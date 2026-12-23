//! A small, forgiving Markdown reader used both for live styling and for HTML export.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Blank,
    Paragraph,
    Heading(u8),
    Bullet,
    Ordered,
    Task(bool),
    Quote,
    Rule,
    Fence,
    Code,
    Table,
}

/// One line of the document.
#[derive(Clone, Debug)]
pub struct LineInfo {
    /// Byte range of the line, without its trailing newline.
    pub range: Range<usize>,
    /// Character index of the first character of the line.
    pub start_char: usize,
    /// Number of characters in the line (without newline).
    pub char_len: usize,
    pub kind: LineKind,
    /// Bytes of leading indentation (relative to line start).
    pub indent: usize,
    /// End of the block marker (relative to line start); content starts here.
    pub content_start: usize,
}

fn count_leading(s: &str, c: u8) -> usize {
    s.bytes().take_while(|&b| b == c).count()
}

fn is_rule(t: &str) -> bool {
    let t = t.trim();
    let mut ch = None;
    let mut n = 0;
    for b in t.bytes() {
        match b {
            b' ' | b'\t' => {}
            b'-' | b'*' | b'_' => {
                if ch.is_some() && ch != Some(b) {
                    return false;
                }
                ch = Some(b);
                n += 1;
            }
            _ => return false,
        }
    }
    n >= 3
}

/// Classify a line. Returns (kind, indent bytes, content start bytes).
pub fn classify(line: &str, in_code: bool) -> (LineKind, usize, usize) {
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let rest = &line[indent..];
    // "```like this```" is inline code, not the start of a block.
    let is_fence = indent <= 3
        && (rest.starts_with("~~~") || (rest.starts_with("```") && (in_code || !rest.trim_start_matches('`').contains('`'))));
    if in_code {
        return if is_fence {
            (LineKind::Fence, indent, line.len())
        } else {
            (LineKind::Code, 0, 0)
        };
    }
    if is_fence {
        return (LineKind::Fence, indent, line.len());
    }
    if rest.is_empty() {
        return (LineKind::Blank, indent, indent);
    }
    if indent <= 3 {
        let hashes = count_leading(rest, b'#');
        if (1..=6).contains(&hashes) {
            let after = &rest[hashes..];
            if after.is_empty() || after.starts_with(' ') {
                let spaces = count_leading(after, b' ');
                return (
                    LineKind::Heading(hashes as u8),
                    indent,
                    indent + hashes + spaces,
                );
            }
        }
        if is_rule(rest) {
            return (LineKind::Rule, indent, line.len());
        }
    }
    let b = rest.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'-' | b'*' | b'+') && b[1] == b' ' {
        let after = &rest[2..];
        if after.len() >= 3 && (after.starts_with("[ ]") || after.starts_with("[x]") || after.starts_with("[X]")) {
            let tail = &after[3..];
            if tail.is_empty() || tail.starts_with(' ') {
                let checked = !after.starts_with("[ ]");
                let extra = if tail.starts_with(' ') { 1 } else { 0 };
                return (LineKind::Task(checked), indent, indent + 2 + 3 + extra);
            }
        }
        return (LineKind::Bullet, indent, indent + 2);
    }
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if (1..=9).contains(&digits) && b.len() > digits + 1 && matches!(b[digits], b'.' | b')') && b[digits + 1] == b' ' {
        return (LineKind::Ordered, indent, indent + digits + 2);
    }
    if indent <= 3 && rest.starts_with('>') {
        let sp = if rest[1..].starts_with(' ') { 1 } else { 0 };
        return (LineKind::Quote, indent, indent + 1 + sp);
    }
    (LineKind::Paragraph, indent, indent)
}

