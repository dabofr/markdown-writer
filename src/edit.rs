//! Text changes made by the toolbar and shortcuts. All positions are character indexes.

use crate::markdown::{self, LineKind};
use crate::table;
use std::ops::Range;

pub fn byte_at(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}

pub fn char_at(s: &str, bi: usize) -> usize {
    s[..bi.min(s.len())].chars().count()
}

pub struct Change {
    pub sel: (usize, usize),
}

/// Is text with these symbols next to it already formatted with `mark`?
/// `***` is bold and italic, so one star is there in runs of one and three.
fn marked(before: &str, after: &str, mark: &str) -> bool {
    if !(before.ends_with(mark) && after.starts_with(mark)) {
        return false;
    }
    if mark != "*" {
        return true;
    }
    let left = before.bytes().rev().take_while(|b| *b == b'*').count();
    let right = after.bytes().take_while(|b| *b == b'*').count();
    left.min(right) % 2 == 1
}

/// Put `mark` around the selection, or take it away if already there.
/// Formatting can't cross lines, so each selected line gets its own.
pub fn wrap(text: &mut String, sel: (usize, usize), mark: &str, placeholder: &str) -> Change {
    let (a, b) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let ml = mark.chars().count();
    if a == b {
        let at = byte_at(text, a);
        text.insert_str(at, &format!("{mark}{placeholder}{mark}"));
        return Change { sel: (a + ml, a + ml + placeholder.chars().count()) };
    }
    // The selected part of each line, without its list or heading symbol and
    // without spaces at the ends (`**word **` would not be bold).
    let (ba, bb) = (byte_at(text, a), byte_at(text, b));
    let several = text[ba..bb].contains('\n');
    let mut parts: Vec<(usize, usize)> = Vec::new();
    for l in markdown::lines(text) {
        if l.range.end < ba || l.range.start > bb {
            continue;
        }
        if several && matches!(l.kind, LineKind::Code | LineKind::Fence | LineKind::Rule | LineKind::Table) {
            continue;
        }
        let content = l.range.start + if several { l.content_start } else { 0 };
        let (s, e) = (ba.max(content), bb.min(l.range.end));
        if s < e {
            let part = &text[s..e];
            let s = s + part.len() - part.trim_start().len();
            let e = s + part.trim().len();
            if s < e {
                parts.push((s, e));
            }
        }
    }
    let (Some(first), Some(last)) = (parts.first().copied(), parts.last().copied()) else {
        return Change { sel };
    };
    let outside = |t: &str, (s, e): (usize, usize)| marked(&t[..s], &t[e..], mark);
    let inside = |t: &str, (s, e): (usize, usize)| {
        let part = &t[s..e];
        part.len() > 2 * mark.len() && {
            let core = part.trim_matches(|c| mark.contains(c));
            let from = part.find(core).unwrap_or(0);
            !core.is_empty() && marked(&part[..from], &part[from + core.len()..], mark)
        }
    };
    let remove = parts.iter().all(|p| outside(text, *p) || inside(text, *p));
    let (start_char, mut end) = (char_at(text, first.0), last.1);
    let mut start = start_char;
    for (i, &(s, e)) in parts.iter().enumerate().rev() {
        let m = mark.len();
        if !remove {
            if outside(text, (s, e)) || inside(text, (s, e)) {
                continue;
            }
            text.insert_str(e, mark);
            text.insert_str(s, mark);
            // One piece stays selected as it was; several, with their symbols,
            // so that doing it again takes them all away.
            end += if parts.len() == 1 { m } else { 2 * m };
            if parts.len() == 1 {
                start += ml;
            }
        } else if outside(text, (s, e)) {
            text.replace_range(e..e + m, "");
            text.replace_range(s - m..s, "");
            end -= if i + 1 == parts.len() { m } else { 2 * m };
            if i == 0 {
                start -= ml;
            }
        } else {
            text.replace_range(e - m..e, "");
            text.replace_range(s..s + m, "");
            end -= 2 * m;
        }
    }
    Change { sel: (start, char_at(text, end)) }
}

/// Character range of the lines touched by the selection: (first line start, last line end).
fn line_span(text: &str, a: usize, b: usize) -> (usize, usize) {
    let ba = byte_at(text, a);
    let bb = byte_at(text, b);
    let start = text[..ba].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let end = text[bb..].find('\n').map(|i| bb + i).unwrap_or(text.len());
    (start, end)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Heading(u8),
    Paragraph,
    Bullet,
    Numbered,
    Task,
    Quote,
}

