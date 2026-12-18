use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::cancel::CancelToken;
use crate::converter::{Availability, Converter};
use crate::converters::ffmpeg::FfmpegConverter;
use crate::converters::image::PureRustImageConverter;
use crate::detect::detect_format;
use crate::error::{Result, VertexError};
use crate::format::Format;
use crate::options::Options;

pub struct Registry {
    converters: Vec<Arc<dyn Converter>>,
}

impl Default for Registry {
    fn default() -> Self {
        let mut reg = Self::new();
        reg.register(Arc::new(PureRustImageConverter));
        reg.register(Arc::new(FfmpegConverter::default()));
        reg.register(Arc::new(crate::converters::data::DataConverter));
        reg.register(Arc::new(crate::converters::data::TextConverter));
        reg.register(Arc::new(crate::converters::archive::ArchiveConverter));
        reg.register(Arc::new(crate::converters::render::SvgConverter));
        // PDFium (bundled) before Poppler (only if the user installed it).
        reg.register(Arc::new(crate::converters::pdfium::PdfiumImageConverter));
        reg.register(Arc::new(crate::converters::pdfium::PdfiumTextConverter));
        reg.register(Arc::new(crate::converters::render::PdfConverter));
        reg.register(Arc::new(crate::converters::render::PdfTextConverter));
        reg.register(Arc::new(
            crate::converters::pdf_document::PdfDocumentConverter,
        ));
        // After pdf2docx, which rebuilds layout better when a user has installed it.
        reg.register(Arc::new(crate::converters::pdfium::PdfiumDocxConverter));
        reg.register(Arc::new(crate::converters::render::AvifFfmpegConverter));
        reg.register(Arc::new(crate::converters::render::MagickImageConverter(
            Format::Avif,
        )));
        reg.register(Arc::new(crate::converters::render::MagickImageConverter(
            Format::Heic,
        )));
        reg.register(Arc::new(crate::converters::office::OfficeConverter));
        reg
    }
}

impl Registry {
    pub fn new() -> Self {
        Self {
            converters: Vec::new(),
        }
    }

    pub fn register(&mut self, converter: Arc<dyn Converter>) {
        self.converters.push(converter);
    }

    pub(crate) fn declared_targets(&self, from: Format) -> Vec<Format> {
        let preferred = from.category();
        let mut targets: Vec<_> = self
            .converters
            .iter()
            .filter(|c| c.sources().contains(&from))
            .flat_map(|c| c.targets(from))
            .collect();
        targets.sort_unstable_by_key(|&f| target_affinity_key(f, preferred));
        targets.dedup();
        targets
    }

    fn available_target_map(&self, from: Format) -> HashMap<Format, Availability> {
        let mut target_map: HashMap<Format, Availability> = HashMap::new();

        for conv in &self.converters {
            if conv.sources().contains(&from) {
                let targets = conv.targets(from);
                if targets.is_empty()
                    || targets
                        .iter()
                        .all(|t| target_map.get(t).is_some_and(Availability::is_ok))
                {
                    continue;
                }
                let avail = conv.available();
                for target in targets {
                    // If we already have a target, keep the one that is available (Ok)
                    target_map
                        .entry(target)
                        .and_modify(|existing| {
                            if !existing.is_ok() && avail.is_ok() {
                                *existing = avail.clone();
                            }
                        })
                        .or_insert_with(|| avail.clone());
                }
            }
        }

        target_map
    }

    /// Find all target formats available from a source format, with their availability.
    pub fn available_targets(&self, from: Format) -> Vec<(Format, Availability)> {
        // Return sorted by category affinity and format priority
        let mut list: Vec<(Format, Availability)> =
            self.available_target_map(from).into_iter().collect();
        sort_targets_by_affinity(&mut list, from.category());
        list
    }

    /// Find all target formats available for a concrete source file, filtering out
    /// targets whose schema/structure constraints reject the file's content.
    pub fn available_targets_for_path(
        &self,
        from: Format,
        path: &Path,
    ) -> Vec<(Format, Availability)> {
        let mut list = self.available_targets(from);
        if path.is_file() {
            crate::converters::data::filter_data_targets(
                crate::converter::DetectedInput { path, format: from },
                &mut list,
            );
        }
        list
    }

    /// For batch conversion: compute common targets supported across all input formats.
    pub fn batch_targets(&self, formats: &[Format]) -> Vec<(Format, Availability)> {
        if formats.is_empty() {
            return Vec::new();
        }

        let mut common = self.available_target_map(formats[0]);
        let mut seen = HashSet::from([formats[0]]);

        for &fmt in &formats[1..] {
            if common.is_empty() {
                break;
            }
            if !seen.insert(fmt) {
                continue;
            }
            let next_targets = self.available_target_map(fmt);

            common.retain(|target, avail| {
                if let Some(other_avail) = next_targets.get(target) {
                    if !other_avail.is_ok() {
                        *avail = other_avail.clone();
                    }
                    true
                } else {
                    false
                }
            });
        }

        let preferred_cat = formats[0].category();
        let mut list: Vec<(Format, Availability)> = common.into_iter().collect();
        sort_targets_by_affinity(&mut list, preferred_cat);
        list
    }