/// Split the whole document into classified lines.
pub fn lines(text: &str) -> Vec<LineInfo> {
    let mut out = Vec::new();
    // The symbol and length of the fence that opened the current code block.
    let mut fence: Option<(u8, usize)> = None;
    let mut byte = 0;
    let mut chr = 0;
    for raw in text.split('\n') {
        let (mut kind, mut indent, mut content_start) = classify(raw, fence.is_some());
        if kind == LineKind::Fence {
            let marks = &raw[indent..];
            let symbol = marks.as_bytes()[0];
            let len = count_leading(marks, symbol);
            match fence {
                None => fence = Some((symbol, len)),
                // Only a bare fence of the same symbol, at least as long, closes the block.
                Some((s, n)) if s == symbol && len >= n && marks[len..].trim().is_empty() => fence = None,
                Some(_) => (kind, indent, content_start) = (LineKind::Code, 0, 0),
            }
        }
        let char_len = raw.chars().count();
        out.push(LineInfo {
            range: byte..byte + raw.len(),
            start_char: chr,
            char_len,
            kind,
            indent,
            content_start,
        });
        byte += raw.len() + 1;
        chr += char_len + 1;
    }
    let mut i = 0;
    while i + 1 < out.len() {
        let current = &text[out[i].range.clone()];
        let next = &text[out[i + 1].range.clone()];
        if !matches!(out[i].kind, LineKind::Code | LineKind::Fence)
            && !matches!(out[i + 1].kind, LineKind::Code | LineKind::Fence)
            && has_pipe(current)
            // A lone "---" under a line with a bar in it is a divider line.
            && has_pipe(next)
            && is_table_divider(next)
            && table_cell_ranges(current).len() == table_cell_ranges(next).len()
        {
            out[i].kind = LineKind::Table;
            out[i + 1].kind = LineKind::Table;
            i += 2;
            while i < out.len()
                && !matches!(out[i].kind, LineKind::Code | LineKind::Fence)
                && has_pipe(&text[out[i].range.clone()])
            {
                out[i].kind = LineKind::Table;
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------- inline

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub link: bool,
    pub image: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegKind {
    Text,
    Marker,
    Code,
}

#[derive(Clone, Debug)]
pub struct Seg {
    /// Byte range relative to the string given to [`parse_inline`].
    pub range: Range<usize>,
    pub kind: SegKind,
    pub flags: Flags,
    pub url: Option<String>,
}

pub fn parse_inline(s: &str) -> Vec<Seg> {
    let mut out = Vec::new();
    inline_rec(s, 0..s.len(), Flags::default(), None, &mut out);
    out
}

fn push(out: &mut Vec<Seg>, range: Range<usize>, kind: SegKind, flags: Flags, url: &Option<String>) {
    if range.is_empty() {
        return;
    }
    // Merge with previous identical text segment.
    if let Some(last) = out.last_mut() {
        if last.range.end == range.start && last.kind == kind && last.flags == flags && last.url == *url && kind == SegKind::Text {
            last.range.end = range.end;
            return;
        }
    }
    out.push(Seg {
        range,
        kind,
        flags,
        url: url.clone(),
    });
}

fn find_from(b: &[u8], from: usize, end: usize, pat: &[u8]) -> Option<usize> {
    if pat.is_empty() || end < pat.len() {
        return None;
    }
    let mut i = from;
    while i + pat.len() <= end {
        if &b[i..i + pat.len()] == pat {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn is_ws(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

/// For the `[` at `open`: where its label ends (the matching `]`) and where the
/// address after it ends (the matching `)`). Brackets and parentheses nest, so
/// `[a] and [b](c_(d))` is one link, "b", to "c_(d)".
fn link_parts(b: &[u8], open: usize, end: usize) -> Option<(usize, usize)> {
    let mut depth = 0;
    let mut i = open;
    let close = loop {
        if i >= end {
            return None;
        }
        match b[i] {
            b'\\' => i += 1,
            b'`' => {
                let run = b[i..end].iter().take_while(|&&x| x == b'`').count();
                i = find_from(b, i + run, end, &b[i..i + run]).unwrap_or(i) + run - 1;
            }
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break i;
                }
            }
            _ => {}
        }
        i += 1;
    };
    if close + 1 >= end || b[close + 1] != b'(' {
        return None;
    }
    let mut depth = 0;
    let mut quoted = false;
    let mut i = close + 1;
    while i < end {
        match b[i] {
            b'\\' => i += 1,
            b'"' => quoted = !quoted,
            b'(' if !quoted => depth += 1,
            b')' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return Some((close, i));
                }
            }
            _ => {}
        }
        i += 1;
    }
    // Not balanced: take the first one, as before.
    find_from(b, close + 2, end, b")").map(|p| (close, p))
}

/// The address in the parentheses of a link, without its title.
fn link_target(s: &str) -> String {
    let s = s.trim();
    match s.strip_prefix('<').and_then(|r| r.split_once('>')) {
        Some((url, _)) => url.to_string(),
        None => s.split_whitespace().next().unwrap_or("").to_string(),
    }
}

/// Length of the web address at the start of `s`, without the punctuation of
/// the sentence around it.
fn address_len(s: &str) -> usize {
    let mut len = s.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '|')).unwrap_or(s.len());
    while let Some(last) = s[..len].chars().next_back() {
        let extra = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '*' | '_' | '~' | '»' | '"' | '\'' => true,
            ')' => s[..len].matches(')').count() > s[..len].matches('(').count(),
            _ => false,
        };
        if !extra {
            break;
        }
        len -= last.len_utf8();
    }
    len
}

/// Find a closing emphasis delimiter run of exactly `n` copies of `c`.
fn find_emph_close(b: &[u8], from: usize, end: usize, c: u8, n: usize) -> Option<usize> {
    let mut i = from;
    while i < end {
        if b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == b'`' {
            // skip code spans
            let run = b[i..end].iter().take_while(|&&x| x == b'`').count();
            let pat = vec![b'`'; run];
            if let Some(j) = find_from(b, i + run, end, &pat) {
                i = j + run;
                continue;
            }
        }
        if b[i] == c {
            let run = b[i..end].iter().take_while(|&&x| x == c).count();
            if i > from && !is_ws(b[i - 1]) {
                let after_ok = c != b'_' || i + run >= end || !b[i + run].is_ascii_alphanumeric();
                // An exact run closes; a run of three can close a single or double opener
                // (the remaining characters then close an outer opener).
                if after_ok && (run == n || (run == 3 && n < 3)) {
                    return Some(i);
                }
            }
            i += run;
            continue;
        }
        i += 1;
    }
    None
}

fn inline_rec(s: &str, span: Range<usize>, flags: Flags, url: Option<String>, out: &mut Vec<Seg>) {
    let b = s.as_bytes();
    let end = span.end;
    let mut i = span.start;
    let mut text_start = i;
    macro_rules! flush {
        ($upto:expr) => {
            push(out, text_start..$upto, SegKind::Text, flags, &url);
        };
    }
    while i < end {
        let c = b[i];
        // escapes
        if c == b'\\' && i + 1 < end && b[i + 1].is_ascii_punctuation() {
            flush!(i);
            push(out, i..i + 1, SegKind::Marker, flags, &url);
            text_start = i + 1;
            i += 2;
            continue;
        }
        // code span
        if c == b'`' {
            let run = b[i..end].iter().take_while(|&&x| x == b'`').count();
            let pat = vec![b'`'; run];
            if let Some(j) = find_from(b, i + run, end, &pat) {
                flush!(i);
                push(out, i..i + run, SegKind::Marker, flags, &url);
                push(out, i + run..j, SegKind::Code, flags, &url);
                push(out, j..j + run, SegKind::Marker, flags, &url);
                i = j + run;
                text_start = i;
                continue;
            }
            i += run;
            continue;
        }
        // links and images
        if (c == b'[' || (c == b'!' && i + 1 < end && b[i + 1] == b'[')) && !flags.link {
            let open = if c == b'!' { i + 1 } else { i };
            if let Some((close_br, close_par)) = link_parts(b, open, end) {
                let target = link_target(&s[close_br + 2..close_par]);
                flush!(i);
                push(out, i..open + 1, SegKind::Marker, flags, &url);
                let mut f = flags;
                if c == b'!' {
                    f.image = true;
                } else {
                    f.link = true;
                }
                inline_rec(s, open + 1..close_br, f, Some(target.clone()), out);
                push(out, close_br..close_par + 1, SegKind::Marker, flags, &Some(target));
                i = close_par + 1;
                text_start = i;
                continue;
            }
        }
        // <https://web.address>
        if c == b'<' && !flags.link && (s[i + 1..end].starts_with("http://") || s[i + 1..end].starts_with("https://")) {
            let len = s[i + 1..end].find(|ch: char| ch.is_whitespace() || ch == '>').unwrap_or(end - i - 1);
            let close = i + 1 + len;
            if close < end && b[close] == b'>' {
                flush!(i);
                let target = Some(s[i + 1..close].to_string());
                push(out, i..i + 1, SegKind::Marker, flags, &url);
                push(out, i + 1..close, SegKind::Text, Flags { link: true, ..flags }, &target);
                push(out, close..close + 1, SegKind::Marker, flags, &url);
                i = close + 1;
                text_start = i;
                continue;
            }
        }
        // bare web addresses
        if c == b'h' && !flags.link && (i == span.start || is_ws(b[i - 1]) || b[i - 1] == b'(') {
            let rest = &s[i..end];
            if rest.starts_with("http://") || rest.starts_with("https://") {
                let len = address_len(rest);
                flush!(i);
                let mut f = flags;
                f.link = true;
                push(out, i..i + len, SegKind::Text, f, &Some(rest[..len].to_string()));
                i += len;
                text_start = i;
                continue;
            }
        }
        // strikethrough
        if c == b'~' && i + 1 < end && b[i + 1] == b'~' && i + 2 < end && !is_ws(b[i + 2]) {
            if let Some(j) = find_from(b, i + 2, end, b"~~") {
                if j > i + 2 && !is_ws(b[j - 1]) {
                    flush!(i);
                    push(out, i..i + 2, SegKind::Marker, flags, &url);
                    let mut f = flags;
                    f.strike = true;
                    inline_rec(s, i + 2..j, f, url.clone(), out);
                    push(out, j..j + 2, SegKind::Marker, flags, &url);
                    i = j + 2;
                    text_start = i;
                    continue;
                }
            }
        }
        // emphasis
        if c == b'*' || c == b'_' {
            let run = b[i..end].iter().take_while(|&&x| x == c).count();
            let left_ok = i + run < end && !is_ws(b[i + run]);
            let word_ok = c != b'_' || i == span.start || !b[i - 1].is_ascii_alphanumeric();
            if left_ok && word_ok {
                let mut matched = false;
                let mut n = run.min(3);
                while n >= 1 {
                    if let Some(j) = find_emph_close(b, i + n, end, c, n) {
                        if j > i + n {
                            flush!(i);
                            // leading extra delimiter characters become text
                            push(out, i..i + n, SegKind::Marker, flags, &url);
                            let mut f = flags;
                            if n == 1 || n == 3 {
                                f.italic = true;
                            }
                            if n >= 2 {
                                f.bold = true;
                            }
                            inline_rec(s, i + n..j, f, url.clone(), out);
                            push(out, j..j + n, SegKind::Marker, flags, &url);
                            i = j + n;
                            text_start = i;
                            matched = true;
                            break;
                        }
                    }
                    n -= 1;
                }
                if matched {
                    continue;
                }
            }
            i += run;
            continue;
        }
        i += 1;
    }
    flush!(end);
}

// ---------------------------------------------------------------- tables, pictures, links

/// Is there a cell separator in this line?
fn has_pipe(line: &str) -> bool {
    line.contains('|') && !pipe_positions(line).is_empty()
}

/// Byte positions of the cell separators `|` in a table row (escaped `\|` skipped).
pub fn pipe_positions(line: &str) -> Vec<usize> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == b'|' {
            out.push(i);
        }
        i += 1;
    }
    out
}

