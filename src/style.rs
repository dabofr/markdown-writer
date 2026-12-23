//! Turns Markdown text into styled text for the editor, and works out the extras
//! (bullets, check boxes, quote bars, code backgrounds, table grids, pictures, rules)
//! drawn around it. The same layout feeds the screen and the PDF export.

use crate::fonts::{self, Available, Face};
use crate::markdown::{self, LineInfo, LineKind, SegKind};
use crate::table;
use eframe::egui::{self, text::LayoutJob, Color32, FontFamily, FontId, Pos2, Rect, Stroke, TextFormat, Vec2};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// What you see is what you get: formatting only, no Markdown symbols.
    Live,
    /// Plain Markdown text with gentle colouring.
    Source,
    /// Finished look, no editing.
    Reading,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub window_bg: Color32,
    pub page_bg: Color32,
    pub page_border: Color32,
    pub text: Color32,
    pub heading: Color32,
    pub muted: Color32,
    pub marker: Color32,
    pub accent: Color32,
    pub link: Color32,
    pub code_text: Color32,
    pub code_bg: Color32,
    pub quote_text: Color32,
    pub rule: Color32,
    pub selection: Color32,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            window_bg: Color32::from_rgb(0xEE, 0xF0, 0xF4),
            page_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            page_border: Color32::from_rgb(0xDD, 0xE1, 0xE8),
            text: Color32::from_rgb(0x24, 0x27, 0x2E),
            heading: Color32::from_rgb(0x14, 0x17, 0x1F),
            muted: Color32::from_rgb(0x8A, 0x90, 0x9C),
            marker: Color32::from_rgb(0xB0, 0xB6, 0xC2),
            accent: Color32::from_rgb(0x4C, 0x6E, 0xF5),
            link: Color32::from_rgb(0x2F, 0x5F, 0xE0),
            code_text: Color32::from_rgb(0xB4, 0x3C, 0x5A),
            code_bg: Color32::from_rgb(0xF2, 0xF4, 0xF8),
            quote_text: Color32::from_rgb(0x5A, 0x61, 0x6E),
            rule: Color32::from_rgb(0xD5, 0xDA, 0xE3),
            selection: Color32::from_rgba_unmultiplied(0x4C, 0x6E, 0xF5, 0x50),
        }
    }
    pub fn dark() -> Self {
        Self {
            dark: true,
            window_bg: Color32::from_rgb(0x17, 0x19, 0x1E),
            page_bg: Color32::from_rgb(0x21, 0x24, 0x2B),
            page_border: Color32::from_rgb(0x2E, 0x32, 0x3B),
            text: Color32::from_rgb(0xD8, 0xDC, 0xE4),
            heading: Color32::from_rgb(0xF2, 0xF4, 0xF8),
            muted: Color32::from_rgb(0x82, 0x89, 0x96),
            marker: Color32::from_rgb(0x5C, 0x63, 0x70),
            accent: Color32::from_rgb(0x7B, 0x96, 0xFF),
            link: Color32::from_rgb(0x86, 0xA6, 0xFF),
            code_text: Color32::from_rgb(0xF0, 0x8F, 0xA8),
            code_bg: Color32::from_rgb(0x22, 0x2E, 0x45),
            quote_text: Color32::from_rgb(0xA4, 0xAB, 0xB8),
            rule: Color32::from_rgb(0x3A, 0x3F, 0x4A),
            selection: Color32::from_rgba_unmultiplied(0x7B, 0x96, 0xFF, 0x55),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub palette: Palette,
    pub face: Face,
    pub size: f32,
    pub fonts: Available,
    /// Size of one drawing unit (1 on screen; larger when laying out for PDF).
    pub unit: f32,
}

impl Look {
    fn heading_size(&self, level: u8) -> f32 {
        let s = self.size;
        match level {
            1 => s * 2.0,
            2 => s * 1.6,
            3 => s * 1.3,
            4 => s * 1.12,
            _ => s,
        }
    }

    fn font(&self, size: f32, bold: bool, italic: bool) -> (FontId, bool) {
        let real_italic = italic && self.fonts.italic(self.face);
        let use_bold = bold && self.fonts.bold(self.face);
        (
            FontId::new(size, fonts::family(self.face, use_bold, real_italic)),
            italic && !real_italic,
        )
    }

    fn mono(&self, size: f32) -> FontId {
        FontId::new(size, FontFamily::Monospace)
    }
}

/// How big a picture is shown on a page of the given width.
pub fn image_display_size(nat: [usize; 2], wrap: f32, unit: f32) -> Vec2 {
    let (w, h) = (nat[0].max(1) as f32 * unit, nat[1].max(1) as f32 * unit);
    let s = (wrap / w).min(1.0);
    let mut size = Vec2::new(w * s, h * s);
    if size.y > 460.0 * unit {
        size *= 460.0 * unit / size.y;
    }
    size
}

fn fmt(font: FontId, color: Color32, line_height: f32) -> TextFormat {
    TextFormat {
        font_id: font,
        color,
        line_height: Some(line_height),
        ..Default::default()
    }
}

/// A Markdown symbol that takes no room and can't be seen; it is still there for the cursor.
fn hidden(line_height: Option<f32>) -> TextFormat {
    TextFormat {
        font_id: FontId::new(1.0, FontFamily::Monospace),
        color: Color32::TRANSPARENT,
        line_height,
        // cancel the tiny glyph's own width so hidden symbols take no room
        extra_letter_spacing: -0.6,
        ..Default::default()
    }
}

/// Styled text of one table cell. The characters are those of the Markdown,
/// so cursor positions match it.
pub fn cell_job(cell: &str, look: &Look, width: f32, header: bool, align: egui::Align) -> LayoutJob {
    let p = &look.palette;
    let mut job = LayoutJob::default();
    let lh = (look.size * 1.45).round();
    append_inline(&mut job, cell, look, look.size, header, false, if header { p.heading } else { p.text }, false, lh, false);
    if job.sections.is_empty() {
        let (f, _) = look.font(look.size, header, false);
        job.append("", 0.0, fmt(f, p.text, lh));
    }
    job.wrap.max_width = width;
    job.halign = align;
    job
}

/// Measures table cells with the very text that will be shown: bold as bold,
/// links without their address.
pub struct CellMeasure<'a> {
    pub ctx: &'a egui::Context,
    pub look: Look,
}

