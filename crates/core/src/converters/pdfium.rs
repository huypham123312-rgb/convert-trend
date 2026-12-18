//! PDF pages to images and text with PDFium (BSD/Apache), which the installer
//! ships in `bin/`. Replaces Poppler, which is GPL and rendered only page 1.
//! PDF → Word layout rules live in `pdf_layout.rs`.
use super::docx_writer::write_docx;
use super::image::PureRustImageConverter;
use super::pdf_layout::{family_name, is_bold_name, is_designed, is_italic_name, layout_page, Glyph, PageImage, PageInput, Rect, Style};
use super::render::RASTER_TARGETS;
use crate::{Availability, CancelToken, Converter, Format, Options, Result, VertexError};
use pdfium_render::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Rendered pages are capped so a poster-sized page cannot exhaust memory.
const MAX_PAGE_PIXELS: i32 = 10_000;

fn library_path() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(base) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)) {
        candidates.push(base.join("bin").join("pdfium.dll"));
        candidates.push(base.join("pdfium.dll"));
    }
    // Tests and `tauri dev` run from target/, before anything is installed.
    #[cfg(debug_assertions)]
    candidates.push(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engines/pdfium/bin/pdfium.dll"),
    );
    candidates.into_iter().find(|p| p.is_file())
}

/// pdfium-render binds the library once per process, and PDFium itself is not
/// re-entrant, so one instance is shared and every call holds `LOCK`.
static PDFIUM: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

fn with_pdfium<T>(f: impl FnOnce(&Pdfium) -> Result<T>) -> Result<T> {
    let pdfium = PDFIUM.get_or_init(|| {
        let path = library_path().ok_or("pdfium.dll not found")?;
        Pdfium::bind_to_library(&path)
            .map(Pdfium::new)
            .map_err(|e| e.to_string())
    });
    let pdfium = pdfium
        .as_ref()
        .map_err(|e| VertexError::EngineMissing(format!("PDFium: {e}")))?;
    let _guard = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    f(pdfium)
}

fn availability() -> Availability {
    if library_path().is_some() {
        Availability::Ok
    } else {
        Availability::Missing(
            "Thiếu PDFium đi kèm app. Hãy cài lại Convert Trend. / Bundled PDFium is missing; reinstall Convert Trend.".into(),
        )
    }
}

fn open<'a>(pdfium: &'a Pdfium, input: &Path) -> Result<PdfDocument<'a>> {
    pdfium.load_pdf_from_file(input, None).map_err(|e| match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            VertexError::Encoding(
                "PDF có mật khẩu, hãy mở khoá trước. / The PDF is password-protected.".into(),
            )
        }
        other => VertexError::Encoding(format!("PDFium: {other}")),
    })
}

fn pdfium_error(e: PdfiumError) -> VertexError {
    VertexError::Encoding(format!("PDFium: {e}"))
}