fn strip_block(line: &str) -> (&str, &str) {
    // returns (indent, content without block marker)
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let (indent, rest) = line.split_at(indent_len);
    let (kind, _, cs) = crate::markdown::classify(line, false);
    use crate::markdown::LineKind::*;
    match kind {
        Heading(_) | Bullet | Ordered | Task(_) | Quote => (indent, &line[cs.min(line.len())..]),
        _ => (indent, rest),
    }
}

fn current_block(line: &str) -> Option<Block> {
    use crate::markdown::LineKind::*;
    match crate::markdown::classify(line, false).0 {
        Heading(n) => Some(Block::Heading(n)),
        Bullet => Some(Block::Bullet),
        Ordered => Some(Block::Numbered),
        Task(_) => Some(Block::Task),
        Quote => Some(Block::Quote),
        _ => None,
    }
}

/// Turn the selected lines into the given kind of block (or back to plain text if they already are).
pub fn set_block(text: &mut String, sel: (usize, usize), block: Block) -> Change {
    let (a, b) = (sel.0.min(sel.1), sel.0.max(sel.1));
    let (s, e) = line_span(text, a, b);
    // Table rows and code keep their symbols: a "# " would break them.
    let fixed: Vec<bool> = markdown::lines(text)
        .iter()
        .filter(|l| l.range.start >= s && l.range.end <= e)
        .map(|l| matches!(l.kind, LineKind::Table | LineKind::Code | LineKind::Fence))
        .collect();
    if fixed.iter().all(|f| *f) {
        return Change { sel };
    }
    let region = text[s..e].to_string();
    let lines: Vec<&str> = region.split('\n').collect();
    let all_same = lines
        .iter()
        .zip(&fixed)
        .filter(|(l, fixed)| !**fixed && !l.trim().is_empty())
        .all(|(l, _)| current_block(l) == Some(block));
    let mut out = Vec::new();
    let mut n = 0;
    for (l, fixed) in lines.iter().zip(&fixed) {
        if *fixed || (l.trim().is_empty() && lines.len() > 1) {
            out.push(l.to_string());
            continue;
        }
        let (indent, content) = strip_block(l);
        n += 1;
        let marker = if all_same || block == Block::Paragraph {
            String::new()
        } else {
            match block {
                Block::Heading(h) => format!("{} ", "#".repeat(h as usize)),
                Block::Bullet => "- ".into(),
                Block::Numbered => format!("{n}. "),
                Block::Task => "- [ ] ".into(),
                Block::Quote => "> ".into(),
                Block::Paragraph => String::new(),
            }
        };
        let indent = if matches!(block, Block::Heading(_)) && !all_same { "" } else { indent };
        out.push(format!("{indent}{marker}{content}"));
    }
    let new_region = out.join("\n");
    let new_chars = new_region.chars().count();
    let sc = char_at(text, s);
    text.replace_range(s..e, &new_region);
    if a == b {
        // keep the cursor at the end of the (single) line
        Change { sel: (sc + new_chars, sc + new_chars) }
    } else {
        Change { sel: (sc, sc + new_chars) }
    }
}

/// Insert a block of text on its own lines at the cursor.
pub fn insert_block(text: &mut String, at: usize, block: &str, cursor_offset: usize) -> Change {
    let bi = byte_at(text, at);
    let line_start = text[..bi].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[bi..].find('\n').map(|i| bi + i).unwrap_or(text.len());
    let line_empty = text[line_start..line_end].trim().is_empty();
    // In a table, go below it rather than cutting it in two.
    let lines = markdown::lines(text);
    let line_end = table_span(&lines, at).map_or(line_end, |(_, _, last)| lines[last].range.end);
    let (pos, prefix) = if line_empty { (line_start, "") } else { (line_end, "\n\n") };
    let ins = format!("{prefix}{block}\n");
    let pc = char_at(text, pos);
    text.insert_str(pos, &ins);
    let c = pc + prefix.chars().count() + cursor_offset;
    Change { sel: (c, c) }
}

/// What Enter should do inside a list: continue it, or end it on an empty item.
pub fn list_enter(text: &mut String, at: usize) -> Option<Change> {
    let bi = byte_at(text, at);
    let line_start = text[..bi].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[bi..].find('\n').map(|i| bi + i).unwrap_or(text.len());
    let line = &text[line_start..line_end];
    let lines = markdown::lines(text);
    let info = lines.iter().find(|l| l.range.start == line_start)?;
    let (kind, indent, cs) = (info.kind, info.indent, info.content_start);
    use crate::markdown::LineKind::*;
    let next_marker = match kind {
        Bullet => line[indent..cs].to_string(),
        Task(_) => format!("{}[ ] ", &line[indent..indent + 2]),
        Quote => "> ".to_string(),
        Ordered => {
            let digits: String = line[indent..].chars().take_while(|c| c.is_ascii_digit()).collect();
            let n: u64 = digits.parse().unwrap_or(1);
            let delim = &line[indent + digits.len()..indent + digits.len() + 1];
            format!("{}{} ", n + 1, delim)
        }
        _ => return None,
    };
    if bi < line_start + cs {
        return None;
    }
    if line[cs..].trim().is_empty() {
        // Empty item: end the list by clearing the marker.
        let lc = char_at(text, line_start);
        text.replace_range(line_start..line_end, "");
        return Some(Change { sel: (lc, lc) });
    }
    let ins = format!("\n{}{}", &line[..indent], next_marker);
    text.insert_str(bi, &ins);
    let c = at + ins.chars().count();
    Some(Change { sel: (c, c) })
}

