//! A small PDF writer. It takes the very same laid-out page the editor shows
//! (text positions, fonts, bullets, grids, pictures) and writes it to A4 pages,
//! embedding the real fonts so the text stays sharp and selectable.

use crate::fonts;
use crate::style::{Deco, Decos};
use eframe::egui::{text::LayoutJob, Color32, ColorImage, FontFamily, Galley, Pos2, Rect};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::Arc;

pub const PAGE_W: f32 = 595.28;
pub const PAGE_H: f32 = 841.89;
pub const MARGIN_X: f32 = 60.0;
pub const MARGIN_TOP: f32 = 64.0;
pub const MARGIN_BOTTOM: f32 = 64.0;

pub fn content_width() -> f32 {
    PAGE_W - 2.0 * MARGIN_X
}

fn content_height() -> f32 {
    PAGE_H - MARGIN_TOP - MARGIN_BOTTOM
}

type Blob = Arc<dyn AsRef<[u8]> + Send + Sync>;

struct FontEntry {
    blob: Blob,
    used: BTreeMap<u16, char>,
}

impl FontEntry {
    fn bytes(&self) -> &[u8] {
        (*self.blob).as_ref()
    }
}

#[derive(Default)]
struct FontBook {
    entries: Vec<FontEntry>,
    by_name: HashMap<String, usize>,
    lookup: HashMap<(String, char), Option<u16>>,
}

impl FontBook {
    fn glyph(&mut self, family: &FontFamily, ch: char) -> Option<(usize, u16)> {
        let reg = fonts::registry()?;
        let names = reg.families.get(family)?;
        for name in names {
            let key = (name.clone(), ch);
            let gid = match self.lookup.get(&key) {
                Some(g) => *g,
                None => {
                    let blob = reg.data.get(name)?;
                    let g = ttf_parser::Face::parse((**blob).as_ref(), 0)
                        .ok()
                        .and_then(|f| f.glyph_index(ch))
                        .map(|g| g.0);
                    self.lookup.insert(key, g);
                    g
                }
            };
            if let Some(g) = gid {
                let idx = match self.by_name.get(name) {
                    Some(i) => *i,
                    None => {
                        let blob = reg.data.get(name)?.clone();
                        self.entries.push(FontEntry { blob, used: BTreeMap::new() });
                        self.by_name.insert(name.clone(), self.entries.len() - 1);
                        self.entries.len() - 1
                    }
                };
                self.entries[idx].used.insert(g, ch);
                return Some((idx, g));
            }
        }
        None
    }
}

fn n(v: f32) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    if s == "-0" { "0".into() } else { s }
}

/// A colour flattened onto white paper, as PDF 0..1 components.
fn rgb(c: Color32) -> (f32, f32, f32) {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let a = a as f32 / 255.0;
    let f = |v: u8| ((v as f32 / 255.0) * a + (1.0 - a)).clamp(0.0, 1.0);
    (f(r), f(g), f(b))
}

fn fill_color(c: Color32) -> String {
    let (r, g, b) = rgb(c);
    format!("{} {} {} rg\n", n(r), n(g), n(b))
}

fn stroke_color(c: Color32) -> String {
    let (r, g, b) = rgb(c);
    format!("{} {} {} RG\n", n(r), n(g), n(b))
}

struct Pager {
    top: f32,
    /// PDF points per layout unit.
    scale: f32,
}

impl Pager {
    fn x(&self, x: f32) -> f32 {
        MARGIN_X + x * self.scale
    }
    fn y(&self, y: f32) -> f32 {
        PAGE_H - MARGIN_TOP - (y - self.top) * self.scale
    }
    fn len(&self, v: f32) -> f32 {
        v * self.scale
    }
}

