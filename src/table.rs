//! Independent table-cell geometry. Markdown remains the source of truth.
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TableOptions {
    pub max_lines: Option<usize>,
    pub min_font: Option<f32>,
}
impl Default for TableOptions {
    fn default() -> Self {
        Self {
            max_lines: None,
            min_font: None,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct CellGeometry {
    pub lines: Vec<Range<usize>>,
    pub clipped: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct RowGeometry {
    pub cells: Vec<CellGeometry>,
    pub height: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct TableGeometry {
    pub column_widths: Vec<f32>,
    pub rows: Vec<RowGeometry>,
    pub font_size: f32,
    pub horizontal_overflow: bool,
}

fn natural_widths(
    source: &str,
    rows: &[Vec<Range<usize>>],
    font: f32,
    measure: &dyn Fn(&str, f32) -> f32,
) -> Vec<f32> {
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths = vec![0.0_f32; count];
    for row in rows {
        for (i, range) in row.iter().enumerate() {
            widths[i] = widths[i].max(measure(source[range.clone()].trim_start(), font));
        }
    }
    widths
}
fn allocate_widths(natural: &[f32], available: f32, min_width: f32) -> (Vec<f32>, bool) {
    if natural.is_empty() {
        return (Vec::new(), false);
    }
    let gaps = 12.0 * natural.len().saturating_sub(1) as f32;
    let room = (available - gaps).max(0.0);
    if min_width * natural.len() as f32 > room {
        return (vec![min_width; natural.len()], true);
    }
    if natural.iter().sum::<f32>() <= room {
        return (natural.to_vec(), false);
    }
    let mut low = 0.0;
    let mut high = 1.0;
    for _ in 0..28 {
        let mid = (low + high) * 0.5;
        let total = natural
            .iter()
            .map(|w| (w * mid).max(min_width))
            .sum::<f32>();
        if total > room {
            high = mid;
        } else {
            low = mid;
        }
    }
    (
        natural.iter().map(|w| (w * low).max(min_width)).collect(),
        false,
    )
}
fn visual_lines(
    source: &str,
    range: Range<usize>,
    width: f32,
    font: f32,
    max_lines: Option<usize>,
    measure: &dyn Fn(&str, f32) -> f32,
) -> CellGeometry {
    let raw_value = &source[range.clone()];
    let leading_bytes = raw_value.len() - raw_value.trim_start().len();
    let value = &raw_value[leading_bytes..];
    let source_start = range.start + leading_bytes;
    if value.is_empty() {
        return CellGeometry {
            lines: vec![source_start..range.end],
            clipped: false,
        };
    }

    // Measuring every growing character prefix makes a cell quadratic in its
    // length. Find the longest fitting prefix with binary search instead.
    let boundaries: Vec<usize> = value
        .char_indices()
        .map(|(offset, _)| offset)
        .chain(std::iter::once(value.len()))
        .collect();
    let char_count = boundaries.len() - 1;
    let mut lines = Vec::new();
    let mut line_start = 0;
    while line_start < char_count {
        let mut low = line_start + 1;
        let mut high = char_count;
        let mut best = line_start + 1; // Keep one character even if it is wider than the cell.
        while low <= high {
            let middle = low + (high - low) / 2;
            let candidate = &value[boundaries[line_start]..boundaries[middle]];
            if measure(candidate, font) <= width {
                best = middle;
                low = middle + 1;
            } else {
                high = middle - 1;
            }
        }

        if best == char_count {
            lines.push((source_start + boundaries[line_start])..(source_start + value.len()));
            break;
        }

        // Prefer the last whitespace in the fitting prefix, matching the old
        // greedy wrapping policy. If the next character is whitespace, keep it
        // on the preceding line just as the previous character-by-character
        // implementation did.
        let mut split = best;
        for index in line_start..best {
            let ch = value[boundaries[index]..boundaries[index + 1]]
                .chars()
                .next()
                .expect("character boundary must contain a character");
            if ch.is_whitespace() {
                split = index + 1;
            }
        }
        if split == best {
            let next = value[boundaries[best]..boundaries[best + 1]]
                .chars()
                .next()
                .expect("character boundary must contain a character");
            if next.is_whitespace() {
                split = best + 1;
            }
        }
        lines.push((source_start + boundaries[line_start])..(source_start + boundaries[split]));
        line_start = split;
    }

    let clipped = max_lines.is_some_and(|limit| lines.len() > limit.max(1));
    if let Some(limit) = max_lines {
        lines.truncate(limit.max(1));
    }
    CellGeometry { lines, clipped }
}
fn width_for_line_limit(
    source: &str,
    range: Range<usize>,
    current_width: f32,
    font: f32,
    limit: usize,
    measure: &dyn Fn(&str, f32) -> f32,
) -> f32 {
    let full_width = measure(source[range.clone()].trim_start(), font).max(current_width);
    let lines_at = |width| {
        visual_lines(source, range.clone(), width, font, None, measure)
            .lines
            .len()
    };
    if lines_at(current_width) <= limit {
        return current_width;
    }
    let mut low = current_width;
    let mut high = full_width;
    for _ in 0..24 {
        let middle = (low + high) * 0.5;
        if lines_at(middle) <= limit {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

fn widths_at_font(
    source: &str,
    rows: &[Vec<Range<usize>>],
    available_width: f32,
    font_size: f32,
    options: TableOptions,
    measure: &dyn Fn(&str, f32) -> f32,
) -> (Vec<f32>, bool) {
    let natural = natural_widths(source, rows, font_size, measure);
    let (mut widths, _) = allocate_widths(&natural, available_width, font_size * 4.5);

    if let Some(limit) = options.max_lines {
        let limit = limit.max(1);
        for row in rows {
            for (column, range) in row.iter().enumerate() {
                let current = widths.get(column).copied().unwrap_or(font_size * 4.5);
                if visual_lines(source, range.clone(), current, font_size, None, measure)
                    .lines
                    .len()
                    > limit
                {
                    let required = width_for_line_limit(
                        source,
                        range.clone(),
                        current,
                        font_size,
                        limit,
                        measure,
                    );
                    if let Some(width) = widths.get_mut(column) {
                        *width = width.max(required);
                    }
                }
            }
        }
    }

    let gaps = 12.0 * widths.len().saturating_sub(1) as f32;
    let overflow = widths.iter().sum::<f32>() + gaps > available_width + 0.5;
    (widths, overflow)
}

/// Calculate independent cell wrapping and row heights. When a line limit is
/// active, widen columns as needed; horizontal scrolling is the final fallback.
pub fn layout_table(
    source: &str,
    rows: &[Vec<Range<usize>>],
    available_width: f32,
    base_font: f32,
    line_height: f32,
    options: TableOptions,
    measure: &dyn Fn(&str, f32) -> f32,
) -> TableGeometry {
    let mut font_size = base_font;
    let (mut widths, mut overflow) =
        widths_at_font(source, rows, available_width, font_size, options, measure);

    if overflow {
        if let Some(min_font) = options.min_font {
            let minimum = min_font.clamp(6.0, base_font);
            let (minimum_widths, minimum_overflow) =
                widths_at_font(source, rows, available_width, minimum, options, measure);
            if minimum_overflow {
                font_size = minimum;
                widths = minimum_widths;
                overflow = true;
            } else {
                let mut low = minimum;
                let mut high = base_font;
                let mut best_widths = minimum_widths;
                for _ in 0..20 {
                    let middle = (low + high) * 0.5;
                    let (candidate_widths, candidate_overflow) =
                        widths_at_font(source, rows, available_width, middle, options, measure);
                    if candidate_overflow {
                        high = middle;
                    } else {
                        low = middle;
                        best_widths = candidate_widths;
                    }
                }
                font_size = low;
                widths = best_widths;
                overflow = false;
            }
        }
    }

    let effective_line_height = line_height * (font_size / base_font.max(1.0));
    let mut result_rows = Vec::with_capacity(rows.len());
    for row in rows {
        let mut cells = Vec::with_capacity(row.len());
        let mut height = effective_line_height;
        for (index, range) in row.iter().enumerate() {
            let cell = visual_lines(
                source,
                range.clone(),
                widths.get(index).copied().unwrap_or(font_size * 4.5),
                font_size,
                options.max_lines,
                measure,
            );
            height = height.max(cell.lines.len() as f32 * effective_line_height);
            cells.push(cell);
        }
        result_rows.push(RowGeometry { cells, height });
    }

    TableGeometry {
        column_widths: widths,
        rows: result_rows,
        font_size,
        horizontal_overflow: overflow,
    }
}
#[derive(Clone, Debug)]
pub struct TableRowLayout {
    pub start_char: usize,
    pub source_range: Range<usize>,
    pub cells: Vec<Range<usize>>,
    pub geometry: RowGeometry,
}
#[derive(Clone, Debug)]
pub struct TableBlockLayout {
    pub rows: Vec<TableRowLayout>,
    pub column_widths: Vec<f32>,
    pub font_size: f32,
    pub horizontal_overflow: bool,
}

pub fn layout_blocks(
    source: &str,
    available_width: f32,
    base_font: f32,
    line_height: f32,
    options: TableOptions,
    measure: &dyn Fn(&str, f32) -> f32,
) -> Vec<TableBlockLayout> {
    let lines = crate::markdown::lines(source);
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if lines[index].kind != crate::markdown::LineKind::Table {
            index += 1;
            continue;
        }
        let start = index;
        while index < lines.len() && lines[index].kind == crate::markdown::LineKind::Table {
            index += 1;
        }
        let mut source_rows = Vec::new();
        let mut metadata = Vec::new();
        for line_index in start..index {
            let line = &lines[line_index];
            let raw = &source[line.range.clone()];
            if crate::markdown::is_table_divider(raw) {
                continue;
            }
            let cells: Vec<Range<usize>> = crate::markdown::table_cell_ranges(raw)
                .into_iter()
                .map(|cell| (line.range.start + cell.start)..(line.range.start + cell.end))
                .collect();
            source_rows.push(cells.clone());
            metadata.push((line.start_char, line.range.clone(), cells));
        }
        let geometry = layout_table(
            source,
            &source_rows,
            available_width,
            base_font,
            line_height,
            options,
            measure,
        );
        let rows = metadata
            .into_iter()
            .zip(geometry.rows.into_iter())
            .map(
                |((start_char, source_range, cells), geometry)| TableRowLayout {
                    start_char,
                    source_range,
                    cells,
                    geometry,
                },
            )
            .collect();
        blocks.push(TableBlockLayout {
            rows,
            column_widths: geometry.column_widths,
            font_size: geometry.font_size,
            horizontal_overflow: geometry.horizontal_overflow,
        });
    }
    blocks
}
/// Apply multiple cell edits from right to left so earlier byte ranges remain valid.
pub fn apply_cell_edits(source: &mut String, mut edits: Vec<(Range<usize>, String)>) {
    edits.sort_by_key(|(range, _)| range.start);
    for (range, value) in edits.into_iter().rev() {
        source.replace_range(range, &value);
    }
}

pub fn hide_table_text(job: &mut eframe::egui::text::LayoutJob, blocks: &[TableBlockLayout]) {
    for block in blocks {
        for row in &block.rows {
            let start = row.source_range.start;
            let end = row.source_range.end.saturating_add(1);
            for section in &mut job.sections {
                if section.byte_range.start.0 < end && section.byte_range.end.0 > start {
                    section.format.font_id.size = 1.0;
                    section.format.color = eframe::egui::Color32::TRANSPARENT;
                    section.format.background = eframe::egui::Color32::TRANSPARENT;
                    section.format.extra_letter_spacing = -0.6;
                    section.format.line_height = Some(row.geometry.height);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ranges(source: &str, rows: &[&[&str]]) -> Vec<Vec<Range<usize>>> {
        let mut search_from = 0;
        rows.iter()
            .map(|row| {
                row.iter()
                    .map(|cell| {
                        let at = source[search_from..].find(cell).unwrap() + search_from;
                        search_from = at + cell.len();
                        at..at + cell.len()
                    })
                    .collect()
            })
            .collect()
    }
    #[test]
    fn cells_wrap_independently_and_row_height_tracks_tallest_cell() {
        let source = "Short|a much longer cell with several words";
        let rows = ranges(
            source,
            &[&["Short", "a much longer cell with several words"]],
        );
        let g = layout_table(
            source,
            &rows,
            180.0,
            12.0,
            18.0,
            TableOptions::default(),
            &|s, _| s.chars().count() as f32 * 7.0,
        );
        assert!(g.rows[0].cells[1].lines.len() > g.rows[0].cells[0].lines.len());
        assert_eq!(
            g.rows[0].height,
            g.rows[0].cells[1].lines.len() as f32 * 18.0
        );
    }
    #[test]
    fn each_row_gets_its_own_height_from_its_tallest_cell() {
        let source = "a|b c d e f g h i j k l m n o p q r s t u v w x y z\nshort|tiny";
        let rows = ranges(source, &[&["a", "b c d e f g h i j k l m n o p q r s t u v w x y z"], &["short", "tiny"]]);
        let geometry = layout_table(
            source,
            &rows,
            150.0,
            12.0,
            18.0,
            TableOptions::default(),
            &|value, _| value.chars().count() as f32 * 7.0,
        );
        assert!(geometry.rows[0].height > geometry.rows[1].height);
        assert_eq!(geometry.rows[1].height, 18.0);
    }

    #[test]
    fn max_lines_is_optional_and_widens_cells_to_respect_the_cap() {
        let source = "one two three four five";
        let rows = ranges(source, &[&["one two three four five"]]);
        let measure = |s: &str, _| s.chars().count() as f32 * 8.0;
        let normal = layout_table(
            source,
            &rows,
            60.0,
            12.0,
            18.0,
            TableOptions::default(),
            &measure,
        );
        let limited = layout_table(
            source,
            &rows,
            60.0,
            12.0,
            18.0,
            TableOptions {
                max_lines: Some(2),
                min_font: None,
            },
            &measure,
        );
        assert!(normal.rows[0].cells[0].lines.len() > 2);
        assert_eq!(limited.rows[0].cells[0].lines.len(), 2);
        assert!(!limited.rows[0].cells[0].clipped);
        assert!(limited.horizontal_overflow);
    }
    #[test]
    fn minimum_font_is_tried_before_horizontal_scrolling_for_a_line_cap() {
        let source = "alpha beta gamma delta";
        let rows = ranges(source, &[&["alpha beta gamma delta"]]);
        let g = layout_table(
            source,
            &rows,
            48.0,
            12.0,
            18.0,
            TableOptions {
                max_lines: Some(2),
                min_font: Some(8.0),
            },
            &|s, font| s.chars().count() as f32 * font * 0.5,
        );
        assert!(g.font_size >= 8.0 && g.font_size < 12.0);
        assert!(!g.horizontal_overflow);
        assert!(g.rows[0].cells[0].lines.len() <= 2);
    }
    #[test]
    fn horizontal_scroll_is_the_fallback_when_the_minimum_font_still_cannot_fit() {
        let source = "a very long unbroken cell value";
        let rows = ranges(source, &[&["a very long unbroken cell value"]]);
        let g = layout_table(
            source,
            &rows,
            32.0,
            12.0,
            18.0,
            TableOptions {
                max_lines: Some(1),
                min_font: Some(6.0),
            },
            &|s, font| s.chars().count() as f32 * font * 0.5,
        );
        assert_eq!(g.font_size, 6.0);
        assert!(g.horizontal_overflow);
        assert_eq!(g.rows[0].cells[0].lines.len(), 1);
    }
    #[test]
    fn minimum_font_is_applied_only_when_width_cannot_be_allocated() {
        let source = "verylongfirstcolumn|verylongsecondcolumn";
        let rows = ranges(source, &[&["verylongfirstcolumn", "verylongsecondcolumn"]]);
        let g = layout_table(
            source,
            &rows,
            70.0,
            12.0,
            18.0,
            TableOptions {
                max_lines: None,
                min_font: Some(8.0),
            },
            &|s, font| s.chars().count() as f32 * font,
        );
        assert!(g.font_size <= 12.0);
        assert!(g.horizontal_overflow || g.font_size < 12.0);
    }
    #[test]
    fn blocks_keep_source_line_and_cell_mapping() {
        let source = "before\n| A | B |\n|---|---|\n| x | longer text |\nafter";
        let blocks = layout_blocks(
            source,
            160.0,
            12.0,
            18.0,
            TableOptions::default(),
            &|s, _| s.chars().count() as f32 * 6.0,
        );
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].rows.len(), 2);
        assert_eq!(&source[blocks[0].rows[1].cells[1].clone()], " longer text ");
    }
    #[test]
    fn multiple_cell_edits_keep_original_ranges_valid() {
        let mut source = String::from("| one | two |");
        let cell_ranges = ranges(&source, &[&["one", "two"]]);
        apply_cell_edits(
            &mut source,
            vec![
                (cell_ranges[0][0].clone(), "a much longer value".into()),
                (cell_ranges[0][1].clone(), "x".into()),
            ],
        );
        assert_eq!(source, "| a much longer value | x |");
    }

    #[test]
    fn leading_cell_whitespace_is_ignored_for_width_and_wrapping() {
        let source = "   Rec-DATA-01";
        let rows = ranges(source, &[&["   Rec-DATA-01"]]);
        let geometry = layout_table(
            source,
            &rows,
            80.0,
            12.0,
            18.0,
            TableOptions::default(),
            &|value, _| value.chars().count() as f32 * 7.0,
        );
        assert_eq!(geometry.rows[0].cells[0].lines.len(), 1);
        assert_eq!(&source[geometry.rows[0].cells[0].lines[0].clone()], "Rec-DATA-01");
    }

    #[test]
    fn unicode_wrapping_keeps_valid_byte_ranges_and_all_text() {
        let source = "éclair très long texte";
        let rows = ranges(source, &[&["éclair très long texte"]]);
        let g = layout_table(
            source,
            &rows,
            55.0,
            12.0,
            18.0,
            TableOptions::default(),
            &|s, _| s.chars().count() as f32 * 8.0,
        );
        let pieces = &g.rows[0].cells[0].lines;
        assert!(pieces.len() > 1);
        let rebuilt = pieces
            .iter()
            .map(|r| &source[r.clone()])
            .collect::<String>();
        assert_eq!(rebuilt, source);
    }

    #[test]
    fn long_cell_wrapping_uses_sublinear_text_measurements() {
        use std::cell::Cell;

        let source = "x".repeat(1024);
        let rows = vec![vec![0..source.len()]];
        let calls = Cell::new(0);
        let measure = |value: &str, _font: f32| {
            calls.set(calls.get() + 1);
            value.chars().count() as f32
        };
        let geometry = layout_table(
            &source,
            &rows,
            64.0,
            12.0,
            18.0,
            TableOptions::default(),
            &measure,
        );

        assert_eq!(geometry.rows[0].cells[0].lines.len(), 16);
        assert!(calls.get() < 200, "unexpectedly many measurements: {}", calls.get());
    }
}
