//! Rebuilds Word structure (paragraphs, tab stops, ruled tables, pictures) from
//! glyph positions on a PDF page. Pure: PDFium extraction lives in `pdfium.rs`,
//! so the layout rules are testable without the library.
//!
//! Coordinates are PDF points measured from the top-left corner of the page.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: [u8; 3],
}

#[derive(Clone, Debug)]
pub struct Glyph {
    pub ch: char,
    pub x0: f32,
    pub x1: f32,
    pub baseline: f32,
    pub size: f32,
    pub style: usize,
    /// The content stream had whitespace right before this glyph.
    pub space_before: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
}

pub struct PageImage {
    pub rect: Rect,
    pub data: Vec<u8>,
    /// `png` or `jpeg`.
    pub ext: &'static str,
}

#[derive(Default)]
pub struct PageInput {
    pub width: f32,
    pub height: f32,
    pub glyphs: Vec<Glyph>,
    pub styles: Vec<Style>,
    pub images: Vec<PageImage>,
    /// Thin filled or stroked shapes: candidate table borders.
    pub rules: Vec<Rect>,
    /// Filled shapes with their colour: candidate cell shading.
    pub fills: Vec<(Rect, [u8; 3])>,
    /// Area of curves and complex filled shapes, which Word cannot rebuild.
    pub shape_area: f32,
    /// The page is a design (slide, poster): `images` holds one picture of
    /// everything but the text, and the text is placed over it.
    pub designed: bool,
}