fn rounded_rect_path(pg: &Pager, r: Rect, radius: f32) -> String {
    let (x0, x1) = (pg.x(r.min.x), pg.x(r.max.x));
    let (y0, y1) = (pg.y(r.max.y), pg.y(r.min.y)); // y0 bottom, y1 top
    let rad = pg.len(radius).min((x1 - x0) / 2.0).min((y1 - y0) / 2.0).max(0.0);
    if rad < 0.5 {
        return format!("{} {} {} {} re\n", n(x0), n(y0), n(x1 - x0), n(y1 - y0));
    }
    let k = rad * 0.5523;
    let mut s = String::new();
    let _ = writeln!(s, "{} {} m", n(x0 + rad), n(y0));
    let _ = writeln!(s, "{} {} l", n(x1 - rad), n(y0));
    let _ = writeln!(s, "{} {} {} {} {} {} c", n(x1 - rad + k), n(y0), n(x1), n(y0 + rad - k), n(x1), n(y0 + rad));
    let _ = writeln!(s, "{} {} l", n(x1), n(y1 - rad));
    let _ = writeln!(s, "{} {} {} {} {} {} c", n(x1), n(y1 - rad + k), n(x1 - rad + k), n(y1), n(x1 - rad), n(y1));
    let _ = writeln!(s, "{} {} l", n(x0 + rad), n(y1));
    let _ = writeln!(s, "{} {} {} {} {} {} c", n(x0 + rad - k), n(y1), n(x0), n(y1 - rad + k), n(x0), n(y1 - rad));
    let _ = writeln!(s, "{} {} l", n(x0), n(y0 + rad));
    let _ = writeln!(s, "{} {} {} {} {} {} c", n(x0), n(y0 + rad - k), n(x0 + rad - k), n(y0), n(x0 + rad), n(y0));
    s.push_str("h\n");
    s
}

fn circle_path(pg: &Pager, c: Pos2, r: f32) -> String {
    let (cx, cy) = (pg.x(c.x), pg.y(c.y));
    let r = pg.len(r);
    let k = r * 0.5523;
    let mut s = String::new();
    let _ = writeln!(s, "{} {} m", n(cx + r), n(cy));
    let _ = writeln!(s, "{} {} {} {} {} {} c", n(cx + r), n(cy + k), n(cx + k), n(cy + r), n(cx), n(cy + r));
    let _ = writeln!(s, "{} {} {} {} {} {} c", n(cx - k), n(cy + r), n(cx - r), n(cy + k), n(cx - r), n(cy));
    let _ = writeln!(s, "{} {} {} {} {} {} c", n(cx - r), n(cy - k), n(cx - k), n(cy - r), n(cx), n(cy - r));
    let _ = writeln!(s, "{} {} {} {} {} {} c", n(cx + k), n(cy - r), n(cx + r), n(cy - k), n(cx + r), n(cy));
    s.push_str("h\n");
    s
}

fn draw_deco(out: &mut String, pg: &Pager, d: &Deco, image_names: &HashMap<String, usize>) {
    match d {
        Deco::Rect { rect, radius, fill } => {
            out.push_str(&fill_color(*fill));
            out.push_str(&rounded_rect_path(pg, *rect, *radius));
            out.push_str("f\n");
        }
        Deco::RectStroke { rect, radius, width, color } => {
            out.push_str(&stroke_color(*color));
            let _ = writeln!(out, "{} w", n(pg.len(*width)));
            out.push_str(&rounded_rect_path(pg, rect.shrink(width / 2.0), *radius));
            out.push_str("S\n");
        }
        Deco::Line { points, width, color } => {
            if points.len() < 2 {
                return;
            }
            out.push_str(&stroke_color(*color));
            let _ = writeln!(out, "{} w 1 J 1 j", n(pg.len(*width)));
            for (i, p) in points.iter().enumerate() {
                let _ = writeln!(out, "{} {} {}", n(pg.x(p.x)), n(pg.y(p.y)), if i == 0 { "m" } else { "l" });
            }
            out.push_str("S\n");
        }
        Deco::Circle { center, radius, fill, stroke } => {
            if let Some(f) = fill {
                out.push_str(&fill_color(*f));
                out.push_str(&circle_path(pg, *center, *radius));
                out.push_str("f\n");
            }
            if let Some((w, c)) = stroke {
                out.push_str(&stroke_color(*c));
                let _ = writeln!(out, "{} w", n(pg.len(*w)));
                out.push_str(&circle_path(pg, *center, *radius));
                out.push_str("S\n");
            }
        }
        Deco::Image { rect, url } => {
            if let Some(i) = image_names.get(url) {
                let _ = writeln!(
                    out,
                    "q {} 0 0 {} {} {} cm /Im{} Do Q",
                    n(pg.len(rect.width())),
                    n(pg.len(rect.height())),
                    n(pg.x(rect.min.x)),
                    n(pg.y(rect.max.y)),
                    i
                );
            }
        }
    }
}

