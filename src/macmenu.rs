//! The menu bar on a Mac. As in other Mac apps, the menus live in the bar at
//! the top of the screen rather than inside the window. Other systems keep
//! the menus drawn in the window (see `EditorApp::menu_bar`).
//!
//! Choosing an item sends a [`Command`] to the app. Items with shortcuts take
//! those keys before the window sees them, so each key does its job once.

use crate::edit::Block;
use crate::fonts::Face;
use crate::settings::PageMargins;
use crate::style::Mode;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{AboutMetadata, CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

#[derive(Clone, PartialEq)]
pub enum Command {
    NewTab,
    Open,
    OpenRecent(PathBuf),
    ClearRecent,
    CloseTab,
    Save,
    SaveAs,
    Autosave,
    ExportPdf,
    ExportHtml,
    Quit,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    Find,
    Replace,
    FindNext,
    FindPrevious,
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    Block(Block),
    Picture,
    Table,
    TableRow,
    TableColumn,
    DeleteTableRow,
    DeleteTableColumn,
    CodeBlock,
    Divider,
    View(Mode),
    Outline,
    Dark,
    LineNumbers,
    MaxTableLinesEnabled,
    MaxTableLines(u8),
    MinTableFontEnabled,
    MinTableFont(u8),
    Font(Face),
    Margins(PageMargins),
    Bigger,
    Smaller,
    NextTab,
    PreviousTab,
}

/// What the menus show ticks for.
pub struct State<'a> {
    pub mode: Mode,
    pub outline: bool,
    pub dark: bool,
    pub line_numbers: bool,
    pub autosave: bool,
    pub margins: PageMargins,
    pub max_table_lines_enabled: bool,
    pub max_table_lines: u8,
    pub min_table_font_enabled: bool,
    pub min_table_font: u8,
    pub face: Face,
    pub recent: &'a [PathBuf],
    pub can_undo: bool,
    pub can_redo: bool,
}

const CMD: Modifiers = Modifiers::SUPER;
const SHIFT: Modifiers = Modifiers::SHIFT;
const ALT: Modifiers = Modifiers::ALT;

fn key(mods: Modifiers, code: Code) -> Option<Accelerator> {
    Some(Accelerator::new(Some(mods), code))
}

/// Builds items and remembers which command each one stands for.
#[derive(Default)]
struct Items {
    commands: HashMap<MenuId, Command>,
}

impl Items {
    fn item(&mut self, text: &str, accel: Option<Accelerator>, cmd: Command) -> MenuItem {
        let item = MenuItem::new(text, true, accel);
        self.commands.insert(item.id().clone(), cmd);
        item
    }

    fn check(&mut self, text: &str, accel: Option<Accelerator>, cmd: Command) -> CheckMenuItem {
        let item = CheckMenuItem::new(text, true, false, accel);
        self.commands.insert(item.id().clone(), cmd);
        item
    }
}

pub struct MacMenu {
    _bar: Menu,
    commands: HashMap<MenuId, Command>,
    events: Receiver<MenuId>,
    views: Vec<(Mode, CheckMenuItem)>,
    fonts: Vec<(Face, CheckMenuItem)>,
    outline: CheckMenuItem,
    dark: CheckMenuItem,
    line_numbers: CheckMenuItem,
    autosave: CheckMenuItem,
    margins: Vec<(PageMargins, CheckMenuItem)>,
    max_table_lines_enabled: CheckMenuItem,
    max_table_lines: Vec<(u8, CheckMenuItem)>,
    min_table_font_enabled: CheckMenuItem,
    min_table_fonts: Vec<(u8, CheckMenuItem)>,
    undo: MenuItem,
    redo: MenuItem,
    recent_menu: Submenu,
    /// The list the Open Recent menu was last built from.
    recent_shown: Option<Vec<PathBuf>>,
    recent_ids: Vec<MenuId>,
}