pub struct PdfiumImageConverter;
impl Converter for PdfiumImageConverter {
    fn name(&self) -> &'static str {
        "PdfiumImageConverter"
    }
    fn sources(&self) -> &[Format] {
        &[Format::Pdf]
    }
    fn targets(&self, _: Format) -> Vec<Format> {
        RASTER_TARGETS.to_vec()
    }
    fn available(&self) -> Availability {
        availability()
    }
    /// Page 1 goes to `output`. A multi-page PDF also fills
    /// [`crate::path_utils::pages_dir`], which the pipeline publishes as a folder.
    fn convert(
        &self,
        input: &Path,
        output: &Path,
        opts: &Options,
        progress: &dyn Fn(f32),
        cancel: &CancelToken,
    ) -> Result<()> {
        cancel.check()?;
        crate::path_utils::ensure_distinct(input, output)?;
        let opts = opts.normalized();
        let target = Format::from_path_extension(output)
            .ok_or_else(|| VertexError::UnrecognizedFormat(output.to_path_buf()))?;
        let work = tempfile::tempdir().map_err(|source| VertexError::Io {
            path: std::env::temp_dir(),
            source,
        })?;
        let pages_dir = crate::path_utils::pages_dir(output);
        with_pdfium(|pdfium| {
            let document = open(pdfium, input)?;
            let pages = document.pages();
            let count = usize::try_from(pages.len()).unwrap_or(0);
            if count == 0 {
                return Err(VertexError::Encoding("PDF không có trang nào. / The PDF has no pages.".into()));
            }
            if count > 1 {
                std::fs::create_dir(&pages_dir).map_err(|source| VertexError::Io {
                    path: pages_dir.clone(),
                    source,
                })?;
            }
            let config = PdfRenderConfig::new()
                .scale_page_by_factor(opts.dpi as f32 / 72.0)
                .set_maximum_width(MAX_PAGE_PIXELS)
                .set_maximum_height(MAX_PAGE_PIXELS)
                .render_form_data(true);
            for (index, page) in pages.iter().enumerate() {
                cancel.check()?;
                let png = work.path().join(format!("{index}.png"));
                page.render_with_config(&config)
                    .and_then(|bitmap| bitmap.as_image())
                    .map_err(pdfium_error)?
                    .save(&png)
                    .map_err(|e| VertexError::Encoding(format!("PNG: {e}")))?;
                let page_out = if count > 1 {
                    pages_dir.join(format!("{:04}.{}", index + 1, target.extension()))
                } else {
                    output.to_path_buf()
                };
                let step = |p: f32| progress((index as f32 + p) / count as f32);
                PureRustImageConverter.convert(&png, &page_out, &opts, &step, cancel)?;
                let _ = std::fs::remove_file(&png);
            }
            Ok(())
        })?;
        if count_files(&pages_dir) > 1 {
            let first = pages_dir.join(format!("0001.{}", target.extension()));
            std::fs::copy(&first, output).map_err(|source| VertexError::Io {
                path: output.to_path_buf(),
                source,
            })?;
        }
        progress(1.0);
        Ok(())
    }
}

fn count_files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map(|d| d.flatten().count()).unwrap_or(0)
}

pub struct PdfiumTextConverter;
impl Converter for PdfiumTextConverter {
    fn name(&self) -> &'static str {
        "PdfiumTextConverter"
    }
    fn sources(&self) -> &[Format] {
        &[Format::Pdf]
    }
    fn targets(&self, _: Format) -> Vec<Format> {
        vec![Format::Txt]
    }
    fn available(&self) -> Availability {
        availability()
    }
    fn convert(
        &self,
        input: &Path,
        output: &Path,
        _: &Options,
        progress: &dyn Fn(f32),
        cancel: &CancelToken,
    ) -> Result<()> {
        cancel.check()?;
        crate::path_utils::ensure_distinct(input, output)?;
        let text = with_pdfium(|pdfium| page_texts(pdfium, input, progress, cancel))?;
        // Normalise PDFium's CRLF so the file matches the rest of the app's text output.
        let text = text.join("\n\n").replace("\r\n", "\n");
        std::fs::write(output, text).map_err(|source| VertexError::Io {
            path: output.to_path_buf(),
            source,
        })?;
        progress(1.0);
        Ok(())
    }
}

/// Plain text of each page, in reading order as PDFium extracts it.
pub(crate) fn page_texts(
    pdfium: &Pdfium,
    input: &Path,
    progress: &dyn Fn(f32),
    cancel: &CancelToken,
) -> Result<Vec<String>> {
    let document = open(pdfium, input)?;
    let pages = document.pages();
    let count = usize::try_from(pages.len()).unwrap_or(0).max(1);
    let mut out = Vec::with_capacity(count);
    for (index, page) in pages.iter().enumerate() {
        cancel.check()?;
        out.push(page.text().map_err(pdfium_error)?.all());
        progress((index + 1) as f32 / count as f32 * 0.95);
    }
    Ok(out)
}