impl CellMeasure<'_> {
    fn galley(&self, cell: &str, header: bool, font: f32, width: f32) -> std::sync::Arc<egui::Galley> {
        let look = Look { size: font, ..self.look };
        let job = cell_job(cell, &look, width, header, egui::Align::Min);
        self.ctx.fonts_mut(|f| f.layout_job(job))
    }
}

impl table::Measure for CellMeasure<'_> {
    fn widths(&self, cell: &str, header: bool, font: f32) -> (f32, f32) {
        let galley = self.galley(cell, header, font, f32::INFINITY);
        let mut longest: f32 = 0.0;
        for row in &galley.rows {
            let mut start: Option<f32> = None;
            for g in &row.row.glyphs {
                if g.chr.is_whitespace() {
                    start = None;
                } else {
                    let from = *start.get_or_insert(g.pos.x);
                    longest = longest.max(g.pos.x + g.advance_width - from);
                }
            }
        }
        (galley.size().x, longest)
    }

    fn wrapped(&self, cell: &str, header: bool, font: f32, width: f32) -> (usize, f32) {
        let galley = self.galley(cell, header, font, width);
        (galley.rows.len(), galley.size().y)
    }
}

/// The lines and header shading of a table whose rows start and end at `rows`.
pub fn table_grid(g: &table::Geometry, rows: &[(f32, f32)], left: f32, look: &Look, back: &mut Vec<Deco>, front: &mut Vec<Deco>) {
    let p = &look.palette;
    let u = look.unit;
    let right = left + g.width;
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return };
    front.push(line(Pos2::new(left, first.0), Pos2::new(right, first.0), u, p.rule));
    for (row, (top, bottom)) in g.rows.iter().zip(rows) {
        if row.header {
            back.push(Deco::Rect {
                rect: Rect::from_min_max(Pos2::new(left, *top), Pos2::new(right, *bottom)),
                radius: 0.0,
                fill: p.code_bg,
            });
        }
        front.push(line(Pos2::new(left, *bottom), Pos2::new(right, *bottom), if row.header { 1.5 * u } else { u }, p.rule));
    }
    for x in g.lefts().chain([g.width]) {
        front.push(line(Pos2::new(left + x, first.0), Pos2::new(left + x, last.1), u, p.rule));
    }
}