/// Flip a task line between done and not done.
pub fn toggle_task(text: &mut String, line_start_char: usize) {
    let bs = byte_at(text, line_start_char);
    let line_end = text[bs..].find('\n').map(|i| bs + i).unwrap_or(text.len());
    let line = &text[bs..line_end];
    let (kind, indent, _) = crate::markdown::classify(line, false);
    if let crate::markdown::LineKind::Task(done) = kind {
        let p = bs + indent + 3;
        text.replace_range(p..p + 1, if done { " " } else { "x" });
    }
}


fn line_of(lines: &[markdown::LineInfo], c: usize) -> Option<&markdown::LineInfo> {
    lines.iter().find(|l| c >= l.start_char && c <= l.start_char + l.char_len)
}

fn delete_chars(text: &mut String, a: usize, b: usize) {
    let (ba, bb) = (byte_at(text, a), byte_at(text, b));
    text.replace_range(ba..bb, "");
}

fn has_hidden_marker(l: &markdown::LineInfo) -> bool {
    matches!(l.kind, LineKind::Heading(_) | LineKind::Bullet | LineKind::Task(_) | LineKind::Quote | LineKind::Ordered)
        && l.content_start > l.indent
}

/// After a deletion: remove the formatting around the cursor if it has just
/// become empty, such as `****` or `[](address)`. Returns the new cursor.
pub fn cleanup_empty(text: &mut String, cursor: usize) -> Option<usize> {
    let lines = markdown::lines(text);
    let l = line_of(&lines, cursor)?;
    if matches!(l.kind, LineKind::Code | LineKind::Fence | LineKind::Rule) {
        return None;
    }
    let raw = &text[l.range.clone()];
    let at = byte_at(raw, cursor - l.start_char);
    // Only what touches the cursor: the same symbols elsewhere are the writer's own.
    let found = ["****", "~~~~"]
        .iter()
        .find_map(|pat| {
            let symbol = &pat[..1];
            raw.match_indices(pat).map(|(s, _)| s..s + pat.len()).find(|r| {
                r.start <= at && at <= r.end && !raw[..r.start].ends_with(symbol) && !raw[r.end..].starts_with(symbol)
            })
        })
        .or_else(|| {
            raw.match_indices("[](").find_map(|(s, _)| {
                let end = s + raw[s..].find(')')? + 1;
                (!raw[..s].ends_with('!') && s <= at && at <= end).then_some(s..end)
            })
        })?;
    let start_char = l.start_char + raw[..found.start].chars().count();
    let range = l.range.start + found.start..l.range.start + found.end;
    text.replace_range(range, "");
    Some(start_char)
}

/// Indent (or outdent) a list line by two spaces.
pub fn indent_line(text: &mut String, c: usize, outdent: bool) -> Option<Change> {
    let lines = markdown::lines(text);
    let l = line_of(&lines, c)?;
    if !matches!(l.kind, LineKind::Bullet | LineKind::Task(_) | LineKind::Ordered) {
        return None;
    }
    let bs = l.range.start;
    if outdent {
        let n = text[bs..].bytes().take(2).take_while(|b| *b == b' ').count();
        if n == 0 {
            return Some(Change { sel: (c, c) });
        }
        text.replace_range(bs..bs + n, "");
        Some(Change { sel: (c.saturating_sub(n).max(l.start_char), c.saturating_sub(n).max(l.start_char)) })
    } else {
        text.insert_str(bs, "  ");
        Some(Change { sel: (c + 2, c + 2) })
    }
}