/// PDF → editable Word that keeps the look: fonts, sizes, colours, alignment,
/// ruled tables and pictures, one Word section per PDF page. Driving Microsoft
/// Word to do this hangs on hidden dialogs (see rules/bay-da-gap.md).
pub struct PdfiumDocxConverter;
impl Converter for PdfiumDocxConverter {
    fn name(&self) -> &'static str {
        "PdfiumDocxConverter"
    }
    fn sources(&self) -> &[Format] {
        &[Format::Pdf]
    }
    fn targets(&self, _: Format) -> Vec<Format> {
        vec![Format::Docx]
    }
    fn available(&self) -> Availability {
        availability()
    }
    fn convert(
        &self,
        input: &Path,
        output: &Path,
        _: &Options,
        progress: &dyn Fn(f32),
        cancel: &CancelToken,
    ) -> Result<()> {
        cancel.check()?;
        crate::path_utils::ensure_distinct(input, output)?;
        let pages = with_pdfium(|pdfium| {
            let document = open(pdfium, input)?;
            let pages = document.pages();
            let count = usize::try_from(pages.len()).unwrap_or(0).max(1);
            let mut out = Vec::with_capacity(count);
            for index in 0..pages.len() {
                cancel.check()?;
                let mut page = pages.get(index).map_err(pdfium_error)?;
                let mut input = read_page(&document, &page)?;
                if is_designed(&input) || layout_page(&input).overflows {
                    let backdrop = render_without_text(&mut page)?;
                    input.images = vec![backdrop];
                    input.designed = true;
                }
                out.push(input);
                progress((index + 1) as f32 / count as f32 * 0.9);
            }
            Ok(out)
        })?;
        if pages.iter().all(|p| p.glyphs.is_empty()) {
            return Err(VertexError::Encoding(
                "PDF này không có chữ (có thể là bản scan). Hãy đổi sang ảnh. / This PDF has no text (likely scanned); convert it to images instead.".into(),
            ));
        }
        let pages: Vec<_> = pages
            .into_iter()
            .map(|page| {
                let layout = layout_page(&page);
                (page, layout)
            })
            .collect();
        cancel.check()?;
        write_docx(output, &pages)?;
        progress(1.0);
        Ok(())
    }
}

/// Designed pages keep their look as one picture; 150 DPI stays sharp on
/// screen and in print without making the file heavy.
const BACKDROP_DPI: f32 = 150.0;

/// Everything on the page except the text, as a JPEG. Changes the page in
/// memory only; the document is never saved.
fn render_without_text(page: &mut PdfPage) -> Result<PageImage> {
    page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
    let objects = page.objects_mut();
    for index in (0..objects.len()).rev() {
        let is_text = objects.get(index).is_ok_and(|o| o.object_type() == PdfPageObjectType::Text);
        if is_text {
            objects.remove_object_at_index(index).map_err(pdfium_error)?;
        }
    }
    let config = PdfRenderConfig::new()
        .scale_page_by_factor(BACKDROP_DPI / 72.0)
        .set_maximum_width(MAX_PAGE_PIXELS)
        .set_maximum_height(MAX_PAGE_PIXELS);
    let picture = page.render_with_config(&config).and_then(|b| b.as_image()).map_err(pdfium_error)?;
    let mut data = std::io::Cursor::new(Vec::new());
    picture
        .to_rgb8()
        .write_to(&mut data, ::image::ImageFormat::Jpeg)
        .map_err(|e| VertexError::Encoding(format!("JPEG: {e}")))?;
    let rect = Rect { x0: 0.0, y0: 0.0, x1: page.width().value, y1: page.height().value };
    Ok(PageImage { rect, data: data.into_inner(), ext: "jpeg" })
}

/// Pictures larger than this are scaled down; Word shows them at page size anyway.
const MAX_IMAGE_SIDE: i32 = 3000;