/// Break the lines of `job` at `width`, by turning the space at the end of
/// each row into a line break. Needed when the page has to be laid out wider
/// than its paragraphs, because of a wide table. Characters and bytes keep
/// their positions.
fn break_lines(job: &mut LayoutJob, width: f32, wrap: &dyn Fn(LayoutJob) -> std::sync::Arc<egui::Galley>) {
    let mut narrow = job.clone();
    narrow.wrap.max_width = width;
    let galley = wrap(narrow);
    if galley.rows.len() < 2 {
        return;
    }
    let mut ends = Vec::new();
    let mut at = 0;
    for row in &galley.rows[..galley.rows.len() - 1] {
        at += row.char_count_including_newline().0;
        ends.push(at);
    }
    let mut ends = ends.into_iter().peekable();
    job.text = job
        .text
        .chars()
        .enumerate()
        .map(|(i, c)| {
            let last = ends.next_if_eq(&(i + 1)).is_some();
            if last && c == ' ' { '\n' } else { c }
        })
        .collect();
}

/// Append a finished piece to a job.
fn append_job(job: &mut LayoutJob, piece: LayoutJob) {
    let base = job.text.len();
    job.text.push_str(&piece.text);
    job.sections.extend(piece.sections.into_iter().map(|mut s| {
        s.byte_range = (s.byte_range.start + base)..(s.byte_range.end + base);
        s
    }));
}

/// Width of the widest table shown as Markdown source, which is not wrapped.
pub fn source_table_width(text: &str, lines: &[LineInfo], look: &Look, measure: &dyn Fn(LayoutJob) -> f32) -> f32 {
    let mut widest: f32 = 0.0;
    // Fixed-width letters: only the longest line has to be measured, except
    // that wide (say, Chinese) letters make a line with fewer of them longer.
    let mut longest = 0;
    for l in lines.iter().filter(|l| l.kind == LineKind::Table) {
        if l.range.len() > longest {
            longest = l.range.len();
            let mut job = LayoutJob::default();
            job.append(&text[l.range.clone()], 0.0, fmt(look.mono(look.size * 0.9), look.palette.muted, look.size));
            widest = widest.max(measure(job));
        }
    }
    widest
}

/// What the layout of a page depends on, besides its text and look.
pub struct Page<'a> {
    pub mode: Mode,
    /// Width that paragraphs wrap at.
    pub wrap: f32,
    /// Width of the page; more than `wrap` when a source table needs it.
    pub width: f32,
    /// The tables of the document. They are drawn over the room left for them.
    pub tables: &'a [table::Block],
    /// Natural pixel size of each picture that loaded, by its address as written.
    pub images: &'a HashMap<String, [usize; 2]>,
}

