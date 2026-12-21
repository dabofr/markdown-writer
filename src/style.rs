//! Turns Markdown text into styled text for the editor, and works out the extras
//! (bullets, check boxes, quote bars, code backgrounds, table grids, pictures, rules)
//! drawn around it. The same layout feeds the screen and the PDF export.

use crate::fonts::{self, Available, Face};
use crate::markdown::{self, LineInfo, LineKind, SegKind};
use eframe::egui::{self, text::LayoutJob, Color32, FontFamily, FontId, Pos2, Rect, Stroke, TextFormat, Vec2};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TableLayout { Fit, Overflow, MinFont }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// What you see is what you get: formatting only, no Markdown symbols.
    Live,
    /// Plain Markdown text with gentle colouring.
    Source,
    /// Finished look, no editing.
    Reading,
}

#[derive(Clone, Copy)]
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

#[derive(Clone, Copy)]
pub struct Look {
    pub palette: Palette,
    pub face: Face,
    pub size: f32,
    pub fonts: Available,
    /// Size of one drawing unit (1 on screen; larger when laying out for PDF).
    pub unit: f32,
    pub table_layout: TableLayout,
    pub min_table_font: f32,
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

/// What the layout needs from outside: a way to measure text, and picture sizes.
pub struct Env<'a> {
    pub measure: &'a dyn Fn(LayoutJob) -> f32,
    /// Natural pixel size of each picture that loaded, by its address as written.
    pub images: &'a HashMap<String, [usize; 2]>,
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

fn cell_job(cell: &str, look: &Look, header: bool, font_size: f32, row_h: f32, no_wrap: bool) -> LayoutJob {
    let mut j = LayoutJob::default();
    append_inline(&mut j, cell, look, font_size, header, false, look.palette.text, false, row_h, false, no_wrap);
    j
}

fn table_widths(text: &str, lines: &[LineInfo], start: usize, look: &Look, env: &Env, font_size: f32, row_h: f32, no_wrap: bool) -> Vec<f32> {
    let mut w: Vec<f32> = Vec::new();
    let mut i = start;
    while i < lines.len() && lines[i].kind == LineKind::Table {
        let raw = &text[lines[i].range.clone()];
        if !markdown::is_table_divider(raw) {
            let header = is_header_row(text, lines, i);
            let pipes = markdown::pipe_positions(raw);
            for k in 0..pipes.len().saturating_sub(1) {
                let cell = &raw[pipes[k] + 1..pipes[k + 1]];
                let cw = (env.measure)(cell_job(cell, look, header, font_size, row_h, no_wrap));
                if w.len() <= k {
                    w.push(0.0);
                }
                w[k] = w[k].max(cw);
            }
        }
        i += 1;
    }
    w
}

fn is_header_row(text: &str, lines: &[LineInfo], idx: usize) -> bool {
    lines
        .get(idx + 1)
        .is_some_and(|n| n.kind == LineKind::Table && markdown::is_table_divider(&text[n.range.clone()]))
}


/// Maximum natural width of a table, used to let the page scroll horizontally.
pub fn table_width(text: &str, look: &Look, mode: Mode, wrap_width: f32, env: &Env) -> f32 {
    if look.table_layout == TableLayout::Fit { return 0.0; }
    let lines = markdown::lines(text);
    let mut widest: f32 = 0.0;
    if mode == Mode::Source {
        for line in &lines {
            if line.kind == LineKind::Table {
                let raw = &text[line.range.clone()];
                let rendered = raw.replace(' ', "\u{00a0}");
                let mut job = LayoutJob::default();
                job.append(&rendered, 0.0, fmt(look.mono(look.size * 0.9), look.palette.muted, (look.size * 1.55).round()));
                widest = widest.max((env.measure)(job));
            }
        }
        return widest;
    }
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != LineKind::Table { i += 1; continue; }
        let start = i;
        while i < lines.len() && lines[i].kind == LineKind::Table { i += 1; }
        let mut font_size = look.size;
        let row_h = (font_size * 2.1).round();
        if look.table_layout == TableLayout::MinFont {
            let natural = table_widths(text, &lines, start, look, env, font_size, row_h, false);
            let pad = font_size * 0.6;
            let total = natural.iter().sum::<f32>() + pad * natural.len() as f32;
            if total > wrap_width && total > 0.0 {
                font_size = (font_size * wrap_width / total).max(look.min_table_font).min(font_size);
            }
        }
        let row_h = (font_size * 2.1).round();
        let widths = table_widths(text, &lines, start, look, env, font_size, row_h, true);
        let width = widths.iter().sum::<f32>() + font_size * 0.6 * widths.len() as f32;
        widest = widest.max(width);
    }
    widest
}

