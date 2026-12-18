//! A route owns one private workspace on the destination volume. A successful
//! converter must create its output there, including for a valid empty document.
use crate::converter::DetectedInput;
use crate::path_utils::{ensure_distinct, parent_dir};
use crate::{
    resolve_target_path, CancelToken, CollisionPolicy, Converter, Format, Options, Result,
    VertexError,
};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub(crate) fn execute(
    source: &Path,
    from: Format,
    target: Format,
    opts: &Options,
    route: &[(Format, &dyn Converter)],
    progress: &dyn Fn(f32),
    cancel: &CancelToken,
) -> Result<PathBuf> {
    let mut destination = resolve_target_path(source, target, opts)?;
    let directory = parent_dir(&destination);
    let io = |source| VertexError::Io {
        path: directory.into(),
        source,
    };
    let mut builder = tempfile::Builder::new();
    builder.prefix(".vertex-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let workspace = builder.tempdir_in(directory).map_err(io)?;
    let mut current = source.to_owned();
    let mut current_format = from;
    for (index, (format, converter)) in route.iter().enumerate() {
        cancel.check()?;
        let output = workspace
            .path()
            .join(format!("{index}.{}", format.extension()));
        converter.convert_detected(
            DetectedInput {
                path: &current,
                format: current_format,
            },
            &output,
            opts,
            &|p| {
                if p.is_finite() {
                    progress(((index as f32 + p.clamp(0.0, 1.0)) / route.len() as f32).min(0.99));
                }
            },
            cancel,
        )?;
        cancel.check()?;
        validate_output(&output, *format, cancel)?;
        ensure_distinct(source, &output)?;
        current = output;
        current_format = *format;
    }

    // A multi-page result (PDF → images) is published as a folder instead.
    let pages = crate::path_utils::pages_dir(&current);
    if pages.is_dir() {
        let folder = crate::path_utils::publish_pages(source, &pages, opts)?;
        progress(1.0);
        return Ok(folder);
    }

    let mut staged = tempfile::TempPath::try_from_path(current).map_err(io)?;
    loop {
        cancel.check()?;
        ensure_distinct(source, &destination)?;
        let result = match opts.collision_policy {
            CollisionPolicy::Overwrite => staged.persist(&destination),
            _ => staged.persist_noclobber(&destination),
        };
        match result {
            Ok(()) => {
                progress(1.0);
                return Ok(destination);
            }
            Err(error)
                if error.error.kind() == io::ErrorKind::AlreadyExists
                    && opts.collision_policy == CollisionPolicy::RenameWithSuffix =>
            {
                staged = error.path;
                destination = resolve_target_path(source, target, opts)?;
            }
            Err(error) => {
                return Err(VertexError::Io {
                    path: destination,
                    source: error.error,
                })
            }
        }
    }
}

fn validate_output(path: &Path, format: Format, cancel: &CancelToken) -> Result<()> {
    let io = |source| VertexError::Io {
        path: path.into(),
        source,
    };
    let invalid = |reason: &str| VertexError::InvalidOutput {
        format,
        reason: reason.into(),
    };
    let meta = fs::symlink_metadata(path).map_err(io)?;
    if !meta.is_file() {
        return Err(invalid("expected a regular file"));
    }
    use Format::*;
    if matches!(format, Txt | Md | Html | Csv | Tsv | Toml | Yaml) {
        // Empty text, a headerless empty table, and an empty mapping are valid.
        return Ok(());
    }
    if meta.len() == 0 {
        return Err(invalid("empty file"));
    }
    let mut reader = BufReader::new(File::open(path).map_err(io)?);
    let mut prefix = [0; 32];
    let n = meta.len().min(prefix.len() as u64) as usize;
    reader.read_exact(&mut prefix[..n]).map_err(io)?;
    let head = &prefix[..n];
    let signature_ok = match format {
        Png | Jpg | Webp | Bmp | Tiff | Gif | Ico => {
            let guessed =
                image::guess_format(head).map_err(|_| invalid("unrecognized image header"))?;
            if Some(guessed) != image::ImageFormat::from_extension(format.extension()) {
                return Err(invalid("incorrect image format"));
            }
            reader.rewind().map_err(io)?;
            image::ImageReader::with_format(&mut reader, guessed)
                .into_dimensions()
                .map_err(|e| invalid(&e.to_string()))?;
            match format {
                Png => {
                    ends_with(&mut reader, meta.len(), b"\0\0\0\0IEND\xaeB\x60\x82").map_err(io)?
                }
                Jpg => ends_with(&mut reader, meta.len(), b"\xff\xd9").map_err(io)?,
                _ => true,
            }
        }
        Zip | Docx | Dotx | Docm | Dotm | Xlsx | Pptx | Odt | Ott | Ods | Odp | Sxw => {
            let archive = zip::ZipArchive::new(reader).map_err(|e| invalid(&e.to_string()))?;
            let part = match format {
                Zip => return Ok(()),
                Docx | Dotx | Docm | Dotm => "word/document.xml",
                Xlsx => "xl/workbook.xml",
                Pptx => "ppt/presentation.xml",
                _ => "content.xml",
            };
            archive.index_for_name(part).is_some()
        }
        Pdf => {
            let tail_len = meta.len().min(1024) as usize;
            reader.seek(SeekFrom::End(-(tail_len as i64))).map_err(io)?;
            let mut tail = [0; 1024];
            reader.read_exact(&mut tail[..tail_len]).map_err(io)?;
            head.starts_with(b"%PDF-") && tail[..tail_len].trim_ascii_end().ends_with(b"%%EOF")
        }
        Avif | Heic | Mov | Mp4 | M4a | ThreeGp => {
            matches!(head.get(4..8), Some(b"ftyp" | b"moov" | b"wide" | b"mdat"))
        }
        Mkv | Webm => head.starts_with(b"\x1aE\xdf\xa3"),
        Aiff => head.starts_with(b"FORM") && matches!(head.get(8..12), Some(b"AIFF" | b"AIFC")),
        Wav | Avi => {
            (head.starts_with(b"RIFF") || head.starts_with(b"RF64"))
                && head.get(8..12) == Some(if format == Wav { b"WAVE" } else { b"AVI " })
        }
        Aac | Mp3 => {
            head.starts_with(b"ID3") || (n >= 2 && head[0] == 0xff && head[1] & 0xe0 == 0xe0)
        }
        Flac => head.starts_with(b"fLaC"),
        Ogg | Opus => head.starts_with(b"OggS"),
        Flv => head.starts_with(b"FLV"),
        Wma | Wmv => head.starts_with(b"\x30\x26\xb2\x75\x8e\x66\xcf\x11"),
        Ts => head.first() == Some(&0x47) && meta.len() >= 188,
        TarGz | Gz => head.starts_with(b"\x1f\x8b\x08"),
        SevenZ => head.starts_with(b"7z\xbc\xaf\x27\x1c"),
        Doc | Dot | Xls | Ppt => head.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"),
        Rtf => head.starts_with(b"{\\rtf"),
        Json => {
            use serde::Deserialize;
            let mut file = reader.into_inner();
            file.rewind().map_err(io)?;
            let mut parser = serde_json::Deserializer::from_reader(BufReader::new(CheckedRead {
                reader: file,
                cancel,
            }));
            let result = serde::de::IgnoredAny::deserialize(&mut parser).and_then(|_| parser.end());
            cancel.check()?;
            result.map_err(|e| invalid(&e.to_string()))?;
            true
        }
        Xml | Fodt | Svg => {
            reader.rewind().map_err(io)?;
            let mut xml = quick_xml::Reader::from_reader(reader);
            let mut buf = Vec::new();
            let mut depth = 0usize;
            let mut root = false;
            loop {
                use quick_xml::events::Event;
                cancel.check()?;
                match xml
                    .read_event_into(&mut buf)
                    .map_err(|e| invalid(&e.to_string()))?
                {
                    Event::Start(_) | Event::Empty(_) if depth == 0 && root => {
                        return Err(invalid("multiple document elements"))
                    }
                    Event::Start(_) => {
                        root = true;
                        depth += 1;
                    }
                    Event::Empty(_) => root = true,
                    Event::End(_) => {
                        depth = depth
                            .checked_sub(1)
                            .ok_or_else(|| invalid("unexpected closing tag"))?
                    }
                    Event::Text(text) if depth == 0 && !text.as_ref().trim_ascii().is_empty() => {
                        return Err(invalid("text outside document element"))
                    }
                    Event::Eof => break,
                    _ => {}
                }
                buf.clear();
            }
            root && depth == 0
        }
        // These legacy import formats have no registered production encoder.
        Wps | Wpd | Wri => true,
        Txt | Md | Html | Csv | Tsv | Toml | Yaml => true,
    };
    if signature_ok {
        Ok(())
    } else {
        Err(invalid("unexpected or incomplete format structure"))
    }
}

fn ends_with(reader: &mut BufReader<File>, len: u64, suffix: &[u8]) -> io::Result<bool> {
    if len < suffix.len() as u64 {
        return Ok(false);
    }
    reader.seek(SeekFrom::End(-(suffix.len() as i64)))?;
    let mut tail = [0; 12];
    reader.read_exact(&mut tail[..suffix.len()])?;
    Ok(&tail[..suffix.len()] == suffix)
}

struct CheckedRead<'a> {
    reader: File,
    cancel: &'a CancelToken,
}

impl Read for CheckedRead<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other("Conversion cancelled"));
        }
        self.reader.read(buf)
    }
}
