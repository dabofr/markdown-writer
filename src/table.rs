//! Works out how tables are drawn: column widths, wrapped cells, row heights.
//! Each cell is laid out by itself; the Markdown text stays the source of truth.

use crate::markdown::{self, LineInfo, LineKind};
use eframe::egui::Align;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TableOptions {
    /// Widen columns so no cell takes more lines than this.
    pub max_lines: Option<usize>,
    /// Shrink the text down to this size before letting a table overflow.
    pub min_font: Option<f32>,
    /// Never overflow, even if words have to be cut (paper can't scroll).
    pub force_fit: bool,
}

/// How a piece of cell text measures up, in the styles it is shown with.
pub trait Measure {
    /// Width on a single line, and width of the longest word.
    fn widths(&self, cell: &str, header: bool, font: f32) -> (f32, f32);
    /// Number of lines, and height, when wrapped at a width.
    fn wrapped(&self, cell: &str, header: bool, font: f32, width: f32) -> (usize, f32);
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// The text shown and edited, without the spaces next to the bars,
    /// as byte and character positions from the start of the table.
    pub bytes: Range<usize>,
    pub chars: Range<usize>,
    /// Height of the text inside the cell.
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Line number, counted from the first line of the table.
    pub line: usize,
    pub header: bool,
    pub height: f32,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    /// Column widths, including the padding on both sides.
    pub columns: Vec<f32>,
    pub aligns: Vec<Align>,
    pub rows: Vec<Row>,
    pub font: f32,
    pub width: f32,
    pub pad_x: f32,
    pub overflow: bool,
}

impl Geometry {
    /// Left edge of each column.
    pub fn lefts(&self) -> impl Iterator<Item = f32> + '_ {
        self.columns.iter().scan(0.0, |x, w| {
            let left = *x;
            *x += w;
            Some(left)
        })
    }
}

/// One table and where it sits in the document.
#[derive(Clone, Debug)]
pub struct Block {
    pub first_line: usize,
    pub line_count: usize,
    pub start_byte: usize,
    pub start_char: usize,
    pub geometry: Arc<Geometry>,
}

impl Block {
    pub fn cell_bytes(&self, cell: &Cell) -> Range<usize> {
        self.start_byte + cell.bytes.start..self.start_byte + cell.bytes.end
    }

    pub fn cell_chars(&self, cell: &Cell) -> Range<usize> {
        self.start_char + cell.chars.start..self.start_char + cell.chars.end
    }
}

/// What the layout depends on, besides the text of the table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub available: f32,
    pub base_font: f32,
    /// Size of one drawing unit, for the padding.
    pub unit: f32,
    pub options: TableOptions,
}

/// Tables laid out before, by their text, so that typing in one place
/// doesn't lay out every table of the document again.
#[derive(Default)]
pub struct Cache {
    setup: Option<Setup>,
    known: HashMap<String, Arc<Geometry>>,
}

impl Cache {
    pub fn blocks(&mut self, text: &str, lines: &[LineInfo], setup: Setup, measure: &dyn Measure) -> Vec<Block> {
        let mut old = std::mem::take(&mut self.known);
        if self.setup != Some(setup) {
            self.setup = Some(setup);
            old.clear();
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            if lines[i].kind != LineKind::Table {
                i += 1;
                continue;
            }
            let first = i;
            while i < lines.len() && lines[i].kind == LineKind::Table {
                i += 1;
            }
            let source = &text[lines[first].range.start..lines[i - 1].range.end];
            let geometry = match self.known.get(source) {
                Some(g) => Arc::clone(g),
                None => {
                    let (key, g) = old
                        .remove_entry(source)
                        .unwrap_or_else(|| (source.to_string(), Arc::new(layout(source, setup, measure))));
                    self.known.insert(key, Arc::clone(&g));
                    g
                }
            };
            out.push(Block {
                first_line: first,
                line_count: i - first,
                start_byte: lines[first].range.start,
                start_char: lines[first].start_char,
                geometry,
            });
        }
        out
    }
}

/// The part of a cell that is shown: no spaces next to the bars. An empty
/// cell keeps one space before the place where typing starts.
fn shown(raw: &str) -> Range<usize> {
    let start = raw.len() - raw.trim_start_matches([' ', '\t']).len();
    if start == raw.len() {
        let at = raw.len().min(1);
        return at..at;
    }
    let end = if raw.ends_with(' ') { raw.len() - 1 } else { raw.len() };
    start..end.max(start)
}