/// Backspace that understands hidden Markdown symbols.
pub fn smart_backspace(text: &mut String, c: usize, mask: &[bool]) -> Option<Change> {
    if mask.len() != text.chars().count() || c == 0 {
        return None;
    }
    let lines = markdown::lines(text);
    let l = line_of(&lines, c)?.clone();
    let raw = text[l.range.clone()].to_string();
    if l.kind == LineKind::Table {
        // The line of dashes is only reached while typing it.
        return if is_divider(text, &l) { None } else { Some(Change { sel: (c, c) }) };
    }
    // Just below a table: go into it, taking this line away if it is empty.
    if c == l.start_char && lines.iter().any(|p| p.kind == LineKind::Table && p.start_char + p.char_len + 1 == c) {
        if raw.is_empty() {
            delete_chars(text, c - 1, c);
        }
        return Some(Change { sel: (c - 1, c - 1) });
    }
    let cs_chars = raw[..l.content_start.min(raw.len())].chars().count();
    // At the start of a heading, list item or quote: turn it back into normal text.
    if has_hidden_marker(&l) && c == l.start_char + cs_chars {
        if l.indent > 0 && matches!(l.kind, LineKind::Bullet | LineKind::Task(_) | LineKind::Ordered) {
            return indent_line(text, c, true);
        }
        delete_chars(text, l.start_char, l.start_char + cs_chars);
        return Some(Change { sel: (l.start_char, l.start_char) });
    }
    if mask[c - 1] {
        let mut a = c;
        while a > 0 && mask[a - 1] {
            a -= 1;
        }
        // A whole hidden line (a picture or a divider): remove it.
        if a == l.start_char && c == l.start_char + l.char_len {
            delete_chars(text, a, c);
            return Some(Change { sel: (a, a) });
        }
        if a == 0 {
            return Some(Change { sel: (c, c) });
        }
        delete_chars(text, a - 1, a);
        let mut cur = c - 1;
        if let Some(n) = cleanup_empty(text, cur) {
            cur = n;
        }
        return Some(Change { sel: (cur, cur) });
    }
    None
}

/// Forward delete that understands hidden Markdown symbols.
pub fn smart_delete(text: &mut String, c: usize, mask: &[bool]) -> Option<Change> {
    let len = text.chars().count();
    if mask.len() != len || c >= len {
        return None;
    }
    let lines = markdown::lines(text);
    let l = line_of(&lines, c)?.clone();
    if l.kind == LineKind::Table {
        // The line of dashes is only reached while typing it.
        return if is_divider(text, &l) { None } else { Some(Change { sel: (c, c) }) };
    }
    // Just above a table: its first row can't be joined to this line.
    if c == l.start_char + l.char_len && lines.iter().any(|n| n.kind == LineKind::Table && n.start_char == c + 1) {
        if l.char_len == 0 {
            delete_chars(text, c, c + 1);
        }
        return Some(Change { sel: (c, c) });
    }
    if mask[c] {
        let mut b = c;
        while b < len && mask[b] {
            b += 1;
        }
        if c == l.start_char && b == l.start_char + l.char_len {
            delete_chars(text, c, b);
            return Some(Change { sel: (c, c) });
        }
        if b < len {
            delete_chars(text, b, b + 1);
        }
        let cur = cleanup_empty(text, c).unwrap_or(c);
        return Some(Change { sel: (cur, cur) });
    }
    // Joining the next line: drop its hidden heading / list symbol too.
    if c == l.start_char + l.char_len {
        if let Some(next) = lines.iter().find(|n| n.start_char == c + 1) {
            if has_hidden_marker(next) && next.kind != LineKind::Ordered {
                let raw = &text[next.range.clone()];
                let cs = raw[..next.content_start.min(raw.len())].chars().count();
                delete_chars(text, c, c + 1 + cs);
                return Some(Change { sel: (c, c) });
            }
        }
    }
    None
}

/// Enter at the very start of a heading or quote: open a normal line above it.
pub fn block_start_enter(text: &mut String, c: usize) -> Option<Change> {
    let lines = markdown::lines(text);
    let l = line_of(&lines, c)?;
    if !matches!(l.kind, LineKind::Heading(_)) {
        return None;
    }
    let raw = &text[l.range.clone()];
    let cs = raw[..l.content_start.min(raw.len())].chars().count();
    if c != l.start_char + cs || cs == 0 || raw[l.content_start.min(raw.len())..].trim().is_empty() {
        return None;
    }
    let b = l.range.start;
    text.insert(b, '\n');
    Some(Change { sel: (c + 1, c + 1) })
}

/// Backspace (or Delete) inside a table cell holding the characters `cell`:
/// steps over hidden symbols and never leaves the cell. `mask` tells which of
/// the cell's characters are hidden. `None` when a plain deletion will do.
pub fn cell_delete(text: &mut String, c: usize, cell: Range<usize>, mask: &[bool], forward: bool) -> Option<Change> {
    let hidden = |i: usize| mask.get(i - cell.start).copied().unwrap_or(false);
    let stay = Some(Change { sel: (c, c) });
    let (target, cur) = if forward {
        let mut b = c;
        while b < cell.end && hidden(b) {
            b += 1;
        }
        if b >= cell.end {
            return stay;
        }
        (b, c)
    } else {
        let mut a = c;
        while a > cell.start && hidden(a - 1) {
            a -= 1;
        }
        if a <= cell.start {
            return stay;
        }
        (a - 1, c - 1)
    };
    if target == cur {
        return None;
    }
    delete_chars(text, target, target + 1);
    let cur = cleanup_empty(text, cur).unwrap_or(cur);
    Some(Change { sel: (cur, cur) })
}