/// Pages whose look comes from pictures and vector shapes rather than text
/// flow. Rebuilding them as flowing paragraphs loses the shapes and pushes
/// side-by-side text onto extra pages.
pub fn is_designed(page: &PageInput) -> bool {
    let area = page.width * page.height;
    if area <= 0.0 {
        return false;
    }
    let backdrop = page.images.iter().any(|i| i.rect.width() * i.rect.height() >= 0.5 * area);
    let panels: f32 = page
        .fills
        .iter()
        .filter(|(_, color)| *color != [255, 255, 255])
        .map(|(r, _)| r.width() * r.height())
        .sum();
    backdrop || panels + page.shape_area >= 0.15 * area
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunText {
    Text(String),
    Tab,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub text: RunText,
    pub style: usize,
    /// Extra space between letters, in points (tracked headings).
    pub spacing: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabKind {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Para {
    pub runs: Vec<Run>,
    pub align: Align,
    pub indent_left: f32,
    /// Negative = hanging indent.
    pub first_line: f32,
    pub before: f32,
    /// Exact line height; `None` lets Word size the line (pictures).
    pub line: Option<f32>,
    pub tabs: Vec<(TabKind, f32)>,
    /// Image index on the page, shown inline in this paragraph.
    pub image: Option<(usize, f32, f32)>,
    /// Fixed position on the page (designed pages): left, top, width.
    pub frame: Option<(f32, f32, f32)>,
}

impl Para {
    fn empty(before: f32, line: f32) -> Self {
        Para {
            runs: Vec::new(),
            align: Align::Left,
            indent_left: 0.0,
            first_line: 0.0,
            before,
            line: Some(line),
            tabs: Vec::new(),
            image: None,
            frame: None,
        }
    }
    #[cfg(test)]
    pub fn text(&self) -> String {
        self.runs
            .iter()
            .map(|r| match &r.text {
                RunText::Text(t) => t.as_str(),
                RunText::Tab => "\t",
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VMerge {
    None,
    Restart,
    Continue,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub span: usize,
    pub vmerge: VMerge,
    /// top, right, bottom, left.
    pub borders: [bool; 4],
    pub fill: Option<[u8; 3]>,
    pub paras: Vec<Para>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub indent: f32,
    pub cols: Vec<f32>,
    pub rows: Vec<(f32, Vec<Cell>)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Para(Para),
    Table(Table),
}

pub struct PageLayout {
    pub width: f32,
    pub height: f32,
    /// top, right, bottom, left.
    pub margins: [f32; 4],
    pub blocks: Vec<Block>,
    /// Images placed at their page position; `true` = under the text (it
    /// overlaps text), otherwise in front so a page background cannot hide it.
    pub floating: Vec<(usize, Rect, bool)>,
    /// The flowing text needs more height than the page has: side-by-side
    /// blocks of different heights. Such a page is better laid out as a design.
    pub overflows: bool,
}

/// Cell text starts this far from the border (Word cell margin).
pub const CELL_PAD: f32 = 2.0;
const MIN_MARGIN: f32 = 14.0;

/// One run of glyphs on a baseline, with no large gap inside.
#[derive(Clone, Debug)]
struct Fragment {
    glyphs: Vec<Glyph>,
    x0: f32,
    x1: f32,
    baseline: f32,
    size: f32,
}

impl Fragment {
    fn new(glyphs: Vec<Glyph>) -> Self {
        let x0 = glyphs.iter().map(|g| g.x0).fold(f32::MAX, f32::min);
        let x1 = glyphs.iter().map(|g| g.x1).fold(f32::MIN, f32::max);
        let size = glyphs.iter().map(|g| g.size).fold(0.0, f32::max);
        // The most common baseline, so a superscript does not shift the line.
        let baseline = glyphs[glyphs.len() / 2].baseline;
        Fragment { glyphs, x0, x1, baseline, size }
    }
    fn first_word_width(&self) -> f32 {
        let end = self
            .glyphs
            .iter()
            .skip(1)
            .position(|g| g.space_before)
            .map_or(self.glyphs.len(), |i| i + 1);
        self.glyphs[end - 1].x1 - self.x0
    }
    fn text_start(&self) -> String {
        self.glyphs.iter().take(4).map(|g| g.ch).collect()
    }
}

/// All fragments sharing one baseline, left to right.
#[derive(Clone, Debug)]
struct Row {
    frags: Vec<Fragment>,
}

impl Row {
    fn baseline(&self) -> f32 {
        self.frags[0].baseline
    }
    fn size(&self) -> f32 {
        self.frags.iter().map(|f| f.size).fold(0.0, f32::max)
    }
    fn x0(&self) -> f32 {
        self.frags[0].x0
    }
    fn x1(&self) -> f32 {
        self.frags[self.frags.len() - 1].x1
    }
    fn top(&self) -> f32 {
        self.baseline() - self.size() * 0.8
    }
    fn bottom(&self) -> f32 {
        self.baseline() + self.size() * 0.25
    }
}

/// Groups glyphs into rows: same baseline, split where a gap is wider than
/// about a character (form fields, right-aligned dates, table-less columns).
fn build_rows(glyphs: &[Glyph]) -> Vec<Row> {
    let mut sorted: Vec<Glyph> = glyphs.to_vec();
    sorted.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
    let mut lines: Vec<Vec<Glyph>> = Vec::new();
    for g in sorted {
        match lines.last_mut() {
            Some(line)
                if (g.baseline - line[line.len() - 1].baseline).abs()
                    <= 0.35 * g.size.min(line[0].size).max(1.0) =>
            {
                line.push(g)
            }
            _ => lines.push(vec![g]),
        }
    }
    let mut rows = Vec::new();
    for mut line in lines {
        line.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut frags: Vec<Vec<Glyph>> = Vec::new();
        for g in line {
            if let Some(frag) = frags.last_mut() {
                let prev = &frag[frag.len() - 1];
                // A glyph drawn twice to fake bold.
                if prev.ch == g.ch && (g.x0 - prev.x0).abs() < 0.1 * g.size {
                    continue;
                }
                if g.x0 - prev.x1 <= (1.25 * g.size).max(8.0) {
                    frag.push(g);
                    continue;
                }
            }
            frags.push(vec![g]);
        }
        rows.push(Row { frags: frags.into_iter().map(Fragment::new).collect() });
    }
    rows
}

/// Runs of one fragment, inserting spaces where the PDF had them or where the
/// gap is too wide for letters of the same word.
fn fragment_runs(frag: &Fragment, out: &mut Vec<Run>) {
    let spacing = letter_spacing(frag);
    let mut prev: Option<&Glyph> = None;
    for g in &frag.glyphs {
        let mut text = String::new();
        if let Some(p) = prev {
            if g.space_before || g.x0 - p.x1 > spacing + 0.15 * g.size {
                text.push(' ');
            }
        }
        text.push(g.ch);
        match out.last_mut() {
            Some(Run { text: RunText::Text(t), style, spacing: s }) if *style == g.style && *s == spacing => {
                t.push_str(&text)
            }
            _ => out.push(Run { text: RunText::Text(text), style: g.style, spacing }),
        }
        prev = Some(g);
    }
}

/// Letter-spaced text (`D I G I T A L`) has wide gaps inside words; Word
/// reproduces it with character spacing instead of inserted spaces.
fn letter_spacing(frag: &Fragment) -> f32 {
    let mut gaps: Vec<f32> = frag
        .glyphs
        .windows(2)
        .filter(|w| !w[1].space_before)
        .map(|w| w[1].x0 - w[0].x1)
        .collect();
    if gaps.len() < 3 {
        return 0.0;
    }
    gaps.sort_by(f32::total_cmp);
    let median = gaps[gaps.len() / 2];
    if median > 0.08 * frag.size { (median * 2.0).round() / 2.0 } else { 0.0 }
}

fn starts_list_item(s: &str) -> bool {
    if s.starts_with(['•', '-', '–', '*', '◦', '+', '▪', '●']) {
        return true;
    }
    let head: String = s.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    let rest = &s[head.len()..];
    !head.is_empty()
        && head.len() <= 2
        && (head.chars().all(|c| c.is_ascii_digit()) || head.len() == 1)
        && rest.starts_with(['.', ')'])
}

/// Horizontal extent the text is measured against: the page text area or a cell.
#[derive(Clone, Copy)]
struct Area {
    left: f32,
    right: f32,
}

/// Single-fragment rows that continue each other become one paragraph.
fn group_paragraphs(rows: &[Row], area: Area) -> Vec<Vec<Row>> {
    let mut out: Vec<Vec<Row>> = Vec::new();
    for row in rows {
        let joins = match out.last() {
            Some(para) => continues(para, row, area),
            None => false,
        };
        if joins {
            out.last_mut().unwrap().push(row.clone());
        } else {
            out.push(vec![row.clone()]);
        }
    }
    out
}

fn continues(para: &[Row], next: &Row, area: Area) -> bool {
    let last = &para[para.len() - 1];
    if last.frags.len() > 1 || next.frags.len() > 1 || para[0].frags.len() > 1 {
        return false;
    }
    let size = last.size();
    let pitch = next.baseline() - last.baseline();
    if pitch < 0.5 * size || pitch > 1.7 * size || (next.size() - size).abs() > 1.0 {
        return false;
    }
    if para.len() >= 2 {
        let first_pitch = para[1].baseline() - para[0].baseline();
        if (pitch - first_pitch).abs() > 0.15 * size {
            return false;
        }
        if (next.x0() - para[1].x0()).abs() > 2.0 {
            return false;
        }
    } else if (next.x0() - last.x0()).abs() > 4.0 * size {
        return false;
    }
    if starts_list_item(&next.frags[0].text_start()) {
        return false;
    }
    // Word wrapped the line only if the next word would not have fitted.
    last.x1() + 0.25 * size + next.frags[0].first_word_width() > area.right - 1.0
}

fn make_para(rows: &[Row], area: Area) -> Para {
    let mut runs = Vec::new();
    let mut tabs = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        if i > 0 {
            let style = runs.last().map_or(0, |r: &Run| r.style);
            let hyphen = matches!(runs.last(), Some(Run { text: RunText::Text(t), .. }) if t.ends_with('-') && !t.ends_with(" -"))
                && row.frags[0].glyphs[0].ch.is_lowercase();
            if let Some(Run { text: RunText::Text(t), .. }) = runs.last_mut() {
                if hyphen {
                    t.pop();
                } else {
                    t.push(' ');
                }
            } else {
                runs.push(Run { text: RunText::Text(" ".into()), style, spacing: 0.0 });
            }
        }
        for (j, frag) in row.frags.iter().enumerate() {
            if j > 0 {
                let style = frag.glyphs[0].style;
                runs.push(Run { text: RunText::Tab, style, spacing: 0.0 });
                if (area.right - frag.x1).abs() <= 3.0 {
                    tabs.push((TabKind::Right, area.right - area.left));
                } else {
                    tabs.push((TabKind::Left, frag.x0 - area.left));
                }
            }
            fragment_runs(frag, &mut runs);
        }
    }
    let size = rows.iter().map(Row::size).fold(0.0, f32::max);
    let line = if rows.len() >= 2 {
        (rows[1].baseline() - rows[0].baseline()).max(size)
    } else {
        size * 1.2
    };
    let width = area.right - area.left;
    let first = &rows[0];
    let (align, indent_left, first_line) = if rows.len() == 1 {
        let center = (first.x0() + first.x1()) / 2.0;
        let mid = (area.left + area.right) / 2.0;
        if first.frags.len() == 1
            && first.x0() - area.left > 2.0 * size
            && (center - mid).abs() <= (0.02 * width).max(3.0)
        {
            (Align::Center, 0.0, 0.0)
        } else if first.frags.len() == 1
            && (area.right - first.x1()).abs() <= 3.0
            && first.x0() - area.left > 0.3 * width
        {
            (Align::Right, 0.0, 0.0)
        } else {
            (Align::Left, first.x0() - area.left, 0.0)
        }
    } else {
        let body = rows[1].x0() - area.left;
        let inner = &rows[..rows.len() - 1];
        let max_right = inner.iter().map(Row::x1).fold(f32::MIN, f32::max);
        let flush_right = inner.len() >= 2 && inner.iter().all(|r| max_right - r.x1() <= 1.5);
        let align = if flush_right { Align::Both } else { Align::Left };
        (align, body, first.x0() - rows[1].x0())
    };
    Para {
        runs,
        align,
        indent_left: indent_left.max(0.0),
        first_line,
        before: 0.0,
        line: Some(line),
        tabs,
        image: None,
        frame: None,
    }
}

/// Text paragraphs of an area; `top` is where Word's cursor starts.
fn area_paras(glyphs: &[Glyph], area: Area, top: f32) -> Vec<Para> {
    let rows = build_rows(glyphs);
    let mut cursor = top;
    group_paragraphs(&rows, area)
        .iter()
        .map(|group| {
            let mut p = make_para(group, area);
            let line = p.line.unwrap_or(0.0);
            // With exact spacing Word puts the extra height above the text.
            let want = group[0].baseline() - (line - 0.22 * group[0].size());
            p.before = (want - cursor).max(0.0);
            cursor = cursor.max(want) + line * group.len() as f32;
            p
        })
        .collect()
}

// ---------- tables ----------

#[derive(Clone, Copy, Debug)]
struct HLine {
    y: f32,
    x0: f32,
    x1: f32,
}
#[derive(Clone, Copy, Debug)]
struct VLine {
    x: f32,
    y0: f32,
    y1: f32,
}

const TOL: f32 = 2.0;

fn split_rules(rules: &[Rect]) -> (Vec<HLine>, Vec<VLine>) {
    let mut h = Vec::new();
    let mut v = Vec::new();
    for r in rules {
        if r.height() <= 2.5 && r.width() > 3.0 * r.height().max(0.5) {
            h.push(HLine { y: (r.y0 + r.y1) / 2.0, x0: r.x0, x1: r.x1 });
        } else if r.width() <= 2.5 && r.height() > 3.0 * r.width().max(0.5) {
            v.push(VLine { x: (r.x0 + r.x1) / 2.0, y0: r.y0, y1: r.y1 });
        }
    }
    // Borders drawn cell by cell become one line.
    h.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x0.total_cmp(&b.x0)));
    let mut hm: Vec<HLine> = Vec::new();
    for l in h {
        match hm.last_mut() {
            Some(m) if (m.y - l.y).abs() <= 1.0 && l.x0 <= m.x1 + TOL => m.x1 = m.x1.max(l.x1),
            _ => hm.push(l),
        }
    }
    v.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y0.total_cmp(&b.y0)));
    let mut vm: Vec<VLine> = Vec::new();
    for l in v {
        match vm.last_mut() {
            Some(m) if (m.x - l.x).abs() <= 1.0 && l.y0 <= m.y1 + TOL => m.y1 = m.y1.max(l.y1),
            _ => vm.push(l),
        }
    }
    (hm, vm)
}

fn crosses(h: &HLine, v: &VLine) -> bool {
    v.x >= h.x0 - TOL && v.x <= h.x1 + TOL && h.y >= v.y0 - TOL && h.y <= v.y1 + TOL
}

fn cluster(mut values: Vec<f32>) -> Vec<f32> {
    values.sort_by(f32::total_cmp);
    let mut out: Vec<f32> = Vec::new();
    for v in values {
        match out.last() {
            Some(&last) if v - last <= TOL => {}
            _ => out.push(v),
        }
    }
    out
}

struct Grid {
    xs: Vec<f32>,
    ys: Vec<f32>,
    h: Vec<HLine>,
    v: Vec<VLine>,
}

impl Grid {
    fn rect(&self) -> Rect {
        Rect { x0: self.xs[0], y0: self.ys[0], x1: self.xs[self.xs.len() - 1], y1: self.ys[self.ys.len() - 1] }
    }
    fn has_v(&self, x: f32, y: f32) -> bool {
        self.v.iter().any(|l| (l.x - x).abs() <= TOL && y >= l.y0 - TOL && y <= l.y1 + TOL)
    }
    fn has_h(&self, y: f32, x: f32) -> bool {
        self.h.iter().any(|l| (l.y - y).abs() <= TOL && x >= l.x0 - TOL && x <= l.x1 + TOL)
    }
}

/// Ruled tables: horizontal and vertical lines that cross each other and form
/// at least two cells. Anything less stays ordinary text.
fn find_grids(rules: &[Rect]) -> Vec<Grid> {
    let (h, v) = split_rules(rules);
    let n = h.len() + v.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for (i, hl) in h.iter().enumerate() {
        for (j, vl) in v.iter().enumerate() {
            if crosses(hl, vl) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, h.len() + j));
                parent[a] = b;
            }
        }
    }
    let mut groups: HashMap<usize, (Vec<HLine>, Vec<VLine>)> = HashMap::new();
    for (i, hl) in h.iter().enumerate() {
        groups.entry(root(&mut parent, i)).or_default().0.push(*hl);
    }
    for (j, vl) in v.iter().enumerate() {
        groups.entry(root(&mut parent, h.len() + j)).or_default().1.push(*vl);
    }
    let mut grids: Vec<Grid> = groups
        .into_values()
        .filter(|(h, v)| !h.is_empty() && !v.is_empty())
        .filter_map(|(h, v)| {
            let mut xs: Vec<f32> = v.iter().map(|l| l.x).collect();
            xs.push(h.iter().map(|l| l.x0).fold(f32::MAX, f32::min));
            xs.push(h.iter().map(|l| l.x1).fold(f32::MIN, f32::max));
            let mut ys: Vec<f32> = h.iter().map(|l| l.y).collect();
            ys.push(v.iter().map(|l| l.y0).fold(f32::MAX, f32::min));
            ys.push(v.iter().map(|l| l.y1).fold(f32::MIN, f32::max));
            let (xs, ys) = (cluster(xs), cluster(ys));
            let cells = (xs.len().saturating_sub(1)) * (ys.len().saturating_sub(1));
            (cells >= 2).then_some(Grid { xs, ys, h, v })
        })
        .collect();
    grids.sort_by(|a, b| a.ys[0].total_cmp(&b.ys[0]));
    grids
}