fn compress(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

struct Writer {
    objects: Vec<Vec<u8>>,
}

impl Writer {
    fn alloc(&mut self) -> usize {
        self.objects.push(Vec::new());
        self.objects.len()
    }
    fn set(&mut self, id: usize, body: Vec<u8>) {
        self.objects[id - 1] = body;
    }
    fn set_str(&mut self, id: usize, body: String) {
        self.set(id, body.into_bytes());
    }
    fn stream(&mut self, id: usize, dict_extra: &str, data: &[u8]) {
        let z = compress(data);
        let mut v = format!("<< /Length {} /Filter /FlateDecode {} >>\nstream\n", z.len(), dict_extra).into_bytes();
        v.extend_from_slice(&z);
        v.extend_from_slice(b"\nendstream");
        self.set(id, v);
    }
    fn finish(self, root: usize, info: usize) -> Vec<u8> {
        let mut out: Vec<u8> = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in self.objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", self.objects.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{:010} 00000 n \n", o).as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root {} 0 R /Info {} 0 R >>\nstartxref\n{}\n%%EOF\n",
                self.objects.len() + 1,
                root,
                info,
                xref
            )
            .as_bytes(),
        );
        out
    }
}

fn pdf_text(s: &str) -> String {
    // UTF-16BE text string in hex
    let mut h = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(h, "{:04X}", u);
    }
    h.push('>');
    h
}

/// Index of the section a byte of the text belongs to.
fn section_of(job: &LayoutJob, byte: usize) -> usize {
    job.sections.partition_point(|s| usize::from(s.byte_range.end) <= byte).min(job.sections.len().saturating_sub(1))
}

