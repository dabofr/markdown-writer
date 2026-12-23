//! Undo and redo for one document.
//!
//! The app looks at the text once a frame and records each change, wherever
//! it came from: typing, the toolbar, list and table keys, find and replace.
//! Typing is grouped into words, so one undo takes back a word rather than a
//! letter; any other change is a step of its own.

/// The most steps kept.
const LIMIT: usize = 1000;
/// A pause in typing this long (seconds) starts a new step.
const PAUSE: f64 = 1.5;

use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq)]
pub struct Snap {
    pub text: String,
    /// Selection as (anchor, cursor) character indices.
    pub sel: (usize, usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Typing {
    Insert { space: bool },
    Delete,
}

/// One change: at byte `at`, `old` became `new`. Keeping only what changed,
/// rather than the whole document each time, keeps long sessions light.
#[derive(Clone, Debug)]
struct Step {
    at: usize,
    old: String,
    new: String,
    /// The selection before and after.
    before: (usize, usize),
    after: (usize, usize),
}

impl Step {
    fn between(a: &Snap, b: &Snap) -> Self {
        let (at, a_end, b_end) = changed(&a.text, &b.text);
        Self {
            at,
            old: a.text[at..a_end].to_string(),
            new: b.text[at..b_end].to_string(),
            before: a.sel,
            after: b.sel,
        }
    }

    fn revert(&self, snap: &mut Snap) {
        snap.text.replace_range(self.at..self.at + self.new.len(), &self.old);
        snap.sel = self.before;
    }

    fn apply(&self, snap: &mut Snap) {
        snap.text.replace_range(self.at..self.at + self.old.len(), &self.new);
        snap.sel = self.after;
    }
}

pub struct History {
    undo: VecDeque<Step>,
    redo: Vec<Step>,
    /// The document as last seen.
    now: Snap,
    /// The step being typed into, which more typing can join.
    typing: Option<Typing>,
    last_edit: f64,
}

impl History {
    pub fn new(text: &str) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            now: Snap { text: text.to_string(), sel: (0, 0) },
            typing: None,
            last_edit: 0.0,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Record the document as it is now. Call once a frame. Returns whether
    /// the text has changed.
    pub fn observe(&mut self, text: &str, sel: (usize, usize), time: f64) -> bool {
        if text == self.now.text {
            // Only the cursor moved: remember it, so undo puts it back, and
            // let the next letter start a new step.
            if sel != self.now.sel {
                self.now.sel = sel;
                self.typing = None;
            }
            return false;
        }
        let kind = typing(&self.now.text, text);
        let joins = match (self.typing, kind) {
            (Some(prev), Some(k)) if time - self.last_edit < PAUSE => match (prev, k) {
                (Typing::Delete, Typing::Delete) => true,
                // A space after a word starts the next word's step.
                (Typing::Insert { space: a }, Typing::Insert { space: b }) => a || !b,
                _ => false,
            },
            _ => false,
        };
        let next = Snap { text: text.to_string(), sel };
        let mut before = std::mem::replace(&mut self.now, next);
        if joins {
            // Merge with the step being typed: start again from where it began.
            if let Some(step) = self.undo.pop_back() {
                step.revert(&mut before);
            }
        }
        self.undo.push_back(Step::between(&before, &self.now));
        if self.undo.len() > LIMIT {
            self.undo.pop_front();
        }
        self.redo.clear();
        self.typing = kind;
        self.last_edit = time;
        true
    }

    /// Step back. Returns the document to show.
    pub fn undo(&mut self) -> Option<Snap> {
        let step = self.undo.pop_back()?;
        step.revert(&mut self.now);
        self.redo.push(step);
        self.typing = None;
        Some(self.now.clone())
    }

    /// Step forward again after an undo.
    pub fn redo(&mut self) -> Option<Snap> {
        let step = self.redo.pop()?;
        step.apply(&mut self.now);
        self.undo.push_back(step);
        self.typing = None;
        Some(self.now.clone())
    }
}

/// The part that differs between two texts: where it starts, and where it
/// ends in each.
fn changed(a: &str, b: &str) -> (usize, usize, usize) {
    let mut pre = common(a.as_bytes().iter(), b.as_bytes().iter());
    while !a.is_char_boundary(pre) || !b.is_char_boundary(pre) {
        pre -= 1;
    }
    let mut suf = common(a.as_bytes()[pre..].iter().rev(), b.as_bytes()[pre..].iter().rev());
    while !a.is_char_boundary(a.len() - suf) || !b.is_char_boundary(b.len() - suf) {
        suf -= 1;
    }
    (pre, a.len() - suf, b.len() - suf)
}

fn common<'a>(a: impl Iterator<Item = &'a u8>, b: impl Iterator<Item = &'a u8>) -> usize {
    a.zip(b).take_while(|(x, y)| x == y).count()
}

/// Whether going from `a` to `b` is one letter typed or deleted.
fn typing(a: &str, b: &str) -> Option<Typing> {
    let (at, a_end, b_end) = changed(a, b);
    let (a, b) = (&a[at..a_end], &b[at..b_end]);
    let one = |s: &str| s.chars().count() == 1;
    match (a.is_empty(), b.is_empty()) {
        (true, false) if one(b) => Some(Typing::Insert { space: b.chars().all(char::is_whitespace) }),
        (false, true) if one(a) => Some(Typing::Delete),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_text(h: &mut History, text: &mut String, s: &str, t: &mut f64) {
        for c in s.chars() {
            text.push(c);
            *t += 0.1;
            let n = text.chars().count();
            h.observe(text, (n, n), *t);
        }
    }

    #[test]
    fn typing_undoes_a_word_at_a_time() {
        let mut h = History::new("");
        let (mut text, mut t) = (String::new(), 0.0);
        type_text(&mut h, &mut text, "hello big world", &mut t);
        assert_eq!(h.undo().unwrap().text, "hello big");
        assert_eq!(h.undo().unwrap().text, "hello");
        assert_eq!(h.undo().unwrap().text, "");
        assert!(h.undo().is_none());
        assert_eq!(h.redo().unwrap().text, "hello");
        assert_eq!(h.redo().unwrap().text, "hello big");
    }

    #[test]
    fn other_changes_are_steps_of_their_own() {
        let mut h = History::new("word");
        h.observe("word", (0, 4), 1.0);
        h.observe("**word**", (2, 6), 1.1);
        h.observe("# **word**", (4, 8), 1.2);
        let s = h.undo().unwrap();
        assert_eq!(s, Snap { text: "**word**".into(), sel: (2, 6) });
        let s = h.undo().unwrap();
        assert_eq!(s, Snap { text: "word".into(), sel: (0, 4) });
    }

    #[test]
    fn a_pause_or_moving_the_cursor_starts_a_new_step() {
        let mut h = History::new("");
        h.observe("a", (1, 1), 0.0);
        h.observe("ab", (2, 2), 5.0);
        h.observe("ab", (0, 0), 5.1);
        h.observe("cab", (1, 1), 5.2);
        assert_eq!(h.undo().unwrap().text, "ab");
        assert_eq!(h.undo().unwrap().text, "a");
    }

    #[test]
    fn deleting_groups_and_a_new_change_clears_redo() {
        let mut h = History::new("abc");
        h.observe("abc", (3, 3), 0.0);
        h.observe("ab", (2, 2), 0.1);
        h.observe("a", (1, 1), 0.2);
        assert_eq!(h.undo().unwrap().text, "abc");
        assert!(h.can_redo());
        h.observe("abcd", (4, 4), 0.3);
        assert!(!h.can_redo());
    }

    #[test]
    fn one_letter_changes_in_unicode_text() {
        assert!(matches!(typing("café", "cafée"), Some(Typing::Insert { space: false })));
        assert!(matches!(typing("naïve", "nave"), Some(Typing::Delete)));
        assert!(typing("é", "è").is_none());
        assert!(typing("ab", "a\n- ").is_none());
    }

    #[test]
    fn steps_keep_only_what_changed() {
        let big = "é".repeat(50_000);
        let mut h = History::new(&big);
        let mut t = 0.0;
        for i in 1..=50 {
            t += 10.0;
            h.observe(&format!("{big}{}", "x".repeat(i)), (0, 0), t);
        }
        let kept: usize = h.undo.iter().map(|s| s.old.len() + s.new.len()).sum();
        assert_eq!(kept, 50);
        for _ in 0..50 {
            h.undo().unwrap();
        }
        assert_eq!(h.now.text, big);
        for _ in 0..50 {
            h.redo().unwrap();
        }
        assert_eq!(h.now.text.len(), big.len() + 50);
    }
}