fn build_table(grid: &Grid, glyphs: &[Glyph], fills: &[(Rect, [u8; 3])]) -> Table {
    let (ncols, nrows) = (grid.xs.len() - 1, grid.ys.len() - 1);
    // Cells as (row, col, span), then vertical merges where no line separates
    // a cell from the one above it with the same columns.
    let mut layout: Vec<Vec<(usize, usize)>> = Vec::new();
    for r in 0..nrows {
        let mid_y = (grid.ys[r] + grid.ys[r + 1]) / 2.0;
        let mut row = Vec::new();
        let mut c = 0;
        while c < ncols {
            let mut span = 1;
            while c + span < ncols && !grid.has_v(grid.xs[c + span], mid_y) {
                span += 1;
            }
            row.push((c, span));
            c += span;
        }
        layout.push(row);
    }
    let mut merge = vec![Vec::new(); nrows];
    let mut region_bottom: Vec<Vec<usize>> = vec![Vec::new(); nrows];
    for r in 0..nrows {
        for &(c, span) in &layout[r] {
            let mid_x = (grid.xs[c] + grid.xs[c + span]) / 2.0;
            let continues = r > 0
                && layout[r - 1].contains(&(c, span))
                && !grid.has_h(grid.ys[r], mid_x);
            merge[r].push(if continues { VMerge::Continue } else { VMerge::None });
            region_bottom[r].push(r + 1);
        }
    }
    // Mark restarts and extend each region down through its continuations.
    for r in (1..nrows).rev() {
        for (i, &(c, span)) in layout[r].iter().enumerate() {
            if merge[r][i] == VMerge::Continue {
                let above = layout[r - 1].iter().position(|&cs| cs == (c, span)).unwrap();
                if merge[r - 1][above] == VMerge::None {
                    merge[r - 1][above] = VMerge::Restart;
                }
                region_bottom[r - 1][above] = region_bottom[r - 1][above].max(region_bottom[r][i]);
            }
        }
    }
    let mut rows = Vec::new();
    for r in 0..nrows {
        let mut cells = Vec::new();
        for (i, &(c, span)) in layout[r].iter().enumerate() {
            let (x0, x1) = (grid.xs[c], grid.xs[c + span]);
            let (y0, y1) = (grid.ys[r], grid.ys[r + 1]);
            let mid = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
            let borders = [
                grid.has_h(y0, mid.0),
                grid.has_v(x1, mid.1),
                grid.has_h(y1, mid.0),
                grid.has_v(x0, mid.1),
            ];
            // A page-wide background is not cell shading.
            let table = grid.rect();
            let fill = fills
                .iter()
                .find(|(f, color)| {
                    f.contains(mid.0, mid.1)
                        && f.width() <= table.width() + 1.0
                        && f.height() <= table.height() + 1.0
                        && *color != [255, 255, 255]
                })
                .map(|(_, color)| *color);
            let paras = if merge[r][i] == VMerge::Continue {
                vec![Para::empty(0.0, 1.0)]
            } else {
                let region = Rect { x0, y0, x1, y1: grid.ys[region_bottom[r][i]] };
                let inside: Vec<Glyph> = glyphs
                    .iter()
                    .filter(|g| region.contains((g.x0 + g.x1) / 2.0, g.baseline - g.size * 0.3))
                    .cloned()
                    .collect();
                let area = Area { left: x0 + CELL_PAD, right: x1 - CELL_PAD };
                let paras = area_paras(&inside, area, y0);
                if paras.is_empty() { vec![Para::empty(0.0, 1.0)] } else { paras }
            };
            cells.push(Cell { span, vmerge: merge[r][i], borders, fill, paras });
        }
        rows.push((grid.ys[r + 1] - grid.ys[r], cells));
    }
    Table {
        indent: 0.0,
        cols: grid.xs.windows(2).map(|w| w[1] - w[0]).collect(),
        rows,
    }
}

