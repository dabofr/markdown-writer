//! Drives the whole app without a window: real events in, document text out.

use super::*;
use eframe::egui::{Event, RawInput};

struct Rig {
    ctx: egui::Context,
    app: EditorApp,
    time: f64,
    focused: bool,
}

impl Rig {
    fn new(text: &str, mode: Mode) -> Self {
        let ctx = egui::Context::default();
        let mut app = EditorApp::with_context(&ctx, Vec::new(), None, Startup::default(), None, true);
        app.mode = mode;
        app.docs = vec![Doc::new(1, text.to_string(), None)];
        app.next_id = 1;
        let mut rig = Self { ctx, app, time: 0.0, focused: true };
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 820.0))),
            time: Some(self.time),
            focused: self.focused,
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| app.frame(ui));
        out.textures_delta.clear(); // nothing paints them here
        out
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.frame(vec![Event::ModifiersChanged(modifiers), ev(true)]);
        self.frame(vec![ev(false), Event::ModifiersChanged(Modifiers::NONE)]);
    }

    fn typed(&mut self, s: &str) {
        for c in s.chars() {
            self.frame(vec![Event::Text(c.to_string())]);
            self.frame(vec![]);
        }
    }

    fn paste(&mut self, s: &str) {
        self.frame(vec![Event::Paste(s.into())]);
        self.frame(vec![]);
    }

    /// Put the cursor just before the first `needle`.
    fn cursor_at(&mut self, needle: &str) {
        let c = self.text().find(needle).expect("needle in the text");
        let c = edit::char_at(self.text(), c);
        self.app.set_cursor(&self.ctx, (c, c));
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn text(&self) -> &str {
        &self.app.doc().text
    }
}

const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };

const TABLE: &str = "Avant\n\n| Clé | Donnée |\n| --- | --- |\n| été | café |\n";

#[test]
fn typing_an_accent_above_a_table() {
    let mut r = Rig::new(TABLE, Mode::Live);
    r.cursor_at("Avant");
    r.typed("é");
    assert!(r.text().starts_with("éAvant"));
}

#[test]
fn select_all_and_type_over_a_table() {
    let mut r = Rig::new(TABLE, Mode::Live);
    r.cursor_at("Avant");
    r.key(Key::A, CTRL);
    r.typed("x");
    assert_eq!(r.text(), "x");
}

#[test]
fn typing_in_a_cell_edits_that_cell() {
    let mut r = Rig::new(TABLE, Mode::Live);
    r.cursor_at("café");
    r.typed("un ");
    assert!(r.text().contains("| été | un café |"), "{}", r.text());
    r.typed("|");
    assert!(r.text().contains("| un \\|café |"), "{}", r.text());
    r.typed("x");
    assert!(r.text().contains("| un \\|xcafé |"), "{}", r.text());
    r.paste("a\nb");
    assert!(r.text().contains("| un \\|xa bcafé |"), "{}", r.text());
    assert_eq!(r.text().lines().count(), TABLE.lines().count());
}

#[test]
fn keys_move_between_cells() {
    let mut r = Rig::new(TABLE, Mode::Live);
    r.cursor_at("Clé");
    r.key(Key::Tab, Modifiers::NONE);
    r.typed("1");
    r.key(Key::ArrowDown, Modifiers::NONE);
    r.typed("2");
    r.key(Key::Tab, Modifiers::SHIFT);
    r.typed("3");
    assert_eq!(r.text(), "Avant\n\n| Clé | 1Donnée |\n| --- | --- |\n| 3été | 2café |\n");
    // Enter adds a row; Enter in an empty one leaves the table.
    r.key(Key::Enter, Modifiers::NONE);
    r.typed("4");
    assert!(r.text().ends_with("| 3été | 2café |\n| 4  |   |\n"), "{}", r.text());
    r.key(Key::Enter, Modifiers::NONE);
    r.key(Key::Enter, Modifiers::NONE);
    r.typed("Après");
    assert!(r.text().ends_with("| 4  |   |\nAprès\n"), "{}", r.text());
}