/// Build the styled text for the editor.
pub fn layout(text: &str, look: &Look, mode: Mode, wrap_width: f32, env: &Env) -> LayoutJob {
    let p = &look.palette;
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let lines = markdown::lines(text);
    let source = mode == Mode::Source;
    let body = look.size;
    let lh = (body * 1.55).round();
    let row_h = (body * 2.1).round();
    let mut table_cols: Vec<f32> = Vec::new();
    let mut table_font = body;
    let no_wrap_tables = look.table_layout != TableLayout::Fit;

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
                    let rendered = if l.kind == LineKind::Table && no_wrap_tables { raw.replace(' ', "\u{00a0}") } else { raw.to_string() };
                    job.append(&rendered, 0.0, fmt(look.mono(body * 0.9), if l.kind == LineKind::Code { p.text } else { p.muted }, lh));
                }
                _ => {
                    if cs > 0 {
                        job.append(&raw[..cs], 0.0, fmt(look.mono(body * 0.9), p.marker, lh));
                    }
                    append_inline(&mut job, &raw[cs..], look, body, false, false, base_color, false, lh, true, false);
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
                if idx == 0 || lines[idx - 1].kind != LineKind::Table {
                    table_font = body;
                    if look.table_layout == TableLayout::MinFont {
                        let natural = table_widths(text, &lines, idx, look, env, body, row_h, false);
                        let pad = table_font * 0.6;
                        let total = natural.iter().sum::<f32>() + pad * natural.len() as f32;
                        if total > wrap_width && total > 0.0 {
                            table_font = (body * wrap_width / total).max(look.min_table_font).min(body);
                        }
                    }
                    let table_row_h = (table_font * 2.1).round();
                    table_cols = table_widths(text, &lines, idx, look, env, table_font, table_row_h, no_wrap_tables);
                }
                if markdown::is_table_divider(raw) {
                    job.append(raw, 0.0, hidden(Some(1.0)));
                    newline_fmt = TextFormat {
                        color: p.text,
                        ..hidden(Some(1.0))
                    };
                } else {
                    let header = is_header_row(text, &lines, idx);
                    let pipes = markdown::pipe_positions(raw);
                    let table_row_h = (table_font * 2.1).round();
                    let (bf, _) = look.font(table_font, false, false);
                    let pipe_fmt = fmt(bf.clone(), Color32::TRANSPARENT, table_row_h);
                    let first = pipes.first().copied().unwrap_or(raw.len());
                    if first > 0 {
                        append_inline(&mut job, &raw[..first], look, table_font, header, false, p.text, false, table_row_h, false, no_wrap_tables);
                    }
                    let pad = table_font * 0.6;
                    for (k, &pp) in pipes.iter().enumerate() {
                        let lead = if k == 0 {
                            0.0
                        } else {
                            let cell = &raw[pipes[k - 1] + 1..pp];
                            let cw = (env.measure)(cell_job(cell, look, header, table_font, table_row_h, no_wrap_tables));
                            table_cols.get(k - 1).map(|w| (w - cw).max(0.0)).unwrap_or(0.0) + pad
                        };
                        job.append("|", lead, pipe_fmt.clone());
                        let end = pipes.get(k + 1).copied().unwrap_or(raw.len());
                        let cell = &raw[pp + 1..end];
                        if !cell.is_empty() {
                            append_inline(&mut job, cell, look, table_font, header, false, if header { p.heading } else { p.text }, false, table_row_h, false, no_wrap_tables);
                        }
                    }
                    newline_fmt = fmt(bf, p.text, table_row_h);
                }
            }
            LineKind::Rule => {
                job.append(raw, 0.0, fmt(look.mono(body), Color32::TRANSPARENT, lh));
            }
            LineKind::Paragraph
                if markdown::image_line(&raw[cs..])
                    .and_then(|(_, url)| env.images.get(&url).copied())
                    .is_some() =>
            {
                let (_, url) = markdown::image_line(&raw[cs..]).unwrap_or_default();
                let nat = env.images[&url];
                let h = image_display_size(nat, wrap_width, look.unit).y + 16.0 * look.unit;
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
    no_wrap: bool,
) {
    if s.is_empty() {
        return;
    }
    let p = &look.palette;
    for seg in markdown::parse_inline(s) {
        let raw_piece = &s[seg.range.clone()];
        let owned_piece;
        let piece = if no_wrap && raw_piece.contains(' ') {
            owned_piece = raw_piece.replace(' ', "\u{00a0}");
            owned_piece.as_str()
        } else {
            raw_piece
        };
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
                    t.line_height = None;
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
}

fn char_rect(galley: &egui::Galley, origin: Pos2, ci: usize) -> Rect {
    galley.pos_from_cursor(egui::text::CCursor::new(ci)).translate(origin.to_vec2())
}

fn line(a: Pos2, b: Pos2, width: f32, color: Color32) -> Deco {
    Deco::Line { points: vec![a, b], width, color }
}

#[allow(clippy::too_many_arguments)]
pub fn decorations(
    text: &str,
    lines: &[LineInfo],
    galley: &egui::Galley,
    origin: Pos2,
    width: f32,
    look: &Look,
    mode: Mode,
    images: &HashMap<String, [usize; 2]>,
) -> Decos {
    let p = &look.palette;
    let u = look.unit;
    let mut d = Decos { back: Vec::new(), front: Vec::new(), hits: Vec::new() };
    if mode == Mode::Source {
        return d;
    }
    let left = origin.x;
    let right = origin.x + width;
    let mut code_start: Option<Rect> = None;
    let mut quote_run: Option<(f32, f32)> = None;
    // Table rows: (top, bottom, separator x positions, header?)
    let mut table: Vec<(f32, f32, Vec<f32>, bool)> = Vec::new();

    let flush_quote = |front: &mut Vec<Deco>, q: &mut Option<(f32, f32)>| {
        if let Some((top, bottom)) = q.take() {
            front.push(Deco::Rect {
                rect: Rect::from_min_max(Pos2::new(left, top + 2.0 * u), Pos2::new(left + 3.5 * u, bottom - 2.0 * u)),
                radius: 2.0 * u,
                fill: p.accent.gamma_multiply(0.8),
            });
        }
    };
    let flush_table = |back: &mut Vec<Deco>, front: &mut Vec<Deco>, t: &mut Vec<(f32, f32, Vec<f32>, bool)>| {
        if t.is_empty() {
            return;
        }
        let x0 = t.iter().filter_map(|r| r.2.first().copied()).fold(f32::INFINITY, f32::min);
        let x1 = t.iter().filter_map(|r| r.2.last().copied()).fold(f32::NEG_INFINITY, f32::max);
        if x0.is_finite() && x1.is_finite() {
            for (top, bottom, _, header) in t.iter() {
                if *header {
                    back.push(Deco::Rect {
                        rect: Rect::from_min_max(Pos2::new(x0, *top), Pos2::new(x1, *bottom)),
                        radius: 0.0,
                        fill: p.code_bg,
                    });
                }
            }
            let stroke = if p.dark { p.rule } else { p.rule.gamma_multiply(1.0) };
            front.push(line(Pos2::new(x0, t[0].0), Pos2::new(x1, t[0].0), u, stroke));
            for (top, bottom, xs, header) in t.iter() {
                front.push(line(Pos2::new(x0, *bottom), Pos2::new(x1, *bottom), if *header { 1.5 * u } else { u }, stroke));
                for x in xs {
                    front.push(line(Pos2::new(*x, *top), Pos2::new(*x, *bottom), u, stroke));
                }
            }
        }
        t.clear();
    };

    for (idx, l) in lines.iter().enumerate() {
        let first = char_rect(galley, origin, l.start_char);
        let last = char_rect(galley, origin, l.start_char + l.char_len);
        let line_rect = Rect::from_min_max(Pos2::new(left, first.min.y), Pos2::new(right, last.max.y));
        let raw = &text[l.range.clone()];

        if l.kind != LineKind::Quote {
            flush_quote(&mut d.front, &mut quote_run);
        }
        if l.kind != LineKind::Table {
            flush_table(&mut d.back, &mut d.front, &mut table);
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
            LineKind::Table => {
                if !markdown::is_table_divider(raw) {
                    let header = is_header_row(text, lines, idx);
                    let xs: Vec<f32> = markdown::pipe_positions(raw)
                        .into_iter()
                        .map(|pp| {
                            let ci = l.start_char + raw[..pp].chars().count();
                            let a = char_rect(galley, origin, ci).min.x;
                            let b = char_rect(galley, origin, ci + 1).min.x;
                            (a + b) / 2.0
                        })
                        .collect();
                    table.push((line_rect.min.y, line_rect.max.y, xs, header));
                }
            }
            LineKind::Paragraph => {
                let content = &raw[l.content_start.min(raw.len())..];
                if let Some((_, url)) = markdown::image_line(content) {
                    if let Some(nat) = images.get(&url) {
                        let size = image_display_size(*nat, width, u);
                        let rect = Rect::from_min_size(Pos2::new(left, line_rect.min.y + 8.0 * u), size);
                        d.front.push(Deco::Image { rect, url });
                    }
                }
            }
            LineKind::Bullet => {
                let a = char_rect(galley, origin, l.start_char + raw[..l.indent].chars().count());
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
                let a = char_rect(galley, origin, l.start_char + raw[..l.indent].chars().count());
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
    flush_table(&mut d.back, &mut d.front, &mut table);
    if let Some(start) = code_start {
        if let Some(l) = lines.last() {
            let last = char_rect(galley, origin, l.start_char + l.char_len);
            d.back.push(Deco::Rect {
                rect: Rect::from_min_max(Pos2::new(left - 10.0 * u, start.min.y + 6.0 * u), Pos2::new(right + 10.0 * u, last.max.y - u)),
                radius: 6.0 * u,
                fill: p.code_bg,
            });
        }
    }
    d
}