// ---------- page ----------

enum Item {
    Rows(Vec<Row>),
    Table(Table, Rect),
    Image(usize, Rect),
}

impl Item {
    fn top(&self) -> f32 {
        match self {
            Item::Rows(rows) => rows[0].top(),
            Item::Table(_, r) | Item::Image(_, r) => r.y0,
        }
    }
}

/// Designed page: the background picture carries every shape; each run of
/// text sits in a frame at its own position, so columns of different
/// heights cannot push each other down.
fn layout_designed(page: &PageInput) -> PageLayout {
    let mut blocks = Vec::new();
    for row in build_rows(&page.glyphs) {
        for frag in row.frags {
            let row = Row { frags: vec![frag] };
            let (x0, x1) = (row.x0(), row.x1());
            let mut p = make_para(std::slice::from_ref(&row), Area { left: x0, right: x1 });
            let line = p.line.unwrap_or(row.size() * 1.2);
            let top = row.baseline() - (line - 0.22 * row.size());
            // Room for a substitute font that runs a little wider.
            let width = ((x1 - x0) * 1.15 + 8.0).min(page.width - x0).max(x1 - x0);
            p.frame = Some((x0, top.max(0.0), width));
            blocks.push(Block::Para(p));
        }
    }
    let floating = page
        .images
        .iter()
        .enumerate()
        .map(|(i, img)| (i, img.rect, true))
        .collect();
    PageLayout { width: page.width, height: page.height, margins: [MIN_MARGIN; 4], blocks, floating, overflows: false }
}