#[test]
fn arrows_go_into_a_table_and_out_again() {
    let mut r = Rig::new(TABLE, Mode::Live);
    r.cursor_at("Avant");
    for _ in 0..2 {
        r.key(Key::ArrowDown, Modifiers::NONE);
    }
    r.typed("a");
    assert!(r.text().contains("| aClé |"), "{}", r.text());
    for _ in 0..2 {
        r.key(Key::ArrowDown, Modifiers::NONE);
    }
    r.typed("fin");
    assert!(r.text().ends_with("| café |\nfin"), "{}", r.text());
    r.key(Key::Home, Modifiers::NONE);
    r.key(Key::ArrowUp, Modifiers::NONE);
    r.typed("b");
    assert!(r.text().contains("| bété |"), "{}", r.text());
}

#[test]
fn a_table_can_be_typed_by_hand() {
    let mut r = Rig::new("", Mode::Live);
    r.app.set_cursor(&r.ctx, (0, 0));
    r.frame(vec![]);
    r.typed("| a | b |");
    r.key(Key::Enter, Modifiers::NONE);
    r.typed("|---|---|");
    assert_eq!(r.text(), "| a | b |\n|---|---|");
    r.key(Key::Enter, Modifiers::NONE);
    r.typed("c");
    r.key(Key::Tab, Modifiers::NONE);
    r.typed("d");
    assert_eq!(r.text(), "| a | b |\n|---|---|\n| c  | d  |");
}

#[test]
fn formatting_and_undo_work_in_a_cell() {
    let mut r = Rig::new(TABLE, Mode::Live);
    let c = edit::char_at(TABLE, TABLE.find("café").unwrap());
    r.app.set_cursor(&r.ctx, (c, c + 4));
    r.frame(vec![]);
    r.frame(vec![]);
    r.key(Key::B, CTRL);
    assert!(r.text().contains("| **café** |"), "{}", r.text());
    // Still in the cell: typing goes on there.
    r.typed("thé");
    assert!(r.text().contains("| **thé** |"), "{}", r.text());
    r.key(Key::Z, CTRL);
    r.key(Key::Z, CTRL);
    r.key(Key::Z, CTRL);
    assert_eq!(r.text(), TABLE);
}

#[test]
fn deleting_in_a_cell_keeps_the_table() {
    let mut r = Rig::new(TABLE, Mode::Live);
    r.cursor_at("café");
    for _ in 0..3 {
        r.key(Key::Backspace, Modifiers::NONE);
    }
    assert_eq!(r.text(), TABLE);
    for _ in 0..9 {
        r.key(Key::Delete, Modifiers::NONE);
    }
    assert!(r.text().ends_with("| été |  |\n"), "{:?}", r.text());
}

#[test]
fn stars_elsewhere_survive_typing() {
    let mut r = Rig::new("mot de passe : ****\n\nfin", Mode::Live);
    r.cursor_at("fin");
    r.typed("ab");
    r.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(r.text(), "mot de passe : ****\n\nafin");
}

#[test]
fn find_goes_from_match_to_match_and_replaces() {
    for mode in [Mode::Live, Mode::Source] {
        let mut r = Rig::new("un chat\n\n| chat | b |\n|---|---|\n| c | chat |\n", mode);
        r.cursor_at("un");
        r.app.find = FindBar { open: true, show_replace: true, query: "chat".into(), replace: "chien".into(), ..Default::default() };
        let mut seen = Vec::new();
        for _ in 0..3 {
            r.key(Key::F3, Modifiers::NONE);
            seen.push(r.app.find_anchor(&r.ctx));
        }
        assert_eq!(seen, find::find_all(r.text(), "chat", Default::default()), "{mode:?}");
        r.app.replace_one(&r.ctx.clone());
        r.frame(vec![]);
        assert!(r.text().contains("| c | chien |"), "{mode:?} {}", r.text());
    }
}

