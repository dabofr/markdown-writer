use crate::edit::{self, Block, Change};
use crate::find;
use crate::history::History;
use crate::fonts::{self, Available, Face};
use crate::markdown::{self, LineKind};
use crate::pdf;
use crate::recent;
use crate::settings::{self, PageMargins, Settings};
use crate::style::{self, Deco, Env, Look, Mode, Palette, TableLayout};
use crate::table;
use eframe::egui::{
    self, text::CCursor, text::CCursorRange, text::LayoutJob, Align, Align2, Color32, ColorImage, CornerRadius, FontId,
    Frame, Id, Key, KeyboardShortcut, Layout, Margin, Modifiers, Pos2, Rect, RichText, Sense, Shadow, Shape, Stroke,
    TextEdit, TextureHandle, TextureOptions, Vec2, ViewportCommand,
};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const SAMPLE: &str = "# Welcome to Markdown Writer

What you see is what you get: write with **bold**, *italic* and headings, and the page shows the finished result. The Markdown underneath is saved for you, and never gets in the way.

## Things to try

- Select some words and press **B** or *I* in the toolbar
- Press Enter at the end of a list item to start the next one
  - Press Tab to nest an item, Shift+Tab to bring it back
- Click a heading in the outline to jump to it

### A short to-do list

- [x] Open a document
- [ ] Write the first draft
- [ ] Export it as a PDF

> Good writing is rewriting. Keep the first draft simple.

| Feature | Where to find it |
| --- | --- |
| Tables | Insert menu: Table, then Tab between cells |
| Pictures | Insert menu: Picture |
| PDF | File menu: Export as PDF |

1. Numbered lists count for you
2. Links look like [this sample link](https://example.com)
3. Strike through ~~old ideas~~ when plans change

```
fn main() {
    println!(\"Code blocks keep their spacing\");
}
```

---

Switch to **Markdown** to see and edit every symbol, or **Reading** for the finished page.";

const EDITOR_ID: &str = "md-editor";

/// An action waiting on the "Save changes?" question.
#[derive(Clone, Copy)]
enum Pending {
    /// Close the tab holding the document with this id.
    Close(u64),
    Quit,
}

struct Shot {
    path: PathBuf,
    frames: u32,
    requested: bool,
    done: Arc<AtomicBool>,
}

enum Picture {
    Loaded { tex: TextureHandle, rgba: Arc<ColorImage> },
    Failed,
}

struct LinkDialog {
    label: String,
    url: String,
    /// Byte range of an existing link being changed.
    replace: Option<(usize, usize)>,
    /// Character selection to replace when adding a new link.
    sel: (usize, usize),
    focused: bool,
}

/// Optional starting choices given on the command line.
#[derive(Default)]
pub struct Startup {
    pub dark: bool,
    pub view: Option<String>,
    /// Export the document to this PDF and quit (used for testing).
    pub export_pdf: Option<PathBuf>,
    /// Start with the find bar open, searching for this.
    pub find: Option<String>,
}

const FIND_ID: &str = "find-query";
const REPLACE_ID: &str = "find-replace";

/// The find and replace bar. One for the window; it searches the current tab.
#[derive(Default)]
struct FindBar {
    open: bool,
    show_replace: bool,
    query: String,
    replace: String,
    opts: find::Options,
    /// Put the keyboard in the search box (and select its text) next frame.
    focus_query: bool,
    /// The match last gone to: (document id, match). The Reading view has no
    /// selection, so this is where searching carries on from there.
    at: Option<(u64, (usize, usize))>,
}

/// One open document: a tab.
struct Doc {
    /// Stays the same while the tab is open; keys the editor's own state
    /// (cursor, undo) and scroll position.
    id: u64,
    text: String,
    saved_text: String,
    path: Option<PathBuf>,
    pictures: HashMap<String, Picture>,
    /// Which characters were hidden symbols in the last frame.
    mask: Vec<bool>,
    scroll_to: Option<usize>,
    /// Scroll just enough to show this character (a search match).
    reveal: Option<usize>,
    scroll_top: bool,
    /// While quitting: the person chose "Don't Save" for this one.
    discard: bool,
    history: History,
    /// Cached table geometry. Rebuilt only when the document or layout inputs change.
    table_cache: Option<TableLayoutCache>,
}

struct TableLayoutCache {
    source_hash: u64,
    mode: Mode,
    available_width: u32,
    zoom: u32,
    base_font: u32,
    line_height: u32,
    face: Face,
    options: table::TableOptions,
    blocks: Arc<Vec<table::TableBlockLayout>>,
}

impl Doc {
    fn new(id: u64, text: String, path: Option<PathBuf>) -> Self {
        Self {
            id,
            history: History::new(&text),
            table_cache: None,
            saved_text: text.clone(),
            text,
            path,
            pictures: HashMap::new(),
            mask: Vec::new(),
            scroll_to: None,
            reveal: None,
            scroll_top: true,
            discard: false,
        }
    }

    fn dirty(&self) -> bool {
        self.text != self.saved_text
    }

    fn name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled.md".into())
    }

    fn stem(&self) -> String {
        let n = self.name();
        n.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or(n)
    }

    fn editor_id(&self) -> Id {
        Id::unique((EDITOR_ID, self.id))
    }

    /// A blank or untouched welcome page, which opening a file can take over
    /// instead of adding a tab.
    fn replaceable(&self) -> bool {
        self.path.is_none() && !self.dirty() && (self.text.is_empty() || self.text == SAMPLE)
    }

    fn is_file(&self, p: &Path) -> bool {
        let canon = |q: &Path| std::fs::canonicalize(q).unwrap_or_else(|_| q.to_path_buf());
        self.path.as_deref().is_some_and(|q| canon(q) == canon(p))
    }

    fn table_blocks(
        &mut self,
        mode: Mode,
        available_width: f32,
        zoom: f32,
        base_font: f32,
        line_height: f32,
        face: Face,
        options: table::TableOptions,
        measure: &dyn Fn(&str, f32) -> f32,
    ) -> Arc<Vec<table::TableBlockLayout>> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.text.hash(&mut hasher);
        let source_hash = hasher.finish();
        let width_bits = available_width.to_bits();
        let zoom_bits = zoom.to_bits();
        let font_bits = base_font.to_bits();
        let line_height_bits = line_height.to_bits();
        if let Some(cache) = &self.table_cache {
            if cache.source_hash == source_hash
                && cache.mode == mode
                && cache.available_width == width_bits
                && cache.zoom == zoom_bits
                && cache.base_font == font_bits
                && cache.line_height == line_height_bits
                && cache.face == face
                && cache.options == options
            {
                return Arc::clone(&cache.blocks);
            }
        }
        let blocks = Arc::new(table::layout_blocks(
            &self.text,
            available_width,
            base_font,
            line_height,
            options,
            measure,
        ));
        self.table_cache = Some(TableLayoutCache {
            source_hash,
            mode,
            available_width: width_bits,
            zoom: zoom_bits,
            base_font: font_bits,
            line_height: line_height_bits,
            face,
            options,
            blocks: Arc::clone(&blocks),
        });
        blocks
    }

    fn selection(&self, ctx: &egui::Context) -> (usize, usize) {
        let len = self.text.chars().count();
        egui::TextEdit::load_state(ctx, self.editor_id())
            .and_then(|s| s.cursor.char_range())
            .map(|r| (r.secondary.index.0.min(len), r.primary.index.0.min(len)))
            .unwrap_or((len, len))
    }

    fn set_cursor(&self, ctx: &egui::Context, sel: (usize, usize)) {
        self.select(ctx, sel);
        ctx.memory_mut(|m| m.request_focus(self.editor_id()));
    }

    /// Set the editor's selection without moving the keyboard focus to it.
    fn select(&self, ctx: &egui::Context, sel: (usize, usize)) {
        let id = self.editor_id();
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(sel.0), CCursor::new(sel.1))));
        egui::TextEdit::store_state(ctx, id, state);
    }
}

pub struct EditorApp {
    /// The open documents, in tab order. Never empty.
    docs: Vec<Doc>,
    active: usize,
    next_id: u64,
    /// Scroll the tab strip to show the active tab.
    tab_scroll: bool,
    mode: Mode,
    dark: bool,
    face: Face,
    size: f32,
    /// Uniform scale for the whole document page, independent of text size.
    page_zoom: f32,
    page_margins: PageMargins,
    show_outline: bool,
    show_line_numbers: bool,
    table_layout: TableLayout,
    min_table_font: f32,
    max_table_lines_enabled: bool,
    max_table_lines: usize,
    min_table_font_enabled: bool,
    saved_settings: Settings,
    fonts: Available,
    pending: Option<Pending>,
    allow_close: bool,
    message: Option<(String, f64)>,
    title: String,
    shot: Option<Shot>,
    first_frame: bool,
    applied_dark: Option<bool>,
    link: Option<LinkDialog>,
    find: FindBar,
    export_pdf: Option<PathBuf>,
    /// Recently used documents, newest first.
    recent: Vec<PathBuf>,
    /// Picture-taking or test export: don't touch the recent list.
    quiet: bool,
    /// Holds the cross-process lock and receives file-open requests.
    instance: Option<crate::instance::Instance>,
    /// The menus in the bar at the top of the screen.
    #[cfg(target_os = "macos")]
    mac_menu: crate::macmenu::MacMenu,
    /// Menu choices waiting for this frame.
    #[cfg(target_os = "macos")]
    menu_queue: Vec<crate::macmenu::Command>,
}

