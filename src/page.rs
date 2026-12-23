//! Remembers everything worked out from a document's text: its lines, outline
//! and word count, the laid-out page, the search matches. egui redraws the
//! window many times a second; none of this changes unless the text does.

use crate::find;
use crate::markdown::{self, LineInfo, Stats};
use crate::style::{self, CellMeasure, Decos, Look, Mode, Page, Rows};
use crate::table::{self, TableOptions};
use eframe::egui::{self, text::LayoutJob, Galley};
use std::collections::HashMap;
use std::sync::Arc;

/// What only depends on the text.
pub struct Facts {
    pub lines: Vec<LineInfo>,
    /// Headings: (level, title, character index).
    pub outline: Vec<(u8, String, usize)>,
    pub stats: Stats,
}

impl Facts {
    fn new(text: &str) -> Self {
        let lines = markdown::lines(text);
        Self {
            outline: markdown::outline(text, &lines),
            stats: markdown::stats(text),
            lines,
        }
    }

    /// Index of the line a character is on.
    pub fn line_at(&self, char_index: usize) -> usize {
        self.lines.partition_point(|l| l.start_char <= char_index).saturating_sub(1)
    }
}

/// What the page looks like, besides its text.
#[derive(Clone, PartialEq)]
pub struct Setup {
    pub look: Look,
    pub mode: Mode,
    /// Width that paragraphs wrap at.
    pub wrap: f32,
    pub tables: TableOptions,
    /// Natural size of each picture that loaded.
    pub images: HashMap<String, [usize; 2]>,
}

/// A page ready to draw, with its top left corner at zero.
pub struct Sheet {
    pub facts: Arc<Facts>,
    pub tables: Vec<table::Block>,
    /// Width of the page: that of the paragraphs, or of a wider table.
    pub width: f32,
    pub galley: Arc<Galley>,
    pub rows: Rows,
    pub decos: Decos,
    job: LayoutJob,
    /// For each character: is it a hidden Markdown symbol?
    mask: Vec<bool>,
}

impl Sheet {
    /// The characters on the rows between two heights.
    pub fn chars_between(&self, top: f32, bottom: f32) -> std::ops::Range<usize> {
        self.rows.chars_between(&self.galley, top, bottom)
    }

    fn new(ctx: &egui::Context, text: &str, facts: Arc<Facts>, setup: &Setup, known: &mut table::Cache) -> Self {
        let Setup { look, mode, wrap, .. } = setup;
        let lay = |job: LayoutJob| ctx.fonts_mut(|f| f.layout_job(job));
        let tables = if *mode == Mode::Source {
            Vec::new()
        } else {
            let measure = CellMeasure { ctx, look: *look };
            let setup = table::Setup { available: *wrap, base_font: look.size, unit: look.unit, options: setup.tables };
            known.blocks(text, &facts.lines, setup, &measure)
        };
        let widest = if *mode == Mode::Source {
            style::source_table_width(text, &facts.lines, look, &|job| lay(job).size().x + 1.0)
        } else {
            tables.iter().map(|b| b.geometry.width).fold(0.0, f32::max)
        };
        let width = widest.max(*wrap);
        let page = Page {
            mode: *mode,
            wrap: *wrap,
            // Outside the source view, the text of tables takes no room.
            width: if *mode == Mode::Source { width } else { *wrap },
            tables: &tables,
            images: &setup.images,
        };
        let job = style::layout(text, &facts.lines, look, &page, &lay);
        let galley = lay(job.clone());
        let rows = Rows::new(&galley);
        let decos = style::decorations(text, &facts.lines, &galley, &rows, look, &page);
        let mask = if *mode == Mode::Live { style::hidden_mask(&job) } else { Vec::new() };
        Self { facts, tables, width, galley, rows, decos, job, mask }
    }
}

#[derive(Default)]
pub struct Cache {
    /// The text the rest was made from.
    text: String,
    facts: Option<Arc<Facts>>,
    setup: Option<Setup>,
    sheet: Option<Arc<Sheet>>,
    /// The pass in which egui last confirmed the sheet's text.
    checked: u64,
    tables: table::Cache,
    search: Option<(String, find::Options)>,
    matches: Arc<Vec<(usize, usize)>>,
}

impl Cache {
    fn update(&mut self, text: &str) {
        if self.facts.is_none() || self.text != text {
            self.text.clear();
            self.text.push_str(text);
            self.facts = None;
            self.sheet = None;
            self.search = None;
        }
    }

    pub fn facts(&mut self, text: &str) -> Arc<Facts> {
        self.update(text);
        Arc::clone(self.facts.get_or_insert_with(|| Arc::new(Facts::new(text))))
    }

    pub fn sheet(&mut self, ctx: &egui::Context, text: &str, setup: &Setup) -> Arc<Sheet> {
        let facts = self.facts(text);
        let pass = ctx.cumulative_pass_nr();
        if self.setup.as_ref() == Some(setup) {
            if let Some(sheet) = &self.sheet {
                if self.checked == pass {
                    return Arc::clone(sheet);
                }
                // Ask egui for the text again even though we have it: egui
                // drops what goes unused for a frame, and when its font
                // texture fills up it starts over, which this notices.
                let galley = ctx.fonts_mut(|f| f.layout_job(sheet.job.clone()));
                if Arc::ptr_eq(&galley, &sheet.galley) {
                    self.checked = pass;
                    return Arc::clone(sheet);
                }
            }
        }
        let sheet = Arc::new(Sheet::new(ctx, text, facts, setup, &mut self.tables));
        self.setup = Some(setup.clone());
        self.sheet = Some(Arc::clone(&sheet));
        self.checked = pass;
        sheet
    }

    /// Which characters of this text the Visual view hides. Empty when the
    /// text hasn't been shown yet.
    pub fn mask(&self, text: &str) -> &[bool] {
        match &self.sheet {
            Some(sheet) if self.text == text => &sheet.mask,
            _ => &[],
        }
    }

    pub fn matches(&mut self, text: &str, query: &str, opts: find::Options) -> Arc<Vec<(usize, usize)>> {
        self.update(text);
        if self.search.as_ref().is_none_or(|(q, o)| q != query || *o != opts) {
            self.matches = Arc::new(find::find_all(text, query, opts));
            self.search = Some((query.to_string(), opts));
        }
        Arc::clone(&self.matches)
    }
}