#[test]
fn searching_from_the_find_bar() {
    let mut r = Rig::new("chat chat\n\n| chat | b |\n|---|---|\n", Mode::Live);
    r.cursor_at("chat");
    r.key(Key::F, CTRL);
    r.typed("chat");
    let all = find::find_all(r.text(), "chat", Default::default());
    assert_eq!(r.app.find_anchor(&r.ctx), all[0]);
    r.key(Key::Enter, Modifiers::NONE);
    assert_eq!(r.app.find_anchor(&r.ctx), all[1]);
    r.key(Key::Enter, Modifiers::NONE);
    assert_eq!(r.app.find_anchor(&r.ctx), all[2]);
    r.app.find.replace = "rat".into();
    r.app.replace_one(&r.ctx.clone());
    r.frame(vec![]);
    assert_eq!(r.text(), "chat chat\n\n| rat | b |\n|---|---|\n");
    assert_eq!(r.app.find_anchor(&r.ctx), all[0]);
}

#[test]
fn every_view_and_setting_draws() {
    for mode in [Mode::Live, Mode::Source, Mode::Reading] {
        let mut r = Rig::new(SAMPLE, mode);
        r.app.max_table_lines_enabled = true;
        r.app.max_table_lines = 1;
        r.frame(vec![]);
        r.app.min_table_font_enabled = true;
        r.app.page_zoom = 2.0;
        r.frame(vec![]);
        r.app.page_zoom = 0.5;
        r.app.dark = true;
        r.frame(vec![]);
        assert_eq!(r.text(), SAMPLE);
    }
}

#[test]
fn pdf_tables_stay_readable() {
    let cell = "un texte de cellule assez long pour passer à la ligne ".repeat(3);
    let row = format!("| {cell} | {cell} | {cell} | {cell} |\n");
    let mut r = Rig::new(&format!("| a | b | c | d |\n|---|---|---|---|\n{}", row.repeat(12)), Mode::Live);
    let ctx = r.ctx.clone();
    let mut pdf = Vec::new();
    let app = &mut r.app;
    ctx.run_ui(RawInput::default(), |_| pdf = app.pdf_bytes(&ctx)).textures_delta.clear();
    assert!(pdf.starts_with(b"%PDF"));
    // Wrapped cells need several pages; shrunk to one line they fitted on one.
    let count = String::from_utf8_lossy(&pdf).matches("/Type /Page ").count();
    assert!(count > 1, "{count} page(s)");
}

#[test]
fn picture_addresses_are_decoded() {
    assert_eq!(decode_percent("%C3%A9t%C3%A9%20(1).png"), "été (1).png");
    assert_eq!(decode_percent("100%.png"), "100%.png");
}

/// Random keys around accented tables, lists and links: nothing may crash, and
/// undoing everything must bring back the first text. `MDW_FUZZ=200` runs longer.
#[test]
fn random_typing_never_crashes() {
    const START: &str = "# Été\n\n- [ ] à **faire** [où](http://x.y)\n\n| Clé | Donnée |\n|:-:|---|\n| été | **café** |\n| é | `à` |\n\n```\nœuvre\n```\nfin é";
    let pieces = ["é", "|", "*", " ", "`", "a\nb", "\\", "- ", "\n", "|---|---|", "[", "](", ")", "œ|é"];
    let keys = [
        Key::Enter, Key::Tab, Key::Backspace, Key::Delete, Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End,
    ];
    let commands = [Key::A, Key::B, Key::I, Key::E, Key::Z, Key::Y, Key::Num1, Key::Num0];
    let runs: u64 = std::env::var("MDW_FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(4);
    for seed in 1..=runs {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut pick = |n: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 20) as usize % n
        };
        let mut r = Rig::new(START, if seed % 4 == 0 { Mode::Source } else { Mode::Live });
        r.cursor_at("Clé");
        for _ in 0..150 {
            match pick(12) {
                0..=3 => r.paste(pieces[pick(pieces.len())]),
                4..=8 => r.key(keys[pick(keys.len())], if pick(4) == 0 { Modifiers::SHIFT } else { Modifiers::NONE }),
                9 => r.key(commands[pick(commands.len())], CTRL),
                10 => {
                    let c = pick(r.text().chars().count() + 1);
                    r.app.set_cursor(&r.ctx, (c, c));
                }
                _ => {
                    let ctx = r.ctx.clone();
                    match pick(4) {
                        0 => r.app.add_row(&ctx),
                        1 => r.app.add_column(&ctx),
                        2 => r.app.delete_row(&ctx),
                        _ => r.app.delete_column(&ctx),
                    }
                }
            }
        }
        r.frame(vec![]);
        let ctx = r.ctx.clone();
        while r.app.doc().history.can_undo() {
            r.app.undo(&ctx, false);
        }
        assert_eq!(r.text(), START, "seed {seed}");
    }
}