impl EditorApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        open: Vec<PathBuf>,
        screenshot: Option<PathBuf>,
        start: Startup,
        instance: Option<crate::instance::Instance>,
    ) -> Self {
        let fonts = fonts::install(&cc.egui_ctx);
        #[cfg(target_os = "macos")]
        crate::macopen::set_waker(&cc.egui_ctx);
        let quiet = screenshot.is_some() || start.export_pdf.is_some();
        let saved_settings = settings::load();
        let dark = start.dark || saved_settings.dark;
        let mut app = Self {
            docs: vec![Doc::new(0, SAMPLE.to_string(), None)],
            active: 0,
            next_id: 0,
            tab_scroll: false,
            mode: match start.view.as_deref() {
                Some("source") | Some("markdown") => Mode::Source,
                Some("reading") => Mode::Reading,
                _ => Mode::Live,
            },
            dark,
            face: Face::Sans,
            size: 17.0,
            // Leave a visible workspace gutter around the page at first launch.
            page_zoom: 0.95,
            page_margins: saved_settings.page_margins,
            show_outline: true,
            show_line_numbers: true,
            table_layout: TableLayout::Fit,
            min_table_font: saved_settings.min_table_font as f32,
            max_table_lines_enabled: saved_settings.max_table_lines_enabled,
            max_table_lines: saved_settings.max_table_lines as usize,
            min_table_font_enabled: saved_settings.min_table_font_enabled,
            saved_settings,
            fonts,
            pending: None,
            allow_close: false,
            message: None,
            title: String::new(),
            shot: screenshot.map(|path| Shot {
                path,
                frames: 0,
                requested: false,
                done: Arc::new(AtomicBool::new(false)),
            }),
            first_frame: true,
            applied_dark: None,
            link: None,
            find: FindBar {
                open: start.find.is_some(),
                query: start.find.unwrap_or_default(),
                ..Default::default()
            },
            export_pdf: start.export_pdf,
            recent: recent::load(),
            quiet,
            instance,
            #[cfg(target_os = "macos")]
            mac_menu: crate::macmenu::MacMenu::install(&cc.egui_ctx),
            #[cfg(target_os = "macos")]
            menu_queue: Vec::new(),
        };
        if let Some(instance) = &app.instance {
            instance.set_waker(&cc.egui_ctx);
        }
        let mut all_ok = true;
        for p in open {
            all_ok &= app.open_path(&cc.egui_ctx, p);
        }
        if all_ok {
            app.message = None;
        }
        app
    }

    fn doc(&self) -> &Doc {
        &self.docs[self.active]
    }

    fn doc_mut(&mut self) -> &mut Doc {
        &mut self.docs[self.active]
    }

    fn make_doc(&mut self, text: String, path: Option<PathBuf>) -> Doc {
        self.next_id += 1;
        Doc::new(self.next_id, text, path)
    }

    fn palette(&self) -> Palette {
        if self.dark {
            Palette::dark()
        } else {
            Palette::light()
        }
    }

    fn look(&self) -> Look {
        Look {
            palette: self.palette(),
            face: self.face,
            size: self.size,
            fonts: self.fonts,
            unit: 1.0,
        }
    }

    fn say(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        self.message = Some((msg.into(), ctx.input(|i| i.time) + 4.0));
    }

    // ------------------------------------------------------------ tabs

    fn focus_editor(&self, ctx: &egui::Context) {
        let id = self.doc().editor_id();
        ctx.memory_mut(|m| m.request_focus(id));
    }

    fn switch_tab(&mut self, ctx: &egui::Context, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        if i != self.active {
            self.active = i;
            self.tab_scroll = true;
            self.link = None;
        }
        self.focus_editor(ctx);
    }

    /// Move to the next tab (or the previous one), wrapping around.
    fn cycle_tab(&mut self, ctx: &egui::Context, back: bool) {
        let n = self.docs.len();
        let i = if back { (self.active + n - 1) % n } else { (self.active + 1) % n };
        self.switch_tab(ctx, i);
    }

    fn new_tab(&mut self, ctx: &egui::Context) {
        let d = self.make_doc(String::new(), None);
        self.docs.insert(self.active + 1, d);
        self.active += 1;
        self.tab_scroll = true;
        self.link = None;
        self.set_cursor(ctx, (0, 0));
    }

    /// Show a newly opened document: in place of a blank or welcome tab,
    /// otherwise in a new tab next to the current one.
    fn add_doc(&mut self, doc: Doc) {
        if self.doc().replaceable() {
            self.docs[self.active] = doc;
        } else {
            self.docs.insert(self.active + 1, doc);
            self.active += 1;
        }
        self.tab_scroll = true;
        self.link = None;
    }

    /// Close a tab without asking. Closing the last one leaves a blank document.
    fn close_tab(&mut self, ctx: &egui::Context, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        let id = self.docs.remove(i).editor_id();
        ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(id));
        if self.docs.is_empty() {
            let d = self.make_doc(String::new(), None);
            self.docs.push(d);
        }
        if self.active > i {
            self.active -= 1;
        }
        self.active = self.active.min(self.docs.len() - 1);
        self.tab_scroll = true;
        self.link = None;
        self.focus_editor(ctx);
    }

    // ------------------------------------------------------------ files

    fn do_open(&mut self, ctx: &egui::Context, path: Option<PathBuf>) {
        let paths = match path {
            Some(p) => vec![p],
            None => rfd::FileDialog::new()
                .add_filter("Markdown", &["md", "markdown", "mdown", "txt"])
                .add_filter("All files", &["*"])
                .pick_files()
                .unwrap_or_default(),
        };
        for p in paths {
            self.open_path(ctx, p);
        }
    }

    /// Open a file in a tab, or go to its tab when it's already open.
    fn open_path(&mut self, ctx: &egui::Context, p: PathBuf) -> bool {
        if let Some(i) = self.docs.iter().position(|d| d.is_file(&p)) {
            self.switch_tab(ctx, i);
            let n = self.doc().name();
            self.say(ctx, format!("{n} is already open"));
            return true;
        }
        match std::fs::read(&p) {
            Ok(bytes) => {
                let t = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
                if !self.quiet {
                    recent::push(&mut self.recent, &p);
                }
                let doc = self.make_doc(t, Some(p));
                self.add_doc(doc);
                self.set_cursor(ctx, (0, 0));
                let n = self.doc().name();
                self.say(ctx, format!("Opened {n}"));
                true
            }
            Err(e) => {
                if self.recent.contains(&p) {
                    recent::remove(&mut self.recent, &p);
                    self.say(ctx, "That file couldn't be found, so it was taken off the recent list");
                } else {
                    self.message = Some((format!("Couldn't open the file: {e}"), f64::MAX));
                }
                false
            }
        }
    }

    /// Save the current tab. Returns true when the document was written.
    fn save(&mut self, ctx: &egui::Context, force_dialog: bool) -> bool {
        let doc = self.doc();
        let path = if force_dialog || doc.path.is_none() {
            rfd::FileDialog::new()
                .add_filter("Markdown", &["md"])
                .set_file_name(doc.name())
                .save_file()
        } else {
            doc.path.clone()
        };
        let Some(p) = path else { return false };
        match std::fs::write(&p, &doc.text) {
            Ok(()) => {
                if !self.quiet {
                    recent::push(&mut self.recent, &p);
                }
                let doc = self.doc_mut();
                doc.saved_text = doc.text.clone();
                if doc.path.as_ref().map(|o| o.parent()) != Some(p.parent()) {
                    doc.pictures.clear();
                }
                doc.path = Some(p);
                let n = doc.name();
                self.say(ctx, format!("Saved {n}"));
                true
            }
            Err(e) => {
                self.say(ctx, format!("Couldn't save: {e}"));
                false
            }
        }
    }

    fn export_html(&mut self, ctx: &egui::Context) {
        let stem = self.doc().stem();
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("Web page", &["html"])
            .set_file_name(format!("{stem}.html"))
            .save_file()
        {
            let html = markdown::to_html(&self.doc().text, &stem);
            match std::fs::write(&p, html) {
                Ok(()) => self.say(ctx, "Exported as a web page"),
                Err(e) => self.say(ctx, format!("Couldn't export: {e}")),
            }
        }
    }

    fn pdf_bytes(&mut self, ctx: &egui::Context) -> Vec<u8> {
        self.doc_mut().ensure_pictures(ctx);
        let doc = self.doc();
        // Lay out four times larger, then scale down: keeps letter spacing exact.
        let scale = 4.0;
        let look = Look {
            palette: Palette::light(),
            face: self.face,
            size: 11.0 * scale,
            fonts: self.fonts,
            unit: scale * 0.75,
        };
        let wrap = pdf::content_width() * scale;
        let sizes = doc.picture_sizes();
        let measure = |job: LayoutJob| ctx.fonts_mut(|f| f.layout_job(job)).size().x;
        let env = Env {
            measure: &measure,
            images: &sizes,
        };
        let job = style::layout(&doc.text, &look, Mode::Reading, wrap, TableLayout::Fit, 8.0, &env);
        let galley = ctx.fonts_mut(|f| f.layout_job(job));
        let lines = markdown::lines(&doc.text);
        let decos = style::decorations(&doc.text, &lines, &galley, Pos2::ZERO, wrap, &look, Mode::Reading, &sizes, true);
        let imgs: HashMap<String, Arc<ColorImage>> = doc
            .pictures
            .iter()
            .filter_map(|(k, v)| match v {
                Picture::Loaded { rgba, .. } => Some((k.clone(), rgba.clone())),
                Picture::Failed => None,
            })
            .collect();
        pdf::render(&galley, &decos, &imgs, &doc.stem(), look.palette.muted, 1.0 / scale)
    }

    fn export_pdf(&mut self, ctx: &egui::Context, to: Option<PathBuf>) {
        let stem = self.doc().stem();
        let path = to.or_else(|| {
            rfd::FileDialog::new()
                .add_filter("PDF document", &["pdf"])
                .set_file_name(format!("{stem}.pdf"))
                .save_file()
        });
        if let Some(p) = path {
            let bytes = self.pdf_bytes(ctx);
            match std::fs::write(&p, bytes) {
                Ok(()) => self.say(ctx, "Exported as PDF"),
                Err(e) => self.say(ctx, format!("Couldn't export: {e}")),
            }
        }
    }

    /// Close a tab or quit, first asking about unsaved changes. Quitting
    /// asks about each edited document in turn.
    fn request(&mut self, ctx: &egui::Context, action: Pending) {
        match action {
            Pending::Close(id) => {
                let Some(i) = self.docs.iter().position(|d| d.id == id) else { return };
                if self.docs[i].dirty() {
                    self.switch_tab(ctx, i);
                    self.pending = Some(action);
                } else {
                    self.close_tab(ctx, i);
                }
            }
            Pending::Quit => {
                if let Some(i) = self.docs.iter().position(|d| d.dirty() && !d.discard) {
                    self.switch_tab(ctx, i);
                    self.pending = Some(action);
                } else {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    fn close_current(&mut self, ctx: &egui::Context) {
        let id = self.doc().id;
        self.request(ctx, Pending::Close(id));
    }

    // ------------------------------------------------------------ undo

    /// Undo (or redo) the last change in the current tab.
    fn undo(&mut self, ctx: &egui::Context, redo: bool) {
        let reading = self.mode == Mode::Reading;
        let doc = self.doc_mut();
        let snap = if redo { doc.history.redo() } else { doc.history.undo() };
        let Some(snap) = snap else {
            self.say(ctx, if redo { "Nothing to redo" } else { "Nothing to undo" });
            return;
        };
        let len = snap.text.chars().count();
        let sel = (snap.sel.0.min(len), snap.sel.1.min(len));
        doc.text = snap.text;
        doc.mask.clear();
        doc.reveal = Some(sel.1);
        if reading {
            doc.select(ctx, sel);
        } else {
            doc.set_cursor(ctx, sel);
        }
    }

    // ------------------------------------------------------------ find and replace

    fn matches(&self) -> Vec<(usize, usize)> {
        find::find_all(&self.doc().text, &self.find.query, self.find.opts)
    }

    /// The selection with its start first.
    fn sorted_selection(&self, ctx: &egui::Context) -> (usize, usize) {
        let (a, b) = self.selection(ctx);
        (a.min(b), a.max(b))
    }

    /// Show the find bar. Selected text (on one line) becomes the search.
    fn open_find(&mut self, ctx: &egui::Context, replace: bool) {
        let (a, b) = self.sorted_selection(ctx);
        if a != b {
            let picked: String = self.doc().text.chars().skip(a).take(b - a).collect();
            if !picked.contains('\n') && picked.chars().count() <= 200 {
                self.find.query = picked;
            }
        }
        self.find.open = true;
        self.find.show_replace = replace;
        self.find.focus_query = true;
    }

    fn close_find(&mut self, ctx: &egui::Context) {
        self.find.open = false;
        self.focus_editor(ctx);
    }

    /// Where searching carries on from: the selection, or in the Reading
    /// view (which has none) the match last gone to.
    fn find_anchor(&self, ctx: &egui::Context) -> (usize, usize) {
        match self.find.at {
            Some((id, m)) if self.mode == Mode::Reading && id == self.doc().id => m,
            _ => self.sorted_selection(ctx),
        }
    }

    /// Select a match and scroll to it, leaving the keyboard where it is.
    fn show_match(&mut self, ctx: &egui::Context, m: (usize, usize)) {
        self.find.at = Some((self.doc().id, m));
        let doc = self.doc_mut();
        doc.select(ctx, m);
        doc.reveal = Some(m.0);
    }

    /// Go to the next (or previous) match from the selection, wrapping around.
    fn find_step(&mut self, ctx: &egui::Context, back: bool) {
        if self.find.query.is_empty() {
            self.open_find(ctx, false);
            return;
        }
        let ms = self.matches();
        let (a, b) = self.find_anchor(ctx);
        match if back { find::prev(&ms, a) } else { find::next(&ms, b) } {
            Some(m) => self.show_match(ctx, m),
            None => self.say(ctx, "No matches"),
        }
    }

    /// While typing a search: go to the first match from where the selection starts.
    fn find_as_you_type(&mut self, ctx: &egui::Context) {
        let ms = self.matches();
        let (a, _) = self.find_anchor(ctx);
        if let Some(m) = find::next(&ms, a) {
            self.show_match(ctx, m);
        }
    }

    /// Replace the selected match, then go to the next one. When no match is
    /// selected, just go to the next one.
    fn replace_one(&mut self, ctx: &egui::Context) {
        let sel = self.find_anchor(ctx);
        if sel.0 != sel.1 && self.matches().contains(&sel) {
            if self.mode == Mode::Reading {
                self.mode = Mode::Live;
            }
            let with = self.find.replace.clone();
            let doc = self.doc_mut();
            let (s, e) = (edit::byte_at(&doc.text, sel.0), edit::byte_at(&doc.text, sel.1));
            doc.text.replace_range(s..e, &with);
            let end = sel.0 + with.chars().count();
            doc.select(ctx, (end, end));
        }
        self.find_step(ctx, false);
    }

    fn replace_all(&mut self, ctx: &egui::Context) {
        let (text, n) = find::replace_all(&self.doc().text, &self.find.query, &self.find.replace, self.find.opts);
        if n == 0 {
            self.say(ctx, "No matches");
            return;
        }
        if self.mode == Mode::Reading {
            self.mode = Mode::Live;
        }
        let doc = self.doc_mut();
        doc.text = text;
        let (a, _) = doc.selection(ctx);
        doc.select(ctx, (a, a));
        self.say(ctx, format!("Replaced {n} {}", if n == 1 { "match" } else { "matches" }));
    }
}

impl Doc {
    // ------------------------------------------------------------ pictures

    fn resolve_picture(&self, url: &str) -> Option<PathBuf> {
        if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("data:") {
            return None;
        }
        let u = url.strip_prefix("file://").unwrap_or(url).replace("%20", " ");
        let p = PathBuf::from(u);
        if p.is_absolute() {
            return Some(p);
        }
        match self.path.as_ref().and_then(|d| d.parent()) {
            Some(dir) => Some(dir.join(p)),
            None => std::env::current_dir().ok().map(|d| d.join(p)),
        }
    }

    fn ensure_pictures(&mut self, ctx: &egui::Context) {
        if !self.text.contains("![") {
            return;
        }
        for l in markdown::lines(&self.text) {
            if l.kind != LineKind::Paragraph {
                continue;
            }
            let raw = &self.text[l.range.clone()];
            let Some((_, url)) = markdown::image_line(&raw[l.content_start.min(raw.len())..]) else { continue };
            if self.pictures.contains_key(&url) {
                continue;
            }
            let entry = self
                .resolve_picture(&url)
                .and_then(|p| image::open(p).ok())
                .map(|img| {
                    let img = if img.width() > 1600 || img.height() > 1600 { img.thumbnail(1600, 1600) } else { img };
                    let rgba = img.to_rgba8();
                    let ci = Arc::new(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()));
                    let tex = ctx.load_texture(format!("pic:{url}"), (*ci).clone(), TextureOptions::LINEAR);
                    Picture::Loaded { tex, rgba: ci }
                })
                .unwrap_or(Picture::Failed);
            self.pictures.insert(url, entry);
        }
    }

    fn picture_sizes(&self) -> HashMap<String, [usize; 2]> {
        self.pictures
            .iter()
            .filter_map(|(k, v)| match v {
                Picture::Loaded { rgba, .. } => Some((k.clone(), rgba.size)),
                Picture::Failed => None,
            })
            .collect()
    }

    /// After the editor moved the cursor: step over hidden symbols so every
    /// arrow press moves visibly, and never leave the cursor inside one.
    fn fix_cursor(&self, ctx: &egui::Context, prev: usize, text_changed: bool) {
        let id = self.editor_id();
        let Some(mut state) = egui::TextEdit::load_state(ctx, id) else { return };
        let Some(range) = state.cursor.char_range() else { return };
        let mask = &self.mask;
        let len = self.text.chars().count();
        if mask.len() != len {
            return;
        }
        let c = range.primary.index.0.min(len);
        let (right, left, shift) = ctx.input(|i| {
            let plain = i.modifiers.matches_logically(Modifiers::NONE) || i.modifiers.matches_logically(Modifiers::SHIFT);
            (
                plain && i.key_pressed(Key::ArrowRight),
                plain && i.key_pressed(Key::ArrowLeft),
                i.modifiers.shift,
            )
        });
        let mut n = c;
        if !text_changed && c.abs_diff(prev) == 1 && (right || left) {
            n = prev;
            if right && c > prev {
                while n < len {
                    let h = mask[n];
                    n += 1;
                    if !h {
                        break;
                    }
                }
            } else if left && c < prev {
                while n > 0 {
                    let h = mask[n - 1];
                    n -= 1;
                    if !h {
                        break;
                    }
                }
            } else {
                n = c;
            }
        }
        // Never sit in front of a hidden heading / list symbol at the start of a line.
        let chars: Vec<char> = self.text.chars().collect();
        if n < len && mask[n] {
            let mut ls = n;
            while ls > 0 && chars[ls - 1] != '\n' {
                ls -= 1;
            }
            if (ls..n).all(|i| mask[i] || chars[i] == ' ') {
                while n < len && mask[n] {
                    n += 1;
                }
            }
        }
        // Not between two hidden symbols.
        if n > 0 && n < len && mask[n - 1] && mask[n] && chars[n] != '\n' {
            if left && n < prev {
                while n > 0 && mask[n - 1] {
                    n -= 1;
                }
            } else {
                while n < len && mask[n] {
                    n += 1;
                }
            }
        }
        if n != c {
            let secondary = if shift { range.secondary } else { CCursor::new(n) };
            state.cursor.set_char_range(Some(CCursorRange::two(secondary, CCursor::new(n))));
            egui::TextEdit::store_state(ctx, id, state);
        }
    }
}

impl EditorApp {
    fn insert_picture(&mut self, ctx: &egui::Context) {
        let Some(p) = rfd::FileDialog::new()
            .add_filter("Pictures", &["png", "jpg", "jpeg", "gif"])
            .pick_file()
        else {
            return;
        };
        let rel = self
            .doc()
            .path
            .as_ref()
            .and_then(|d| d.parent())
            .and_then(|dir| p.strip_prefix(dir).ok().map(|r| r.to_path_buf()))
            .unwrap_or_else(|| p.clone());
        let addr = rel.to_string_lossy().replace('\\', "/").replace(' ', "%20");
        let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "picture".into());
        let md = format!("![{name}]({addr})");
        self.apply(ctx, |t, s| {
            let at = s.0.max(s.1);
            let bi = edit::byte_at(t, at);
            let ls = t[..bi].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let le = t[bi..].find('\n').map(|i| bi + i).unwrap_or(t.len());
            let empty = t[ls..le].trim().is_empty();
            let (pos, ins) = if empty { (ls, format!("{md}\n")) } else { (le, format!("\n\n{md}\n")) };
            let pc = edit::char_at(t, pos);
            t.insert_str(pos, &ins);
            let c = pc + ins.chars().count();
            Change { sel: (c, c) }
        });
    }

    // ------------------------------------------------------------ editing helpers

    fn selection(&self, ctx: &egui::Context) -> (usize, usize) {
        self.doc().selection(ctx)
    }

    fn set_cursor(&self, ctx: &egui::Context, sel: (usize, usize)) {
        self.doc().set_cursor(ctx, sel);
    }

    fn apply(&mut self, ctx: &egui::Context, f: impl FnOnce(&mut String, (usize, usize)) -> Change) {
        if self.mode == Mode::Reading {
            self.mode = Mode::Live;
        }
        let doc = self.doc_mut();
        let sel = doc.selection(ctx);
        let ch = f(&mut doc.text, sel);
        doc.set_cursor(ctx, ch.sel);
    }

    fn bold(&mut self, ctx: &egui::Context) {
        self.apply(ctx, |t, s| edit::wrap(t, s, "**", "**", "bold text"));
    }
    fn italic(&mut self, ctx: &egui::Context) {
        self.apply(ctx, |t, s| edit::wrap(t, s, "*", "*", "italic text"));
    }
    fn strike(&mut self, ctx: &egui::Context) {
        self.apply(ctx, |t, s| edit::wrap(t, s, "~~", "~~", "struck text"));
    }
    fn code(&mut self, ctx: &egui::Context) {
        self.apply(ctx, |t, s| edit::wrap(t, s, "`", "`", "code"));
    }
    fn block(&mut self, ctx: &egui::Context, b: Block) {
        self.apply(ctx, |t, s| edit::set_block(t, s, b));
    }
    fn insert(&mut self, ctx: &egui::Context, text: &'static str, offset: usize) {
        self.apply(ctx, |t, s| edit::insert_block(t, s.0.max(s.1), text, offset));
    }
    fn insert_table(&mut self, ctx: &egui::Context) {
        self.insert(ctx, "| Column 1 | Column 2 | Column 3 |\n| --- | --- | --- |\n|   |   |   |", 2);
    }
    fn add_column(&mut self, ctx: &egui::Context) {
        let sel = self.selection(ctx);
        if let Some(ch) = edit::table_add_column(&mut self.doc_mut().text, sel.1) {
            self.set_cursor(ctx, ch.sel);
        } else {
            self.say(ctx, "Put the cursor in a table first");
        }
    }
    fn add_row(&mut self, ctx: &egui::Context) {
        let sel = self.selection(ctx);
        if let Some(ch) = edit::table_enter(&mut self.doc_mut().text, sel.1) {
            self.set_cursor(ctx, ch.sel);
        } else {
            self.say(ctx, "Put the cursor in a table first");
        }
    }

    fn open_link_dialog(&mut self, ctx: &egui::Context) {
        if self.mode == Mode::Reading {
            self.mode = Mode::Live;
        }
        let sel = self.selection(ctx);
        let (a, b) = (sel.0.min(sel.1), sel.0.max(sel.1));
        let text = &self.doc().text;
        let byte = edit::byte_at(text, b);
        if let Some((s, e, label, url)) = markdown::link_at(text, byte) {
            self.link = Some(LinkDialog {
                label: markdown::plain_text(&label),
                url,
                replace: Some((s, e)),
                sel,
                focused: false,
            });
        } else {
            let picked: String = text.chars().skip(a).take(b - a).collect();
            let looks_like_url = picked.starts_with("http://") || picked.starts_with("https://");
            self.link = Some(LinkDialog {
                label: if looks_like_url { String::new() } else { picked.clone() },
                url: if looks_like_url { picked } else { "https://".into() },
                replace: None,
                sel: (a, b),
                focused: false,
            });
        }
    }

    fn link_dialog(&mut self, ctx: &egui::Context) {
        let Some(dlg) = &mut self.link else { return };
        let mut result: Option<Option<String>> = None; // Some(Some(md)) apply, Some(None) cancel
        let mut remove = false;
        egui::Modal::new(Id::unique("link-dialog")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading(if dlg.replace.is_some() { "Edit link" } else { "Add link" });
            ui.add_space(6.0);
            egui::Grid::new("link-grid").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                ui.label("Text");
                let r = ui.add(TextEdit::singleline(&mut dlg.label).desired_width(280.0).hint_text("Words to show"));
                if !dlg.focused {
                    if dlg.label.is_empty() {
                        r.request_focus();
                    }
                }
                ui.end_row();
                ui.label("Address");
                let r2 = ui.add(TextEdit::singleline(&mut dlg.url).desired_width(280.0).hint_text("https://…"));
                if !dlg.focused {
                    if !dlg.label.is_empty() {
                        r2.request_focus();
                    }
                    dlg.focused = true;
                }
                ui.end_row();
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ok = ui.button("  OK  ").clicked() || ui.input(|i| i.key_pressed(Key::Enter));
                if ok {
                    let url = dlg.url.trim().to_string();
                    let label = if dlg.label.trim().is_empty() { url.clone() } else { dlg.label.trim().to_string() };
                    if url.is_empty() || url == "https://" {
                        result = Some(Some(label));
                    } else {
                        result = Some(Some(format!("[{label}]({})", url.replace(' ', "%20"))));
                    }
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    result = Some(None);
                }
                if dlg.replace.is_some() && ui.button("Remove link").clicked() {
                    remove = true;
                    result = Some(Some(dlg.label.clone()));
                }
            });
        });
        let _ = remove;
        if let Some(r) = result {
            let dlg = self.link.take().unwrap();
            let doc = self.doc_mut();
            if let Some(md) = r {
                let (start, end) = match dlg.replace {
                    Some((s, e)) => (s, e),
                    None => (edit::byte_at(&doc.text, dlg.sel.0), edit::byte_at(&doc.text, dlg.sel.1)),
                };
                doc.text.replace_range(start..end, &md);
                let c = edit::char_at(&doc.text, start) + md.chars().count();
                doc.set_cursor(ctx, (c, c));
            } else {
                doc.set_cursor(ctx, dlg.sel);
            }
        }
    }

    /// Formatting at the cursor, for lighting up toolbar buttons.
    fn current_format(&self, ctx: &egui::Context) -> (markdown::Flags, Option<LineKind>, bool) {
        let (_, c) = self.selection(ctx);
        let text = &self.doc().text;
        let b = edit::byte_at(text, c);
        let lines = markdown::lines(text);
        let Some(l) = lines.iter().find(|l| b >= l.range.start && b <= l.range.end) else {
            return (Default::default(), None, false);
        };
        let raw = &text[l.range.clone()];
        let cs = l.content_start.min(raw.len());
        let off = (b - l.range.start).saturating_sub(cs);
        if b - l.range.start < cs || matches!(l.kind, LineKind::Code | LineKind::Fence) {
            return (Default::default(), Some(l.kind), l.kind == LineKind::Code);
        }
        let content = &raw[cs..];
        (markdown::flags_at(content, off), Some(l.kind), markdown::code_at(content, off))
    }

    // ------------------------------------------------------------ input

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let cmd = Modifiers::COMMAND;
        let sc = |m: Modifiers, k: Key| KeyboardShortcut::new(m, k);
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&sc(m, k)));
        if hit(cmd | Modifiers::SHIFT, Key::S) {
            self.save(ctx, true);
        }
        if hit(cmd, Key::S) {
            self.save(ctx, false);
        }
        if hit(cmd, Key::O) {
            self.do_open(ctx, None);
        }
        if hit(cmd, Key::N) {
            self.new_tab(ctx);
        }
        if hit(cmd, Key::W) {
            self.close_current(ctx);
        }
        if hit(cmd, Key::F) {
            self.open_find(ctx, false);
        }
        if hit(cmd, Key::H) {
            self.open_find(ctx, true);
        }
        if hit(Modifiers::SHIFT, Key::F3) {
            self.find_step(ctx, true);
        }
        if hit(Modifiers::NONE, Key::F3) {
            self.find_step(ctx, false);
        }
        // Ctrl (not ⌘) on every platform, as in web browsers.
        let ctrl = Modifiers::CTRL;
        if hit(ctrl | Modifiers::SHIFT, Key::Tab) || hit(ctrl, Key::PageUp) {
            self.cycle_tab(ctx, true);
        }
        if hit(ctrl, Key::Tab) || hit(ctrl, Key::PageDown) {
            self.cycle_tab(ctx, false);
        }
        if hit(cmd, Key::P) {
            self.export_pdf(ctx, None);
        }
        // Formatting keys act on the document, not on the find bar's boxes.
        let in_find = ctx.memory(|m| m.has_focus(Id::unique(FIND_ID)) || m.has_focus(Id::unique(REPLACE_ID)));
        if in_find {
            return;
        }
        // Undo is the app's, not the text box's, so it also takes back
        // formatting, list keys and replacing.
        if hit(cmd | Modifiers::SHIFT, Key::Z) || hit(cmd, Key::Y) {
            self.undo(ctx, true);
        }
        if hit(cmd, Key::Z) {
            self.undo(ctx, false);
        }
        if hit(cmd, Key::B) {
            self.bold(ctx);
        }
        if hit(cmd, Key::I) {
            self.italic(ctx);
        }
        if hit(cmd, Key::K) {
            self.open_link_dialog(ctx);
        }
        if hit(cmd | Modifiers::SHIFT, Key::X) {
            self.strike(ctx);
        }
        if hit(cmd, Key::E) {
            self.code(ctx);
        }
        for (k, n) in [(Key::Num1, 1), (Key::Num2, 2), (Key::Num3, 3), (Key::Num4, 4)] {
            if hit(cmd, k) {
                self.block(ctx, Block::Heading(n));
            }
        }
        if hit(cmd, Key::Num0) {
            self.block(ctx, Block::Paragraph);
        }
        if hit(cmd | Modifiers::SHIFT, Key::Num8) {
            self.block(ctx, Block::Bullet);
        }
        if hit(cmd | Modifiers::SHIFT, Key::Num7) {
            self.block(ctx, Block::Numbered);
        }
        if hit(cmd, Key::Slash) {
            self.mode = match self.mode {
                Mode::Live => Mode::Source,
                Mode::Source => Mode::Reading,
                Mode::Reading => Mode::Live,
            };
        }

        // Keys that behave like a word processor.
        let doc = self.doc();
        let id = doc.editor_id();
        if self.mode == Mode::Reading || !ctx.memory(|m| m.has_focus(id)) {
            return;
        }
        let sel = doc.selection(ctx);
        if sel.0 != sel.1 {
            return;
        }
        let c = sel.0;
        let pressed = |k: Key, m: Modifiers| ctx.input(|i| i.key_pressed(k) && i.modifiers.matches_exact(m));
        let mut t = doc.text.clone();
        let mut done: Option<(Change, Key, Modifiers)> = None;
        if pressed(Key::Enter, Modifiers::NONE) {
            let r = edit::table_enter(&mut t, c)
                .or_else(|| edit::block_start_enter(&mut t, c))
                .or_else(|| edit::list_enter(&mut t, c));
            done = r.map(|ch| (ch, Key::Enter, Modifiers::NONE));
        } else if pressed(Key::Tab, Modifiers::NONE) {
            let r = edit::table_tab(&mut t, c, false).or_else(|| edit::indent_line(&mut t, c, false));
            done = r.map(|ch| (ch, Key::Tab, Modifiers::NONE));
        } else if pressed(Key::Tab, Modifiers::SHIFT) {
            let r = edit::table_tab(&mut t, c, true).or_else(|| edit::indent_line(&mut t, c, true));
            done = r.map(|ch| (ch, Key::Tab, Modifiers::SHIFT));
        } else if self.mode == Mode::Live && pressed(Key::Backspace, Modifiers::NONE) {
            done = edit::smart_backspace(&mut t, c, &doc.mask).map(|ch| (ch, Key::Backspace, Modifiers::NONE));
        } else if self.mode == Mode::Live && pressed(Key::Delete, Modifiers::NONE) {
            done = edit::smart_delete(&mut t, c, &doc.mask).map(|ch| (ch, Key::Delete, Modifiers::NONE));
        }
        if let Some((ch, key, m)) = done {
            ctx.input_mut(|i| i.consume_key(m, key));
            let doc = self.doc_mut();
            doc.text = t;
            doc.set_cursor(ctx, ch.sel);
        }
    }

    fn persist_settings(&mut self) {
        if self.quiet { return; }
        let current = Settings {
            dark: self.dark,
            table_layout: TableLayout::Fit,
            min_table_font: self.min_table_font.round().clamp(6.0, 14.0) as u8,
            max_table_lines_enabled: self.max_table_lines_enabled,
            max_table_lines: self.max_table_lines.clamp(1, 12) as u8,
            min_table_font_enabled: self.min_table_font_enabled,
            page_margins: self.page_margins,
        };
        if current != self.saved_settings {
            settings::save(&current);
            self.saved_settings = current;
        }
    }

    fn apply_visuals(&mut self, ctx: &egui::Context) {
        if self.applied_dark == Some(self.dark) {
            return;
        }
        self.applied_dark = Some(self.dark);
        let p = self.palette();
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.selection.bg_fill = p.selection;
        v.selection.stroke = Stroke::new(1.0, p.accent);
        v.text_cursor.stroke = Stroke::new(2.0, p.accent);
        v.panel_fill = if self.dark { Color32::from_rgb(0x1C, 0x1F, 0x25) } else { Color32::from_rgb(0xF8, 0xF9, 0xFB) };
        v.hyperlink_color = p.link;
        ctx.set_visuals(v);
        ctx.global_style_mut(|s| {
            s.spacing.button_padding = Vec2::new(7.0, 3.0);
            s.spacing.item_spacing = Vec2::new(6.0, 6.0);
        });
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let doc = self.doc();
        let t = format!("{}{} — Markdown Writer", if doc.dirty() { "● " } else { "" }, doc.name());
        if t != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(t.clone()));
            self.title = t;
        }
    }

    fn screenshot_tick(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.shot else { return };
        ctx.request_repaint();
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        shot.frames += 1;
        if shot.done.load(Ordering::SeqCst) {
            self.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        if shot.frames >= 120 && !shot.requested {
            shot.requested = true;
            let path = shot.path.clone();
            let done = shot.done.clone();
            ctx.request_screenshot(move |img| {
                let [w, h] = img.size;
                let mut bytes = Vec::with_capacity(w * h * 4);
                for c in &img.pixels {
                    bytes.extend_from_slice(&c.to_srgba_unmultiplied());
                }
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                if let Err(e) = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ExtendedColorType::Rgba8) {
                    eprintln!("could not save screenshot: {e}");
                }
                done.store(true, Ordering::SeqCst);
            });
        }
        if shot.frames > 1500 {
            eprintln!("screenshot timed out");
            std::process::exit(1);
        }
    }

    /// Carry out a choice from the Mac menu bar. Cut, copy, paste, undo and
    /// select all are passed to the text boxes in `raw_input_hook` instead.
    #[cfg(target_os = "macos")]
    fn menu_command(&mut self, ctx: &egui::Context, cmd: crate::macmenu::Command) {
        use crate::macmenu::Command as C;
        match cmd {
            C::NewTab => self.new_tab(ctx),
            C::Open => self.do_open(ctx, None),
            C::OpenRecent(p) => self.do_open(ctx, Some(p)),
            C::ClearRecent => recent::clear(&mut self.recent),
            C::CloseTab => self.close_current(ctx),
            C::Save => {
                self.save(ctx, false);
            }
            C::SaveAs => {
                self.save(ctx, true);
            }
            C::ExportPdf => self.export_pdf(ctx, None),
            C::ExportHtml => self.export_html(ctx),
            C::Quit => self.request(ctx, Pending::Quit),
            C::Find => self.open_find(ctx, false),
            C::Replace => self.open_find(ctx, true),
            C::FindNext => self.find_step(ctx, false),
            C::FindPrevious => self.find_step(ctx, true),
            C::Bold => self.bold(ctx),
            C::Italic => self.italic(ctx),
            C::Strike => self.strike(ctx),
            C::Code => self.code(ctx),
            C::Link => self.open_link_dialog(ctx),
            C::Block(b) => self.block(ctx, b),
            C::Picture => self.insert_picture(ctx),
            C::Table => self.insert_table(ctx),
            C::TableRow => self.add_row(ctx),
            C::TableColumn => self.add_column(ctx),
            C::CodeBlock => self.insert(ctx, "```\n\n```", 4),
            C::Divider => self.insert(ctx, "---\n", 4),
            C::View(m) => self.mode = m,
            C::Outline => self.show_outline = !self.show_outline,
            C::Dark => self.dark = !self.dark,
            C::LineNumbers => self.show_line_numbers = !self.show_line_numbers,
            C::MaxTableLinesEnabled => self.max_table_lines_enabled = !self.max_table_lines_enabled,
            C::MaxTableLines(size) => self.max_table_lines = size as usize,
            C::MinTableFontEnabled => self.min_table_font_enabled = !self.min_table_font_enabled,
            C::MinTableFont(size) => self.min_table_font = size as f32,
            C::Font(f) => self.face = f,
            C::Bigger => self.size = (self.size + 1.0).min(26.0),
            C::Smaller => self.size = (self.size - 1.0).max(12.0),
            C::NextTab => self.cycle_tab(ctx, false),
            C::PreviousTab => self.cycle_tab(ctx, true),
            C::Undo | C::Redo | C::Cut | C::Copy | C::Paste | C::SelectAll => {}
        }
    }

    // ------------------------------------------------------------ panels

    /// The menus drawn inside the window. A Mac uses the menu bar at the top
    /// of the screen instead (see `macmenu`).
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New Tab").clicked() {
                    self.new_tab(&ctx);
                }
                if ui.button("Open…").clicked() {
                    self.do_open(&ctx, None);
                }
                ui.menu_button("Open Recent", |ui| {
                    if self.recent.is_empty() {
                        ui.label(RichText::new("No recent documents").italics());
                    }
                    let mut chosen = None;
                    for (i, p) in self.recent.iter().enumerate() {
                        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        let folder = p
                            .parent()
                            .and_then(|d| d.file_name())
                            .map(|n| format!("  — {}", n.to_string_lossy()))
                            .unwrap_or_default();
                        let label = if i < 9 { format!("{}  {name}{folder}", i + 1) } else { format!("    {name}{folder}") };
                        if ui.button(label).on_hover_text(p.to_string_lossy()).clicked() {
                            chosen = Some(p.clone());
                        }
                    }
                    if !self.recent.is_empty() {
                        ui.separator();
                        if ui.button("Clear list").clicked() {
                            recent::clear(&mut self.recent);
                        }
                    }
                    if let Some(p) = chosen {
                        self.do_open(&ctx, Some(p));
                    }
                });
                if ui.button("Close Tab").clicked() {
                    self.close_current(&ctx);
                }
                ui.separator();
                if ui.button("Save").clicked() {
                    self.save(&ctx, false);
                }
                if ui.button("Save As…").clicked() {
                    self.save(&ctx, true);
                }
                ui.separator();
                if ui.button("Export as PDF…").clicked() {
                    self.export_pdf(&ctx, None);
                }
                if ui.button("Export as Web Page…").clicked() {
                    self.export_html(&ctx);
                }
                ui.separator();
                if ui.button("Quit").clicked() {
                    self.request(&ctx, Pending::Quit);
                }
            });
            ui.menu_button("Edit", |ui| {
                let (can_undo, can_redo) = (self.doc().history.can_undo(), self.doc().history.can_redo());
                if ui.add_enabled(can_undo, egui::Button::new("Undo").shortcut_text(ctx.format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Z)))).clicked() {
                    self.undo(&ctx, false);
                }
                if ui.add_enabled(can_redo, egui::Button::new("Redo").shortcut_text(ctx.format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Y)))).clicked() {
                    self.undo(&ctx, true);
                }
                ui.separator();
                if ui.button("Find…").clicked() {
                    self.open_find(&ctx, false);
                }
                if ui.button("Replace…").clicked() {
                    self.open_find(&ctx, true);
                }
                ui.separator();
                if ui.button("Find Next").clicked() {
                    self.find_step(&ctx, false);
                }
                if ui.button("Find Previous").clicked() {
                    self.find_step(&ctx, true);
                }
            });
            ui.menu_button("Format", |ui| {
                if ui.button("Bold").clicked() {
                    self.bold(&ctx);
                }
                if ui.button("Italic").clicked() {
                    self.italic(&ctx);
                }
                if ui.button("Strikethrough").clicked() {
                    self.strike(&ctx);
                }
                if ui.button("Inline code").clicked() {
                    self.code(&ctx);
                }
                if ui.button("Link…").clicked() {
                    self.open_link_dialog(&ctx);
                }
                ui.separator();
                for n in 1..=4u8 {
                    if ui.button(format!("Heading {n}")).clicked() {
                        self.block(&ctx, Block::Heading(n));
                    }
                }
                if ui.button("Normal text").clicked() {
                    self.block(&ctx, Block::Paragraph);
                }
                ui.separator();
                if ui.button("Bulleted list").clicked() {
                    self.block(&ctx, Block::Bullet);
                }
                if ui.button("Numbered list").clicked() {
                    self.block(&ctx, Block::Numbered);
                }
                if ui.button("To-do list").clicked() {
                    self.block(&ctx, Block::Task);
                }
                if ui.button("Quote").clicked() {
                    self.block(&ctx, Block::Quote);
                }
            });
            ui.menu_button("Insert", |ui| {
                if ui.button("Picture…").clicked() {
                    self.insert_picture(&ctx);
                }
                if ui.button("Table").clicked() {
                    self.insert_table(&ctx);
                }
                if ui.button("Table: add row").clicked() {
                    self.add_row(&ctx);
                }
                if ui.button("Table: add column").clicked() {
                    self.add_column(&ctx);
                }
                ui.separator();
                if ui.button("Code block").clicked() {
                    self.insert(&ctx, "```\n\n```", 4);
                }
                if ui.button("Divider line").clicked() {
                    self.insert(&ctx, "---\n", 4);
                }
            });
            ui.menu_button("View", |ui| {
                ui.radio_value(&mut self.mode, Mode::Live, "Visual (what you see is what you get)");
                ui.radio_value(&mut self.mode, Mode::Source, "Markdown source");
                ui.radio_value(&mut self.mode, Mode::Reading, "Reading");
                ui.separator();
                ui.checkbox(&mut self.show_outline, "Show outline");
                ui.checkbox(&mut self.dark, "Dark theme");
                ui.checkbox(&mut self.show_line_numbers, "Show line numbers");
                ui.menu_button("Page margins", |ui| {
                    ui.radio_value(&mut self.page_margins, PageMargins::Reduced, "Reduced");
                    ui.radio_value(&mut self.page_margins, PageMargins::Normal, "Normal");
                    ui.radio_value(&mut self.page_margins, PageMargins::Large, "Large");
                });
                ui.menu_button("Table layout", |ui| {
                    ui.checkbox(&mut self.max_table_lines_enabled, "Max lines");
                    ui.add_enabled_ui(self.max_table_lines_enabled, |ui| {
                        ui.horizontal(|ui| {
                            if ui.small_button("?").clicked() {
                                self.max_table_lines = self.max_table_lines.saturating_sub(1).max(1);
                            }
                            ui.add_sized(
                                Vec2::new(28.0, ui.spacing().interact_size.y),
                                egui::Label::new(RichText::new(self.max_table_lines.to_string()).strong()).selectable(false),
                            );
                            if ui.small_button("+").clicked() {
                                self.max_table_lines = (self.max_table_lines + 1).min(12);
                            }
                            ui.label("lines");
                        });
                    });
                    ui.separator();
                    ui.checkbox(&mut self.min_table_font_enabled, "Minimum font");
                    ui.add_enabled_ui(self.min_table_font_enabled, |ui| {
                        ui.add(egui::Slider::new(&mut self.min_table_font, 6.0..=14.0).step_by(1.0).suffix(" pt"));
                    });
                });
                ui.separator();
                ui.radio_value(&mut self.face, Face::Serif, "Serif font");
                ui.radio_value(&mut self.face, Face::Sans, "Sans-serif font");
                ui.horizontal(|ui| {
                    ui.label("Text size");
                    ui.add(egui::Slider::new(&mut self.size, 12.0..=26.0).step_by(1.0));
                });
            });
        });
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = self.palette();
        let (flags, kind, in_code) = if self.mode == Mode::Reading { (Default::default(), None, false) } else { self.current_format(&ctx) };
        ui.horizontal(|ui| {
            let btn = |ui: &mut egui::Ui, label: RichText, tip: &str, on: bool| -> bool {
                ui.add(egui::Button::new(label).selected(on).min_size(Vec2::new(30.0, 26.0)))
                    .on_hover_text(tip)
                    .clicked()
            };
            let (can_undo, can_redo) = (self.doc().history.can_undo(), self.doc().history.can_redo());
            let size = Vec2::new(30.0, 26.0);
            if ui.add_enabled(can_undo, egui::Button::new(RichText::new("⟲").size(16.0)).min_size(size)).on_hover_text("Undo  (Ctrl/⌘ Z)").clicked() {
                self.undo(&ctx, false);
            }
            if ui.add_enabled(can_redo, egui::Button::new(RichText::new("⟳").size(16.0)).min_size(size)).on_hover_text("Redo  (Ctrl/⌘ Y)").clicked() {
                self.undo(&ctx, true);
            }
            ui.separator();
            for (n, label) in [(1u8, "H1"), (2, "H2"), (3, "H3")] {
                if btn(ui, RichText::new(label).strong(), &format!("Heading {n}  (Ctrl/⌘ {n})"), kind == Some(LineKind::Heading(n))) {
                    self.block(&ctx, Block::Heading(n));
                }
            }
            if btn(ui, RichText::new("¶"), "Normal text  (Ctrl/⌘ 0)", kind == Some(LineKind::Paragraph)) {
                self.block(&ctx, Block::Paragraph);
            }
            ui.separator();
            if btn(ui, RichText::new("B").strong().size(15.0), "Bold  (Ctrl/⌘ B)", flags.bold) {
                self.bold(&ctx);
            }
            if btn(ui, RichText::new("I").italics().size(15.0), "Italic  (Ctrl/⌘ I)", flags.italic) {
                self.italic(&ctx);
            }
            if btn(ui, RichText::new("S").strikethrough().size(15.0), "Strikethrough  (Ctrl/⌘ Shift X)", flags.strike) {
                self.strike(&ctx);
            }
            if btn(ui, RichText::new("</>").monospace(), "Inline code  (Ctrl/⌘ E)", in_code) {
                self.code(&ctx);
            }
            if btn(ui, RichText::new("🔗"), "Add or edit link  (Ctrl/⌘ K)", flags.link) {
                self.open_link_dialog(&ctx);
            }
            ui.separator();
            if btn(ui, RichText::new("• List"), "Bulleted list  (Tab nests)", kind == Some(LineKind::Bullet)) {
                self.block(&ctx, Block::Bullet);
            }
            if btn(ui, RichText::new("1. List"), "Numbered list", kind == Some(LineKind::Ordered)) {
                self.block(&ctx, Block::Numbered);
            }
            if btn(ui, RichText::new("☑ To-do"), "To-do list", matches!(kind, Some(LineKind::Task(_)))) {
                self.block(&ctx, Block::Task);
            }
            if btn(ui, RichText::new("“ Quote"), "Quote", kind == Some(LineKind::Quote)) {
                self.block(&ctx, Block::Quote);
            }
            ui.separator();
            if btn(ui, RichText::new("▦ Table"), "Insert a table (Tab moves between cells, Enter adds a row)", kind == Some(LineKind::Table)) {
                self.insert_table(&ctx);
            }
            if btn(ui, RichText::new("🖼 Picture"), "Insert a picture", false) {
                self.insert_picture(&ctx);
            }
            if btn(ui, RichText::new("{ }").monospace(), "Code block", matches!(kind, Some(LineKind::Code))) {
                self.insert(&ctx, "```\n\n```", 4);
            }
            if btn(ui, RichText::new("―"), "Divider line", false) {
                self.insert(&ctx, "---\n", 4);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dark_label = if self.dark { "☀" } else { "🌙" };
                if ui.add(egui::Button::new(dark_label).min_size(Vec2::new(30.0, 26.0))).on_hover_text("Light / dark theme").clicked() {
                    self.dark = !self.dark;
                }
                if ui.add(egui::Button::new("-").min_size(Vec2::new(26.0, 26.0)))
                    .on_hover_text("Zoom out (Ctrl + mouse wheel down)").clicked()
                {
                    self.page_zoom = (self.page_zoom - 0.1).max(0.5);
                }
                ui.label(RichText::new(format!("{}%", (self.page_zoom * 100.0).round() as u32)).size(12.0));
                if ui.add(egui::Button::new("+").min_size(Vec2::new(26.0, 26.0)))
                    .on_hover_text("Zoom in (Ctrl + mouse wheel up)").clicked()
                {
                    self.page_zoom = (self.page_zoom + 0.1).min(2.0);
                }
                if ui.add(egui::Button::new("PDF").min_size(Vec2::new(30.0, 26.0)))
                    .on_hover_text("Export as PDF  (Ctrl/Command P)")
                    .clicked()
                {
                    self.export_pdf(&ctx, None);
                }
                ui.add_space(6.0);
                Frame::new()
                    .fill(if self.dark { Color32::from_rgb(0x2A, 0x2E, 0x37) } else { Color32::from_rgb(0xE8, 0xEB, 0xF0) })
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::same(2))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (m, label, tip) in [
                            (Mode::Reading, "Reading", "Finished page, no editing"),
                            (Mode::Source, "Markdown", "Every Markdown symbol visible and editable"),
                            (Mode::Live, "Visual", "What you see is what you get"),
                        ] {
                            let on = self.mode == m;
                            let text = if on { RichText::new(label).color(Color32::WHITE).strong() } else { RichText::new(label) };
                            let b = egui::Button::new(text)
                                .fill(if on { p.accent } else { Color32::TRANSPARENT })
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(5))
                                .min_size(Vec2::new(70.0, 22.0));
                            if ui.add(b).on_hover_text(tip).clicked() {
                                self.mode = m;
                            }
                        }
                    });
            });
        });
    }

    fn outline(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = self.palette();
        ui.add_space(10.0);
        ui.label(RichText::new("OUTLINE").size(11.0).color(p.muted).strong());
        ui.add_space(4.0);
        let heads = markdown::outline(&self.doc().text);
        let cursor = self.selection(&ctx).1;
        let current = heads.iter().rposition(|h| h.2 <= cursor);
        egui::ScrollArea::vertical().id_salt(("outline", self.doc().id)).auto_shrink([false, false]).show(ui, |ui| {
            if heads.is_empty() {
                ui.label(RichText::new("Headings you write will appear here.").color(p.muted).italics());
            }
            for (i, (level, title, at)) in heads.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_space(((*level as f32) - 1.0) * 12.0);
                    let mut t = RichText::new(title.as_str()).size(if *level == 1 { 14.0 } else { 13.0 });
                    t = if Some(i) == current { t.color(p.accent).strong() } else { t.color(p.text) };
                    if *level == 1 {
                        t = t.strong();
                    }
                    let r = ui.add(egui::Button::new(t).frame(false).truncate());
                    if r.clicked() {
                        if self.mode != Mode::Reading {
                            self.set_cursor(&ctx, (*at, *at));
                        }
                        self.doc_mut().scroll_to = Some(*at);
                    }
                });
            }
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = self.palette();
        let doc = self.doc();
        let st = markdown::stats(&doc.text);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            let small = |s: String| RichText::new(s).size(12.0).color(p.muted);
            let state = if doc.dirty() { "Edited" } else { "Saved" };
            ui.label(RichText::new(doc.name()).size(12.0).color(p.text).strong());
            ui.label(small(state.to_string()));
            let now = ctx.input(|i| i.time);
            if let Some((m, until)) = &self.message {
                if now < *until {
                    ui.label(RichText::new(m.as_str()).size(12.0).color(p.accent));
                    ctx.request_repaint_after(std::time::Duration::from_millis(500));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mode = match self.mode {
                    Mode::Live => "Visual",
                    Mode::Source => "Markdown source",
                    Mode::Reading => "Reading",
                };
                ui.label(small(mode.to_string()));
                let mins = ((st.words as f32) / 230.0).ceil().max(1.0) as usize;
                ui.label(small(format!("{mins} min read")));
                ui.label(small(format!("{} characters", st.chars)));
                ui.label(small(format!("{} words", st.words)));
            });
        });
    }

    fn page(&mut self, ui: &mut egui::Ui) {
        // Ctrl + wheel scales the complete page, independently of text size.
        let over_page = ui.rect_contains_pointer(ui.max_rect());
        let zoom_delta: f32 = ui.input_mut(|i| {
            if !over_page { return 0.0; }
            // Windows sends Ctrl+wheel as a MouseWheel event with its own
            // modifier snapshot. Read it directly, before ScrollArea handles it.
            let mut delta = 0.0;
            for event in &i.raw.events {
                if let egui::Event::MouseWheel { delta: wheel, modifiers, .. } = event {
                    if modifiers.ctrl { delta += wheel.y; }
                }
            }
            if delta != 0.0 {
                i.smooth_scroll_delta = Vec2::ZERO;
                i.raw.events.retain(|event| !matches!(event,
                    egui::Event::MouseWheel { modifiers, .. } if modifiers.ctrl
                ));
            }
            delta
        });
        if zoom_delta != 0.0 {
            self.page_zoom = (self.page_zoom + zoom_delta.signum() * 0.05).clamp(0.5, 2.0);
        }
        let zoom = self.page_zoom;
        let ctx = ui.ctx().clone();
        let mut look = self.look();
        look.size *= zoom;
        look.unit *= zoom;
        let p = look.palette;
        let mode = self.mode;
        let show_line_numbers = self.show_line_numbers;
        let table_layout = self.table_layout;
        let min_table_font = self.min_table_font;
        let search = (self.find.open && !self.find.query.is_empty()).then(|| (self.find.query.clone(), self.find.opts));
        let anchor = self.find_anchor(&ctx);
        let page_margins = self.page_margins;
        let doc = &mut self.docs[self.active];
        let id = doc.editor_id();
        doc.ensure_pictures(&ctx);
        let sizes = doc.picture_sizes();
        let measure = |job: LayoutJob| ctx.fonts_mut(|f| f.layout_job(job)).size().x;
        let env = Env { measure: &measure, images: &sizes };
        let prev_cursor = doc.selection(&ctx).1;
        let text_before = doc.text.len();

        let viewport_h = ui.available_height();
        let viewport_w = ui.available_width();
        // Each tab keeps its own scroll position.
        let mut area = egui::ScrollArea::both().id_salt(("page-scroll", doc.id)).auto_shrink([false, false]);
        if std::mem::take(&mut doc.scroll_top) {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
                let avail = viewport_w;
                // At 100%, let the page use the full available editor width.
                // The user-controlled margins affect only the content inset.
                let page_w = (avail - 24.0).max(320.0) * zoom;
                let (margin_x, margin_top, margin_bottom) = match page_margins {
                    PageMargins::Reduced => (14.0, 20.0, 28.0),
                    PageMargins::Normal => (32.0, 44.0, 52.0),
                    PageMargins::Large => (56.0, 64.0, 76.0),
                };
                let pad_x = margin_x * zoom;
                let pad_top = margin_top * zoom;
                let pad_bottom = margin_bottom * zoom;
                let content_w = (page_w - 2.0 * pad_x).max(120.0 * zoom);
                let line_number_width = if mode == Mode::Reading || !show_line_numbers {
                    0.0
                } else {
                    let digits = doc.text.split('\n').count().to_string().len();
                    digits as f32 * look.size * 0.62 + 20.0 * zoom
                };
                let editor_wrap_width = (content_w - line_number_width).max(120.0 * zoom);
                let measure_cell = |value: &str, font: f32| {
                    let mut job = LayoutJob::default();
                    job.append(value, 0.0, egui::TextFormat::simple(FontId::new(font, fonts::family(look.face, false, false)), p.text));
                    ctx.fonts_mut(|f| f.layout_job(job)).size().x
                };
                let table_options = table::TableOptions {
                    max_lines: self.max_table_lines_enabled.then_some(self.max_table_lines),
                    min_font: self.min_table_font_enabled.then_some(self.min_table_font),
                };
                let table_blocks = if mode == Mode::Source {
                    Arc::new(Vec::new())
                } else {
                    doc.table_blocks(
                        mode,
                        editor_wrap_width,
                        zoom,
                        look.size,
                        (look.size * 1.55).round(),
                        look.face,
                        table_options,
                        &measure_cell,
                    )
                };
                let table_w = if mode == Mode::Source { style::table_width(&doc.text, &look, mode, &env, editor_wrap_width, table_layout, min_table_font) } else { table_blocks.iter().filter(|b| b.horizontal_overflow).map(|b| b.column_widths.iter().sum::<f32>() + 12.0 * b.column_widths.len().saturating_sub(1) as f32).fold(0.0, f32::max) };
                let render_content_w = content_w.max(table_w + line_number_width);
                let render_page_w = render_content_w + 2.0 * pad_x as f32;
                let side = ((avail - render_page_w) / 2.0).max(0.0);
                ui.add_space(24.0 * zoom);
                ui.horizontal(|ui| {
                    ui.add_space(side);
                    Frame::new()
                        .fill(p.page_bg)
                        .stroke(Stroke::new(1.0 * zoom, p.page_border))
                        .corner_radius(CornerRadius::same((10.0 * zoom).round() as u8))
                        .shadow(Shadow {
                            offset: [0, (4.0 * zoom).round() as i8],
                            blur: (18.0 * zoom).round() as u8,
                            spread: 0,
                            color: Color32::from_black_alpha(if p.dark { 60 } else { 18 }),
                        })
                        .inner_margin(Margin {
                            left: pad_x.round() as i8,
                            right: pad_x.round() as i8,
                            top: pad_top.round() as i8,
                            bottom: pad_bottom.round() as i8,
                        })
                        .show(ui, |ui| {
                            ui.set_width(render_content_w);
                            ui.set_min_height((viewport_h - 24.0 - margin_top - margin_bottom - 8.0).max(200.0) * zoom);
                            let back_slot = ui.painter().add(Shape::Noop);
                            let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                                let mut job = style::layout(buf.as_str(), &look, mode, editor_wrap_width, table_layout, min_table_font, &env);
                                if mode != Mode::Source { table::hide_table_text(&mut job, &table_blocks); }
                                job.wrap.max_width = render_content_w;
                                ui.ctx().fonts_mut(|f| f.layout_job(job))
                            };
                            let hint = RichText::new("Start writing…").color(p.muted).size(look.size);
                            let editor_width = (render_content_w - line_number_width).max(120.0);
                            // A horizontal layout defaults to vertical centering. Since the page
                            // fills at least the viewport height, that centers short documents
                            // halfway down the page. Min alignment keeps the editor at the top.
                            let output = ui
                                .with_layout(egui::Layout::left_to_right(egui::Align::Min), |ui| {
                                    if line_number_width > 0.0 {
                                        ui.add_space(line_number_width);
                                    }
                                    TextEdit::multiline(&mut doc.text)
                                        .id(id)
                                        .frame(Frame::NONE)
                                        .hint_text(hint)
                                        .desired_width(editor_width)
                                        .desired_rows(1)
                                        .lock_focus(true)
                                        .interactive(mode != Mode::Reading)
                                        .layouter(&mut layouter)
                                        .show(ui)
                                })
                                .inner;

                            doc.mask = if mode == Mode::Live { style::hidden_mask(&output.galley.job) } else { Vec::new() };

                            let lines = markdown::lines(&doc.text);
                            if line_number_width > 0.0 {
                                let x = output.galley_pos.x - 8.0;
                                for (index, line) in lines.iter().enumerate() {
                                    if mode != Mode::Source && line.kind == markdown::LineKind::Table && markdown::is_table_divider(&doc.text[line.range.clone()]) { continue; }
                                    let pos = output
                                        .galley
                                        .pos_from_cursor(CCursor::new(line.start_char))
                                        .translate(output.galley_pos.to_vec2());
                                    // Use the visual line's vertical centre, not its top edge.
                                    // Table rows have their own computed height, while headings
                                    // expose a taller cursor rectangle through the galley.
                                    let center_y = if mode != Mode::Source && line.kind == markdown::LineKind::Table {
                                        table_blocks
                                            .iter()
                                            .flat_map(|block| block.rows.iter())
                                            .find(|row| row.start_char == line.start_char)
                                            .map(|row| pos.min.y + row.geometry.height * 0.5)
                                            .unwrap_or((pos.min.y + pos.max.y) * 0.5)
                                    } else {
                                        (pos.min.y + pos.max.y) * 0.5
                                    };
                                    ui.painter().text(
                                        Pos2::new(x, center_y),
                                        Align2::RIGHT_CENTER,
                                        (index + 1).to_string(),
                                        FontId::monospace((look.size * 0.72).round()),
                                        p.muted,
                                    );
                                }
                            }
                            let decos = style::decorations(
                                &doc.text,
                                &lines,
                                &output.galley,
                                output.galley_pos,
                                render_content_w,
                                &look,
                                mode,
                                &sizes,
                                false,
                            );
                            let to_shape = |d: &Deco| -> Shape {
                                match d {
                                    Deco::Rect { rect, radius, fill } => Shape::rect_filled(*rect, CornerRadius::same(*radius as u8), *fill),
                                    Deco::RectStroke { rect, radius, width, color } => Shape::rect_stroke(
                                        *rect,
                                        CornerRadius::same(*radius as u8),
                                        Stroke::new(*width, *color),
                                        egui::StrokeKind::Inside,
                                    ),
                                    Deco::Line { points, width, color } => Shape::line(points.clone(), Stroke::new(*width, *color)),
                                    Deco::Circle { center, radius, fill, stroke } => {
                                        let mut v = Vec::new();
                                        if let Some(f) = fill {
                                            v.push(Shape::circle_filled(*center, *radius, *f));
                                        }
                                        if let Some((w, c)) = stroke {
                                            v.push(Shape::circle_stroke(*center, *radius, Stroke::new(*w, *c)));
                                        }
                                        Shape::Vec(v)
                                    }
                                    Deco::Image { rect, url } => match doc.pictures.get(url) {
                                        Some(Picture::Loaded { tex, .. }) => Shape::image(
                                            tex.id(),
                                            *rect,
                                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                            Color32::WHITE,
                                        ),
                                        _ => Shape::Noop,
                                    },
                                }
                            };
                            let mut back: Vec<Shape> = decos.back.iter().map(to_shape).collect();
                            // Search matches behind the text. The current one is
                            // also the selection, so it gets an outline on top.
                            let mut ring = Vec::new();
                            if let Some((query, opts)) = &search {
                                let sel = anchor;
                                let fill = Color32::from_rgba_unmultiplied(255, 205, 0, if p.dark { 60 } else { 90 });
                                let edge = Stroke::new(1.5, Color32::from_rgb(0xF0, 0x8C, 0x00));
                                for m in find::find_all(&doc.text, query, *opts).into_iter().take(5000) {
                                    for r in match_rects(&output.galley, output.galley_pos, m) {
                                        if m == sel {
                                            ring.push(Shape::rect_stroke(r.expand(1.0), CornerRadius::same(3), edge, egui::StrokeKind::Outside));
                                        } else {
                                            back.push(Shape::rect_filled(r, CornerRadius::same(2), fill));
                                        }
                                    }
                                }
                            }
                            ui.painter().set(back_slot, Shape::Vec(back));
                            ui.painter().add(Shape::Vec(ring));
                            for d in &decos.front {
                                ui.painter().add(to_shape(d));
                            }
                            let mut pending_table_edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
                            for (block_index, block) in table_blocks.iter().enumerate() {
                                let mut cell_look = look;
                                cell_look.size = block.font_size;
                                for (row_index, row) in block.rows.iter().enumerate() {
                                    let row_pos = output.galley.pos_from_cursor(CCursor::new(row.start_char)).translate(output.galley_pos.to_vec2());
                                    let mut x = output.galley_pos.x;
                                    for (cell_index, range) in row.cells.iter().enumerate() {
                                        let width = block.column_widths.get(cell_index).copied().unwrap_or(block.font_size * 4.0).max(24.0);
                                        let original = doc.text[range.clone()].to_owned();
                                        let visible_value = original.trim_start_matches(char::is_whitespace);
                                        let leading_prefix = &original[..original.len() - visible_value.len()];
                                        let leading_chars = leading_prefix.chars().count();
                                        let mut value = visible_value.to_owned();
                                        let cell_lines = row.geometry.cells.get(cell_index).map(|g| g.lines.len()).unwrap_or(1).max(1);
                                        let rect = Rect::from_min_size(Pos2::new(x, row_pos.min.y), Vec2::new(width, row.geometry.height));
                                        let editor_height = (cell_lines as f32 * block.font_size * 1.55).min(row.geometry.height);
                                        let editor_rect = Rect::from_min_size(
                                            Pos2::new(x, row_pos.min.y + (row.geometry.height - editor_height) * 0.5),
                                            Vec2::new(width, editor_height),
                                        );
                                        ui.painter().rect_stroke(rect, CornerRadius::same(2), Stroke::new(0.7, p.page_border), egui::StrokeKind::Inside);
                                        #[allow(deprecated)]
                                        let cell_id = Id::new(("table-cell", doc.id, block_index, row_index, cell_index));
                                        let mut cell_layouter = |cell_ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                                            let job = style::layout_table_cell(buf.as_str(), &cell_look, mode, width, row_index == 0);
                                            cell_ui.ctx().fonts_mut(|f| f.layout_job(job))
                                        };
                                        let previous_clip = ui.clip_rect();
                                        ui.set_clip_rect(previous_clip.intersect(rect));
                                        let response = ui.put(editor_rect, TextEdit::multiline(&mut value).id(cell_id).frame(Frame::NONE).margin(Margin::ZERO).desired_width(width).desired_rows(cell_lines).font(FontId::new(block.font_size, fonts::family(look.face, false, false))).interactive(mode != Mode::Reading).return_key(None).layouter(&mut cell_layouter));
                                        ui.set_clip_rect(previous_clip);
                                        if row.geometry.cells.get(cell_index).is_some_and(|cell| cell.clipped) && !response.has_focus() {
                                            ui.painter().text(rect.right_bottom() - Vec2::new(5.0, 3.0), Align2::RIGHT_BOTTOM, "…", FontId::proportional(block.font_size), p.muted);
                                        }
                                        let mask_job = style::layout_table_cell(&value, &cell_look, mode, width, row_index == 0);
                                        let cell_mask = style::hidden_mask(&mask_job);
                                        let global_char = edit::char_at(&doc.text, range.start);
                                        for (offset, hidden) in cell_mask.into_iter().enumerate() {
                                            if let Some(slot) = doc.mask.get_mut(global_char + leading_chars + offset) { *slot = hidden; }
                                        }
                                        if response.has_focus() {
                                            if let Some(state) = TextEdit::load_state(&ctx, cell_id) {
                                                if let Some(selection) = state.cursor.char_range() {
                                                    doc.select(&ctx, (global_char + leading_chars + selection.secondary.index.0, global_char + leading_chars + selection.primary.index.0));
                                                }
                                            }
                                        }
                                        if value != visible_value { pending_table_edits.push((range.clone(), format!("{leading_prefix}{value}"))); }
                                        x += width + 12.0;
                                    }
                                }
                            }

                            // Tick a to-do box when it is clicked.
                            let (click, command) =
                                ctx.input(|i| (if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None }, i.modifiers.command));
                            if let Some(pos) = click {
                                if let Some(h) = decos.hits.iter().find(|h| h.rect.contains(pos)) {
                                    edit::toggle_task(&mut doc.text, lines[h.line].start_char);
                                } else if (command || mode == Mode::Reading) && output.galley_pos.y <= pos.y {
                                    // Ctrl/⌘-click (or any click while reading) opens a link.
                                    let ci = output.galley.cursor_from_pos(pos - output.galley_pos).index.0;
                                    let b = edit::byte_at(&doc.text, ci);
                                    if let Some((_, _, _, url)) = markdown::link_at(&doc.text, b) {
                                        ctx.open_url(egui::OpenUrl::new_tab(url));
                                    }
                                }
                            }

                            if !pending_table_edits.is_empty() {
                                table::apply_cell_edits(&mut doc.text, pending_table_edits);
                                doc.mask.clear();
                            }
                            if let Some(ci) = doc.scroll_to.take() {
                                let r = output
                                    .galley
                                    .pos_from_cursor(CCursor::new(ci))
                                    .translate(output.galley_pos.to_vec2());
                                ui.scroll_to_rect(r.expand2(Vec2::new(0.0, 24.0)), Some(Align::Min));
                            }
                            if let Some(ci) = doc.reveal.take() {
                                let r = output
                                    .galley
                                    .pos_from_cursor(CCursor::new(ci))
                                    .translate(output.galley_pos.to_vec2());
                                ui.scroll_to_rect(r.expand2(Vec2::new(0.0, 60.0)), None);
                            }
                        });
                });
                ui.add_space(24.0 * zoom);
            });

        if mode == Mode::Live && ctx.memory(|m| m.has_focus(id)) {
            let changed = doc.text.len() != text_before;
            if changed {
                let c = doc.selection(&ctx).1;
                if let Some(n) = edit::cleanup_empty(&mut doc.text, c) {
                    doc.set_cursor(&ctx, (n, n));
                    doc.mask.clear();
                }
            }
            doc.fix_cursor(&ctx, prev_cursor, changed);
        }
    }

    fn pending_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending else { return };
        let name = self.doc().name();
        let mut choice = None;
        egui::Modal::new(Id::unique("save-changes")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading(format!("Save changes to “{name}”?"));
            ui.add_space(4.0);
            ui.label("Your changes will be lost if you don't save them.");
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(0);
                }
                if ui.button("Don't Save").clicked() {
                    choice = Some(1);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    choice = Some(2);
                }
            });
        });
        match choice {
            Some(0) => {
                self.pending = None;
                if self.save(ctx, false) {
                    self.request(ctx, action);
                } else {
                    self.cancel_pending();
                }
            }
            Some(1) => {
                self.pending = None;
                match action {
                    Pending::Close(_) => {
                        let i = self.active;
                        self.close_tab(ctx, i);
                    }
                    Pending::Quit => {
                        self.doc_mut().discard = true;
                        self.request(ctx, action);
                    }
                }
            }
            Some(_) => self.cancel_pending(),
            None => {}
        }
    }

    fn find_bar(&mut self, ui: &mut egui::Ui) {
        enum Act {
            Next,
            Prev,
            Typed,
            ReplaceOne,
            ReplaceAll,
            Close,
        }
        let ctx = ui.ctx().clone();
        let p = self.palette();
        let ms = self.matches();
        let sel = self.find_anchor(&ctx);
        let current = ms.iter().position(|m| *m == sel);
        let (qid, rid) = (Id::unique(FIND_ID), Id::unique(REPLACE_ID));
        if std::mem::take(&mut self.find.focus_query) {
            let mut st = TextEdit::load_state(&ctx, qid).unwrap_or_default();
            let n = self.find.query.chars().count();
            st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(n))));
            TextEdit::store_state(&ctx, qid, st);
            ctx.memory_mut(|m| m.request_focus(qid));
        }
        let shift = ui.input(|i| i.modifiers.shift);
        let enter = |ui: &egui::Ui| ui.input(|i| i.key_pressed(Key::Enter));
        let toggle = |ui: &mut egui::Ui, on: &mut bool, label: RichText, tip: &str| -> bool {
            let clicked = ui
                .add(egui::Button::new(label).selected(*on).min_size(Vec2::new(28.0, 24.0)))
                .on_hover_text(tip)
                .clicked();
            if clicked {
                *on = !*on;
            }
            clicked
        };
        let small = |label: &str| egui::Button::new(label.to_string()).min_size(Vec2::new(28.0, 24.0));
        let mut act = None;

        Frame::new()
            .fill(p.page_bg)
            .stroke(Stroke::new(1.0, p.page_border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // A chevron that shows or hides the replace row.
                    let (rect, r) = ui.allocate_exact_size(Vec2::new(20.0, 24.0), Sense::click());
                    let c = rect.center();
                    let pts = if self.find.show_replace {
                        vec![c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0), c + Vec2::new(4.0, -2.0)]
                    } else {
                        vec![c + Vec2::new(-2.0, -4.0), c + Vec2::new(2.0, 0.0), c + Vec2::new(-2.0, 4.0)]
                    };
                    let col = if r.hovered() { p.text } else { p.muted };
                    ui.painter().add(Shape::line(pts, Stroke::new(1.5, col)));
                    if r.on_hover_text(if cfg!(target_os = "macos") { "Replace  (⌘⌥F)" } else { "Replace  (Ctrl H)" }).clicked() {
                        self.find.show_replace = !self.find.show_replace;
                    }

                    let r = ui.add(TextEdit::singleline(&mut self.find.query).id(qid).desired_width(240.0).hint_text("Find"));
                    if r.changed() {
                        act = Some(Act::Typed);
                    }
                    if r.lost_focus() && enter(ui) {
                        act = Some(if shift { Act::Prev } else { Act::Next });
                        ctx.memory_mut(|m| m.request_focus(qid));
                    }
                    if toggle(ui, &mut self.find.opts.match_case, RichText::new("Aa"), "Match case") {
                        act = Some(Act::Typed);
                    }
                    if toggle(ui, &mut self.find.opts.whole_word, RichText::new("ab").underline(), "Whole words only") {
                        act = Some(Act::Typed);
                    }
                    let count = if self.find.query.is_empty() {
                        String::new()
                    } else if ms.is_empty() {
                        "No results".into()
                    } else if let Some(i) = current {
                        format!("{} of {}", i + 1, ms.len())
                    } else {
                        format!("{} found", ms.len())
                    };
                    ui.add_sized([78.0, 20.0], egui::Label::new(RichText::new(count).size(12.0).color(p.muted)));
                    let any = !ms.is_empty();
                    if ui.add_enabled(any, small("↑")).on_hover_text("Previous match  (Shift+Enter, Shift+F3)").clicked() {
                        act = Some(Act::Prev);
                    }
                    if ui.add_enabled(any, small("↓")).on_hover_text("Next match  (Enter, F3)").clicked() {
                        act = Some(Act::Next);
                    }
                    if ui.add(small("×").frame(false)).on_hover_text("Close  (Esc)").clicked() {
                        act = Some(Act::Close);
                    }
                });
                if self.find.show_replace {
                    ui.horizontal(|ui| {
                        ui.add_space(26.0);
                        let r = ui.add(
                            TextEdit::singleline(&mut self.find.replace)
                                .id(rid)
                                .desired_width(240.0)
                                .hint_text("Replace with"),
                        );
                        if r.lost_focus() && enter(ui) {
                            act = Some(Act::ReplaceOne);
                            ctx.memory_mut(|m| m.request_focus(rid));
                        }
                        let any = !ms.is_empty();
                        if ui
                            .add_enabled(any, egui::Button::new("Replace"))
                            .on_hover_text("Replace this match and go to the next  (Enter)")
                            .clicked()
                        {
                            act = Some(Act::ReplaceOne);
                        }
                        if ui.add_enabled(any, egui::Button::new("Replace all")).clicked() {
                            act = Some(Act::ReplaceAll);
                        }
                    });
                }
            });
        if self.pending.is_none() && self.link.is_none() && ui.input(|i| i.key_pressed(Key::Escape)) {
            act = Some(Act::Close);
        }
        match act {
            Some(Act::Next) => self.find_step(&ctx, false),
            Some(Act::Prev) => self.find_step(&ctx, true),
            Some(Act::Typed) => self.find_as_you_type(&ctx),
            Some(Act::ReplaceOne) => self.replace_one(&ctx),
            Some(Act::ReplaceAll) => self.replace_all(&ctx),
            Some(Act::Close) => self.close_find(&ctx),
            None => {}
        }
    }

    fn cancel_pending(&mut self) {
        self.pending = None;
        for d in &mut self.docs {
            d.discard = false;
        }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = self.palette();
        let hover_fill = ui.visuals().widgets.hovered.weak_bg_fill;
        let close_fill = ui.visuals().widgets.hovered.bg_fill;
        let scroll_active = std::mem::take(&mut self.tab_scroll);
        let mut activate = None;
        let mut close = None;
        let mut new = false;
        egui::ScrollArea::horizontal().id_salt("tabs").auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (i, d) in self.docs.iter().enumerate() {
                    let on = i == self.active;
                    let color = if on { p.text } else { p.muted };
                    let title = if d.dirty() { format!("● {}", d.name()) } else { d.name() };
                    let mut job = LayoutJob::simple_singleline(title, FontId::proportional(13.0), color);
                    job.wrap = egui::text::TextWrapping::truncate_at_width(200.0);
                    let galley = ctx.fonts_mut(|f| f.layout_job(job));
                    let close_size = 18.0;
                    let size = Vec2::new(12.0 + galley.size().x + 6.0 + close_size + 6.0, 28.0);
                    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                    // Registered after the tab, so it sits on top and gets the click.
                    let close_rect = Rect::from_center_size(
                        Pos2::new(rect.right() - 6.0 - close_size / 2.0, rect.center().y),
                        Vec2::splat(close_size),
                    );
                    let close_resp = ui.interact(close_rect, Id::unique(("tab-close", d.id)), Sense::click());
                    let near = resp.contains_pointer();

                    let painter = ui.painter();
                    if on {
                        painter.rect(rect, CornerRadius::same(6), p.page_bg, Stroke::new(1.0, p.page_border), egui::StrokeKind::Inside);
                        painter.line_segment(
                            [rect.left_bottom() + Vec2::new(8.0, -1.5), rect.right_bottom() + Vec2::new(-8.0, -1.5)],
                            Stroke::new(2.0, p.accent),
                        );
                    } else if near {
                        painter.rect_filled(rect, CornerRadius::same(6), hover_fill);
                    }
                    painter.galley(Pos2::new(rect.left() + 12.0, rect.center().y - galley.size().y / 2.0), galley, color);
                    if on || near {
                        if close_resp.hovered() {
                            painter.circle_filled(close_rect.center(), close_size / 2.0, close_fill);
                        }
                        painter.text(close_rect.center(), Align2::CENTER_CENTER, "×", FontId::proportional(15.0), color);
                    }

                    let tip = d.path.as_ref().map(|q| q.to_string_lossy().to_string()).unwrap_or_else(|| "Not saved yet".into());
                    let resp = resp.on_hover_text(tip);
                    if close_resp.on_hover_text("Close  (Ctrl/⌘ W)").clicked() || resp.middle_clicked() {
                        close = Some(d.id);
                    } else if resp.clicked() {
                        activate = Some(i);
                    }
                    if on && scroll_active {
                        resp.scroll_to_me(None);
                    }
                }
                let plus = egui::Button::new(RichText::new("+").size(17.0).color(p.muted)).frame(false).min_size(Vec2::new(28.0, 28.0));
                if ui.add(plus).on_hover_text("New tab  (Ctrl/⌘ N)").clicked() {
                    new = true;
                }
            });
        });
        if let Some(i) = activate {
            self.switch_tab(&ctx, i);
        }
        if let Some(id) = close {
            self.request(&ctx, Pending::Close(id));
        }
        if new {
            self.new_tab(&ctx);
        }
    }
}