    /// For batch conversion of concrete files: compute common targets and validate
    /// file-level structure compatibility across every input file.
    pub fn batch_targets_for_paths(
        &self,
        inputs: &[(Format, PathBuf)],
    ) -> Vec<(Format, Availability)> {
        let formats: Vec<Format> = inputs.iter().map(|(fmt, _)| *fmt).collect();
        let mut list = self.batch_targets(&formats);
        for (fmt, path) in inputs {
            if path.is_file() {
                crate::converters::data::filter_data_targets(
                    crate::converter::DetectedInput { path, format: *fmt },
                    &mut list,
                );
            }
        }
        list
    }

    /// Only select engines that are currently usable, including fallbacks.
    pub fn find_converter(&self, from: Format, to: Format) -> Option<Arc<dyn Converter>> {
        self.converters
            .iter()
            .find(|conv| {
                conv.sources().contains(&from)
                    && conv.targets(from).contains(&to)
                    && conv.available().is_ok()
            })
            .cloned()
    }

    pub fn convert(
        &self,
        input: &Path,
        target: Format,
        opts: &Options,
        progress: &dyn Fn(f32),
        cancel: &CancelToken,
    ) -> Result<PathBuf> {
        cancel.check()?;
        let opts = opts.normalized();
        let from = detect_format(input)?;
        let route = self.plan(from, target)?;
        crate::pipeline::execute(input, from, target, &opts, &route, progress, cancel)
    }

    fn plan(&self, from: Format, target: Format) -> Result<Vec<(Format, &dyn Converter)>> {
        let mut missing_reason = None;
        for conv in &self.converters {
            if conv.sources().contains(&from) && conv.targets(from).contains(&target) {
                match conv.available() {
                    Availability::Ok => {
                        return Ok(vec![(target, conv.as_ref())]);
                    }
                    Availability::Missing(reason) if missing_reason.is_none() => {
                        missing_reason = Some(reason);
                    }
                    Availability::Missing(_) => {}
                }
            }
        }
        if let Some(reason) = missing_reason {
            Err(VertexError::EngineMissing(reason))
        } else if let Some(path) = self.find_path(from, target) {
            Ok(path)
        } else {
            Err(VertexError::NoConversionRoute {
                from: from.to_string(),
                to: target.to_string(),
            })
        }
    }

    /// BFS stores predecessor edges rather than cloning a path per visit.
    fn find_path(&self, from: Format, to: Format) -> Option<Vec<(Format, &dyn Converter)>> {
        if from == to {
            return None;
        }
        let mut queue = VecDeque::from([from]);
        let mut predecessors: HashMap<Format, (Format, &dyn Converter)> = HashMap::new();
        let engines: Vec<_> = self
            .converters
            .iter()
            .filter(|c| c.available().is_ok())
            .collect();
        while let Some(current) = queue.pop_front() {
            for &conv in &engines {
                if !conv.sources().contains(&current) {
                    continue;
                }
                for next in conv.targets(current) {
                    if next == from {
                        continue;
                    }
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        predecessors.entry(next)
                    {
                        entry.insert((current, conv.as_ref()));
                        if next == to {
                            let mut path = Vec::new();
                            let mut at = to;
                            while let Some((previous, edge_conv)) = predecessors.remove(&at) {
                                path.push((at, edge_conv));
                                if previous == from {
                                    break;
                                }
                                at = previous;
                            }
                            path.reverse();
                            return Some(path);
                        }
                        queue.push_back(next);
                    }
                }
            }
        }
        None
    }
}

fn target_affinity_key(
    format: Format,
    preferred: crate::format::Category,
) -> (u8, usize, &'static str) {
    (
        if format.category() == preferred {
            0
        } else if format.category() == crate::format::Category::Audio {
            1
        } else {
            2
        },
        format_priority(format),
        format.label(),
    )
}

fn sort_targets_by_affinity(
    targets: &mut [(Format, Availability)],
    preferred: crate::format::Category,
) {
    targets.sort_unstable_by_key(|(format, _)| target_affinity_key(*format, preferred));
}

fn format_priority(fmt: Format) -> usize {
    match fmt {
        // Video priorities (most standard and popular first)
        Format::Mp4 => 1,
        Format::Webm => 2,
        Format::Mov => 3,
        Format::Mkv => 4,
        Format::Avi => 5,
        Format::Gif => 6,
        Format::Wmv => 7,
        Format::Flv => 8,
        Format::Ts => 9,
        Format::ThreeGp => 10,

        // Audio priorities
        Format::Mp3 => 1,
        Format::Wav => 2,
        Format::Flac => 3,
        Format::Aac => 4,
        Format::M4a => 5,
        Format::Ogg => 6,
        Format::Opus => 7,
        Format::Aiff => 8,
        Format::Wma => 9,

        // Image priorities
        Format::Png => 1,
        Format::Jpg => 2,
        Format::Webp => 3,
        Format::Avif => 4,
        Format::Bmp => 5,
        Format::Ico => 6,
        Format::Tiff => 7,
        Format::Svg => 8,
        Format::Heic => 9,

        // Document priorities
        Format::Pdf => 1,
        Format::Docx => 2,
        Format::Txt => 3,
        Format::Md => 4,
        Format::Html => 5,
        Format::Rtf => 6,
        Format::Odt => 7,
        Format::Doc => 8,
        Format::Fodt => 9,
        Format::Dotx => 10,
        Format::Ott => 11,

        // Spreadsheets
        Format::Xlsx => 1,
        Format::Csv => 2,
        Format::Json => 3,
        Format::Tsv => 4,
        Format::Xls => 5,
        Format::Ods => 6,
        Format::Yaml => 7,
        Format::Toml => 8,
        Format::Xml => 9,

        _ => 50,
    }
}