/// If the line is nothing but one picture, its (description, address).
pub fn image_line(content: &str) -> Option<(String, String)> {
    let t = content.trim();
    if !t.starts_with("![") || !t.ends_with(')') {
        return None;
    }
    let segs = parse_inline(t);
    let mut url = None;
    let mut alt = String::new();
    for s in &segs {
        match s.kind {
            SegKind::Marker => {
                if let Some(u) = &s.url {
                    url = Some(u.clone());
                }
            }
            _ => {
                if !s.flags.image {
                    return None;
                }
                alt.push_str(&t[s.range.clone()]);
            }
        }
    }
    url.map(|u| (alt, u))
}

/// A link around a position: (start byte, end byte, label, address) of `[label](address)`.
pub fn link_at(text: &str, byte: usize) -> Option<(usize, usize, String, String)> {
    let line_start = text[..byte.min(text.len())].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[byte.min(text.len())..].find('\n').map(|i| byte + i).unwrap_or(text.len());
    let line = &text[line_start..line_end];
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'[' && (i == 0 || b[i - 1] != b'!') {
            if let Some((cb, cp)) = link_parts(b, i, b.len()) {
                let (s, e) = (line_start + i, line_start + cp + 1);
                if byte >= s && byte <= e {
                    return Some((s, e, line[i + 1..cb].to_string(), line[cb + 2..cp].trim().to_string()));
                }
                i = cp + 1;
                continue;
            }
        }
        i += 1;
    }
    None
}