/// Screen rectangles covering the characters `a..b` of a laid-out page.
fn match_rects(galley: &egui::Galley, origin: Pos2, (a, b): (usize, usize)) -> Vec<Rect> {
    let at = |i: usize| galley.pos_from_cursor(CCursor::new(i)).translate(origin.to_vec2());
    let same_row = |x: &Rect, y: &Rect| (x.min.y - y.min.y).abs() < 0.5;
    let (s, e) = (at(a), at(b));
    if same_row(&s, &e) {
        return vec![Rect::from_min_max(s.min, e.max)];
    }
    // Wrapped over more than one line: one box per character.
    (a..b)
        .filter_map(|i| {
            let (x, y) = (at(i), at(i + 1));
            (same_row(&x, &y) && y.min.x > x.min.x).then(|| Rect::from_min_max(x.min, y.max))
        })
        .collect()
}

impl eframe::App for EditorApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.screenshot_tick(&ctx);
        self.apply_visuals(&ctx);

        if let Some(out) = self.export_pdf.take() {
            self.export_pdf(&ctx, Some(out));
            self.allow_close = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }

        if self.first_frame {
            self.first_frame = false;
            let end = self.doc().text.chars().count();
            if self.shot.is_none() {
                self.set_cursor(&ctx, (end, end));
            }
            if self.find.open {
                self.find_as_you_type(&ctx);
            }
        }

        // Closing with unsaved changes asks first, one document at a time.
        if ctx.input(|i| i.viewport().close_requested())
            && !self.allow_close
            && self.shot.is_none()
            && self.docs.iter().any(|d| d.dirty())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            if self.pending.is_none() {
                self.request(&ctx, Pending::Quit);
            }
        }

        // Files dropped on the window open, each in its own tab.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| {
                    let p = f.path();
                    (!p.as_os_str().is_empty()).then(|| p.to_path_buf())
                })
                .collect()
        });
        if self.pending.is_none() {
            for p in dropped {
                self.do_open(&ctx, Some(p));
            }
            // Documents opened from Finder (they wait while a dialog is open).
            #[cfg(target_os = "macos")]
            for p in crate::macopen::take() {
                self.do_open(&ctx, Some(p));
            }
            if self.link.is_none() {
                let requests: Vec<_> = self.instance.as_ref().map(|instance| instance.take_requests().collect()).unwrap_or_default();
                for request in requests {
                    match request {
                        crate::instance::Request::Activate => ctx.send_viewport_cmd(ViewportCommand::Focus),
                        crate::instance::Request::Open(path) => {
                            ctx.send_viewport_cmd(ViewportCommand::Focus);
                            self.do_open(&ctx, Some(path));
                        }
                    }
                }
            }
        }

        // Menu choices wait while a dialog is open, like the shortcuts.
        #[cfg(target_os = "macos")]
        for cmd in std::mem::take(&mut self.menu_queue) {
            if self.pending.is_none() && self.link.is_none() {
                self.menu_command(&ctx, cmd);
            }
        }

        if self.pending.is_none() && self.link.is_none() {
            self.shortcuts(&ctx);
        }
        self.update_title(&ctx);

        let p = self.palette();
        let bar_fill = ctx.global_style().visuals.panel_fill;
        egui::Panel::top("top")
            .frame(Frame::new().fill(bar_fill).inner_margin(Margin::symmetric(10, 6)).stroke(Stroke::new(1.0, p.page_border)))
            .show(ui, |ui| {
                #[cfg(not(target_os = "macos"))]
                {
                    self.menu_bar(ui);
                    ui.add_space(2.0);
                }
                self.toolbar(ui);
            });
        egui::Panel::bottom("status")
            .frame(Frame::new().fill(bar_fill).inner_margin(Margin::symmetric(12, 5)).stroke(Stroke::new(1.0, p.page_border)))
            .show(ui, |ui| self.status_bar(ui));
        if self.show_outline {
            egui::Panel::left("outline")
                .default_size(220.0)
                .min_size(140.0)
                .frame(Frame::new().fill(bar_fill).inner_margin(Margin::symmetric(14, 6)).stroke(Stroke::new(1.0, p.page_border)))
                .show(ui, |ui| self.outline(ui));
        }
        egui::Panel::top("tabs")
            .frame(Frame::new().fill(p.window_bg).inner_margin(Margin {
                left: 10,
                right: 10,
                top: 6,
                bottom: 0,
            }))
            .show(ui, |ui| self.tab_bar(ui));
        if self.find.open {
            egui::Panel::top("find")
                .show_separator_line(false)
                .frame(Frame::new().fill(p.window_bg).inner_margin(Margin {
                    left: 10,
                    right: 10,
                    top: 6,
                    bottom: 0,
                }))
                .show(ui, |ui| self.find_bar(ui));
        }
        egui::CentralPanel::no_frame()
            .frame(Frame::new().fill(p.window_bg))
            .show(ui, |ui| self.page(ui));

        self.pending_dialog(&ctx);
        self.link_dialog(&ctx);

        // Record this frame's changes for undo.
        let time = ctx.input(|i| i.time);
        let sel = self.selection(&ctx);
        let doc = self.doc_mut();
        doc.history.observe(&doc.text, sel, time);

        self.persist_settings();

        #[cfg(target_os = "macos")]
        self.mac_menu.sync(&crate::macmenu::State {
            mode: self.mode,
            outline: self.show_outline,
            dark: self.dark,
            line_numbers: self.show_line_numbers,
            max_table_lines_enabled: self.max_table_lines_enabled,
            max_table_lines: self.max_table_lines.clamp(1, 12) as u8,
            min_table_font_enabled: self.min_table_font_enabled,
            min_table_font: self.min_table_font.round().clamp(6.0, 14.0) as u8,
            face: self.face,
            recent: &self.recent,
            can_undo: self.doc().history.can_undo(),
            can_redo: self.doc().history.can_redo(),
        });
    }

    /// Mac menu choices that edit text become the same events the keys would
    /// have made, so they reach whichever text box has the keyboard (the menu
    /// takes those keys before the window sees them).
    #[cfg(target_os = "macos")]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        use crate::macmenu::Command as C;
        let cmd_key = |key: Key, shift: bool| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                mac_cmd: true,
                command: true,
                shift,
                ..Default::default()
            },
        };
        for cmd in self.mac_menu.poll() {
            match cmd {
                C::Undo => raw.events.push(cmd_key(Key::Z, false)),
                C::Redo => raw.events.push(cmd_key(Key::Z, true)),
                C::SelectAll => raw.events.push(cmd_key(Key::A, false)),
                C::Cut => raw.events.push(egui::Event::Cut),
                C::Copy => raw.events.push(egui::Event::Copy),
                C::Paste => {
                    if let Some(text) = arboard::Clipboard::new().ok().and_then(|mut c| c.get_text().ok()) {
                        raw.events.push(egui::Event::Paste(text));
                    }
                }
                other => self.menu_queue.push(other),
            }
        }
    }
}