/// The shown part of every cell of a row, as byte positions in the line.
pub fn shown_cells(raw: &str) -> Vec<Range<usize>> {
    markdown::table_cell_ranges(raw)
        .into_iter()
        .map(|r| {
            let part = shown(&raw[r.clone()]);
            r.start + part.start..r.start + part.end
        })
        .collect()
}

fn aligns(divider: &str) -> Vec<Align> {
    markdown::column_aligns(divider)
        .into_iter()
        .map(|a| match a {
            Some("center") => Align::Center,
            Some("right") => Align::Max,
            _ => Align::Min,
        })
        .collect()
}

/// Lower the largest values to a common ceiling so that they add up to `room`.
fn ceiling(values: &[f32], room: f32) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let mut left = room;
    for (i, v) in sorted.iter().enumerate() {
        let share = left / (sorted.len() - i) as f32;
        if *v >= share {
            return share;
        }
        left -= v;
    }
    f32::INFINITY
}

/// Share the room between columns, as web browsers do: each gets at least
/// `floor`, and what is left goes to the columns that still want more.
/// Returns the widths and whether they are wider than the room.
fn share(natural: &[f32], floor: &[f32], room: f32, least: f32) -> (Vec<f32>, bool) {
    if natural.iter().sum::<f32>() <= room {
        return (natural.to_vec(), false);
    }
    let mut floor: Vec<f32> = floor.iter().zip(natural).map(|(f, n)| f.min(*n)).collect();
    if floor.iter().sum::<f32>() > room {
        let top = ceiling(&floor, room).max(least);
        for f in &mut floor {
            *f = f.min(top);
        }
    }
    let base = floor.iter().sum::<f32>();
    let spare = room - base;
    if spare <= 0.0 {
        return (floor, spare < -0.5);
    }
    let want = natural.iter().sum::<f32>() - base;
    let widths = natural.iter().zip(&floor).map(|(n, f)| f + (n - f) * spare / want.max(f32::EPSILON)).collect();
    (widths, false)
}