/// Build the styled text for the editor.
pub fn layout(text: &str, lines: &[LineInfo], look: &Look, page: &Page, wrap: &dyn Fn(LayoutJob) -> std::sync::Arc<egui::Galley>) -> LayoutJob {
    let p = &look.palette;
    let mut job = LayoutJob::default();
    job.wrap.max_width = page.width;
    let source = page.mode == Mode::Source;
    let body = look.size;
    let lh = (body * 1.55).round();
    let mut rows = page.tables.iter().flat_map(|b| b.geometry.rows.iter().map(|r| (b.first_line + r.line, r.height))).peekable();

    for (idx, l) in lines.iter().enumerate() {
        let raw = &text[l.range.clone()];
        let cs = l.content_start.min(raw.len());

        let (size, bold, color, line_h) = match l.kind {
            LineKind::Heading(n) if !source => {
                let s = look.heading_size(n);
                (s, true, p.heading, (s * 1.6).round())
            }
            _ => (body, false, p.text, lh),
        };
        let base_color = match l.kind {
            LineKind::Quote => p.quote_text,
            LineKind::Task(true) => p.muted,
            LineKind::Heading(_) if source => p.accent,
            _ => color,
        };
        let mut newline_fmt = if source || matches!(l.kind, LineKind::Code) {
            fmt(look.mono(body * 0.9), p.text, lh)
        } else {
            let (f, _) = look.font(size, bold, false);
            fmt(f, base_color, line_h)
        };

        if source {
            match l.kind {
                LineKind::Code | LineKind::Fence | LineKind::Table => {
                    job.append(raw, 0.0, fmt(look.mono(body * 0.9), if l.kind == LineKind::Code { p.text } else { p.muted }, lh));
                }
                _ => {
                    let mut piece = LayoutJob::default();
                    if cs > 0 {
                        piece.append(&raw[..cs], 0.0, fmt(look.mono(body * 0.9), p.marker, lh));
                    }
                    append_inline(&mut piece, &raw[cs..], look, body, false, false, base_color, false, lh, true);
                    if page.width > page.wrap {
                        break_lines(&mut piece, page.wrap, wrap);
                    }
                    append_job(&mut job, piece);
                }
            }
            if idx + 1 < lines.len() {
                job.append("\n", 0.0, newline_fmt);
            }
            continue;
        }

        match l.kind {
            LineKind::Code => {
                job.append(raw, 0.0, fmt(look.mono(body * 0.88), p.text, lh));
            }
            LineKind::Fence => {
                let fh = (body * 1.75).round();
                let marks = raw[l.indent..].bytes().take_while(|&b| b == b'`' || b == b'~').count();
                job.append(&raw[..l.indent + marks], 0.0, hidden(Some(fh)));
                let label = &raw[l.indent + marks..];
                if !label.is_empty() {
                    job.append(label, 0.0, fmt(look.mono(body * 0.72), p.muted, fh));
                }
                newline_fmt = fmt(look.mono(body * 0.72), p.muted, fh);
            }
            LineKind::Table => {
                // Only leaves room: the cells are drawn on top. The line of
                // dashes has no row of its own.
                let height = rows.next_if(|r| r.0 == idx).map_or(1.0, |r| r.1);
                newline_fmt = hidden(Some(height));
                job.append(raw, 0.0, newline_fmt.clone());
            }
            LineKind::Rule => {
                job.append(raw, 0.0, fmt(look.mono(body), Color32::TRANSPARENT, lh));
            }
            LineKind::Paragraph
                if markdown::image_line(&raw[cs..])
                    .and_then(|(_, url)| page.images.get(&url).copied())
                    .is_some() =>
            {
                let (_, url) = markdown::image_line(&raw[cs..]).unwrap_or_default();
                let nat = page.images[&url];
                let h = image_display_size(nat, page.wrap, look.unit).y + 16.0 * look.unit;
                job.append(raw, 0.0, hidden(Some(h)));
                newline_fmt.line_height = Some(h);
            }
            _ => {
                if l.indent > 0 {
                    let (f, _) = look.font(body, false, false);
                    let mut t = fmt(f, p.text, lh);
                    if matches!(l.kind, LineKind::Bullet | LineKind::Task(_) | LineKind::Ordered) {
                        t.extra_letter_spacing = body * 0.55;
                    }
                    job.append(&raw[..l.indent], 0.0, t);
                }
                let marker = &raw[l.indent.min(cs)..cs];
                if !marker.is_empty() {
                    let mf = match l.kind {
                        LineKind::Heading(_) => hidden(None),
                        LineKind::Ordered => {
                            let (f, _) = look.font(body, true, false);
                            fmt(f, p.accent, lh)
                        }
                        // Bullets, check boxes and quote bars are drawn over this room.
                        _ => {
                            let (f, _) = look.font(body, false, false);
                            let mut t = fmt(f, Color32::TRANSPARENT, lh);
                            if l.kind == LineKind::Bullet {
                                t.extra_letter_spacing = body * 0.4;
                            } else if l.kind == LineKind::Quote {
                                t.extra_letter_spacing = body * 0.25;
                            }
                            t
                        }
                    };
                    job.append(marker, 0.0, mf);
                }
                append_inline(
                    &mut job,
                    &raw[cs..],
                    look,
                    size,
                    bold,
                    l.kind == LineKind::Quote,
                    base_color,
                    matches!(l.kind, LineKind::Task(true)),
                    line_h,
                    false,
                );
            }
        }
        if idx + 1 < lines.len() {
            newline_fmt.color = p.text;
            job.append("\n", 0.0, newline_fmt);
        }
    }
    job
}

