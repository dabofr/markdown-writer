//! Loads real bold and italic faces from the computer's own fonts, so the document
//! can show true bold and italic text. Falls back to egui's built-in font.

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// The font files in use, kept so a PDF can embed exactly the same faces.
pub struct Registry {
    pub data: HashMap<String, Arc<dyn AsRef<[u8]> + Send + Sync>>,
    pub families: HashMap<FontFamily, Vec<String>>,
}

static REGISTRY: OnceLock<Registry> = OnceLock::new();

pub fn registry() -> Option<&'static Registry> {
    REGISTRY.get()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    Serif,
    Sans,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Available {
    pub serif_bold: bool,
    pub serif_italic: bool,
    pub sans_bold: bool,
    pub sans_italic: bool,
}

impl Available {
    pub fn bold(&self, face: Face) -> bool {
        match face {
            Face::Serif => self.serif_bold,
            Face::Sans => self.sans_bold,
        }
    }
    pub fn italic(&self, face: Face) -> bool {
        match face {
            Face::Serif => self.serif_italic,
            Face::Sans => self.sans_italic,
        }
    }
}

const VARIANTS: [&str; 4] = ["", "-b", "-i", "-bi"];

fn candidates(face: Face, variant: usize) -> Vec<&'static str> {
    match (face, variant) {
        (Face::Serif, 0) => vec![
            "/System/Library/Fonts/Supplemental/Georgia.ttf",
            "C:\\Windows\\Fonts\\georgia.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
            "/usr/share/fonts/TTF/DejaVuSerif.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Regular.ttf",
        ],
        (Face::Serif, 1) => vec![
            "/System/Library/Fonts/Supplemental/Georgia Bold.ttf",
            "C:\\Windows\\Fonts\\georgiab.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSerif-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Bold.ttf",
        ],
        (Face::Serif, 2) => vec![
            "/System/Library/Fonts/Supplemental/Georgia Italic.ttf",
            "C:\\Windows\\Fonts\\georgiai.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif-Italic.ttf",
            "/usr/share/fonts/TTF/DejaVuSerif-Italic.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-Italic.ttf",
        ],
        (Face::Serif, _) => vec![
            "/System/Library/Fonts/Supplemental/Georgia Bold Italic.ttf",
            "C:\\Windows\\Fonts\\georgiaz.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSerif-BoldItalic.ttf",
            "/usr/share/fonts/TTF/DejaVuSerif-BoldItalic.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSerif-BoldItalic.ttf",
        ],
        (Face::Sans, 0) => vec![
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ],
        (Face::Sans, 1) => vec![
            "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            "C:\\Windows\\Fonts\\segoeuib.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ],
        (Face::Sans, 2) => vec![
            "/System/Library/Fonts/Supplemental/Arial Italic.ttf",
            "C:\\Windows\\Fonts\\segoeuii.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Oblique.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Oblique.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf",
        ],
        (Face::Sans, _) => vec![
            "/System/Library/Fonts/Supplemental/Arial Bold Italic.ttf",
            "C:\\Windows\\Fonts\\segoeuiz.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-BoldOblique.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-BoldOblique.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-BoldItalic.ttf",
        ],
    }
}

fn read_first(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|p| std::fs::read(p).ok())
}

pub fn family(face: Face, bold: bool, italic: bool) -> FontFamily {
    let base = match face {
        Face::Serif => "serif",
        Face::Sans => "sans",
    };
    let v = match (bold, italic) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    };
    FontFamily::Name(format!("{base}{}", VARIANTS[v]).into())
}

pub fn install(ctx: &egui::Context) -> Available {
    let mut defs = FontDefinitions::default();
    let fallback = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut avail = Available::default();

    for face in [Face::Serif, Face::Sans] {
        let base = match face {
            Face::Serif => "serif",
            Face::Sans => "sans",
        };
        let mut loaded: [Option<String>; 4] = Default::default();
        for v in 0..4 {
            if let Some(bytes) = read_first(&candidates(face, v)) {
                let name = format!("{base}{}", VARIANTS[v]);
                defs.font_data.insert(name.clone(), Arc::new(FontData::from_owned(bytes)));
                loaded[v] = Some(name);
            }
        }
        match face {
            Face::Serif => {
                avail.serif_bold = loaded[1].is_some();
                avail.serif_italic = loaded[2].is_some();
            }
            Face::Sans => {
                avail.sans_bold = loaded[1].is_some();
                avail.sans_italic = loaded[2].is_some();
            }
        }
        for v in 0..4 {
            // Pick the best face we have for this variant.
            let order: &[usize] = match v {
                0 => &[0],
                1 => &[1, 0],
                2 => &[2, 0],
                _ => &[3, 1, 2, 0],
            };
            let mut list: Vec<String> = order.iter().filter_map(|&o| loaded[o].clone()).take(1).collect();
            list.extend(fallback.iter().cloned());
            defs.families.insert(FontFamily::Name(format!("{base}{}", VARIANTS[v]).into()), list);
        }
        // Use the sans face for the interface too.
        if face == Face::Sans {
            if let Some(n) = &loaded[0] {
                if let Some(p) = defs.families.get_mut(&FontFamily::Proportional) {
                    p.insert(0, n.clone());
                }
            }
        }
    }
    // Bold-italic real face only counts if loaded; italics flag otherwise fakes the slant.
    let _ = REGISTRY.set(Registry {
        data: defs.font_data.iter().map(|(k, v)| (k.clone(), v.font.clone())).collect(),
        families: defs.families.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
    });
    ctx.set_fonts(defs);
    avail
}