/// The table around a character: (its line, the table's first and last line).
fn table_span(lines: &[markdown::LineInfo], c: usize) -> Option<(usize, usize, usize)> {
    let at = lines.iter().position(|l| c >= l.start_char && c <= l.start_char + l.char_len)?;
    if lines[at].kind != LineKind::Table {
        return None;
    }
    let is_table = |l: &markdown::LineInfo| l.kind == LineKind::Table;
    let first = at - lines[..at].iter().rev().take_while(|l| is_table(l)).count();
    let last = at + lines[at + 1..].iter().take_while(|l| is_table(l)).count();
    Some((at, first, last))
}

/// Where each cell of a line starts, as characters of the document.
fn cell_starts(text: &str, l: &markdown::LineInfo) -> Vec<usize> {
    let raw = &text[l.range.clone()];
    table::shown_cells(raw).iter().map(|r| l.start_char + raw[..r.start].chars().count()).collect()
}

/// The column of a character in a table line.
fn column_at(text: &str, l: &markdown::LineInfo, c: usize) -> usize {
    let raw = &text[l.range.clone()];
    let at = byte_at(raw, c - l.start_char);
    markdown::table_cell_ranges(raw).iter().rposition(|r| r.start <= at).unwrap_or(0)
}

fn is_divider(text: &str, l: &markdown::LineInfo) -> bool {
    markdown::is_table_divider(&text[l.range.clone()])
}

/// The cursor at the start of a cell (or of the last cell, in a short row).
fn to_cell(text: &str, l: &markdown::LineInfo, column: usize) -> Change {
    let starts = cell_starts(text, l);
    let c = starts.get(column).or(starts.last()).copied().unwrap_or(l.start_char);
    Change { sel: (c, c) }
}

fn columns(text: &str, lines: &[markdown::LineInfo]) -> usize {
    lines.iter().map(|l| markdown::table_cell_ranges(&text[l.range.clone()]).len()).max().unwrap_or(1)
}

/// Add an empty row below the one with the cursor (below the header's line of
/// dashes, when that is the header).
pub fn table_add_row(text: &mut String, c: usize) -> Option<Change> {
    let lines = markdown::lines(text);
    let (at, first, last) = table_span(&lines, c)?;
    let after = if at < last && is_divider(text, &lines[at + 1]) { at + 1 } else { at };
    let row = format!("|{}", "   |".repeat(columns(text, &lines[first..=last])));
    let l = &lines[after];
    text.insert_str(l.range.end, &format!("\n{row}"));
    let c = l.start_char + l.char_len + 3;
    Some(Change { sel: (c, c) })
}

/// Enter inside a table adds a row below. In an empty last row it takes that
/// row away and goes on below the table, as at the end of a list.
pub fn table_enter(text: &mut String, c: usize) -> Option<Change> {
    let lines = markdown::lines(text);
    let (at, first, last) = table_span(&lines, c)?;
    let l = &lines[at];
    let raw = &text[l.range.clone()];
    if at == last && at > first + 1 && raw.bytes().all(|b| matches!(b, b'|' | b' ' | b'\t')) {
        let start = l.start_char;
        text.replace_range(l.range.clone(), "");
        return Some(Change { sel: (start, start) });
    }
    table_add_row(text, c)
}

/// Tab inside a table moves to the next cell (adding a row at the end);
/// Shift+Tab goes back.
pub fn table_tab(text: &mut String, c: usize, back: bool) -> Option<Change> {
    let lines = markdown::lines(text);
    let (at, first, last) = table_span(&lines, c)?;
    let l = &lines[at];
    let column = column_at(text, l, c);
    if back {
        if column > 0 {
            return Some(to_cell(text, l, column - 1));
        }
        return Some(match (first..at).rev().find(|i| !is_divider(text, &lines[*i])) {
            Some(i) => to_cell(text, &lines[i], usize::MAX),
            None => Change { sel: (c, c) },
        });
    }
    if column + 1 < cell_starts(text, l).len() {
        return Some(to_cell(text, l, column + 1));
    }
    match (at + 1..=last).find(|i| !is_divider(text, &lines[*i])) {
        Some(i) => Some(to_cell(text, &lines[i], 0)),
        None => table_add_row(text, c),
    }
}

