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

fn cell_job(cell: &str, look: &Look, header: bool, row_h: f32, size: f32, no_wrap: bool) -> LayoutJob {
    let mut j = LayoutJob::default();
    if no_wrap {
        let rendered = cell.replace(' ', "\u{00a0}");
        append_inline(&mut j, &rendered, look, size, header, false, look.palette.text, false, row_h, false);
    } else {
        append_inline(&mut j, cell, look, size, header, false, look.palette.text, false, row_h, false);
    }
    j
}

fn measure_table_layout(
    text: &str,
    lines: &[LineInfo],
    start: usize,
    look: &Look,
    env: &Env,
    row_h: f32,
    wrap_width: f32,
    table_layout: TableLayout,
    min_table_font: f32,
) -> (Vec<f32>, f32, f32) {
    let mut w: Vec<f32> = Vec::new();
    let mut i = start;
    while i < lines.len() && lines[i].kind == LineKind::Table {
        let raw = &text[lines[i].range.clone()];
        if !markdown::is_table_divider(raw) {
            let header = is_header_row(text, lines, i);
            for (k, range) in markdown::table_cell_ranges(raw).iter().enumerate() {
                let cell = &raw[range.clone()];
                let cw = (env.measure)(cell_job(cell, look, header, row_h, look.size, table_layout != TableLayout::Fit));
                if w.len() <= k {
                    w.push(0.0);
                }
                w[k] = w[k].max(cw);
            }
        }
        i += 1;
    }

    let pipe_width = (env.measure)(cell_job("|", look, false, row_h, look.size, false));
    let gaps = (look.size * 0.6 + pipe_width) * w.len().saturating_sub(1) as f32;
    let first_raw = &text[lines[start].range.clone()];
    let first_pipes = markdown::pipe_positions(first_raw);
    let leading_pipe = first_pipes.first().copied().filter(|pp| first_raw[..*pp].trim().is_empty());
    let trailing_pipe = first_pipes.last().copied().filter(|pp| first_raw[*pp + 1..].trim().is_empty() && Some(*pp) != leading_pipe);
    let edge_pipes = leading_pipe.is_some() as usize + trailing_pipe.is_some() as usize;
    let natural = w.iter().sum::<f32>() + gaps + pipe_width * edge_pipes as f32;
    let scale = if natural > wrap_width && natural > 0.0 {
        let fit = wrap_width / natural;
        match table_layout {
            TableLayout::Fit => fit,
            TableLayout::Overflow => 1.0,
            TableLayout::MinFont => fit.max((min_table_font / look.size).clamp(0.0, 1.0)),
        }
    } else {
        1.0
    };
    for width in &mut w {
        *width *= scale;
    }
    (w, scale, natural)
}

fn is_header_row(text: &str, lines: &[LineInfo], idx: usize) -> bool {
    lines
        .get(idx + 1)
        .is_some_and(|n| n.kind == LineKind::Table && markdown::is_table_divider(&text[n.range.clone()]))
}


fn source_table_natural_width(text: &str, lines: &[LineInfo], start: usize, look: &Look, env: &Env) -> f32 {
    let mut widest: f32 = 0.0;
    let mut i = start;
    while i < lines.len() && lines[i].kind == LineKind::Table {
        let raw = &text[lines[i].range.clone()];
        let rendered = raw.replace(' ', "\u{00a0}");
        let mut job = LayoutJob::default();
        job.append(&rendered, 0.0, fmt(look.mono(look.size * 0.9), look.palette.muted, (look.size * 1.55).round()));
        widest = widest.max((env.measure)(job));
        i += 1;
    }
    widest
}