/// The address a click on this byte of a piece of text should open.
pub fn url_at(content: &str, off: usize) -> Option<String> {
    parse_inline(content)
        .into_iter()
        .find(|s| s.flags.link && s.range.contains(&off))
        .and_then(|s| s.url)
        .filter(|u| !u.is_empty())
}

/// Inline formatting at a byte position inside a line's content.
pub fn flags_at(content: &str, off: usize) -> Flags {
    let segs = parse_inline(content);
    let mut found = Flags::default();
    for s in &segs {
        if s.kind == SegKind::Marker {
            continue;
        }
        if off >= s.range.start && off <= s.range.end {
            found = s.flags;
            if s.kind == SegKind::Code {
                found.image = false;
            }
            if off < s.range.end {
                break;
            }
        }
    }
    found
}

/// Is a position inside inline code?
pub fn code_at(content: &str, off: usize) -> bool {
    parse_inline(content)
        .iter()
        .any(|s| s.kind == SegKind::Code && off >= s.range.start && off <= s.range.end)
}

// ---------------------------------------------------------------- statistics

pub struct Stats {
    pub words: usize,
    pub chars: usize,
}

pub fn stats(text: &str) -> Stats {
    Stats {
        words: text
            .split(|c: char| c.is_whitespace())
            .filter(|w| w.chars().any(|c| c.is_alphanumeric()))
            .count(),
        chars: text.chars().count(),
    }
}

