use std::path::Path;
use vertex_core::{CancelToken, Format, Options, Registry};

/// A minimal valid PDF with one line of Helvetica text per page.
fn write_pdf(path: &Path, pages: &[&str]) {
    let n = pages.len();
    let mut objects: Vec<String> = Vec::new();
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into());
    for (i, text) in pages.iter().enumerate() {
        let content_id = 5 + i * 2;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>"
        ));
        let stream = format!("BT /F1 24 Tf 72 760 Td ({text}) Tj ET");
        objects.push(format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1)
            .as_bytes(),
    );
    std::fs::write(path, out).unwrap();
}

fn sha(path: &Path) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    Sha256::digest(std::fs::read(path).unwrap()).to_vec()
}

#[test]
fn multi_page_pdf_becomes_a_folder_of_page_images() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bao cao.pdf");
    write_pdf(&input, &["Trang 1", "Trang 2", "Trang 3"]);
    let before = sha(&input);
    let out = Registry::default()
        .convert(&input, Format::Png, &Options::default(), &|_| {}, &CancelToken::new())
        .unwrap();
    assert_eq!(out, dir.path().join("bao cao"));
    let mut names: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["bao cao-01.png", "bao cao-02.png", "bao cao-03.png"]);
    let page = image::open(out.join("bao cao-02.png")).unwrap();
    // A4 at the default 200 DPI.
    assert_eq!((page.width(), page.height()), (1653, 2339));
    assert_eq!(sha(&input), before, "source PDF must not change");
    // Nothing but the input and the new folder is left behind.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn an_existing_folder_is_never_reused() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("doc.pdf");
    write_pdf(&input, &["A", "B"]);
    std::fs::create_dir(dir.path().join("doc")).unwrap();
    std::fs::write(dir.path().join("doc").join("keep.txt"), "mine").unwrap();
    let out = Registry::default()
        .convert(&input, Format::Jpg, &Options::default(), &|_| {}, &CancelToken::new())
        .unwrap();
    assert_eq!(out, dir.path().join("doc (1)"));
    assert_eq!(std::fs::read_to_string(dir.path().join("doc").join("keep.txt")).unwrap(), "mine");
    assert!(out.join("doc-01.jpg").is_file() && out.join("doc-02.jpg").is_file());
}

#[test]
fn single_page_pdf_stays_a_single_image() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("one.pdf");
    write_pdf(&input, &["Hello"]);
    let out = Registry::default()
        .convert(&input, Format::Webp, &Options::default(), &|_| {}, &CancelToken::new())
        .unwrap();
    assert_eq!(out, dir.path().join("one.webp"));
    assert!(image::open(&out).is_ok());
}

#[test]
fn pdf_text_comes_from_every_page() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("t.pdf");
    write_pdf(&input, &["First page", "Second page"]);
    let out = Registry::default()
        .convert(&input, Format::Txt, &Options::default(), &|_| {}, &CancelToken::new())
        .unwrap();
    let text = std::fs::read_to_string(out).unwrap();
    assert!(text.contains("First page") && text.contains("Second page"), "{text:?}");
}

#[test]
fn a_broken_pdf_fails_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bad.pdf");
    std::fs::write(&input, b"%PDF-1.4\nnot really a pdf").unwrap();
    let result = Registry::default().convert(
        &input,
        Format::Png,
        &Options::default(),
        &|_| {},
        &CancelToken::new(),
    );
    assert!(result.is_err());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no partial output");
}

#[test]
fn pdf_becomes_an_editable_docx() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("w.pdf");
    write_pdf(&input, &["Hello Word", "Second page & more"]);
    let out = Registry::default()
        .convert(&input, Format::Docx, &Options::default(), &|_| {}, &CancelToken::new())
        .unwrap();
    assert_eq!(out, dir.path().join("w.docx"));
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml).unwrap();
    assert!(xml.contains("Hello Word"));
    assert!(xml.contains("Second page &amp; more"));
    // Each PDF page is its own Word section with the PDF paper size.
    assert_eq!(xml.matches("<w:sectPr>").count(), 2);
    assert!(xml.contains(r#"<w:pgSz w:w="11900" w:h="16840"/>"#));
    assert!(xml.contains(r#"<w:sz w:val="48"/>"#), "24 pt Helvetica keeps its size");
    assert!(xml.contains(r#"w:ascii="Helvetica""#));
}
