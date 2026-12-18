//! PDF pages to images and text with PDFium (BSD/Apache), which the installer
//! ships in `bin/`. Replaces Poppler, which is GPL and rendered only page 1.
use super::image::PureRustImageConverter;
use super::render::RASTER_TARGETS;
use crate::{Availability, CancelToken, Converter, Format, Options, Result, VertexError};
use pdfium_render::prelude::*;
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

/// PDF → editable Word text. Keeps the words and paragraphs, one Word page per
/// PDF page; layout, tables and images are not rebuilt. Driving Microsoft Word
/// to do this hangs on hidden dialogs (see rules/bay-da-gap.md).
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
        let pages = with_pdfium(|pdfium| page_texts(pdfium, input, progress, cancel))?;
        let paragraphs: Vec<Vec<String>> = pages.iter().map(|p| page_paragraphs(p)).collect();
        if paragraphs.iter().all(Vec::is_empty) {
            return Err(VertexError::Encoding(
                "PDF này không có chữ (có thể là bản scan). Hãy đổi sang ảnh. / This PDF has no text (likely scanned); convert it to images instead.".into(),
            ));
        }
        write_docx(output, &paragraphs)?;
        progress(1.0);
        Ok(())
    }
}

/// Rebuilds paragraphs from PDFium's line-per-row text: a blank line, a line
/// clearly shorter than the page's text width, or a list marker ends one.
fn page_paragraphs(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let width = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let mut out = Vec::new();
    let mut current = String::new();
    let flush = |current: &mut String, out: &mut Vec<String>| {
        if !current.is_empty() {
            out.push(std::mem::take(current));
        }
    };
    for line in lines {
        if line.is_empty() {
            flush(&mut current, &mut out);
            continue;
        }
        let starts_item = line.starts_with(['•', '-', '–', '*', '◦'])
            || line
                .split_once(['.', ')'])
                .is_some_and(|(n, _)| !n.is_empty() && n.len() <= 3 && n.chars().all(|c| c.is_ascii_digit()));
        if starts_item {
            flush(&mut current, &mut out);
        }
        if current.ends_with('-') && !current.ends_with(" -") {
            current.pop();
        } else if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(line);
        if line.chars().count() * 4 < width * 3 {
            flush(&mut current, &mut out);
        }
    }
    flush(&mut current, &mut out);
    out
}

fn xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' => out.push(' '),
            // XML 1.0 forbids other control characters.
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn write_docx(output: &Path, pages: &[Vec<String>]) -> Result<()> {
    use std::io::Write;
    let mut body = String::new();
    for (index, paragraphs) in pages.iter().enumerate() {
        if index > 0 {
            body.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
        }
        for p in paragraphs {
            body.push_str(r#"<w:p><w:r><w:t xml:space="preserve">"#);
            body.push_str(&xml_text(p));
            body.push_str("</w:t></w:r></w:p>");
        }
    }
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1134" w:right="1134" w:bottom="1134" w:left="1134" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:body></w:document>"#
    );
    let parts: [(&str, &str); 3] = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        ("word/document.xml", &document),
    ];
    let io = |source| VertexError::Io {
        path: output.to_path_buf(),
        source,
    };
    let zip_err = |e: zip::result::ZipError| VertexError::Encoding(format!("DOCX: {e}"));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(output).map_err(io)?);
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in parts {
        zip.start_file(name, options).map_err(zip_err)?;
        zip.write_all(content.as_bytes()).map_err(io)?;
    }
    zip.finish().map_err(zip_err)?;
    Ok(())
}

#[cfg(test)]
mod docx_tests {
    use super::*;

    #[test]
    fn wrapped_lines_join_and_short_lines_end_paragraphs() {
        let text = "Báo cáo tháng 12\r\nDoanh thu tăng 15% so với tháng trước, đây là một đoạn dài\r\nđược PDF cắt thành nhiều dòng liền nhau cho tới\r\nhết đoạn.\r\n\r\n• Mục một\r\n• Mục hai";
        assert_eq!(
            page_paragraphs(text),
            [
                "Báo cáo tháng 12",
                "Doanh thu tăng 15% so với tháng trước, đây là một đoạn dài được PDF cắt thành nhiều dòng liền nhau cho tới hết đoạn.",
                "• Mục một",
                "• Mục hai",
            ]
        );
    }

    #[test]
    fn hyphenated_line_breaks_rejoin_words() {
        assert_eq!(
            page_paragraphs("a long line that ends with a split con-\nversion and continues on and on"),
            ["a long line that ends with a split conversion and continues on and on"]
        );
    }

    #[test]
    fn xml_special_and_control_characters_are_safe() {
        assert_eq!(xml_text("a<b>&c\u{0}\td"), "a&lt;b&gt;&amp;c d");
    }
}