#[test]
#[ignore = "a timing report, not a check: cargo test --release bench -- --ignored --nocapture"]
fn bench() {
    let para = "Un paragraphe **important** avec de *l'italique*, du `code` et [un lien](https://example.com/page) qui se poursuit assez longtemps pour occuper plusieurs lignes à l'écran, comme dans un vrai document de travail.\n\n";
    let table = "| Référence | Scénario | Résultat attendu |\n| --- | --- | --- |\n".to_string()
        + &"| REC-DATA-01 | Écriture acquittée, arrêt normal, **redémarrage** | Toute écriture acquittée est retrouvée après coup |\n".repeat(20)
        + "\n";
    let prose = |n: usize| (0..n).map(|i| format!("## Titre {i}\n\n{para}- un\n- deux\n\n")).collect::<String>();
    let mixed = |n: usize| (0..n).map(|i| format!("## Titre {i}\n\n{para}{table}")).collect::<String>();
    for (name, text) in [("prose 100 titres", prose(100)), ("prose 1000 titres", prose(1000)), ("5 tableaux x 20 lignes", mixed(5)), ("40 tableaux x 20 lignes", mixed(40))] {
        for mode in [Mode::Live, Mode::Source, Mode::Reading] {
            let t = std::time::Instant::now();
            let mut r = Rig::new(&text, mode);
            let open = t.elapsed().as_secs_f64() * 1e3;
            let time = |r: &mut Rig, n: usize, f: &dyn Fn(usize) -> Vec<Event>| {
                let t = std::time::Instant::now();
                for i in 0..n {
                    r.frame(f(i));
                }
                t.elapsed().as_secs_f64() * 1e3 / n as f64
            };
            r.app.set_cursor(&r.ctx, (0, 0));
            r.frame(vec![]);
            let n = if open > 1000.0 { 3 } else { 10 };
            let idle = time(&mut r, n, &|_| vec![]);
            let typing = if mode == Mode::Reading { 0.0 } else { time(&mut r, n, &|_| vec![Event::Text("a".into())]) };
            println!("{name:26} {:5} Ko  {mode:?}: ouverture {open:8.1} ms | au repos {idle:7.2} ms/image | frappe {typing:7.2} ms/image", text.len() / 1024);
        }
    }
}

