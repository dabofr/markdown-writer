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
    let is_fence = indent <= 3 && (rest.starts_with("```") || rest.starts_with("~~~"));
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
    if indent <= 3 && rest.starts_with('|') {
        return (LineKind::Table, indent, indent);
    }
    (LineKind::Paragraph, indent, indent)
}

/// Split the whole document into classified lines.
pub fn lines(text: &str) -> Vec<LineInfo> {
    let mut out = Vec::new();
    let mut in_code = false;
    let mut byte = 0;
    let mut chr = 0;
    for raw in text.split('\n') {
        let (kind, indent, content_start) = classify(raw, in_code);
        if kind == LineKind::Fence {
            in_code = !in_code;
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
            && !pipe_positions(current).is_empty()
            && is_table_divider(next)
        {
            out[i].kind = LineKind::Table;
            out[i + 1].kind = LineKind::Table;
            i += 2;
            while i < out.len()
                && !matches!(out[i].kind, LineKind::Code | LineKind::Fence)
                && !pipe_positions(&text[out[i].range.clone()]).is_empty()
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
            if let Some(close_br) = find_from(b, open + 1, end, b"](") {
                if let Some(close_par) = find_from(b, close_br + 2, end, b")") {
                    let target = s[close_br + 2..close_par].trim().to_string();
                    let target = target.split_whitespace().next().unwrap_or("").to_string();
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
        }
        // bare web addresses
        if c == b'h' && !flags.link && (i == span.start || is_ws(b[i - 1]) || b[i - 1] == b'(') {
            let rest = &s[i..end];
            if rest.starts_with("http://") || rest.starts_with("https://") {
                let len = rest.find(|ch: char| ch.is_whitespace()).unwrap_or(rest.len());
                let len = rest[..len].trim_end_matches(['.', ',', ')', ';', ':']).len();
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
            if let Some(cb) = line[i + 1..].find("](").map(|p| i + 1 + p) {
                if let Some(cp) = line[cb + 2..].find(')').map(|p| cb + 2 + p) {
                    let (s, e) = (line_start + i, line_start + cp + 1);
                    if byte >= s && byte <= e {
                        return Some((s, e, line[i + 1..cb].to_string(), line[cb + 2..cp].trim().to_string()));
                    }
                    i = cp + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    None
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

#[allow(dead_code)]
pub struct Stats {
    pub words: usize,
    pub chars: usize,
    pub lines: usize,
}

pub fn stats(text: &str) -> Stats {
    Stats {
        words: text
            .split(|c: char| c.is_whitespace())
            .filter(|w| w.chars().any(|c| c.is_alphanumeric()))
            .count(),
        chars: text.chars().count(),
        lines: text.split('\n').count(),
    }
}

/// Headings in the document: (level, title, char index of line start).
pub fn outline(text: &str) -> Vec<(u8, String, usize)> {
    lines(text)
        .into_iter()
        .filter_map(|l| match l.kind {
            LineKind::Heading(n) => {
                let t = text[l.range.start + l.content_start..l.range.end]
                    .trim()
                    .trim_end_matches('#')
                    .trim();
                let plain = plain_text(t);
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
    for seg in parse_inline(s) {
        if seg.kind == SegKind::Marker {
            continue;
        }
        let t = esc(&s[seg.range.clone()]);
        if seg.flags.image {
            let u = esc(seg.url.as_deref().unwrap_or(""));
            o.push_str(&format!("<img src=\"{u}\" alt=\"{t}\">"));
            continue;
        }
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

fn table_cells(line: &str) -> Vec<String> {
    table_cell_ranges(line)
        .into_iter()
        .map(|r| line[r].trim().to_string())
        .collect()
}

pub fn is_table_divider(line: &str) -> bool {
    let cells = table_cells(line);
    !cells.is_empty()
        && cells
            .iter()
            .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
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
                let c = content.trim().trim_end_matches('#').trim();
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
                let ordered = l.kind == LineKind::Ordered;
                let tag = if ordered { "ol" } else { "ul" };
                body.push_str(&format!("<{tag}>\n"));
                while i < ls.len() {
                    let li = &ls[i];
                    let same = if ordered { li.kind == LineKind::Ordered } else { matches!(li.kind, LineKind::Bullet | LineKind::Task(_)) };
                    if !same {
                        break;
                    }
                    let r = &text[li.range.clone()];
                    let c = inline_html(&r[li.content_start.min(r.len())..]);
                    let pad = "  ".repeat(li.indent / 2);
                    match li.kind {
                        LineKind::Task(done) => body.push_str(&format!(
                            "{pad}<li class=\"task\"><input type=\"checkbox\" disabled{}> {c}</li>\n",
                            if done { " checked" } else { "" }
                        )),
                        _ => body.push_str(&format!("{pad}<li>{c}</li>\n")),
                    }
                    i += 1;
                }
                body.push_str(&format!("</{tag}>\n"));
            }
            LineKind::Table => {
                let mut rows: Vec<&str> = Vec::new();
                while i < ls.len() && ls[i].kind == LineKind::Table {
                    rows.push(&text[ls[i].range.clone()]);
                    i += 1;
                }
                body.push_str("<table>\n");
                let has_head = rows.len() >= 2 && is_table_divider(rows[1]);
                for (ri, row) in rows.iter().enumerate() {
                    if has_head && ri == 1 {
                        continue;
                    }
                    let cell = if has_head && ri == 0 { "th" } else { "td" };
                    body.push_str("<tr>");
                    for c in table_cells(row) {
                        body.push_str(&format!("<{cell}>{}</{cell}>", inline_html(&c)));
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
        assert_eq!(table_cells("alpha | one \\| two"), ["alpha", "one \\| two"]);
        assert!(is_table_divider("--- | ---"));
        let html = to_html(text, "test");
        assert!(html.contains("<tr><th>Name</th><th>Note</th></tr>"));
        assert!(html.contains("<tr><td>alpha</td><td>one | two</td></tr>"));
    }
}