#[cfg(test)]
mod table_cache_tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn table_geometry_is_reused_until_layout_changes() {
        let mut doc = Doc::new(
            1,
            "| A | B |\n|---|---|\n| alpha | beta |".into(),
            None,
        );
        let calls = Cell::new(0);
        let measure = |value: &str, _font: f32| {
            calls.set(calls.get() + 1);
            value.chars().count() as f32 * 7.0
        };
        let options = table::TableOptions::default();
        let first = doc.table_blocks(Mode::Live, 300.0, 1.0, 12.0, 18.0, Face::Sans, options, &measure);
        assert_eq!(first.len(), 1);
        let measured = calls.get();
        assert!(measured > 0);

        let second = doc.table_blocks(Mode::Live, 300.0, 1.0, 12.0, 18.0, Face::Sans, options, &measure);
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(calls.get(), measured);

        // A view change invalidates the cached geometry even if every other
        // layout input is identical.
        let reading = doc.table_blocks(Mode::Reading, 300.0, 1.0, 12.0, 18.0, Face::Sans, options, &measure);
        assert!(!Arc::ptr_eq(&first, &reading));
        let after_mode_change = calls.get();
        assert!(after_mode_change > measured);

        let back_to_live = doc.table_blocks(Mode::Live, 300.0, 1.0, 12.0, 18.0, Face::Sans, options, &measure);
        assert!(!Arc::ptr_eq(&reading, &back_to_live));
        assert!(calls.get() > after_mode_change);

        let resized = doc.table_blocks(Mode::Live, 301.0, 1.0, 12.0, 18.0, Face::Sans, options, &measure);
        assert!(!Arc::ptr_eq(&back_to_live, &resized));
        let after_resize = calls.get();

        let zoomed = doc.table_blocks(Mode::Live, 301.0, 1.1, 13.2, 19.8, Face::Sans, options, &measure);
        assert!(!Arc::ptr_eq(&resized, &zoomed));
        assert!(calls.get() > after_resize);
    }
}