impl MacMenu {
    /// Build the menus and put them in the bar at the top of the screen.
    pub fn install(ctx: &eframe::egui::Context) -> Self {
        let mut it = Items::default();
        let sep = PredefinedMenuItem::separator;
        let bar = Menu::new();

        // The application menu (macOS titles it with the app's name).
        let about = AboutMetadata {
            name: Some("Markdown Writer".into()),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            comments: Some("A Markdown editor that works like a word processor.".into()),
            license: Some("MIT License".into()),
            ..Default::default()
        };
        let app = Submenu::new("Markdown Writer", true);
        let quit = it.item("Quit Markdown Writer", key(CMD, Code::KeyQ), Command::Quit);
        app.append_items(&[
            &PredefinedMenuItem::about(Some("About Markdown Writer"), Some(about)),
            &sep(),
            &PredefinedMenuItem::services(None),
            &sep(),
            &PredefinedMenuItem::hide(Some("Hide Markdown Writer")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &sep(),
            &quit,
        ])
        .ok();

        let recent_menu = Submenu::new("Open Recent", true);
        let autosave = it.check("Save Automatically", None, Command::Autosave);
        let file = Submenu::new("File", true);
        file.append_items(&[
            &it.item("New Tab", key(CMD, Code::KeyN), Command::NewTab),
            &it.item("Open…", key(CMD, Code::KeyO), Command::Open),
            &recent_menu,
            &sep(),
            &it.item("Close Tab", key(CMD, Code::KeyW), Command::CloseTab),
            &it.item("Save", key(CMD, Code::KeyS), Command::Save),
            &it.item("Save As…", key(CMD | SHIFT, Code::KeyS), Command::SaveAs),
            &autosave,
            &sep(),
            &it.item("Export as PDF…", key(CMD, Code::KeyP), Command::ExportPdf),
            &it.item("Export as Web Page…", None, Command::ExportHtml),
        ])
        .ok();

        let edit = Submenu::new("Edit", true);
        let undo = it.item("Undo", key(CMD, Code::KeyZ), Command::Undo);
        let redo = it.item("Redo", key(CMD | SHIFT, Code::KeyZ), Command::Redo);
        let find = Submenu::new("Find", true);
        find.append_items(&[
            &it.item("Find…", key(CMD, Code::KeyF), Command::Find),
            &it.item("Find and Replace…", key(CMD | ALT, Code::KeyF), Command::Replace),
            &it.item("Find Next", key(CMD, Code::KeyG), Command::FindNext),
            &it.item("Find Previous", key(CMD | SHIFT, Code::KeyG), Command::FindPrevious),
        ])
        .ok();
        edit.append_items(&[
            &undo,
            &redo,
            &sep(),
            &it.item("Cut", key(CMD, Code::KeyX), Command::Cut),
            &it.item("Copy", key(CMD, Code::KeyC), Command::Copy),
            &it.item("Paste", key(CMD, Code::KeyV), Command::Paste),
            &it.item("Select All", key(CMD, Code::KeyA), Command::SelectAll),
            &sep(),
            &find,
        ])
        .ok();

        let format = Submenu::new("Format", true);
        let headings = [Code::Digit1, Code::Digit2, Code::Digit3, Code::Digit4]
            .into_iter()
            .zip(1u8..)
            .map(|(code, n)| it.item(&format!("Heading {n}"), key(CMD, code), Command::Block(Block::Heading(n))))
            .collect::<Vec<_>>();
        format
            .append_items(&[
                &it.item("Bold", key(CMD, Code::KeyB), Command::Bold),
                &it.item("Italic", key(CMD, Code::KeyI), Command::Italic),
                &it.item("Strikethrough", key(CMD | SHIFT, Code::KeyX), Command::Strike),
                &it.item("Inline Code", key(CMD, Code::KeyE), Command::Code),
                &it.item("Link…", key(CMD, Code::KeyK), Command::Link),
                &sep(),
            ])
            .ok();
        for h in &headings {
            format.append(h).ok();
        }
        format
            .append_items(&[
                &it.item("Normal Text", key(CMD, Code::Digit0), Command::Block(Block::Paragraph)),
                &sep(),
                &it.item("Bulleted List", key(CMD | SHIFT, Code::Digit8), Command::Block(Block::Bullet)),
                &it.item("Numbered List", key(CMD | SHIFT, Code::Digit7), Command::Block(Block::Numbered)),
                &it.item("To-do List", None, Command::Block(Block::Task)),
                &it.item("Quote", None, Command::Block(Block::Quote)),
            ])
            .ok();

        let insert = Submenu::new("Insert", true);
        insert
            .append_items(&[
                &it.item("Picture…", None, Command::Picture),
                &it.item("Table", None, Command::Table),
                &it.item("Table Row", None, Command::TableRow),
                &it.item("Table Column", None, Command::TableColumn),
                &it.item("Delete Table Row", None, Command::DeleteTableRow),
                &it.item("Delete Table Column", None, Command::DeleteTableColumn),
                &sep(),
                &it.item("Code Block", None, Command::CodeBlock),
                &it.item("Divider Line", None, Command::Divider),
            ])
            .ok();

        let view = Submenu::new("View", true);
        let views = vec![
            (Mode::Live, it.check("Visual", None, Command::View(Mode::Live))),
            (Mode::Source, it.check("Markdown Source", None, Command::View(Mode::Source))),
            (Mode::Reading, it.check("Reading", None, Command::View(Mode::Reading))),
        ];
        let fonts = vec![
            (Face::Sans, it.check("Sans-serif Font", None, Command::Font(Face::Sans))),
            (Face::Serif, it.check("Serif Font", None, Command::Font(Face::Serif))),
        ];
        let outline = it.check("Show Outline", None, Command::Outline);
        let dark = it.check("Dark Theme", None, Command::Dark);
        let line_numbers = it.check("Show Line Numbers", None, Command::LineNumbers);
        let margins = [(PageMargins::Reduced, "Reduced"), (PageMargins::Normal, "Normal"), (PageMargins::Large, "Large")]
            .map(|(m, label)| (m, it.check(label, None, Command::Margins(m))))
            .to_vec();
        let margins_menu = Submenu::new("Page Margins", true);
        for (_, item) in &margins {
            margins_menu.append(item).ok();
        }
        let tables = Submenu::new("Table Layout", true);
        let max_table_lines_enabled = it.check("Limit Maximum Lines", None, Command::MaxTableLinesEnabled);
        let max_table_lines = (1u8..=12).map(|n| (n, it.check(&format!("Maximum Lines: {n}"), None, Command::MaxTableLines(n)))).collect::<Vec<_>>();
        let min_table_font_enabled = it.check("Minimum Font", None, Command::MinTableFontEnabled);
        let min_table_fonts = (6u8..=14).map(|n| (n, it.check(&format!("Minimum Font: {n} pt"), None, Command::MinTableFont(n)))).collect::<Vec<_>>();
        tables.append(&max_table_lines_enabled).ok();
        for (_, item) in &max_table_lines { tables.append(item).ok(); }
        tables.append(&sep()).ok();
        tables.append(&min_table_font_enabled).ok();
        for (_, item) in &min_table_fonts { tables.append(item).ok(); }
        for (_, v) in &views {
            view.append(v).ok();
        }
        view.append_items(&[&sep(), &outline, &dark, &line_numbers, &margins_menu, &tables, &sep()]).ok();
        for (_, f) in &fonts {
            view.append(f).ok();
        }
        view.append_items(&[
            &it.item("Bigger Text", key(CMD, Code::Equal), Command::Bigger),
            &it.item("Smaller Text", key(CMD, Code::Minus), Command::Smaller),
            &sep(),
            &PredefinedMenuItem::fullscreen(Some("Enter Full Screen")),
        ])
        .ok();

        let window = Submenu::new("Window", true);
        window
            .append_items(&[
                &PredefinedMenuItem::minimize(None),
                &PredefinedMenuItem::maximize(Some("Zoom")),
                &sep(),
                &it.item("Show Previous Tab", key(CMD | SHIFT, Code::BracketLeft), Command::PreviousTab),
                &it.item("Show Next Tab", key(CMD | SHIFT, Code::BracketRight), Command::NextTab),
                &sep(),
                &PredefinedMenuItem::bring_all_to_front(None),
            ])
            .ok();

        bar.append_items(&[&app, &file, &edit, &format, &insert, &view, &window]).ok();
        bar.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();

        // Menu clicks arrive outside egui's own events: pass them on and wake
        // the app so it handles them straight away.
        let (tx, events) = channel();
        let wake = ctx.clone();
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let _ = tx.send(e.id);
            wake.request_repaint();
        }));

        Self {
            _bar: bar,
            commands: it.commands,
            events,
            views,
            fonts,
            outline,
            dark,
            line_numbers,
            autosave,
            margins,
            max_table_lines_enabled,
            max_table_lines,
            min_table_font_enabled,
            min_table_fonts,
            undo,
            redo,
            recent_menu,
            recent_shown: None,
            recent_ids: Vec::new(),
        }
    }

    /// The commands chosen since last time.
    pub fn poll(&self) -> Vec<Command> {
        self.events.try_iter().filter_map(|id| self.commands.get(&id).cloned()).collect()
    }

    /// Bring the ticks and the Open Recent list up to date.
    pub fn sync(&mut self, s: &State) {
        let tick = |item: &CheckMenuItem, on: bool| {
            if item.is_checked() != on {
                item.set_checked(on);
            }
        };
        for (m, item) in &self.views {
            tick(item, *m == s.mode);
        }
        for (f, item) in &self.fonts {
            tick(item, *f == s.face);
        }
        tick(&self.outline, s.outline);
        tick(&self.dark, s.dark);
        tick(&self.line_numbers, s.line_numbers);
        tick(&self.autosave, s.autosave);
        for (m, item) in &self.margins {
            tick(item, *m == s.margins);
        }
        tick(&self.max_table_lines_enabled, s.max_table_lines_enabled);
        for (size, item) in &self.max_table_lines { tick(item, *size == s.max_table_lines); }
        tick(&self.min_table_font_enabled, s.min_table_font_enabled);
        for (size, item) in &self.min_table_fonts { tick(item, *size == s.min_table_font); }
        // A greyed-out item leaves its key to the window, so undo still works
        // in the find box when the document has nothing to undo.
        if self.undo.is_enabled() != s.can_undo {
            self.undo.set_enabled(s.can_undo);
        }
        if self.redo.is_enabled() != s.can_redo {
            self.redo.set_enabled(s.can_redo);
        }

        if self.recent_shown.as_deref() != Some(s.recent) {
            self.rebuild_recent(s.recent);
        }
    }

    fn rebuild_recent(&mut self, list: &[PathBuf]) {
        while self.recent_menu.remove_at(0).is_some() {}
        for id in self.recent_ids.drain(..) {
            self.commands.remove(&id);
        }
        let mut it = Items::default();
        if list.is_empty() {
            self.recent_menu.append(&MenuItem::new("No Recent Documents", false, None)).ok();
        }
        for p in list {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let folder = p
                .parent()
                .and_then(|d| d.file_name())
                .map(|n| format!(" — {}", n.to_string_lossy()))
                .unwrap_or_default();
            self.recent_menu.append(&it.item(&format!("{name}{folder}"), None, Command::OpenRecent(p.clone()))).ok();
        }
        if !list.is_empty() {
            self.recent_menu.append(&PredefinedMenuItem::separator()).ok();
            self.recent_menu.append(&it.item("Clear Menu", None, Command::ClearRecent)).ok();
        }
        self.recent_ids = it.commands.keys().cloned().collect();
        self.commands.extend(it.commands);
        self.recent_shown = Some(list.to_vec());
    }
}