/// The narrowest width at which a cell takes no more than `limit` lines.
fn width_for_lines(cell: &str, header: bool, font: f32, limit: usize, from: f32, natural: f32, measure: &dyn Measure) -> f32 {
    if measure.wrapped(cell, header, font, from).0 <= limit {
        return from;
    }
    let (mut low, mut high) = (from, natural);
    while high - low > 2.0 {
        let middle = (low + high) * 0.5;
        if measure.wrapped(cell, header, font, middle).0 <= limit {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

/// Lay out one table. `source` starts at the first character of its first line.
pub fn layout(source: &str, setup: Setup, measure: &dyn Measure) -> Geometry {
    let Setup { available, base_font, unit, options } = setup;
    let pad_x = 8.0 * unit;
    let pad_y = 4.0 * unit;

    let mut rows: Vec<Row> = Vec::new();
    let mut column_aligns = Vec::new();
    let (mut byte, mut chr) = (0, 0);
    let mut lines = source.split('\n').enumerate().peekable();
    while let Some((line, raw)) = lines.next() {
        if markdown::is_table_divider(raw) {
            if column_aligns.is_empty() {
                column_aligns = aligns(raw);
            }
        } else {
            let mut cells = Vec::new();
            let (mut at, mut at_char) = (0, 0);
            for Range { start: from, end: to } in shown_cells(raw) {
                let from_char = at_char + raw[at..from].chars().count();
                let to_char = from_char + raw[from..to].chars().count();
                (at, at_char) = (to, to_char);
                cells.push(Cell { bytes: byte + from..byte + to, chars: chr + from_char..chr + to_char, height: 0.0 });
            }
            let header = lines.peek().is_some_and(|(_, next)| markdown::is_table_divider(next));
            rows.push(Row { line, header, height: 0.0, cells });
        }
        byte += raw.len() + 1;
        chr += raw.chars().count() + 1;
    }

    let count = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
    column_aligns.resize(count, Align::Min);
    let mut natural = vec![0.0_f32; count];
    let mut longest = vec![0.0_f32; count];
    let mut widths: Vec<Vec<f32>> = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut own = Vec::with_capacity(row.cells.len());
        for (k, cell) in row.cells.iter().enumerate() {
            let (n, w) = measure.widths(&source[cell.bytes.clone()], row.header, base_font);
            // A little slack, so rounding never wraps a line that fits.
            natural[k] = natural[k].max(n + 1.0);
            longest[k] = longest[k].max(w + 1.0);
            own.push(n + 1.0);
        }
        widths.push(own);
    }

    let room = (available - 2.0 * pad_x * count as f32).max(0.0);
    let columns_at = |font: f32| -> (Vec<f32>, bool) {
        let scale = font / base_font;
        let least = if options.force_fit { 0.0 } else { 4.5 * font };
        let natural: Vec<f32> = natural.iter().map(|w| (w * scale).max(font)).collect();
        let mut floor: Vec<f32> = longest.iter().map(|w| w * scale).collect();
        if let Some(limit) = options.max_lines {
            // Start from the widths without a limit: most cells already fit.
            let (start, _) = share(&natural, &floor, room, least);
            for (row, own) in rows.iter().zip(&widths) {
                for (k, cell) in row.cells.iter().enumerate() {
                    let need = width_for_lines(
                        &source[cell.bytes.clone()],
                        row.header,
                        font,
                        limit.max(1),
                        floor[k].min(start[k]),
                        own[k] * scale,
                        measure,
                    );
                    floor[k] = floor[k].max(need);
                }
            }
            if floor.iter().sum::<f32>() > room {
                return (floor, true);
            }
        }
        share(&natural, &floor, room, least)
    };

    let mut font = base_font;
    let (mut columns, mut overflow) = columns_at(font);
    if let (true, Some(min_font)) = (overflow, options.min_font) {
        // Whole steps of half a unit: every new size has to be drawn into
        // the font texture, so in-between sizes are costly.
        let step = 0.5 * unit;
        let (mut low, mut high) = (0, ((base_font - min_font.min(base_font)) / step).floor() as usize);
        while low < high {
            let middle = (low + high) / 2;
            if columns_at(base_font - middle as f32 * step).1 {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        font = base_font - low as f32 * step;
        (columns, overflow) = columns_at(font);
    }

    for row in &mut rows {
        for (cell, width) in row.cells.iter_mut().zip(&columns) {
            cell.height = measure.wrapped(&source[cell.bytes.clone()], row.header, font, *width).1;
            row.height = row.height.max(cell.height);
        }
        row.height = (row.height + 2.0 * pad_y).ceil();
    }
    for w in &mut columns {
        *w += 2.0 * pad_x;
    }
    Geometry {
        width: columns.iter().sum(),
        columns,
        aligns: column_aligns,
        rows,
        font,
        pad_x,
        overflow,
    }
}

/// Text typed or pasted into a cell, made safe for a table row: no line
/// breaks, and every `|` escaped. Returns the text and the moved cursor.
pub fn clean_cell(value: &str, cursor: usize) -> (String, usize) {
    let mut out = String::with_capacity(value.len());
    let mut moved = cursor;
    let mut escaped = false;
    let mut skip_lf = false;
    for (i, c) in value.chars().enumerate() {
        let before = i < cursor;
        if skip_lf && c == '\n' {
            moved -= usize::from(before);
            skip_lf = false;
            continue;
        }
        skip_lf = c == '\r';
        match c {
            '\n' | '\r' => out.push(' '),
            '|' if !escaped => {
                out.push_str("\\|");
                moved += usize::from(before);
            }
            c => out.push(c),
        }
        escaped = c == '\\' && !escaped;
    }
    // A last backslash would swallow the bar that ends the cell.
    if escaped {
        out.push(' ');
    }
    (out, moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell as Counter;

    /// Letters half as wide as the font is tall, words wrapped greedily.
    #[derive(Default)]
    struct Mono(Counter<usize>);

    impl Measure for Mono {
        fn widths(&self, cell: &str, _header: bool, font: f32) -> (f32, f32) {
            self.0.set(self.0.get() + 1);
            let w = |s: &str| s.chars().count() as f32 * font * 0.5;
            (w(cell), cell.split_whitespace().map(w).fold(0.0, f32::max))
        }
        fn wrapped(&self, cell: &str, _header: bool, font: f32, width: f32) -> (usize, f32) {
            self.0.set(self.0.get() + 1);
            let per_line = ((width / (font * 0.5)) as usize).max(1);
            let (mut rows, mut used) = (1, 0);
            for word in cell.split_whitespace().map(|w| w.chars().count()) {
                if used > 0 && used + 1 + word <= per_line {
                    used += 1 + word;
                } else {
                    rows += usize::from(used > 0) + word.saturating_sub(1) / per_line;
                    used = (word.max(1) - 1) % per_line + 1;
                }
            }
            (rows, rows as f32 * font * 1.5)
        }
    }

    fn setup(available: f32, options: TableOptions) -> Setup {
        Setup { available, base_font: 12.0, unit: 1.0, options }
    }

    fn lay(source: &str, available: f32, options: TableOptions) -> Geometry {
        layout(source, setup(available, options), &Mono::default())
    }

    const WIDE: &str = "| ID | Scenario |\n|---|---|\n| REC-DATA-01 | a much longer cell with several words in it |";

    #[test]
    fn rows_grow_with_their_tallest_cell() {
        let g = lay(WIDE, 220.0, TableOptions::default());
        assert!(g.rows[1].height > g.rows[0].height);
        assert!(g.rows[0].header && !g.rows[1].header);
        assert!(!g.overflow && g.width <= 220.5);
    }

    #[test]
    fn short_columns_keep_their_words_whole() {
        let g = lay(WIDE, 220.0, TableOptions::default());
        // "REC-DATA-01" is 66 wide: it gives nothing up to the long column.
        assert!(g.columns[0] - 2.0 * g.pad_x >= 66.0, "{:?}", g.columns);
    }

    #[test]
    fn narrow_tables_keep_their_natural_width() {
        let g = lay("| a | b |\n|---|---|\n| c | d |", 500.0, TableOptions::default());
        assert!(g.width < 100.0 && !g.overflow);
    }

    #[test]
    fn a_line_limit_widens_columns_then_overflows() {
        let limit = |available, max_lines| lay(WIDE, available, TableOptions { max_lines, ..Default::default() });
        let free = limit(220.0, None);
        let capped = limit(220.0, Some(2));
        let lines = |g: &Geometry| (g.rows[1].cells[1].height / 18.0).round() as usize;
        assert!(lines(&free) > 2);
        assert_eq!(lines(&capped), 2);
        assert!(capped.overflow);
    }

    #[test]
    fn the_font_shrinks_before_a_table_overflows() {
        let options = |min_font| TableOptions { max_lines: Some(2), min_font, ..Default::default() };
        let g = lay(WIDE, 220.0, options(Some(6.0)));
        assert!(g.font < 12.0 && g.font >= 6.0 && !g.overflow, "{} {}", g.font, g.overflow);
        // The largest size that fits is the one kept.
        let g = lay(WIDE, 60.0, options(Some(11.0)));
        assert!(g.font == 11.0 && g.overflow);
    }

    #[test]
    fn paper_never_overflows() {
        let long = "x".repeat(300);
        let source = format!("| {long} | {long} | short |\n|---|---|---|");
        let options = TableOptions { force_fit: true, ..Default::default() };
        let g = lay(&source, 200.0, options);
        assert!(!g.overflow && g.width <= 200.5, "{}", g.width);
    }

    #[test]
    fn cells_map_back_to_the_source() {
        let source = "| Clé | Donnée |\n|:-:|--:|\n| été  |   |\n|x|y|";
        let g = lay(source, 400.0, TableOptions::default());
        let text = |r: usize, c: usize| &source[g.rows[r].cells[c].bytes.clone()];
        assert_eq!((text(0, 0), text(0, 1)), ("Clé", "Donnée"));
        assert_eq!((text(1, 0), text(1, 1)), ("été ", ""));
        assert_eq!((text(2, 0), text(2, 1)), ("x", "y"));
        for cell in g.rows.iter().flat_map(|r| &r.cells) {
            let by_char: String = source.chars().skip(cell.chars.start).take(cell.chars.len()).collect();
            assert_eq!(by_char, source[cell.bytes.clone()]);
        }
        assert_eq!(g.aligns, [Align::Center, Align::Max]);
    }

    #[test]
    fn only_changed_tables_are_laid_out_again() {
        let table = |s: &str| format!("| a | b |\n|---|---|\n| {s} | d |\n\n");
        let mut cache = Cache::default();
        let measure = Mono::default();
        let mut run = |text: &str| {
            let before = measure.0.get();
            let blocks = cache.blocks(text, &markdown::lines(text), setup(300.0, TableOptions::default()), &measure);
            (blocks, measure.0.get() - before)
        };
        let (one, first) = run(&(table("one") + &table("two")));
        assert!(first > 0);
        let (two, second) = run(&(String::from("typed above\n\n") + &table("one") + &table("two")));
        assert_eq!(second, 0);
        assert!(Arc::ptr_eq(&one[1].geometry, &two[1].geometry));
        assert_eq!(two[0].start_char, 13);
        let (_, third) = run(&(table("one") + &table("changed")));
        assert_eq!(third, first / 2);
    }

    #[test]
    fn cell_text_cannot_break_the_table() {
        assert_eq!(clean_cell("a|b", 2), ("a\\|b".into(), 3));
        assert_eq!(clean_cell("a\\|b", 4), ("a\\|b".into(), 4));
        assert_eq!(clean_cell("one\r\ntwo\nthree", 9), ("one two three".into(), 8));
        assert_eq!(clean_cell("end\\", 4), ("end\\ ".into(), 4));
    }
}