/// The same column one row up or down; past the edge of the table, the line
/// next to it. `None` when there is nothing there.
pub fn table_vertical(text: &str, c: usize, up: bool) -> Option<Change> {
    let lines = markdown::lines(text);
    let (at, first, last) = table_span(&lines, c)?;
    let column = column_at(text, &lines[at], c);
    let mut rows: Box<dyn Iterator<Item = usize>> = if up { Box::new((first..at).rev()) } else { Box::new(at + 1..=last) };
    if let Some(i) = rows.find(|i| !is_divider(text, &lines[*i])) {
        return Some(to_cell(text, &lines[i], column));
    }
    let next = if up { lines.get(first.checked_sub(1)?)? } else { lines.get(last + 1)? };
    Some(Change { sel: (next.start_char, next.start_char) })
}

/// Left (or Right) from the edge of a cell: the end of the cell before, or
/// the start of the next one; past the first or last cell, out of the table.
pub fn table_horizontal(text: &str, c: usize, left: bool) -> Option<Change> {
    let lines = markdown::lines(text);
    let (_, first, last) = table_span(&lines, c)?;
    let mut cells = lines[first..=last].iter().filter(|l| !is_divider(text, l)).flat_map(|l| {
        let raw = &text[l.range.clone()];
        let at = |b: usize| l.start_char + raw[..b].chars().count();
        table::shown_cells(raw).into_iter().map(move |r| (at(r.start), at(r.end)))
    });
    let to = if left {
        let before = cells.take_while(|r| r.1 < c).last().map(|r| r.1);
        before.or_else(|| lines[first].start_char.checked_sub(1))?
    } else {
        let after = cells.find(|r| r.0 > c).map(|r| r.0);
        after.or_else(|| lines.get(last + 1).map(|l| l.start_char))?
    };
    Some(Change { sel: (to, to) })
}

/// Add a column at the right of the table around the cursor.
pub fn table_add_column(text: &mut String, c: usize) -> Option<Change> {
    let lines = markdown::lines(text);
    let (_, first, last) = table_span(&lines, c)?;
    let count = columns(text, &lines[first..=last]) + 1;
    for l in lines[first..=last].iter().rev() {
        let r = &text[l.range.clone()];
        let cells = markdown::table_cell_ranges(r);
        let closed = cells.last().is_some_and(|last| last.end < r.len());
        let cell = if markdown::is_table_divider(r) { " --- |" } else { "   |" };
        // Rows with missing cells get them too, so the new column lines up.
        let add = format!("{}{}", if closed { "" } else { " |" }, cell.repeat(count - cells.len()));
        text.insert_str(l.range.end, &add);
    }
    Some(Change { sel: (c, c) })
}

/// Take away the row with the cursor. The header row stays.
pub fn table_delete_row(text: &mut String, c: usize) -> Option<Change> {
    let lines = markdown::lines(text);
    let (at, _, last) = table_span(&lines, c)?;
    if is_divider(text, &lines[at]) || (at < last && is_divider(text, &lines[at + 1])) {
        return None;
    }
    let column = column_at(text, &lines[at], c);
    let Range { start, end } = lines[at].range.clone();
    let gone = if start > 0 { start - 1..end } else { 0..(end + 1).min(text.len()) };
    text.replace_range(gone, "");
    let lines = markdown::lines(text);
    let mut near = if at < last { at } else { at.saturating_sub(1) };
    if lines.get(near).is_some_and(|l| is_divider(text, l)) {
        near = near.saturating_sub(1);
    }
    Some(lines.get(near).map_or(Change { sel: (0, 0) }, |l| to_cell(text, l, column)))
}