/// Width occupied by the widest table after applying its selected layout mode.
pub fn table_width(text: &str, look: &Look, mode: Mode, env: &Env, wrap_width: f32, table_layout: TableLayout, min_table_font: f32) -> f32 {
    if table_layout == TableLayout::Fit && mode != Mode::Source { return 0.0; }
    let lines = markdown::lines(text);
    if mode == Mode::Source {
        let mut widest: f32 = 0.0;
        let mut i = 0;
        while i < lines.len() {
            if lines[i].kind != LineKind::Table { i += 1; continue; }
            let natural = source_table_natural_width(text, &lines, i, look, env);
            // Source view is an editor, not a fitted preview: preserve the
            // monospace size and let the page scroll horizontally if needed.
            widest = widest.max(natural);
            while i < lines.len() && lines[i].kind == LineKind::Table { i += 1; }
        }
        return widest;
    }
    let mut widest: f32 = 0.0;
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != LineKind::Table { i += 1; continue; }
        let start = i;
        while i < lines.len() && lines[i].kind == LineKind::Table { i += 1; }
        let (_, scale, natural) = measure_table_layout(text, &lines, start, look, env, (look.size * 2.1).round(), wrap_width, table_layout, min_table_font);
        widest = widest.max(natural * scale);
    }
    widest
}

/// Append a table cell with non-breaking spaces. Character count stays identical,
/// so editor cursor and selection indices continue to match the Markdown buffer.
#[allow(clippy::too_many_arguments)]
fn append_table_inline(job: &mut LayoutJob, s: &str, look: &Look, size: f32, base_bold: bool, base_italic: bool, color: Color32, strike_all: bool, lh: f32, source: bool, no_wrap: bool) {
    if no_wrap {
        let rendered = s.replace(' ', "\u{00a0}");
        append_inline(job, &rendered, look, size, base_bold, base_italic, color, strike_all, lh, source);
    } else {
        append_inline(job, s, look, size, base_bold, base_italic, color, strike_all, lh, source);
    }
}