#[allow(clippy::too_many_arguments)]
fn append_inline(
    job: &mut LayoutJob,
    s: &str,
    look: &Look,
    size: f32,
    base_bold: bool,
    base_italic: bool,
    color: Color32,
    strike_all: bool,
    lh: f32,
    source: bool,
) {
    if s.is_empty() {
        return;
    }
    let p = &look.palette;
    for seg in markdown::parse_inline(s) {
        let piece = &s[seg.range.clone()];
        let mut tf = if source {
            let mut f = fmt(look.mono(look.size * 0.9), color, lh);
            if seg.kind == SegKind::Marker {
                f.color = p.marker;
            } else if seg.kind == SegKind::Code {
                f.color = p.code_text;
            } else if seg.flags.link || seg.flags.image {
                f.color = p.link;
            } else if seg.flags.bold {
                f.color = p.heading;
            }
            f
        } else {
            match seg.kind {
                SegKind::Marker => hidden(Some(lh)),
                SegKind::Code => {
                    let mut t = fmt(look.mono(size * 0.88), p.code_text, lh);
                    // Its own height, so the shading hugs the letters.
                    t.line_height = None;
                    t.valign = egui::Align::Center;
                    t.background = p.code_bg;
                    t.expand_bg = 1.0;
                    t
                }
                SegKind::Text => {
                    let bold = base_bold || seg.flags.bold;
                    let italic = base_italic || seg.flags.italic || seg.flags.image;
                    let (f, fake_italic) = look.font(size, bold, italic);
                    let mut t = fmt(f, color, lh);
                    t.italics = fake_italic;
                    if bold && !look.fonts.bold(look.face) {
                        t.color = p.heading;
                    }
                    if seg.flags.link || seg.flags.image {
                        t.color = p.link;
                    }
                    t
                }
            }
        };
        if (seg.flags.strike || strike_all) && seg.kind != SegKind::Marker && !source {
            tf.strikethrough = Stroke::new(size * 0.07, tf.color);
        }
        job.append(piece, 0.0, tf);
    }
}

/// For each character: is it a hidden Markdown symbol?
pub fn hidden_mask(job: &LayoutJob) -> Vec<bool> {
    let mut mask = Vec::with_capacity(job.text.len());
    for sec in &job.sections {
        let n = job.text[usize::from(sec.byte_range.start)..usize::from(sec.byte_range.end)].chars().count();
        let h = sec.format.color.a() == 0;
        mask.extend(std::iter::repeat_n(h, n));
    }
    mask
}

// ------------------------------------------------------------------ decorations

/// A simple drawing, shared by the screen and the PDF export.
#[derive(Clone, Debug)]
pub enum Deco {
    Rect { rect: Rect, radius: f32, fill: Color32 },
    RectStroke { rect: Rect, radius: f32, width: f32, color: Color32 },
    Line { points: Vec<Pos2>, width: f32, color: Color32 },
    Circle { center: Pos2, radius: f32, fill: Option<Color32>, stroke: Option<(f32, Color32)> },
    Image { rect: Rect, url: String },
}