fn read_page(document: &PdfDocument, page: &PdfPage) -> Result<PageInput> {
    let height = page.height().value;
    let mut input = PageInput { width: page.width().value, height, ..Default::default() };
    let mut style_ids: HashMap<(String, i32, bool, bool, [u8; 3]), usize> = HashMap::new();
    let text = page.text().map_err(pdfium_error)?;
    let mut pending_space = false;
    let mut invisible = 0usize;
    for c in text.chars().iter() {
        let Some(ch) = c.unicode_char() else { continue };
        if ch.is_whitespace() || ch.is_control() {
            // PDFium invents spaces between letter-spaced capitals; the layout
            // measures gaps itself, so only spaces in the file count.
            if !c.is_generated().unwrap_or(false) {
                pending_space = true;
            }
            continue;
        }
        let (Ok(bounds), Ok((_, origin_y))) = (c.loose_bounds(), c.origin()) else { continue };
        let mut size = c.scaled_font_size().value;
        if size <= 0.5 {
            size = (bounds.top().value - bounds.bottom().value).max(1.0);
        }
        let raw = c.font_name();
        let heavy = match c.font_weight() {
            Some(PdfFontWeight::Weight600 | PdfFontWeight::Weight700Bold | PdfFontWeight::Weight800 | PdfFontWeight::Weight900) => true,
            Some(PdfFontWeight::Custom(w)) => w >= 600,
            _ => false,
        };
        let hidden = matches!(c.render_mode(), Ok(PdfPageTextRenderMode::Invisible));
        invisible += usize::from(hidden);
        let color = if hidden {
            [0; 3]
        } else {
            c.fill_color().map_or([0; 3], |c| [c.red(), c.green(), c.blue()])
        };
        let style = Style {
            font: family_name(&raw),
            size: (size * 2.0).round() / 2.0,
            bold: heavy || c.font_is_bold_reenforced() || is_bold_name(&raw),
            italic: c.font_is_italic() || is_italic_name(&raw),
            color,
        };
        let key = (style.font.clone(), (style.size * 2.0) as i32, style.bold, style.italic, style.color);
        let next = input.styles.len();
        let id = *style_ids.entry(key).or_insert(next);
        if id == next {
            input.styles.push(style);
        }
        input.glyphs.push(Glyph {
            ch,
            x0: bounds.left().value,
            x1: bounds.right().value,
            baseline: height - origin_y.value,
            size,
            style: id,
            space_before: std::mem::take(&mut pending_space),
        });
    }
    // OCR'd scans: invisible text over a page photo. Keep the text, which is
    // what someone converting to Word wants, and drop the photo of it.
    let ocr_scan = invisible * 2 > input.glyphs.len();
    let page_area = input.width * input.height;
    let to_rect = |left: f32, top: f32, right: f32, bottom: f32| Rect { x0: left, y0: height - top, x1: right, y1: height - bottom };
    for object in page.objects().iter() {
        let Ok(q) = object.bounds() else { continue };
        let rect = to_rect(q.left().value, q.top().value, q.right().value, q.bottom().value);
        if let Some(image) = object.as_image_object() {
            if rect.width() < 2.0 || rect.height() < 2.0 || (ocr_scan && rect.width() * rect.height() > page_area * 0.5) {
                continue;
            }
            if let Some((data, ext)) = encode_image(document, image) {
                input.images.push(PageImage { rect, data, ext });
            }
        } else if let Some(path) = object.as_path_object() {
            read_path(path, height, &mut input);
        }
    }
    Ok(input)
}

