//! Writes [`PageLayout`]s as a DOCX package: one Word section per PDF page so
//! each keeps its own paper size and margins.
use super::pdf_layout::{Align, Block, Cell, PageInput, PageLayout, Para, Run, RunText, Style, TabKind, Table, VMerge};
use crate::{Result, VertexError};
use std::fmt::Write as _;
use std::path::Path;

pub fn xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push(' '),
            // XML 1.0 forbids other control characters.
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn tw(pt: f32) -> i64 {
    (pt * 20.0).round() as i64
}

fn emu(pt: f32) -> i64 {
    (pt * 12700.0).round() as i64
}

struct Media {
    /// (rId, file name, bytes)
    files: Vec<(String, String, Vec<u8>)>,
    next_id: usize,
}

struct Writer<'a> {
    page: &'a PageInput,
    /// Global image file index for each image on this page, filled on first use.
    image_rids: Vec<Option<String>>,
    media: &'a mut Media,
}

impl Writer<'_> {
    fn rid(&mut self, index: usize) -> String {
        if let Some(rid) = &self.image_rids[index] {
            return rid.clone();
        }
        let image = &self.page.images[index];
        let n = self.media.files.len() + 1;
        let rid = format!("rIdImg{n}");
        self.media.files.push((rid.clone(), format!("image{n}.{}", image.ext), image.data.clone()));
        self.image_rids[index] = Some(rid.clone());
        rid
    }

    fn next_id(&mut self) -> usize {
        self.media.next_id += 1;
        self.media.next_id
    }

    fn graphic(&mut self, index: usize, cx: i64, cy: i64, id: usize) -> String {
        let rid = self.rid(index);
        format!(
            r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="Picture {id}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"#
        )
    }

    fn inline_image(&mut self, index: usize, w: f32, h: f32) -> String {
        let (cx, cy, id) = (emu(w), emu(h), self.next_id());
        let graphic = self.graphic(index, cx, cy, id);
        format!(
            r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{id}" name="Picture {id}"/><wp:cNvGraphicFramePr/>{graphic}</wp:inline></w:drawing></w:r>"#
        )
    }

    fn floating_image(&mut self, index: usize, x: f32, y: f32, w: f32, h: f32, behind: bool) -> String {
        let behind = u8::from(behind);
        let (cx, cy, id) = (emu(w), emu(h), self.next_id());
        let (ox, oy) = (emu(x), emu(y));
        let graphic = self.graphic(index, cx, cy, id);
        format!(
            r#"<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{id}" behindDoc="{behind}" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="page"><wp:posOffset>{ox}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{oy}</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{id}" name="Picture {id}"/><wp:cNvGraphicFramePr/>{graphic}</wp:anchor></w:drawing></w:r>"#
        )
    }

    /// A borderless text box at a fixed page position, in front of the
    /// page picture. Paragraph frames (`w:framePr`) were tried first:
    /// LibreOffice anchors them to the next paragraph, which pushed every
    /// frame onto the following page.
    fn text_box(&mut self, p: &Para, x: f32, y: f32, w: f32) -> String {
        let h = p.line.unwrap_or(12.0);
        let (ox, oy, cx, cy, id) = (emu(x), emu(y), emu(w), emu(h), self.next_id());
        let mut inner = p.clone();
        inner.frame = None;
        let body = self.para(&inner, "", None);
        format!(
            r#"<w:r><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{id}" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="page"><wp:posOffset>{ox}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="page"><wp:posOffset>{oy}</wp:posOffset></wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="{id}" name="Text {id}"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></wps:spPr><wps:txbx><w:txbxContent>{body}</w:txbxContent></wps:txbx><wps:bodyPr rot="0" vert="horz" wrap="square" lIns="0" tIns="0" rIns="0" bIns="0" anchor="t"><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#
        )
    }

    fn run_props(&self, style: &Style, spacing: f32) -> String {
        let mut out = String::from("<w:rPr>");
        let font = xml_text(&style.font);
        if !font.is_empty() {
            let _ = write!(out, r#"<w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}" w:eastAsia="{font}"/>"#);
        }
        if style.bold {
            out.push_str("<w:b/><w:bCs/>");
        }
        if style.italic {
            out.push_str("<w:i/><w:iCs/>");
        }
        if style.color != [0, 0, 0] {
            let [r, g, b] = style.color;
            let _ = write!(out, r#"<w:color w:val="{r:02X}{g:02X}{b:02X}"/>"#);
        }
        if spacing != 0.0 {
            let _ = write!(out, r#"<w:spacing w:val="{}"/>"#, tw(spacing));
        }
        let half_points = (style.size * 2.0).round().clamp(2.0, 3276.0) as i64;
        let _ = write!(out, r#"<w:sz w:val="{half_points}"/><w:szCs w:val="{half_points}"/></w:rPr>"#);
        out
    }

    fn run(&self, run: &Run) -> String {
        let fallback = Style { font: String::new(), size: 11.0, bold: false, italic: false, color: [0; 3] };
        let style = self.page.styles.get(run.style).unwrap_or(&fallback);
        let body = match &run.text {
            RunText::Text(t) => format!(r#"<w:t xml:space="preserve">{}</w:t>"#, xml_text(t)),
            RunText::Tab => "<w:tab/>".into(),
        };
        format!("<w:r>{}{body}</w:r>", self.run_props(style, run.spacing))
    }

    fn para(&mut self, p: &Para, extra_runs: &str, sect: Option<&str>) -> String {
        let mut out = String::from(r#"<w:p><w:pPr><w:widowControl w:val="0"/>"#);
        if !p.tabs.is_empty() {
            out.push_str("<w:tabs>");
            for (kind, pos) in &p.tabs {
                let val = match kind {
                    TabKind::Left => "left",
                    TabKind::Right => "right",
                };
                let _ = write!(out, r#"<w:tab w:val="{val}" w:pos="{}"/>"#, tw(*pos));
            }
            out.push_str("</w:tabs>");
        }
        match p.line {
            Some(line) => {
                let _ = write!(
                    out,
                    r#"<w:spacing w:before="{}" w:after="0" w:line="{}" w:lineRule="exact"/>"#,
                    tw(p.before),
                    tw(line).max(20)
                );
            }
            None => {
                let _ = write!(out, r#"<w:spacing w:before="{}" w:after="0" w:line="240" w:lineRule="auto"/>"#, tw(p.before));
            }
        }
        let (left, first) = (tw(p.indent_left), tw(p.first_line));
        if first < 0 {
            let _ = write!(out, r#"<w:ind w:left="{left}" w:hanging="{}"/>"#, -first);
        } else {
            let _ = write!(out, r#"<w:ind w:left="{left}" w:firstLine="{first}"/>"#);
        }
        let jc = match p.align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Both => "both",
        };
        let _ = write!(out, r#"<w:jc w:val="{jc}"/>"#);
        if p.runs.is_empty() && p.image.is_none() {
            // Keeps a spacer from taking the default 11 pt line height.
            out.push_str(r#"<w:rPr><w:sz w:val="2"/><w:szCs w:val="2"/></w:rPr>"#);
        }
        if let Some(sect) = sect {
            out.push_str(sect);
        }
        out.push_str("</w:pPr>");
        out.push_str(extra_runs);
        if let Some((index, w, h)) = p.image {
            out.push_str(&self.inline_image(index, w, h));
        }
        for run in &p.runs {
            out.push_str(&self.run(run));
        }
        out.push_str("</w:p>");
        out
    }

    fn table(&mut self, t: &Table) -> String {
        let width: f32 = t.cols.iter().sum();
        let mut out = format!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="{}" w:type="dxa"/><w:tblInd w:w="{}" w:type="dxa"/><w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="{pad}" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="{pad}" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#,
            tw(width),
            tw(t.indent),
            pad = tw(super::pdf_layout::CELL_PAD),
        );
        for col in &t.cols {
            let _ = write!(out, r#"<w:gridCol w:w="{}"/>"#, tw(*col));
        }
        out.push_str("</w:tblGrid>");
        for (height, cells) in &t.rows {
            let _ = write!(out, r#"<w:tr><w:trPr><w:trHeight w:val="{}" w:hRule="atLeast"/></w:trPr>"#, tw(*height));
            let mut col = 0;
            for cell in cells {
                out.push_str(&self.cell(t, col, cell));
                col += cell.span;
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
        out
    }

    fn cell(&mut self, t: &Table, col: usize, cell: &Cell) -> String {
        let width: f32 = t.cols[col..col + cell.span].iter().sum();
        let mut out = format!(r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/>"#, tw(width));
        if cell.span > 1 {
            let _ = write!(out, r#"<w:gridSpan w:val="{}"/>"#, cell.span);
        }
        match cell.vmerge {
            VMerge::None => {}
            VMerge::Restart => out.push_str(r#"<w:vMerge w:val="restart"/>"#),
            VMerge::Continue => out.push_str("<w:vMerge/>"),
        }
        out.push_str("<w:tcBorders>");
        for (side, on) in ["top", "right", "bottom", "left"].iter().zip(cell.borders) {
            if on {
                let _ = write!(out, r#"<w:{side} w:val="single" w:sz="4" w:space="0" w:color="000000"/>"#);
            } else {
                let _ = write!(out, r#"<w:{side} w:val="nil"/>"#);
            }
        }
        out.push_str("</w:tcBorders>");
        if let Some([r, g, b]) = cell.fill {
            let _ = write!(out, r#"<w:shd w:val="clear" w:color="auto" w:fill="{r:02X}{g:02X}{b:02X}"/>"#);
        }
        out.push_str("</w:tcPr>");
        for p in &cell.paras {
            out.push_str(&self.para(p, "", None));
        }
        out.push_str("</w:tc>");
        out
    }
}

fn sect_pr(layout: &PageLayout) -> String {
    let [top, right, bottom, left] = layout.margins.map(tw);
    let (w, h) = (tw(layout.width), tw(layout.height));
    let orient = if w > h { r#" w:orient="landscape""# } else { "" };
    format!(
        r#"<w:sectPr><w:type w:val="nextPage"/><w:pgSz w:w="{w}" w:h="{h}"{orient}/><w:pgMar w:top="{top}" w:right="{right}" w:bottom="{bottom}" w:left="{left}" w:header="0" w:footer="0" w:gutter="0"/></w:sectPr>"#
    )
}

fn page_body(writer: &mut Writer, layout: &PageLayout, last_page: bool) -> String {
    let mut floating = String::new();
    for &(index, r, behind) in &layout.floating {
        floating.push_str(&writer.floating_image(index, r.x0, r.y0, r.width(), r.height(), behind));
    }
    let mut blocks = Vec::new();
    for block in &layout.blocks {
        match block {
            Block::Para(p) if p.frame.is_some() => {
                let (x, y, w) = p.frame.unwrap_or_default();
                floating.push_str(&writer.text_box(p, x, y, w));
            }
            other => blocks.push(other.clone()),
        }
    }
    // Floating pictures and text boxes need a paragraph to anchor to; a
    // section break needs the page to end in one.
    if !matches!(blocks.first(), Some(Block::Para(_))) && !floating.is_empty() {
        blocks.insert(0, Block::Para(empty_para()));
    }
    if !matches!(blocks.last(), Some(Block::Para(_))) {
        blocks.push(Block::Para(empty_para()));
    }
    let sect = (!last_page).then(|| sect_pr(layout));
    let count = blocks.len();
    let mut out = String::new();
    for (i, block) in blocks.iter().enumerate() {
        match block {
            Block::Para(p) => {
                let runs = if i == 0 { floating.as_str() } else { "" };
                let sect = if i + 1 == count { sect.as_deref() } else { None };
                out.push_str(&writer.para(p, runs, sect));
            }
            Block::Table(t) => out.push_str(&writer.table(t)),
        }
    }
    out
}

fn empty_para() -> Para {
    Para {
        runs: Vec::new(),
        align: Align::Left,
        indent_left: 0.0,
        first_line: 0.0,
        before: 0.0,
        line: Some(1.0),
        tabs: Vec::new(),
        image: None,
        frame: None,
    }
}

const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape""#;

pub fn write_docx(output: &Path, pages: &[(PageInput, PageLayout)]) -> Result<()> {
    use std::io::Write;
    let mut media = Media { files: Vec::new(), next_id: 0 };
    let mut body = String::new();
    for (i, (input, layout)) in pages.iter().enumerate() {
        let mut writer = Writer { page: input, image_rids: vec![None; input.images.len()], media: &mut media };
        body.push_str(&page_body(&mut writer, layout, i + 1 == pages.len()));
    }
    let final_sect = pages
        .last()
        .map(|(_, l)| sect_pr(l).replace(r#"<w:type w:val="nextPage"/>"#, ""))
        .unwrap_or_default();
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {NS}><w:body>{body}{final_sect}</w:body></w:document>"#
    );
    let mut rels = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rIdSettings" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>"#,
    );
    for (rid, name, _) in &media.files {
        let _ = write!(
            rels,
            r#"<Relationship Id="{rid}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{name}"/>"#
        );
    }
    rels.push_str("</Relationships>");

    let parts: [(&str, &str); 6] = [
        (
            "[Content_Types].xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="jpeg" ContentType="image/jpeg"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/></Types>"#,
        ),
        (
            "_rels/.rels",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
        ),
        // Without defaults Word adds 8 pt after every paragraph and 1.08 line spacing.
        (
            "word/styles.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Arial" w:eastAsia="Arial"/><w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="40" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="40" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style></w:styles>"#,
        ),
        // Word 2013+ layout: the table border sits at its indent, not one cell margin left of it.
        (
            "word/settings.xml",
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#,
        ),
        ("word/_rels/document.xml.rels", &rels),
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
    // Pictures are already compressed.
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (_, name, data) in &media.files {
        zip.start_file(format!("word/media/{name}"), stored).map_err(zip_err)?;
        zip.write_all(data).map_err(io)?;
    }
    zip.finish().map_err(zip_err)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_special_and_control_characters_are_safe() {
        assert_eq!(xml_text("a<b>&c\u{0}\td\""), "a&lt;b&gt;&amp;c d&quot;");
    }
}