impl Deco {
    pub fn moved(&self, by: Vec2) -> Self {
        let mut d = self.clone();
        match &mut d {
            Deco::Rect { rect, .. } | Deco::RectStroke { rect, .. } | Deco::Image { rect, .. } => *rect = rect.translate(by),
            Deco::Line { points, .. } => points.iter_mut().for_each(|p| *p += by),
            Deco::Circle { center, .. } => *center += by,
        }
        d
    }

    pub fn bounds(&self) -> Rect {
        match self {
            Deco::Rect { rect, .. } | Deco::RectStroke { rect, .. } | Deco::Image { rect, .. } => *rect,
            Deco::Line { points, .. } => Rect::from_points(points),
            Deco::Circle { center, radius, .. } => Rect::from_center_size(*center, Vec2::splat(radius * 2.0)),
        }
    }
}

/// Where a check box sits, so clicks on it can tick it.
pub struct CheckBoxHit {
    pub rect: Rect,
    pub line: usize,
}

pub struct Decos {
    pub back: Vec<Deco>,
    pub front: Vec<Deco>,
    pub hits: Vec<CheckBoxHit>,
    /// Top and bottom of every row, for each table.
    pub tables: Vec<Vec<(f32, f32)>>,
}

/// Finds characters in a laid-out page. egui's own search walks through the
/// rows from the top each time, which adds up when every line is looked up.
pub struct Rows {
    /// Index of the first character of each row.
    starts: Vec<usize>,
}

impl Rows {
    pub fn new(galley: &egui::Galley) -> Self {
        let starts = galley
            .rows
            .iter()
            .scan(0, |at, r| {
                let start = *at;
                *at += r.char_count_including_newline().0;
                Some(start)
            })
            .collect();
        Self { starts }
    }

    /// The characters on the rows between two heights.
    pub fn chars_between(&self, galley: &egui::Galley, top: f32, bottom: f32) -> std::ops::Range<usize> {
        let from = galley.rows.partition_point(|r| r.max_y() < top);
        let to = galley.rows.partition_point(|r| r.min_y() <= bottom);
        let end = galley.job.text.len();
        self.starts.get(from).copied().unwrap_or(end)..self.starts.get(to).copied().unwrap_or(end + 1)
    }

    /// Where the cursor stands in front of a character, as
    /// `Galley::pos_from_cursor` has it: at a soft line break, that is at the
    /// end of the first row.
    pub fn at(&self, galley: &egui::Galley, char_index: usize) -> Rect {
        let mut row = self.starts.partition_point(|s| *s <= char_index).saturating_sub(1);
        if row > 0 && self.starts[row] == char_index && !galley.rows[row - 1].ends_with_newline {
            row -= 1;
        }
        let Some(r) = galley.rows.get(row) else { return Rect::ZERO };
        let column = (char_index - self.starts[row]).min(r.row.glyphs.len());
        galley.pos_from_layout_cursor(&egui::epaint::text::cursor::LayoutCursor { row, column: column.into() })
    }
}

fn line(a: Pos2, b: Pos2, width: f32, color: Color32) -> Deco {
    Deco::Line { points: vec![a, b], width, color }
}