/// A heading's text without the optional closing `##`. The `#` of "C#" stays.
fn heading_text(content: &str) -> &str {
    let t = content.trim();
    let bare = t.trim_end_matches('#');
    if bare.is_empty() || bare.ends_with([' ', '\t']) {
        bare.trim_end()
    } else {
        t
    }
}

/// Headings in the document: (level, title, char index of line start).
pub fn outline(text: &str, lines: &[LineInfo]) -> Vec<(u8, String, usize)> {
    lines
        .iter()
        .filter_map(|l| match l.kind {
            LineKind::Heading(n) => {
                let plain = plain_text(heading_text(&text[l.range.start + l.content_start..l.range.end]));
                let cs = text[l.range.start..l.range.start + l.content_start.min(l.range.len())].chars().count();
                Some((n, if plain.is_empty() { "(untitled)".into() } else { plain }, l.start_char + cs))
            }
            _ => None,
        })
        .collect()
}

/// The visible text of an inline string, without markers.
pub fn plain_text(s: &str) -> String {
    parse_inline(s)
        .into_iter()
        .filter(|seg| seg.kind != SegKind::Marker)
        .map(|seg| &s[seg.range])
        .collect()
}

// ---------------------------------------------------------------- HTML export

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

pub fn inline_html(s: &str) -> String {
    let mut o = String::new();
    // The description of the picture being read, which may be empty.
    let mut alt: Option<String> = None;
    for seg in parse_inline(s) {
        let piece = &s[seg.range.clone()];
        if seg.kind == SegKind::Marker {
            if piece == "![" {
                alt = Some(String::new());
            } else if piece.starts_with("](") {
                if let Some(alt) = alt.take() {
                    let u = esc(seg.url.as_deref().unwrap_or(""));
                    o.push_str(&format!("<img src=\"{u}\" alt=\"{}\">", esc(&alt)));
                }
            }
            continue;
        }
        if let Some(alt) = &mut alt {
            alt.push_str(piece);
            continue;
        }
        let t = esc(piece);
        let mut piece = if seg.kind == SegKind::Code { format!("<code>{t}</code>") } else { t };
        if seg.flags.italic {
            piece = format!("<em>{piece}</em>");
        }
        if seg.flags.bold {
            piece = format!("<strong>{piece}</strong>");
        }
        if seg.flags.strike {
            piece = format!("<del>{piece}</del>");
        }
        if seg.flags.link {
            let u = esc(seg.url.as_deref().unwrap_or(""));
            piece = format!("<a href=\"{u}\">{piece}</a>");
        }
        o.push_str(&piece);
    }
    o
}

pub fn table_cell_ranges(line: &str) -> Vec<Range<usize>> {
    let pipes = pipe_positions(line);
    let leading = pipes.first().copied().filter(|p| line[..*p].trim().is_empty());
    let trailing = pipes
        .last()
        .copied()
        .filter(|p| line[*p + 1..].trim().is_empty() && Some(*p) != leading);
    let mut start = leading.map(|p| p + 1).unwrap_or(0);
    let mut cells = Vec::new();
    for pipe in pipes {
        if Some(pipe) == leading || Some(pipe) == trailing {
            continue;
        }
        cells.push(start..pipe);
        start = pipe + 1;
    }
    cells.push(start..trailing.unwrap_or(line.len()));
    cells
}