/// Insert explicit line breaks at word boundaries while preserving one character
/// per source character. Replacing a space with a newline keeps TextEdit cursor
/// indices aligned with the original Markdown buffer.
fn wrap_inline_text(s: &str, max_width: f32, measure: impl Fn(&str) -> f32) -> String {
    if max_width <= 0.0 || s.is_empty() {
        return s.to_string();
    }
    let mut result = String::with_capacity(s.len());
    let mut line = String::new();
    for token in s.split_inclusive(' ') {
        let has_space = token.ends_with(' ');
        let word = if has_space { &token[..token.len() - 1] } else { token };
        let candidate = format!("{line}{word}");
        if !line.is_empty() && measure(&candidate) > max_width {
            if result.ends_with(' ') {
                result.pop();
            }
            result.push('\n');
            result.push_str(word);
            line.clear();
            line.push_str(word);
        } else {
            result.push_str(word);
            line.push_str(word);
        }
        if has_space {
            result.push(' ');
            line.push(' ');
        }
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn append_wrapped_inline(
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
    env: &Env,
    wrap_width: f32,
) {
    let wrapped = wrap_inline_text(s, wrap_width, |candidate| {
        let mut measured = LayoutJob::default();
        append_inline(&mut measured, candidate, look, size, base_bold, base_italic, color, strike_all, lh, source);
        (env.measure)(measured)
    });
    append_inline(job, &wrapped, look, size, base_bold, base_italic, color, strike_all, lh, source);
}

/// Layout one table cell independently while keeping its Markdown character sequence.
pub fn layout_table_cell(text: &str, look: &Look, mode: Mode, wrap_width: f32, header: bool) -> LayoutJob {
    let p = &look.palette;
    let mut job = LayoutJob::default();
    let line_height = (look.size * 1.55).round();
    append_inline(&mut job, text, look, look.size, header, false, if header { p.heading } else { p.text }, false, line_height, mode == Mode::Source);
    job.wrap.max_width = wrap_width;
    job
}

/// Build the styled text for the editor.
pub fn layout(text: &str, look: &Look, mode: Mode, wrap_width: f32, table_layout: TableLayout, min_table_font: f32, env: &Env) -> LayoutJob {
    let p = &look.palette;
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let lines = markdown::lines(text);
    let source = mode == Mode::Source;
    let body = look.size;
    let lh = (body * 1.55).round();
    let row_h = (body * 2.1).round();
    let mut table_cols: Vec<f32> = Vec::new();
    let mut table_scale = 1.0;
    let mut source_table_scale = 1.0;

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
            if l.kind == LineKind::Table && (idx == 0 || lines[idx - 1].kind != LineKind::Table) {
                source_table_scale = 1.0;
            }
            match l.kind {
                LineKind::Code | LineKind::Fence | LineKind::Table => {
                    let table_line = l.kind == LineKind::Table;
                    let rendered = if table_line && table_layout != TableLayout::Fit { raw.replace(' ', "\u{00a0}") } else { raw.to_string() };
                    let scale = if table_line { source_table_scale } else { 1.0 };
                    job.append(&rendered, 0.0, fmt(look.mono(body * 0.9 * scale), if l.kind == LineKind::Code { p.text } else { p.muted }, lh * scale));
                }
                _ => {
                    if cs > 0 {
                        job.append(&raw[..cs], 0.0, fmt(look.mono(body * 0.9), p.marker, lh));
                    }
                    append_wrapped_inline(&mut job, &raw[cs..], look, body, false, false, base_color, false, lh, true, env, wrap_width);
                }
            }
            if l.kind == LineKind::Table {
                newline_fmt = hidden(Some(lh * source_table_scale));
            }
            if idx + 1 < lines.len() {
                job.append("\n", if l.kind == LineKind::Table { 0.0001 } else { 0.0 }, newline_fmt);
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
                    (table_cols, table_scale, _) = measure_table_layout(text, &lines, idx, look, env, row_h, wrap_width, table_layout, min_table_font);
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
                    let table_body = body * table_scale;
                    let table_row_h = row_h * table_scale;
                    let (bf, _) = look.font(table_body, false, false);
                    let pipe_fmt = fmt(bf.clone(), Color32::TRANSPARENT, table_row_h);
                    let cells = markdown::table_cell_ranges(raw);
                    let leading_pipe = pipes.first().copied().filter(|pp| raw[..*pp].trim().is_empty());
                    let trailing_pipe = pipes
                        .last()
                        .copied()
                        .filter(|pp| raw[*pp + 1..].trim().is_empty() && Some(*pp) != leading_pipe);
                    if let Some(pp) = leading_pipe {
                        if pp > 0 {
                            append_table_inline(&mut job, &raw[..pp], look, body, header, false, p.text, false, row_h, false, table_layout != TableLayout::Fit);
                        }
                        job.append("|", 0.0, pipe_fmt.clone());
                    }
                    let pad = table_body * 0.6;
                    for (k, range) in cells.iter().enumerate() {
                        let cell = &raw[range.clone()];
                        append_table_inline(
                            &mut job,
                            cell,
                            look,
                            table_body,
                            header,
                            false,
                            if header { p.heading } else { p.text },
                            false,
                            table_row_h,
                            false,
                            table_layout != TableLayout::Fit,
                        );
                        if k + 1 < cells.len() {
                            let cw = (env.measure)(cell_job(cell, look, header, table_row_h, table_body, table_layout != TableLayout::Fit));
                            let lead = table_cols.get(k).map(|w| (w - cw).max(0.0)).unwrap_or(0.0) + pad;
                            job.append("|", lead, pipe_fmt.clone());
                        }
                    }
                    if let Some(pp) = trailing_pipe {
                        job.append("|", 0.0, pipe_fmt);
                        if pp + 1 < raw.len() {
                            append_table_inline(&mut job, &raw[pp + 1..], look, body, header, false, p.text, false, row_h, false, table_layout != TableLayout::Fit);
                        }
                    }
                    newline_fmt = hidden(Some(table_row_h));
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
                append_wrapped_inline(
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
                    env,
                    wrap_width,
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
    draw_table_grid: bool,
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
                if draw_table_grid && !markdown::is_table_divider(raw) {
                    let header = is_header_row(text, lines, idx);
                    let pipes = markdown::pipe_positions(raw);
                    let leading_pipe = pipes.first().copied().filter(|pp| raw[..*pp].trim().is_empty());
                    let trailing_pipe = pipes
                        .last()
                        .copied()
                        .filter(|pp| raw[*pp + 1..].trim().is_empty() && Some(*pp) != leading_pipe);
                    let mut xs: Vec<f32> = pipes
                        .iter()
                        .map(|pp| {
                            let ci = l.start_char + raw[..*pp].chars().count();
                            let a = char_rect(galley, origin, ci).min.x;
                            let b = char_rect(galley, origin, ci + 1).min.x;
                            (a + b) / 2.0
                        })
                        .collect();
                    if leading_pipe.is_none() {
                        xs.insert(0, char_rect(galley, origin, l.start_char).min.x);
                    }
                    if trailing_pipe.is_none() {
                        xs.push(char_rect(galley, origin, l.start_char + l.char_len).min.x);
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn test_look() -> Look {
        Look {
            palette: Palette::light(),
            face: Face::Sans,
            size: 10.0,
            fonts: Available::default(),
            unit: 1.0,
        }
    }


    #[test]
    fn wraps_paragraphs_at_spaces_without_changing_character_positions() {
        let text = "one two three four";
        let wrapped = wrap_inline_text(text, 7.0, |candidate| candidate.chars().count() as f32);
        assert_eq!(wrapped, "one two\nthree\nfour");
        assert_eq!(wrapped.chars().count(), text.chars().count());
    }

    #[test]
    fn source_tables_keep_their_natural_width_in_fit_mode() {
        let text = "| ID | Scenario with a long title |\n|---|---|\n| 01 | A long source cell that must remain readable |";
        let look = test_look();
        let measure = |job: LayoutJob| job.text.chars().count() as f32 * 7.0;
        let env = Env { measure: &measure, images: &HashMap::new() };
        let lines = markdown::lines(text);
        let natural = source_table_natural_width(text, &lines, 0, &look, &env);
        assert_eq!(table_width(text, &look, Mode::Source, &env, 120.0, TableLayout::Fit, 8.0), natural);
    }

    #[test]
    fn table_text_scales_to_fit_the_available_width() {
        let text = "| ID | Scenario | Attendu essentiel | Maturite initiale |\n|---|---|---|---|\n| REC-DATA-01 | Ecriture acquittee, arret normal, redemarrage | Toute ecriture acquittee est retrouvee | A automatiser en integration |";
        let lines = markdown::lines(text);
        let look = test_look();
        let measure = |job: LayoutJob| job.text.chars().count() as f32 * 7.0;
        let env = Env { measure: &measure, images: &HashMap::new() };
        let (widths, scale, natural) = measure_table_layout(text, &lines, 0, &look, &env, 20.0, 320.0, TableLayout::Fit, 8.0);
        let pipe = measure(cell_job("|", &look, false, 20.0, look.size, false)) * scale;
        let gaps = (look.size * scale * 0.6 + pipe) * 3.0 + pipe * 2.0;

        assert!(scale < 1.0);
        assert!(widths.iter().sum::<f32>() + gaps <= 320.1);
        assert!(natural > 320.0);
        assert_eq!(measure_table_layout(text, &lines, 0, &look, &env, 20.0, 320.0, TableLayout::Overflow, 8.0).1, 1.0);
        let (_, min_scale, _) = measure_table_layout(text, &lines, 0, &look, &env, 20.0, 320.0, TableLayout::MinFont, 8.0);
        assert!(min_scale >= 0.8);
        let cell = cell_job("a long cell", &look, false, 20.0, look.size, true);
        assert!(cell.text.contains('\u{00a0}'));
        assert_eq!(cell.text.chars().count(), "a long cell".chars().count());
    }
}