/// A folder of its own for a test that needs real files.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("markdown-writer-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// The app with automatic saving on and a file holding `bytes` open.
    fn open(&self, bytes: &[u8]) -> (Rig, PathBuf) {
        let p = self.0.join("note.md");
        std::fs::write(&p, bytes).unwrap();
        let mut r = Rig::new("", Mode::Live);
        r.app.autosave = true;
        r.app.open_path(&r.ctx.clone(), p.clone());
        r.frame(vec![]);
        r.frame(vec![]);
        (r, p)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

impl Rig {
    fn wait(&mut self, seconds: f64) {
        self.time += seconds;
        self.frame(vec![]);
    }
}

#[test]
fn autosave_waits_for_a_pause_and_keeps_line_endings() {
    let dir = Folder::new("autosave");
    let (mut r, p) = dir.open(b"un\r\ndeux\r\n");
    r.typed("é");
    r.wait(1.0);
    assert_eq!(read(&p), "un\r\ndeux\r\n");
    r.wait(1.5);
    assert_eq!(read(&p), "éun\r\ndeux\r\n");
    assert!(!r.app.doc().dirty());
    // Undoing goes back in the file too.
    r.key(Key::Z, CTRL);
    r.wait(2.5);
    assert_eq!(read(&p), "un\r\ndeux\r\n");
    // Typing without a pause is saved all the same.
    for _ in 0..12 {
        r.typed("x");
        r.wait(0.9);
    }
    assert!(read(&p).starts_with("xxxx"));
}

#[test]
fn autosave_is_an_option() {
    let dir = Folder::new("autosave-off");
    assert!(!Settings::default().autosave);
    let (mut r, p) = dir.open(b"un\n");
    r.app.autosave = false;
    r.typed("x");
    r.wait(60.0);
    let id = r.app.doc().id;
    r.app.request(&r.ctx.clone(), Pending::Close(id));
    assert_eq!(read(&p), "un\n");
    assert!(r.app.pending.is_some());
}

#[test]
fn autosave_never_overwrites_a_file_changed_elsewhere() {
    let dir = Folder::new("autosave-conflict");
    let (mut r, p) = dir.open(b"un\n");
    std::fs::write(&p, "ailleurs\n").unwrap();
    r.typed("x");
    r.wait(3.0);
    r.wait(30.0);
    assert_eq!(read(&p), "ailleurs\n");
    assert_eq!(r.app.doc().autosave.trouble, Some(Trouble::ChangedElsewhere));
    // Closing asks, and saving by hand keeps this version.
    let ctx = r.ctx.clone();
    let id = r.app.doc().id;
    r.app.request(&ctx, Pending::Close(id));
    assert!(r.app.pending.take().is_some());
    assert_eq!(read(&p), "ailleurs\n");
    assert!(r.app.save(&ctx, false));
    assert_eq!(read(&p), "xun\n");
    r.typed("y");
    r.wait(3.0);
    assert_eq!(read(&p), "xyun\n");
    // A file deleted elsewhere isn't brought back either.
    std::fs::remove_file(&p).unwrap();
    r.typed("z");
    r.wait(3.0);
    assert!(!p.exists() && r.app.doc().dirty());
}

#[test]
fn autosave_leaves_older_encodings_and_new_documents_alone() {
    let dir = Folder::new("autosave-encoding");
    let (mut r, p) = dir.open(b"caf\xE9\n");
    r.typed("x");
    r.wait(3.0);
    assert_eq!(std::fs::read(&p).unwrap(), b"caf\xE9\n");
    assert!(r.app.save(&r.ctx.clone(), false));
    r.typed("y");
    r.wait(3.0);
    assert_eq!(read(&p), "xycafé\n");
    r.app.new_tab(&r.ctx.clone());
    r.frame(vec![]);
    r.typed("neuf");
    r.wait(3.0);
    assert!(r.app.doc().dirty() && r.app.doc().path.is_none());
}

#[test]
fn autosave_on_leaving_the_window_and_on_closing() {
    let dir = Folder::new("autosave-close");
    let (mut r, p) = dir.open(b"un\n");
    r.typed("x");
    r.focused = false;
    r.frame(vec![]);
    assert_eq!(read(&p), "xun\n");
    r.focused = true;
    r.frame(vec![]);
    r.typed("y");
    let id = r.app.doc().id;
    r.app.request(&r.ctx.clone(), Pending::Close(id));
    assert!(r.app.pending.is_none());
    assert!(read(&p).contains('y'), "{}", read(&p));
    // "Don't Save" while quitting is respected.
    let (mut r, p) = dir.open(b"un\n");
    r.typed("x");
    r.app.doc_mut().discard = true;
    r.app.request(&r.ctx.clone(), Pending::Quit);
    r.wait(3.0);
    assert!(r.app.allow_close);
    assert_eq!(read(&p), "un\n");
}