fn encode_image(document: &PdfDocument, image: &PdfPageImageObject) -> Option<(Vec<u8>, &'static str)> {
    let (w, h) = (image.width().ok()?, image.height().ok()?);
    let scale = (MAX_IMAGE_SIDE as f32 / w.max(h).max(1) as f32).min(1.0);
    let picture = if scale < 1.0 {
        let (sw, sh) = (((w as f32) * scale).max(1.0) as i32, ((h as f32) * scale).max(1.0) as i32);
        image.get_processed_image_with_size(document, sw, sh).ok()?
    } else {
        image.get_processed_image(document).ok()?
    };
    // A JPEG with a soft mask (cut-out portrait) needs PNG to keep its transparency.
    let transparent = picture.color().has_alpha() && picture.to_rgba8().pixels().any(|p| p[3] < 255);
    let photo = !transparent && image.filters().iter().any(|f| f.name() == "DCTDecode");
    let mut data = std::io::Cursor::new(Vec::new());
    if photo {
        picture.to_rgb8().write_to(&mut data, ::image::ImageFormat::Jpeg).ok()?;
        Some((data.into_inner(), "jpeg"))
    } else {
        picture.write_to(&mut data, ::image::ImageFormat::Png).ok()?;
        Some((data.into_inner(), "png"))
    }
}

/// Stroked straight lines and thin filled bars become rules (table borders);
/// other filled rectangles become possible cell shading.
fn read_path(path: &PdfPagePathObject, height: f32, input: &mut PageInput) {
    let filled = path.fill_mode().is_ok_and(|m| m != PdfPathFillMode::None);
    let stroked = path.is_stroked().unwrap_or(false);
    if !filled && !stroked {
        return;
    }
    let Ok(matrix) = path.matrix() else { return };
    let fill = path.fill_color().map_or([0; 3], |c| [c.red(), c.green(), c.blue()]);
    let mut subpaths: Vec<Vec<(f32, f32)>> = Vec::new();
    // Curves are never table borders, but they are shapes Word loses.
    let mut curved: Vec<bool> = Vec::new();
    for segment in path.segments().transform(matrix).iter() {
        let (x, y) = segment.point();
        let point = (x.value, height - y.value);
        match segment.segment_type() {
            PdfPathSegmentType::MoveTo => {
                subpaths.push(vec![point]);
                curved.push(false);
            }
            kind => {
                if subpaths.is_empty() {
                    subpaths.push(Vec::new());
                    curved.push(false);
                }
                subpaths.last_mut().unwrap().push(point);
                if kind == PdfPathSegmentType::BezierTo {
                    *curved.last_mut().unwrap() = true;
                }
            }
        }
        if segment.is_close() {
            if let Some(s) = subpaths.last_mut() {
                let start = s[0];
                s.push(start);
            }
        }
    }
    let axis_rect = |a: (f32, f32), b: (f32, f32)| {
        let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
        let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
        Rect { x0, y0, x1, y1 }
    };
    for (s, curved) in subpaths.into_iter().zip(curved) {
        let bbox = s.iter().skip(1).fold(axis_rect(s[0], s[0]), |r, &p| Rect {
            x0: r.x0.min(p.0),
            y0: r.y0.min(p.1),
            x1: r.x1.max(p.0),
            y1: r.y1.max(p.1),
        });
        let thin = bbox.width() <= 2.5 || bbox.height() <= 2.5;
        if curved || (filled && !thin && s.len() > 6) {
            if !thin {
                input.shape_area += bbox.width() * bbox.height();
            }
            continue;
        }
        if filled && thin && (bbox.width() > 2.0 || bbox.height() > 2.0) {
            input.rules.push(bbox);
        } else if filled && !thin && s.len() <= 6 {
            input.fills.push((bbox, fill));
        }
        if stroked {
            for pair in s.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let straight = (a.0 - b.0).abs() < 0.5 || (a.1 - b.1).abs() < 0.5;
                let r = axis_rect(a, b);
                if straight && (r.width() > 2.0 || r.height() > 2.0) {
                    input.rules.push(Rect { x0: r.x0 - 0.25, y0: r.y0 - 0.25, x1: r.x1 + 0.25, y1: r.y1 + 0.25 });
                }
            }
        }
    }
}