fn table_cells(line: &str) -> impl Iterator<Item = &str> {
    table_cell_ranges(line).into_iter().map(|r| line[r].trim())
}

/// The alignment each column asks for with the colons of the `| :-: |` line.
pub fn column_aligns(divider: &str) -> Vec<Option<&'static str>> {
    table_cells(divider)
        .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
            (true, true) => Some("center"),
            (false, true) => Some("right"),
            (true, false) => Some("left"),
            (false, false) => None,
        })
        .collect()
}

/// A line such as `| --- | :-: |`: dashes in every cell, with optional colons.
pub fn is_table_divider(line: &str) -> bool {
    line.contains('-')
        && line.bytes().all(|b| matches!(b, b'-' | b':' | b'|' | b' ' | b'\t'))
        && table_cells(line).all(|c| {
            let dashes = c.strip_prefix(':').unwrap_or(c);
            let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
            !dashes.is_empty() && dashes.bytes().all(|b| b == b'-')
        })
}

/// Bulleted, numbered and to-do lines from `ls[i]` on, nested by their
/// indentation. Returns the line after the list.
fn list_html(text: &str, ls: &[LineInfo], mut i: usize, body: &mut String) -> usize {
    let marker = |k: LineKind| matches!(k, LineKind::Bullet | LineKind::Task(_) | LineKind::Ordered);
    // The lists that are open, outermost first: (indentation, tag).
    let mut open: Vec<(usize, &str)> = Vec::new();
    while i < ls.len() && marker(ls[i].kind) {
        let l = &ls[i];
        let raw = &text[l.range.clone()];
        let tag = if l.kind == LineKind::Ordered { "ol" } else { "ul" };
        while open.len() > 1 && l.indent < open[open.len() - 1].0 {
            body.push_str(&format!("</li>\n</{}>\n", open.pop().map_or("", |o| o.1)));
        }
        let opens = match open.last().copied() {
            // Two columns further in than the list around it: a nested list.
            Some((indent, _)) if l.indent >= indent + 2 => true,
            Some((_, t)) if t == tag => {
                body.push_str("</li>\n");
                false
            }
            // Same place, other kind of list.
            Some((_, t)) => {
                body.push_str(&format!("</li>\n</{t}>\n"));
                open.pop();
                true
            }
            None => true,
        };
        if opens {
            open.push((l.indent, tag));
            let number = raw[l.indent..].split(['.', ')']).next().and_then(|n| n.parse::<u64>().ok());
            match number.filter(|n| tag == "ol" && *n != 1) {
                Some(n) => body.push_str(&format!("\n<{tag} start=\"{n}\">\n")),
                None => body.push_str(&format!("\n<{tag}>\n")),
            }
        }
        let content = inline_html(&raw[l.content_start.min(raw.len())..]);
        match l.kind {
            LineKind::Task(done) => body.push_str(&format!(
                "<li class=\"task\"><input type=\"checkbox\" disabled{}> {content}",
                if done { " checked" } else { "" }
            )),
            _ => body.push_str(&format!("<li>{content}")),
        }
        i += 1;
    }
    for (_, tag) in open.iter().rev() {
        body.push_str(&format!("</li>\n</{tag}>\n"));
    }
    i
}