/// Take away the column with the cursor, unless it is the only one.
pub fn table_delete_column(text: &mut String, c: usize) -> Option<Change> {
    let lines = markdown::lines(text);
    let (at, first, last) = table_span(&lines, c)?;
    if columns(text, &lines[first..=last]) < 2 {
        return None;
    }
    let column = column_at(text, &lines[at], c);
    for l in lines[first..=last].iter().rev() {
        let r = &text[l.range.clone()];
        let Some(cell) = markdown::table_cell_ranges(r).get(column).cloned() else { continue };
        // The cell goes with the bar after it, or the one before it.
        let (s, e) = if cell.end < r.len() { (cell.start, cell.end + 1) } else { (cell.start.saturating_sub(1), cell.end) };
        let mut row = format!("{}{}", &r[..s], &r[e..]);
        if markdown::pipe_positions(&row).is_empty() {
            row = format!("| {} |", row.trim());
        }
        text.replace_range(l.range.clone(), &row);
    }
    let lines = markdown::lines(text);
    Some(to_cell(text, &lines[at], column))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_and_unwrap() {
        let mut t = String::from("hello world");
        let c = wrap(&mut t, (0, 5), "**", "");
        assert_eq!(t, "**hello** world");
        let c2 = wrap(&mut t, c.sel, "**", "");
        assert_eq!(t, "hello world");
        assert_eq!(c2.sel, (0, 5));
    }

    #[test]
    fn headings_toggle() {
        let mut t = String::from("Title\nmore");
        set_block(&mut t, (2, 2), Block::Heading(1));
        assert_eq!(t, "# Title\nmore");
        set_block(&mut t, (2, 2), Block::Heading(2));
        assert_eq!(t, "## Title\nmore");
        set_block(&mut t, (2, 2), Block::Heading(2));
        assert_eq!(t, "Title\nmore");
    }

    #[test]
    fn list_continues() {
        let mut t = String::from("- one");
        let c = list_enter(&mut t, 5).unwrap();
        assert_eq!(t, "- one\n- ");
        list_enter(&mut t, c.sel.0).unwrap();
        assert_eq!(t, "- one\n");
        let mut t = String::from("3. x");
        list_enter(&mut t, 4).unwrap();
        assert_eq!(t, "3. x\n4. ");
    }

    #[test]
    fn hidden_backspace() {
        // "x**b**": cursor after the hidden opening stars deletes the x.
        let mut t = String::from("x**b**");
        let mask = [false, true, true, false, true, true];
        let c = smart_backspace(&mut t, 3, &mask).unwrap();
        assert_eq!(t, "**b**");
        assert_eq!(c.sel, (2, 2));
        // At the start of a heading: becomes normal text.
        let mut t = String::from("# Title");
        let mask = [true, true, false, false, false, false, false];
        smart_backspace(&mut t, 2, &mask).unwrap();
        assert_eq!(t, "Title");
    }

    #[test]
    fn empty_pairs_removed() {
        let mut t = String::from("a **** b");
        assert_eq!(cleanup_empty(&mut t, 6), Some(2));
        assert_eq!(t, "a  b");
        // The same symbols away from the cursor are left as written.
        let mut t = String::from("password: ****\nhello");
        assert_eq!(cleanup_empty(&mut t, 18), None);
        let mut t = String::from("see [](http://x.y) here");
        assert_eq!(cleanup_empty(&mut t, 5), Some(4));
        assert_eq!(t, "see  here");
    }

    #[test]
    fn table_rows_and_cells() {
        let mut t = String::from("| a | b |\n| - | - |\n| c | d |");
        let ch = table_tab(&mut t, 2, false).unwrap();
        assert_eq!(ch.sel, (6, 6));
        let ch = table_tab(&mut t, 6, false).unwrap();
        assert_eq!(&t[byte_at(&t, ch.sel.0)..byte_at(&t, ch.sel.0) + 1], "c");
        // Enter in the header adds the row below the dashes, not between
        // the header and its dashes, which would stop it being a header.
        let ch = table_enter(&mut t, 2).unwrap();
        assert_eq!(t, "| a | b |\n| - | - |\n|   |   |\n| c | d |");
        assert_eq!(ch.sel, (22, 22));
        // Back from the first cell of a row: the last cell of the one above.
        assert_eq!(table_tab(&mut t, 22, true).unwrap().sel, (6, 6));
    }

    #[test]
    fn tables_without_outer_bars() {
        let mut t = String::from("éé | b\n--- | ---\né | d");
        let at = |t: &str, s: &str| t[..t.find(s).unwrap()].chars().count();
        assert_eq!(table_tab(&mut t, 0, false).unwrap().sel.0, at(&t, "b"));
        let from = at(&t, "b");
        assert_eq!(table_tab(&mut t, from, false).unwrap().sel.0, at(&t, "é | d"));
        table_add_column(&mut t, 0).unwrap();
        assert_eq!(t, "éé | b |   |\n--- | --- | --- |\né | d |   |");
        table_delete_column(&mut t, 0).unwrap();
        assert_eq!(t, " b |   |\n --- | --- |\n d |   |");
    }

    #[test]
    fn rows_and_columns_can_be_removed() {
        let mut t = String::from("x\n| a | b |\n|---|---|\n| c | d |\n| e | f |\ny");
        let at = |t: &str, s: &str| t.find(s).unwrap();
        assert!(table_delete_row(&mut t, 4).is_none(), "the header stays");
        let from = at(&t, "d");
        let ch = table_delete_row(&mut t, from).unwrap();
        assert_eq!(t, "x\n| a | b |\n|---|---|\n| e | f |\ny");
        assert_eq!(ch.sel.0, at(&t, "f"));
        let ch = table_delete_column(&mut t, ch.sel.0).unwrap();
        assert_eq!(t, "x\n| a |\n|---|\n| e |\ny");
        assert!(table_delete_column(&mut t, ch.sel.0).is_none(), "the last column stays");
        let ch = table_delete_row(&mut t, ch.sel.0).unwrap();
        assert_eq!((t.as_str(), ch.sel.0), ("x\n| a |\n|---|\ny", 4));
    }

    #[test]
    fn arrows_walk_through_cells_and_out() {
        let t = "x\n| a | b |\n|---|---|\n| c | d |\ny";
        let at = |s: &str| t.find(s).unwrap();
        let go = |c, left| table_horizontal(t, c, left).unwrap().sel.0;
        assert_eq!(go(at("a") + 1, false), at("b"));
        assert_eq!(go(at("b") + 1, false), at("c"));
        assert_eq!(go(at("d") + 1, false), at("y"));
        assert_eq!(go(at("c"), true), at("b") + 1);
        assert_eq!(go(at("a"), true), 1);
        assert_eq!(table_vertical(t, at("b"), false).unwrap().sel.0, at("d"));
        assert_eq!(table_vertical(t, at("d"), false).unwrap().sel.0, at("y"));
        assert_eq!(table_vertical(t, at("a"), true).unwrap().sel.0, 0);
    }

    #[test]
    fn enter_in_an_empty_last_row_leaves_the_table() {
        let mut t = String::from("| a |\n|---|\n| b |\n|   |");
        let end = t.len() - 2;
        let ch = table_enter(&mut t, end).unwrap();
        assert_eq!((t.as_str(), ch.sel.0), ("| a |\n|---|\n| b |\n", 18));
    }

    #[test]
    fn blocks_go_below_a_table_and_headings_leave_it_alone() {
        let mut t = String::from("| a |\n|---|\n| b |\nx");
        insert_block(&mut t, 2, "---", 0);
        assert_eq!(t, "| a |\n|---|\n| b |\n\n---\n\nx");
        let before = t.clone();
        set_block(&mut t, (2, 2), Block::Heading(1));
        assert_eq!(t, before);
    }

    #[test]
    fn bold_and_italic_combine() {
        let mut t = String::from("a word b");
        let c = wrap(&mut t, (2, 6), "**", "");
        let c = wrap(&mut t, c.sel, "*", "");
        assert_eq!(t, "a ***word*** b");
        let c = wrap(&mut t, c.sel, "**", "");
        assert_eq!(t, "a *word* b");
        wrap(&mut t, c.sel, "*", "");
        assert_eq!(t, "a word b");
    }

    #[test]
    fn formatting_skips_outer_spaces_and_covers_each_line() {
        let mut t = String::from("one two");
        assert_eq!(wrap(&mut t, (0, 4), "**", "").sel, (2, 5));
        assert_eq!(t, "**one** two");
        let mut t = String::from("- été\n\n- deux");
        let c = wrap(&mut t, (0, 14), "**", "");
        assert_eq!(t, "- **été**\n\n- **deux**");
        wrap(&mut t, c.sel, "**", "");
        assert_eq!(t, "- été\n\n- deux");
    }

    #[test]
    fn list_keys_leave_code_alone() {
        let mut t = String::from("```\n- x\n```");
        assert!(list_enter(&mut t, 7).is_none());
    }

    #[test]
    fn deleting_next_to_a_table_keeps_it() {
        let mask = |t: &str| vec![false; t.chars().count()];
        let mut t = String::from("| a |\n|---|\nafter");
        let m = mask(&t);
        assert_eq!(smart_backspace(&mut t, 12, &m).unwrap().sel, (11, 11));
        assert_eq!(t, "| a |\n|---|\nafter");
        let mut t = String::from("before\n| a |\n|---|");
        let m = mask(&t);
        smart_delete(&mut t, 6, &m).unwrap();
        assert_eq!(t, "before\n| a |\n|---|");
    }

    #[test]
    fn deleting_in_a_cell_stays_in_the_cell() {
        // "| **b** |": the cell is 2..7 and its stars are hidden.
        let mask = [true, true, false, true, true];
        let mut t = String::from("| **b** |");
        assert_eq!(cell_delete(&mut t, 2, 2..7, &mask, false).unwrap().sel, (2, 2));
        assert_eq!(t, "| **b** |");
        assert_eq!(cell_delete(&mut t, 7, 2..7, &mask, false).unwrap().sel, (2, 2));
        assert_eq!(t, "|  |");
    }

    #[test]
    fn task_toggles() {
        let mut t = String::from("a\n- [ ] do it");
        toggle_task(&mut t, 2);
        assert_eq!(t, "a\n- [x] do it");
    }
}