pub fn layout_page(page: &PageInput) -> PageLayout {
    if page.designed {
        return layout_designed(page);
    }
    let grids = find_grids(&page.rules);
    let in_grid = |g: &Glyph| {
        let (x, y) = ((g.x0 + g.x1) / 2.0, g.baseline - g.size * 0.3);
        grids.iter().position(|grid| grid.rect().contains(x, y))
    };
    let flow: Vec<Glyph> = page.glyphs.iter().filter(|g| in_grid(g).is_none()).cloned().collect();
    let rows = build_rows(&flow);

    // A picture with text on top of it is a background: keep it at its place
    // under the text instead of pushing the text below it.
    let mut floating = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    for (i, img) in page.images.iter().enumerate() {
        // Beside text counts too: as its own line it would push the text down.
        let beside = page.glyphs.iter().any(|g| {
            let y = g.baseline - g.size * 0.3;
            y >= img.rect.y0 && y <= img.rect.y1
        });
        if beside {
            let under = page.glyphs.iter().any(|g| img.rect.contains((g.x0 + g.x1) / 2.0, g.baseline - g.size * 0.3));
            floating.push((i, img.rect, under));
        } else {
            items.push(Item::Image(i, img.rect));
        }
    }

    let mut left = f32::MAX;
    let mut right = f32::MIN;
    let mut top = f32::MAX;
    let mut bottom = f32::MIN;
    let mut extend = |r: Rect| {
        left = left.min(r.x0);
        right = right.max(r.x1);
        top = top.min(r.y0);
        bottom = bottom.max(r.y1);
    };
    for row in &rows {
        extend(Rect { x0: row.x0(), y0: row.top(), x1: row.x1(), y1: row.bottom() });
    }
    for grid in &grids {
        extend(grid.rect());
    }
    for item in &items {
        if let Item::Image(_, r) = item {
            extend(*r);
        }
    }
    let margins = if left == f32::MAX {
        [72.0; 4]
    } else {
        [
            top.max(MIN_MARGIN),
            (page.width - right).max(MIN_MARGIN),
            (page.height - bottom).clamp(MIN_MARGIN, 36.0),
            left.max(MIN_MARGIN),
        ]
    };
    let area = Area { left: margins[3], right: page.width - margins[1] };

    for (gi, grid) in grids.iter().enumerate() {
        let glyphs: Vec<Glyph> = page.glyphs.iter().filter(|g| in_grid(g) == Some(gi)).cloned().collect();
        let mut table = build_table(grid, &glyphs, &page.fills);
        table.indent = grid.xs[0] - area.left;
        items.push(Item::Table(table, grid.rect()));
    }
    // Paragraph grouping runs over consecutive text rows only.
    let mut text_items: Vec<Item> = rows.into_iter().map(|r| Item::Rows(vec![r])).collect();
    items.append(&mut text_items);
    items.sort_by(|a, b| a.top().total_cmp(&b.top()));
    let mut merged: Vec<Item> = Vec::new();
    for item in items {
        if let (Some(Item::Rows(para)), Item::Rows(next)) = (merged.last_mut(), &item) {
            if continues(para, &next[0], area) {
                para.push(next[0].clone());
                continue;
            }
        }
        merged.push(item);
    }

    let mut blocks = Vec::new();
    let mut cursor = margins[0];
    for item in merged {
        match item {
            Item::Rows(group) => {
                let mut p = make_para(&group, area);
                let line = p.line.unwrap_or(0.0);
                let want = group[0].baseline() - (line - 0.22 * group[0].size());
                p.before = (want - cursor).max(0.0);
                cursor = cursor.max(want) + line * group.len() as f32;
                blocks.push(Block::Para(p));
            }
            Item::Table(table, rect) => {
                // Also keeps two tables in a row from fusing into one in Word.
                let gap = (rect.y0 - cursor).max(1.0);
                blocks.push(Block::Para(Para::empty(0.0, gap)));
                cursor = rect.y1.max(cursor + gap);
                blocks.push(Block::Table(table));
            }
            Item::Image(index, rect) => {
                let max_w = area.right - area.left;
                let scale = if rect.width() > max_w { max_w / rect.width() } else { 1.0 };
                let (w, h) = (rect.width() * scale, rect.height() * scale);
                let center = (rect.x0 + rect.x1) / 2.0;
                let mid = (area.left + area.right) / 2.0;
                let centered = (center - mid).abs() <= 3.0 && rect.x0 - area.left > 6.0;
                let mut p = Para::empty((rect.y0 - cursor).max(0.0), 0.0);
                p.line = None;
                p.image = Some((index, w, h));
                if centered {
                    p.align = Align::Center;
                } else {
                    p.indent_left = (rect.x0 - area.left).clamp(0.0, (max_w - w).max(0.0));
                }
                cursor = cursor.max(rect.y0) + h;
                blocks.push(Block::Para(p));
            }
        }
    }
    let overflows = cursor > page.height - margins[2] + 2.0;
    PageLayout { width: page.width, height: page.height, margins, blocks, floating, overflows }
}