pub fn to_html(text: &str, title: &str) -> String {
    let ls = lines(text);
    let mut body = String::new();
    let mut i = 0;
    while i < ls.len() {
        let l = &ls[i];
        let raw = &text[l.range.clone()];
        let content = &raw[l.content_start.min(raw.len())..];
        match l.kind {
            LineKind::Blank => i += 1,
            LineKind::Heading(n) => {
                let c = heading_text(content);
                body.push_str(&format!("<h{n}>{}</h{n}>\n", inline_html(c)));
                i += 1;
            }
            LineKind::Rule => {
                body.push_str("<hr>\n");
                i += 1;
            }
            LineKind::Fence => {
                let lang = raw.trim().trim_start_matches(['`', '~']).trim();
                let mut code = String::new();
                i += 1;
                while i < ls.len() && ls[i].kind == LineKind::Code {
                    code.push_str(&text[ls[i].range.clone()]);
                    code.push('\n');
                    i += 1;
                }
                if i < ls.len() && ls[i].kind == LineKind::Fence {
                    i += 1;
                }
                let cls = if lang.is_empty() { String::new() } else { format!(" class=\"language-{}\"", esc(lang)) };
                body.push_str(&format!("<pre><code{cls}>{}</code></pre>\n", esc(&code)));
            }
            LineKind::Code => {
                body.push_str(&format!("<pre><code>{}</code></pre>\n", esc(raw)));
                i += 1;
            }
            LineKind::Quote => {
                let mut inner = String::new();
                while i < ls.len() && ls[i].kind == LineKind::Quote {
                    let r = &text[ls[i].range.clone()];
                    inner.push_str(&r[ls[i].content_start.min(r.len())..]);
                    inner.push('\n');
                    i += 1;
                }
                body.push_str(&format!("<blockquote>\n{}</blockquote>\n", to_html_body(inner.trim_end())));
            }
            LineKind::Bullet | LineKind::Task(_) | LineKind::Ordered => {
                i = list_html(text, &ls, i, &mut body);
            }
            LineKind::Table => {
                let mut rows: Vec<&str> = Vec::new();
                while i < ls.len() && ls[i].kind == LineKind::Table {
                    rows.push(&text[ls[i].range.clone()]);
                    i += 1;
                }
                body.push_str("<table>\n");
                let has_head = rows.len() >= 2 && is_table_divider(rows[1]);
                let aligns = if has_head { column_aligns(rows[1]) } else { Vec::new() };
                for (ri, row) in rows.iter().enumerate() {
                    if has_head && ri == 1 {
                        continue;
                    }
                    let cell = if has_head && ri == 0 { "th" } else { "td" };
                    body.push_str("<tr>");
                    for (k, c) in table_cells(row).enumerate() {
                        let align = match aligns.get(k) {
                            Some(Some(a)) => format!(" style=\"text-align:{a}\""),
                            _ => String::new(),
                        };
                        body.push_str(&format!("<{cell}{align}>{}</{cell}>", inline_html(c)));
                    }
                    body.push_str("</tr>\n");
                }
                body.push_str("</table>\n");
            }
            LineKind::Paragraph => {
                let mut para: Vec<&str> = Vec::new();
                while i < ls.len() && ls[i].kind == LineKind::Paragraph {
                    para.push(text[ls[i].range.clone()].trim());
                    i += 1;
                }
                let joined: Vec<String> = para.iter().map(|p| inline_html(p)).collect();
                body.push_str(&format!("<p>{}</p>\n", joined.join("<br>\n")));
            }
        }
    }
    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>\n\
body{{font-family:Georgia,serif;max-width:46em;margin:3em auto;padding:0 1em;line-height:1.6;color:#222}}\n\
h1,h2{{border-bottom:1px solid #e3e3e3;padding-bottom:.2em}}\n\
code{{background:#f3f4f6;padding:.1em .3em;border-radius:4px;font-size:90%}}\n\
pre{{background:#f3f4f6;padding:1em;border-radius:6px;overflow:auto}}\npre code{{background:none;padding:0}}\n\
blockquote{{border-left:4px solid #6b8afd;margin:0;padding:.2em 1em;color:#555}}\n\
table{{border-collapse:collapse}}td,th{{border:1px solid #ddd;padding:.3em .7em}}\n\
li.task{{list-style:none}}a{{color:#2f5fe0}}\n</style>\n</head>\n<body>\n{}</body>\n</html>\n",
        esc(title),
        body
    )
}

fn to_html_body(text: &str) -> String {
    let full = to_html(text, "");
    let start = full.find("<body>\n").map(|p| p + 7).unwrap_or(0);
    let end = full.rfind("</body>").unwrap_or(full.len());
    full[start..end].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covered(s: &str) -> String {
        parse_inline(s).iter().map(|g| &s[g.range.clone()]).collect()
    }

    #[test]
    fn segments_cover_everything() {
        for s in [
            "plain",
            "a **bold** and *it* and `code` x",
            "**unclosed",
            "snake_case_name and _it_",
            "[link](http://x.y) ![img](a.png) ~~del~~",
            "***both*** é ünïcode **bö**",
            "\\*escaped\\*",
            "see https://example.com.",
        ] {
            assert_eq!(covered(s), s);
        }
    }

    #[test]
    fn bold_found() {
        let s = "a **b** c";
        let segs = parse_inline(s);
        assert!(segs.iter().any(|g| g.flags.bold && &s[g.range.clone()] == "b"));
    }

    #[test]
    fn classify_lines() {
        assert_eq!(classify("# Hi", false).0, LineKind::Heading(1));
        assert_eq!(classify("- [x] done", false).0, LineKind::Task(true));
        assert_eq!(classify("  - item", false).0, LineKind::Bullet);
        assert_eq!(classify("12. item", false).0, LineKind::Ordered);
        assert_eq!(classify("---", false).0, LineKind::Rule);
        assert_eq!(classify("> q", false).0, LineKind::Quote);
    }

    #[test]
    fn pipe_tables_allow_optional_outer_pipes_and_escaped_pipes() {
        let text = "Name | Note\n--- | ---\nalpha | one \\| two\n";
        let ls = lines(text);
        assert!(ls.iter().take(3).all(|l| l.kind == LineKind::Table));
        assert!(table_cells("alpha | one \\| two").eq(["alpha", "one \\| two"]));
        assert!(is_table_divider("--- | ---"));
        let html = to_html(text, "test");
        assert!(html.contains("<tr><th>Name</th><th>Note</th></tr>"));
        assert!(html.contains("<tr><td>alpha</td><td>one | two</td></tr>"));
    }

    #[test]
    fn a_rule_under_text_with_a_bar_is_not_a_table() {
        let ls = lines("yes | no\n---\nmore");
        assert_eq!(ls[0].kind, LineKind::Paragraph);
        assert_eq!(ls[1].kind, LineKind::Rule);
        assert!(!is_table_divider("| : | - |"));
    }

    #[test]
    fn code_blocks_end_at_their_own_fence() {
        let kinds = |t: &str| lines(t).iter().map(|l| l.kind).collect::<Vec<_>>();
        use LineKind::{Code, Fence, Paragraph};
        assert_eq!(kinds("````\n```\n~~~\n````\nx"), [Fence, Code, Code, Fence, Paragraph]);
        assert_eq!(kinds("```\n```rust\n```\nx"), [Fence, Code, Fence, Paragraph]);
        assert_eq!(kinds("```inline```\nx"), [Paragraph, Paragraph]);
    }

    fn links(s: &str) -> Vec<(String, String)> {
        parse_inline(s)
            .into_iter()
            .filter(|g| g.flags.link && g.kind == SegKind::Text)
            .map(|g| (s[g.range].to_string(), g.url.unwrap_or_default()))
            .collect()
    }

    #[test]
    fn links_match_their_own_brackets() {
        let wiki = "https://fr.wikipedia.org/wiki/Python_(langage)";
        let one = |s: &str, label: &str, url: &str| assert_eq!(links(s), [(label.to_string(), url.to_string())], "{s}");
        one("see [note] then [this](http://x.y)", "this", "http://x.y");
        one(&format!("[wiki]({wiki}) end"), "wiki", wiki);
        one(&format!("({wiki})."), wiki, wiki);
        one("<https://x.y/z>", "https://x.y/z", "https://x.y/z");
        one("[a](http://x.y \"a (title)\")", "a", "http://x.y");
        assert_eq!(url_at("go to https://x.y now", 8).as_deref(), Some("https://x.y"));
        assert_eq!(url_at("go to https://x.y now", 1), None);
        assert_eq!(link_at(&format!("[wiki]({wiki})"), 3).unwrap().3, wiki);
    }

    #[test]
    fn headings_keep_a_sharp_that_is_part_of_the_text() {
        let t = "# C#\n## Two ##\n";
        let titles: Vec<String> = outline(t, &lines(t)).into_iter().map(|h| h.1).collect();
        assert_eq!(titles, ["C#", "Two"]);
    }

    #[test]
    fn html_lists_nest() {
        let html = to_html("- a\n  1. b\n  2. c\n- d\n\n3. e", "");
        let flat: String = html[html.find("<body>").unwrap()..].split('\n').collect();
        assert!(
            flat.contains("<ul><li>a<ol><li>b</li><li>c</li></ol></li><li>d</li></ul><ol start=\"3\"><li>e</li></ol>"),
            "{flat}"
        );
    }

    #[test]
    fn html_keeps_pictures_without_a_description_and_column_alignment() {
        assert_eq!(inline_html("![](a.png) ![**b** c](d.png)"), "<img src=\"a.png\" alt=\"\"> <img src=\"d.png\" alt=\"b c\">");
        let html = to_html("| a | b |\n|:-:|--:|\n| c | d |", "");
        assert!(html.contains("<td style=\"text-align:center\">c</td><td style=\"text-align:right\">d</td>"));
    }
}