#[allow(clippy::too_many_arguments)]
pub fn decorations(
    text: &str,
    lines: &[LineInfo],
    galley: &egui::Galley,
    rows: &Rows,
    look: &Look,
    page: &Page,
) -> Decos {
    let p = &look.palette;
    let u = look.unit;
    let mut d = Decos { back: Vec::new(), front: Vec::new(), hits: Vec::new(), tables: Vec::new() };
    if page.mode == Mode::Source {
        return d;
    }
    let at = |ci: usize| rows.at(galley, ci);
    let left = 0.0;
    let right = page.wrap;
    let mut code_start: Option<Rect> = None;
    let mut quote_run: Option<(f32, f32)> = None;

    let flush_quote = |front: &mut Vec<Deco>, q: &mut Option<(f32, f32)>| {
        if let Some((top, bottom)) = q.take() {
            front.push(Deco::Rect {
                rect: Rect::from_min_max(Pos2::new(left, top + 2.0 * u), Pos2::new(left + 3.5 * u, bottom - 2.0 * u)),
                radius: 2.0 * u,
                fill: p.accent.gamma_multiply(0.8),
            });
        }
    };
    for (idx, l) in lines.iter().enumerate() {
        let first = at(l.start_char);
        let last = at(l.start_char + l.char_len);
        let line_rect = Rect::from_min_max(Pos2::new(left, first.min.y), Pos2::new(right, last.max.y));
        let raw = &text[l.range.clone()];

        if l.kind != LineKind::Quote {
            flush_quote(&mut d.front, &mut quote_run);
        }
        match l.kind {
            LineKind::Fence => {
                if let Some(start) = code_start.take() {
                    d.back.push(Deco::Rect {
                        rect: Rect::from_min_max(Pos2::new(left - 10.0 * u, start.min.y + 6.0 * u), Pos2::new(right + 10.0 * u, line_rect.max.y - u)),
                        radius: 6.0 * u,
                        fill: p.code_bg,
                    });
                } else {
                    code_start = Some(line_rect);
                }
            }
            LineKind::Quote => {
                let q = quote_run.get_or_insert((line_rect.min.y, line_rect.max.y));
                q.1 = line_rect.max.y;
            }
            LineKind::Heading(n) if n <= 2 => {
                let y = line_rect.max.y - 3.0 * u;
                d.front.push(line(Pos2::new(left, y), Pos2::new(right, y), u, p.rule));
            }
            LineKind::Rule => {
                let y = line_rect.center().y;
                d.front.push(line(Pos2::new(left, y), Pos2::new(right, y), 1.5 * u, p.rule));
            }
            LineKind::Paragraph => {
                let content = &raw[l.content_start.min(raw.len())..];
                if let Some((_, url)) = markdown::image_line(content) {
                    if let Some(nat) = page.images.get(&url) {
                        let size = image_display_size(*nat, page.wrap, u);
                        let rect = Rect::from_min_size(Pos2::new(left, line_rect.min.y + 8.0 * u), size);
                        d.front.push(Deco::Image { rect, url });
                    }
                }
            }
            LineKind::Bullet => {
                let a = at(l.start_char + raw[..l.indent].chars().count());
                let c = Pos2::new(a.min.x + look.size * 0.45, a.center().y);
                let depth = l.indent / 2;
                let r = look.size * 0.16;
                d.front.push(match depth % 3 {
                    0 => Deco::Circle { center: c, radius: r, fill: Some(p.text), stroke: None },
                    1 => Deco::Circle { center: c, radius: r, fill: None, stroke: Some((1.2 * u, p.text)) },
                    _ => Deco::Rect { rect: Rect::from_center_size(c, Vec2::splat(r * 1.8)), radius: 0.0, fill: p.text },
                });
            }
            LineKind::Task(done) => {
                let a = at(l.start_char + raw[..l.indent].chars().count());
                let s = look.size * 0.95;
                let rect = Rect::from_min_size(Pos2::new(a.min.x + u, a.center().y - s / 2.0), Vec2::splat(s));
                if done {
                    d.front.push(Deco::Rect { rect, radius: s * 0.24, fill: p.accent });
                    let m = |x: f32, y: f32| Pos2::new(rect.min.x + x * s, rect.min.y + y * s);
                    d.front.push(Deco::Line { points: vec![m(0.24, 0.52), m(0.43, 0.70), m(0.77, 0.32)], width: s * 0.12, color: Color32::WHITE });
                } else {
                    d.front.push(Deco::RectStroke { rect, radius: s * 0.24, width: s * 0.09, color: p.muted });
                }
                d.hits.push(CheckBoxHit { rect: rect.expand(3.0 * u), line: idx });
            }
            _ => {}
        }
    }
    flush_quote(&mut d.front, &mut quote_run);
    for block in page.tables {
        let spans: Vec<(f32, f32)> = block
            .geometry
            .rows
            .iter()
            .map(|r| {
                let rect = at(lines[block.first_line + r.line].start_char);
                (rect.min.y, rect.max.y)
            })
            .collect();
        table_grid(&block.geometry, &spans, left, look, &mut d.back, &mut d.front);
        d.tables.push(spans);
    }
    if let Some(start) = code_start {
        if let Some(l) = lines.last() {
            let last = at(l.start_char + l.char_len);
            d.back.push(Deco::Rect {
                rect: Rect::from_min_max(Pos2::new(left - 10.0 * u, start.min.y + 6.0 * u), Pos2::new(right + 10.0 * u, last.max.y - u)),
                radius: 6.0 * u,
                fill: p.code_bg,
            });
        }
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn look() -> Look {
        Look {
            palette: Palette::light(),
            face: Face::Sans,
            size: 16.0,
            fonts: Available::default(),
            unit: 1.0,
        }
    }

    fn with_fonts(f: impl Fn(&egui::Context)) {
        let ctx = egui::Context::default();
        fonts::install(&ctx);
        for _ in 0..2 {
            ctx.run_ui(Default::default(), |ui| f(ui.ctx())).textures_delta.clear();
        }
    }

    const TEXT: &str = "# Titre\n\nUn paragraphe assez long, avec 3 * 4 et 5 * 6, pour **passer** à la ligne plusieurs fois.\n\n| a | b |\n|---|---|\n| été | un texte de cellule plutôt long |\n\nfin";

    #[test]
    fn rows_agree_with_egui() {
        with_fonts(|ctx| {
            let lay = |job: LayoutJob| ctx.fonts_mut(|f| f.layout_job(job));
            let lines = markdown::lines(TEXT);
            for mode in [Mode::Live, Mode::Source] {
                let page = Page { mode, wrap: 200.0, width: 200.0, tables: &[], images: &HashMap::new() };
                let galley = lay(layout(TEXT, &lines, &look(), &page, &lay));
                assert!(galley.rows.len() > lines.len());
                let rows = Rows::new(&galley);
                for i in 0..=TEXT.chars().count() {
                    assert_eq!(rows.at(&galley, i), galley.pos_from_cursor(egui::text::CCursor::new(i)), "{mode:?} {i}");
                }
            }
        });
    }

    #[test]
    fn source_paragraphs_wrap_beside_a_wide_table() {
        with_fonts(|ctx| {
            let lay = |job: LayoutJob| -> Arc<egui::Galley> { ctx.fonts_mut(|f| f.layout_job(job)) };
            let lines = markdown::lines(TEXT);
            let page = Page { mode: Mode::Source, wrap: 200.0, width: 900.0, tables: &[], images: &HashMap::new() };
            let job = layout(TEXT, &lines, &look(), &page, &lay);
            assert_eq!(job.text.len(), TEXT.len());
            assert_eq!(job.text.replace('\n', " "), TEXT.replace('\n', " "));
            let galley = lay(job);
            let row_of = |needle: &str| {
                let c = TEXT[..TEXT.find(needle).unwrap()].chars().count();
                galley.layout_from_cursor(egui::text::CCursor::new(c)).row
            };
            assert!(row_of("ligne") > row_of("Un para") + 1);
            // The table row itself stays on one line.
            assert_eq!(row_of("été"), row_of("plutôt"));
        });
    }

    #[test]
    fn hidden_table_text_takes_one_row_per_line() {
        with_fonts(|ctx| {
            let lay = |job: LayoutJob| ctx.fonts_mut(|f| f.layout_job(job));
            let text = format!("| a | b |\n|---|---|\n| {} | x |", "mot ".repeat(400));
            let lines = markdown::lines(&text);
            let look = look();
            let setup = table::Setup { available: 300.0, base_font: 16.0, unit: 1.0, options: Default::default() };
            let blocks = table::Cache::default().blocks(&text, &lines, setup, &CellMeasure { ctx, look });
            let page = Page { mode: Mode::Live, wrap: 300.0, width: 300.0, tables: &blocks, images: &HashMap::new() };
            let galley = lay(layout(&text, &lines, &look, &page, &lay));
            assert_eq!(galley.rows.len(), 3);
            assert!((galley.rows[2].size.y - blocks[0].geometry.rows[1].height).abs() < 1.0);
        });
    }
}