/// Write the laid-out document as a PDF file's bytes. `texts` holds the page
/// itself, then the text of each table cell with its place on the page.
pub fn render(
    texts: &[(Arc<Galley>, Pos2)],
    decos: &Decos,
    images: &HashMap<String, Arc<ColorImage>>,
    title: &str,
    footer_color: Color32,
    scale: f32,
) -> Vec<u8> {
    let Some((page, _)) = texts.first() else { return Vec::new() };
    // Byte offset of every character of each text.
    let char_bytes: Vec<Vec<usize>> = texts.iter().map(|(g, _)| g.job.text.char_indices().map(|(b, _)| b).collect()).collect();

    // ---- split rows into pages (in layout units)
    let ch = content_height() / scale;
    let mut page_tops = vec![0.0f32];
    let mut rows: Vec<(f32, f32)> = Vec::new();
    for pr in &page.rows {
        let (top, bottom) = (pr.pos.y, pr.pos.y + pr.row.size.y);
        if bottom - top <= ch {
            rows.push((top, bottom));
            continue;
        }
        // A table row taller than a page breaks between the lines of its longest cell.
        let inside = |(_, at): &&(Arc<Galley>, Pos2)| at.y >= top && at.y < bottom;
        match texts[1..].iter().filter(inside).max_by_key(|(g, _)| g.rows.len()) {
            Some((g, at)) => rows.extend(g.rows.iter().map(|r| (at.y + r.min_y(), at.y + r.max_y()))),
            None => rows.push((top, bottom)),
        }
    }
    for (top, bottom) in rows {
        let cur = page_tops[page_tops.len() - 1];
        if bottom - cur > ch && top > cur {
            page_tops.push(top);
        }
    }
    let doc_bottom = page.rows.last().map(|r| r.pos.y + r.row.size.y).unwrap_or(0.0);

    // ---- images used
    let mut image_names: HashMap<String, usize> = HashMap::new();
    for d in decos.back.iter().chain(decos.front.iter()) {
        if let Deco::Image { url, .. } = d {
            if images.contains_key(url) && !image_names.contains_key(url) {
                let k = image_names.len();
                image_names.insert(url.clone(), k);
            }
        }
    }

    let mut book = FontBook::default();
    let mut pages: Vec<String> = Vec::new();
    let total = page_tops.len();

    for (pi, &top) in page_tops.iter().enumerate() {
        let bottom = page_tops.get(pi + 1).copied().unwrap_or(doc_bottom.max(top + 1.0));
        let pg = Pager { top, scale };
        let mut out = String::new();
        // Clip to the writing area (a little wider so code backgrounds show).
        let _ = writeln!(
            out,
            "q {} {} {} {} re W n",
            n(MARGIN_X - 14.0),
            n(MARGIN_BOTTOM - 2.0),
            n(content_width() + 28.0),
            n(content_height() + 4.0)
        );
        let visible = |r: Rect| r.max.y > top && r.min.y < bottom;

        for d in &decos.back {
            if visible(d.bounds()) {
                draw_deco(&mut out, &pg, d, &image_names);
            }
        }

        // Text, with inline backgrounds and strike lines.
        let mut bg = String::new();
        let mut lines_out = String::new();
        let mut txt = String::from("BT\n");
        let mut cur_font: Option<(usize, u32)> = None;
        let mut cur_color: Option<Color32> = None;
        for ((galley, at), char_bytes) in texts.iter().zip(&char_bytes) {
            let job = &galley.job;
            let mut ci = 0usize;
            for pr in &galley.rows {
                let row_top = at.y + pr.pos.y;
                let count = pr.row.glyphs.len() + pr.ends_with_newline as usize;
                if row_top < top || row_top >= bottom {
                    ci += count;
                    continue;
                }
                for (gi, g) in pr.row.glyphs.iter().enumerate() {
                    let c_index = ci + gi;
                    let Some(&byte) = char_bytes.get(c_index) else { continue };
                    let sec = &job.sections[section_of(job, byte)];
                    let f = &sec.format;
                    if f.color.a() == 0 {
                        continue;
                    }
                    let x = at.x + pr.pos.x + g.pos.x;
                    let base = row_top + g.pos.y;
                    if f.background.a() > 0 {
                        let r = Rect::from_min_max(
                            Pos2::new(x - f.expand_bg, base - g.font_ascent - f.expand_bg),
                            Pos2::new(x + g.advance_width + f.expand_bg, base - g.font_ascent + g.font_height + f.expand_bg),
                        );
                        bg.push_str(&fill_color(f.background));
                        bg.push_str(&rounded_rect_path(&pg, r, 0.0));
                        bg.push_str("f\n");
                    }
                    if f.strikethrough.width > 0.0 {
                        let y = base - g.font_height * 0.3;
                        lines_out.push_str(&stroke_color(f.strikethrough.color));
                        let _ = writeln!(
                            lines_out,
                            "{} w {} {} m {} {} l S",
                            n(pg.len(f.strikethrough.width)),
                            n(pg.x(x)),
                            n(pg.y(y)),
                            n(pg.x(x + g.advance_width)),
                            n(pg.y(y))
                        );
                    }
                    if g.chr.is_whitespace() {
                        continue;
                    }
                    let Some((fi, gid)) = book.glyph(&f.font_id.family, g.chr) else { continue };
                    let size = pg.len(f.font_id.size);
                    let key = (fi, size.to_bits());
                    if cur_font != Some(key) {
                        let _ = writeln!(txt, "/F{} {} Tf", fi, n(size));
                        cur_font = Some(key);
                    }
                    if cur_color != Some(f.color) {
                        txt.push_str(&fill_color(f.color));
                        cur_color = Some(f.color);
                    }
                    let skew = if f.italics { 0.2 } else { 0.0 };
                    let _ = writeln!(txt, "1 0 {} 1 {} {} Tm <{:04X}> Tj", n(skew), n(pg.x(x)), n(pg.y(base)), gid);
                }
                ci += count;
            }
        }
        txt.push_str("ET\n");
        out.push_str(&bg);
        out.push_str(&txt);
        out.push_str(&lines_out);

        for d in &decos.front {
            if visible(d.bounds()) {
                draw_deco(&mut out, &pg, d, &image_names);
            }
        }
        out.push_str("Q\n");

        // Page number
        if total > 1 {
            let label = format!("{} / {}", pi + 1, total);
            let size = 9.0;
            let fam = FontFamily::Proportional;
            let mut glyphs = Vec::new();
            let mut width = 0.0;
            for c in label.chars() {
                if let Some((fi, gid)) = book.glyph(&fam, c) {
                    let adv = ttf_parser::Face::parse(book.entries[fi].bytes(), 0)
                        .ok()
                        .and_then(|f| f.glyph_hor_advance(ttf_parser::GlyphId(gid)).map(|a| a as f32 / f.units_per_em() as f32))
                        .unwrap_or(0.5)
                        * size;
                    glyphs.push((fi, gid, width));
                    width += adv;
                } else {
                    width += size * 0.3;
                }
            }
            let x0 = (PAGE_W - width) / 2.0;
            let y = MARGIN_BOTTOM / 2.0;
            out.push_str("BT\n");
            out.push_str(&fill_color(footer_color));
            for (fi, gid, dx) in glyphs {
                let _ = writeln!(out, "/F{} {} Tf 1 0 0 1 {} {} Tm <{:04X}> Tj", fi, n(size), n(x0 + dx), n(y), gid);
            }
            out.push_str("ET\n");
        }
        pages.push(out);
    }

    // ---- write objects
    let mut w = Writer { objects: Vec::new() };
    let catalog = w.alloc();
    let pages_id = w.alloc();
    let info = w.alloc();

    // fonts
    let mut font_refs = String::new();
    for (fi, entry) in book.entries.iter().enumerate() {
        let data = entry.bytes();
        let Ok(face) = ttf_parser::Face::parse(data, 0) else { continue };
        let upm = face.units_per_em() as f32;
        let sc = |v: f32| (v * 1000.0 / upm).round() as i32;
        let ps_name: String = face
            .names()
            .into_iter()
            .find(|nm| nm.name_id == ttf_parser::name_id::POST_SCRIPT_NAME)
            .and_then(|nm| nm.to_string())
            .unwrap_or_else(|| format!("Font{fi}"))
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        let ps_name = if ps_name.is_empty() { format!("Font{fi}") } else { ps_name };
        let type0 = w.alloc();
        let cid = w.alloc();
        let desc = w.alloc();
        let file = w.alloc();
        let tounicode = w.alloc();

        let mut widths = String::new();
        for gid in entry.used.keys() {
            let adv = face.glyph_hor_advance(ttf_parser::GlyphId(*gid)).unwrap_or(0) as f32;
            let _ = write!(widths, "{} [{}] ", gid, sc(adv));
        }
        let bb = face.global_bounding_box();
        let italic_angle = face.italic_angle();
        let flags = 32 | if italic_angle != 0.0 { 64 } else { 0 };
        w.set_str(
            type0,
            format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /{ps_name} /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {tounicode} 0 R >>"
            ),
        );
        w.set_str(
            cid,
            format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{ps_name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc} 0 R /W [{widths}] /CIDToGIDMap /Identity >>"
            ),
        );
        w.set_str(
            desc,
            format!(
                "<< /Type /FontDescriptor /FontName /{ps_name} /Flags {flags} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 {file} 0 R >>",
                sc(bb.x_min as f32),
                sc(bb.y_min as f32),
                sc(bb.x_max as f32),
                sc(bb.y_max as f32),
                n(italic_angle),
                sc(face.ascender() as f32),
                sc(face.descender() as f32),
                sc(face.capital_height().unwrap_or(face.ascender()) as f32),
            ),
        );
        w.stream(file, &format!("/Length1 {}", data.len()), data);

        let mut cmap = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let pairs: Vec<(&u16, &char)> = entry.used.iter().collect();
        for chunk in pairs.chunks(100) {
            let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
            for (gid, c) in chunk {
                let mut u = String::new();
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(u, "{:04X}", unit);
                }
                let _ = writeln!(cmap, "<{:04X}> <{}>", gid, u);
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        w.stream(tounicode, "", cmap.as_bytes());
        let _ = write!(font_refs, "/F{fi} {type0} 0 R ");
    }

    // images
    let mut xobjects = String::new();
    let mut by_index: Vec<(&String, &usize)> = image_names.iter().collect();
    by_index.sort_by_key(|(_, i)| **i);
    for (url, i) in by_index {
        let img = &images[url];
        let [iw, ih] = img.size;
        let mut rgb_bytes = Vec::with_capacity(iw * ih * 3);
        let mut alpha = Vec::with_capacity(iw * ih);
        let mut has_alpha = false;
        for c in &img.pixels {
            let [r, g, b, a] = c.to_srgba_unmultiplied();
            rgb_bytes.extend_from_slice(&[r, g, b]);
            alpha.push(a);
            has_alpha |= a < 255;
        }
        let im = w.alloc();
        let smask = if has_alpha {
            let s = w.alloc();
            w.stream(s, &format!("/Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceGray /BitsPerComponent 8"), &alpha);
            format!("/SMask {s} 0 R")
        } else {
            String::new()
        };
        w.stream(
            im,
            &format!("/Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 {smask}"),
            &rgb_bytes,
        );
        let _ = write!(xobjects, "/Im{i} {im} 0 R ");
    }

    let resources = format!("<< /Font << {font_refs}>> /XObject << {xobjects}>> >>");
    let mut kids = String::new();
    for content in &pages {
        let page = w.alloc();
        let stream = w.alloc();
        w.stream(stream, "", content.as_bytes());
        w.set_str(
            page,
            format!(
                "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {} {}] /Resources {resources} /Contents {stream} 0 R >>",
                n(PAGE_W),
                n(PAGE_H)
            ),
        );
        let _ = write!(kids, "{page} 0 R ");
    }
    w.set_str(pages_id, format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()));
    w.set_str(catalog, format!("<< /Type /Catalog /Pages {pages_id} 0 R >>"));
    w.set_str(info, format!("<< /Title {} /Producer (Markdown Writer) >>", pdf_text(title)));
    w.finish(catalog, info)
}