// ---------- font names ----------

/// `ABCDEF+TimesNewRomanPS-BoldMT` → `Times New Roman`: Word needs the
/// family name to find the installed font.
pub fn family_name(raw: &str) -> String {
    let name = raw.split_once('+').map_or(raw, |(_, n)| n);
    let name = name.split([',', '-']).next().unwrap_or(name);
    let mut name = name.to_string();
    for suffix in ["PSMT", "PS", "MT"] {
        if name.len() > suffix.len() + 2 && name.ends_with(suffix) {
            name.truncate(name.len() - suffix.len());
            break;
        }
    }
    let mut out = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_uppercase() && chars[i - 1].is_lowercase() {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

pub fn is_bold_name(raw: &str) -> bool {
    let n = raw.to_ascii_lowercase();
    ["bold", "black", "heavy", "semibold", "demi"].iter().any(|k| n.contains(k))
}

pub fn is_italic_name(raw: &str) -> bool {
    let n = raw.to_ascii_lowercase();
    n.contains("italic") || n.contains("oblique")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyphs(text: &str, x: f32, baseline: f32, size: f32, style: usize) -> Vec<Glyph> {
        let w = size * 0.5;
        let mut out = Vec::new();
        let mut cx = x;
        let mut space = false;
        for ch in text.chars() {
            if ch == ' ' {
                cx += w;
                space = true;
                continue;
            }
            out.push(Glyph { ch, x0: cx, x1: cx + w, baseline, size, style, space_before: space });
            cx += w;
            space = false;
        }
        out
    }

    fn page(glyphs: Vec<Glyph>) -> PageInput {
        PageInput {
            width: 595.0,
            height: 842.0,
            glyphs,
            styles: vec![Style { font: "Arial".into(), size: 12.0, bold: false, italic: false, color: [0; 3] }],
            ..Default::default()
        }
    }

    fn paras(layout: &PageLayout) -> Vec<&Para> {
        layout
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Para(p) if !p.runs.is_empty() => Some(p),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn wrapped_lines_join_and_title_is_centred() {
        // Text area 72..520 (448 pt), 12 pt glyphs 6 pt wide: 74 glyphs per line.
        let mut g = glyphs("Bao cao", 276.0, 80.0, 12.0, 0);
        let long = "word ".repeat(15);
        g.extend(glyphs(long.trim_end(), 72.0, 120.0, 12.0, 0)); // ends at 72+74*6=516
        g.extend(glyphs("next line of the same paragraph", 72.0, 134.0, 12.0, 0));
        g.extend(glyphs("x", 514.0, 160.0, 12.0, 0)); // sets the right edge
        let layout = layout_page(&page(g));
        let p = paras(&layout);
        assert_eq!(p[0].text(), "Bao cao");
        assert_eq!(p[0].align, Align::Center);
        assert_eq!(p[1].text(), format!("{} next line of the same paragraph", long.trim_end()));
        assert_eq!(p[1].line, Some(14.0));
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn short_line_ends_paragraph_and_list_items_split() {
        let mut g = glyphs("Short line", 72.0, 100.0, 12.0, 0);
        g.extend(glyphs("Another one", 72.0, 114.0, 12.0, 0));
        g.extend(glyphs(&"w ".repeat(37), 72.0, 128.0, 12.0, 0));
        g.extend(glyphs("1. item", 72.0, 142.0, 12.0, 0));
        let p = paras(&layout_page(&page(g))).iter().map(|p| p.text()).collect::<Vec<_>>();
        assert_eq!(p.len(), 4, "{p:?}");
        assert_eq!(p[3], "1. item");
    }

    #[test]
    fn wide_gap_becomes_a_right_tab() {
        let mut g = glyphs("Ho ten: Nguyen Van A", 72.0, 100.0, 12.0, 0);
        g.extend(glyphs("Ngay 18/12", 460.0, 100.0, 12.0, 0)); // ends at 520
        let layout = layout_page(&page(g));
        let p = paras(&layout);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].text(), "Ho ten: Nguyen Van A\tNgay 18/12");
        assert_eq!(p[0].tabs, [(TabKind::Right, 448.0)]);
    }

    #[test]
    fn styles_split_runs_and_spaces_survive() {
        let mut g = glyphs("Bold", 72.0, 100.0, 12.0, 1);
        g.extend(glyphs("normal text", 102.0, 100.0, 12.0, 0));
        let layout = layout_page(&page(g));
        let p = paras(&layout);
        assert_eq!(p[0].runs.len(), 2);
        assert_eq!(p[0].text(), "Bold normal text");
    }

    fn line(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        if y0 == y1 {
            Rect { x0, y0: y0 - 0.25, x1, y1: y1 + 0.25 }
        } else {
            Rect { x0: x0 - 0.25, y0, x1: x1 + 0.25, y1 }
        }
    }

    #[test]
    fn ruled_grid_becomes_a_table_with_cell_text() {
        let mut p = page(Vec::new());
        // 2 rows x 3 columns, the first row's last two cells merged.
        for y in [100.0, 120.0, 140.0] {
            p.rules.push(line(72.0, y, 372.0, y));
        }
        p.rules.push(line(72.0, 100.0, 72.0, 140.0));
        p.rules.push(line(172.0, 100.0, 172.0, 140.0));
        p.rules.push(line(272.0, 120.0, 272.0, 140.0));
        p.rules.push(line(372.0, 100.0, 372.0, 140.0));
        p.glyphs.extend(glyphs("Ten", 76.0, 114.0, 10.0, 0));
        p.glyphs.extend(glyphs("Gop", 176.0, 114.0, 10.0, 0));
        p.glyphs.extend(glyphs("A", 76.0, 134.0, 10.0, 0));
        p.glyphs.extend(glyphs("B", 176.0, 134.0, 10.0, 0));
        p.glyphs.extend(glyphs("C", 276.0, 134.0, 10.0, 0));
        p.glyphs.extend(glyphs("Below the table", 72.0, 170.0, 10.0, 0));
        let layout = layout_page(&p);
        let table = layout
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Table(t) => Some(t),
                _ => None,
            })
            .expect("table");
        assert_eq!(table.cols, [100.0, 100.0, 100.0]);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0].1.len(), 2);
        assert_eq!(table.rows[0].1[1].span, 2);
        assert_eq!(table.rows[0].1[1].paras[0].text(), "Gop");
        assert_eq!(table.rows[1].1[2].paras[0].text(), "C");
        let after = paras(&layout).iter().map(|p| p.text()).collect::<Vec<_>>();
        assert_eq!(after, ["Below the table"]);
    }

    #[test]
    fn vertical_merge_without_line_between_rows() {
        let mut p = page(Vec::new());
        p.rules.push(line(72.0, 100.0, 272.0, 100.0));
        p.rules.push(line(172.0, 120.0, 272.0, 120.0)); // only the right column is split
        p.rules.push(line(72.0, 140.0, 272.0, 140.0));
        for x in [72.0, 172.0, 272.0] {
            p.rules.push(line(x, 100.0, x, 140.0));
        }
        p.glyphs.extend(glyphs("Merged", 76.0, 124.0, 10.0, 0));
        let layout = layout_page(&p);
        let Some(Block::Table(t)) = layout.blocks.iter().find(|b| matches!(b, Block::Table(_))) else {
            panic!("table")
        };
        assert_eq!(t.rows[0].1[0].vmerge, VMerge::Restart);
        assert_eq!(t.rows[1].1[0].vmerge, VMerge::Continue);
        assert_eq!(t.rows[0].1[0].paras[0].text(), "Merged");
    }

    #[test]
    fn a_single_box_or_underline_is_not_a_table() {
        let mut p = page(glyphs("Boxed", 80.0, 110.0, 12.0, 0));
        p.rules.push(line(72.0, 100.0, 200.0, 100.0));
        p.rules.push(line(72.0, 120.0, 200.0, 120.0));
        p.rules.push(line(72.0, 100.0, 72.0, 120.0));
        p.rules.push(line(200.0, 100.0, 200.0, 120.0));
        p.rules.push(line(72.0, 200.0, 300.0, 200.0));
        let layout = layout_page(&p);
        assert!(layout.blocks.iter().all(|b| matches!(b, Block::Para(_))));
    }

    #[test]
    fn picture_under_text_floats_and_others_flow() {
        let mut p = page(glyphs("Over the logo", 100.0, 110.0, 12.0, 0));
        p.images.push(PageImage { rect: Rect { x0: 90.0, y0: 90.0, x1: 300.0, y1: 130.0 }, data: vec![], ext: "png" });
        p.images.push(PageImage { rect: Rect { x0: 72.0, y0: 200.0, x1: 172.0, y1: 250.0 }, data: vec![], ext: "png" });
        let layout = layout_page(&p);
        assert_eq!(layout.floating.len(), 1);
        assert_eq!(layout.floating[0].0, 0);
        assert!(layout.floating[0].2, "text on top: under the text");
        let inline: Vec<_> = layout
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Para(p) => p.image,
                _ => None,
            })
            .collect();
        assert_eq!(inline, [(1, 100.0, 50.0)]);
    }

    #[test]
    fn letter_spaced_heading_uses_character_spacing() {
        let mut g: Vec<Glyph> = "DIGITAL".chars().enumerate().map(|(i, ch)| Glyph {
            ch, x0: 72.0 + i as f32 * 10.0, x1: 78.0 + i as f32 * 10.0, baseline: 100.0, size: 12.0, style: 0, space_before: false,
        }).collect();
        g.push(Glyph { ch: 'X', x0: 150.0, x1: 156.0, baseline: 100.0, size: 12.0, style: 0, space_before: true });
        let layout = layout_page(&page(g));
        let p = paras(&layout);
        assert_eq!(p[0].text(), "DIGITAL X");
        assert_eq!(p[0].runs[0].spacing, 4.0);
    }

    #[test]
    fn picture_beside_text_floats() {
        let mut p = page(glyphs("Name", 72.0, 110.0, 12.0, 0));
        p.images.push(PageImage { rect: Rect { x0: 400.0, y0: 60.0, x1: 500.0, y1: 300.0 }, data: vec![], ext: "png" });
        let layout = layout_page(&p);
        assert_eq!(layout.floating.len(), 1);
        assert!(!layout.floating[0].2, "beside text: in front");
    }

    #[test]
    fn designed_page_puts_each_text_run_in_its_own_frame() {
        let mut p = page(glyphs("4.7", 72.0, 200.0, 60.0, 0));
        p.glyphs.extend(glyphs("Small right", 400.0, 120.0, 10.0, 0));
        p.glyphs.extend(glyphs("Below", 400.0, 140.0, 10.0, 0));
        p.images.push(PageImage { rect: Rect { x0: 0.0, y0: 0.0, x1: 595.0, y1: 842.0 }, data: vec![], ext: "jpeg" });
        assert!(is_designed(&p));
        p.designed = true;
        let layout = layout_page(&p);
        let frames: Vec<_> = paras(&layout).iter().map(|p| (p.text(), p.frame.unwrap().0)).collect();
        assert_eq!(frames, [("Small right".to_string(), 400.0), ("Below".to_string(), 400.0), ("4.7".to_string(), 72.0)]);
        assert_eq!(layout.floating.len(), 1);
    }

    #[test]
    fn big_number_beside_small_lines_overflows_the_flow() {
        // A 200 pt figure on the left pushes the small lines on its right below it.
        let mut g = glyphs("4.7", 72.0, 400.0, 200.0, 0);
        for i in 0..30 {
            g.extend(glyphs("line", 400.0, 250.0 + i as f32 * 18.0, 12.0, 0));
        }
        let mut p = page(g);
        p.height = 842.0;
        assert!(layout_page(&p).overflows);
        assert!(!layout_page(&page(glyphs("Short", 72.0, 100.0, 12.0, 0))).overflows);
    }

    #[test]
    fn plain_document_is_not_designed() {
        let mut p = page(glyphs("Text", 72.0, 100.0, 12.0, 0));
        p.fills.push((Rect { x0: 72.0, y0: 90.0, x1: 300.0, y1: 110.0 }, [217, 226, 243]));
        assert!(!is_designed(&p));
    }

    #[test]
    fn font_names_lose_subset_tags_and_suffixes() {
        assert_eq!(family_name("ABCDEF+TimesNewRomanPS-BoldMT"), "Times New Roman");
        assert_eq!(family_name("ArialMT"), "Arial");
        assert_eq!(family_name("Calibri,Bold"), "Calibri");
        assert_eq!(family_name("SegoeUI-Semibold"), "Segoe UI");
        assert!(is_bold_name("Arial-BoldMT") && !is_bold_name("ArialMT"));
        assert!(is_italic_name("Times-Italic"));
    }

    #[test]
    fn list_markers() {
        assert!(starts_list_item("• a"));
        assert!(starts_list_item("12. a"));
        assert!(starts_list_item("a) b"));
        assert!(!starts_list_item("Tháng 12"));
        assert!(!starts_list_item("ab. x"));
    }
}
