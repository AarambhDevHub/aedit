//! The welcome screen: choose a folder when none was given on the command line.
//!
//! The screen has three things you can point at with the arrow keys: the path
//! box, the sub-folders of the folder you are typing in, and the recent folders.
//! `Tab` completes names, like a shell.

use std::fs;
use std::path::{Path, PathBuf};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::cli::{display_path, expand_tilde};
use crate::input::{Edited, Input};

const MAX_CANDIDATES: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sel {
    Input,
    Dir(usize),
    Recent(usize),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Pending,
    /// Open this text as a path (the caller validates it).
    Open(String),
    Quit,
}

pub struct PickerState {
    pub input: Input,
    pub recent: Vec<PathBuf>,
    /// Names of the folders that match what is typed.
    pub dirs: Vec<String>,
    pub sel: Sel,
    pub message: Option<String>,
    /// Nothing typed yet: the starting text is only a suggestion.
    fresh: bool,
}

/// Split `~/code/ap` into (`~/code/`, `ap`).
fn split_typed(text: &str) -> (&str, &str) {
    match text.rfind(['/', '\\']) {
        Some(i) => (&text[..=i], &text[i + 1..]),
        None => ("", text),
    }
}

/// Longest common start of some strings, by characters.
fn common_prefix(names: &[String]) -> String {
    let Some(first) = names.first() else {
        return String::new();
    };
    let mut prefix: Vec<char> = first.chars().collect();
    for name in &names[1..] {
        let n = prefix
            .iter()
            .zip(name.chars())
            .take_while(|(a, b)| **a == *b)
            .count();
        prefix.truncate(n);
    }
    prefix.into_iter().collect()
}

impl PickerState {
    pub fn new(recent: Vec<PathBuf>, message: Option<String>, start: &str) -> Self {
        let mut state = Self {
            input: Input::new(start),
            recent,
            dirs: Vec::new(),
            sel: Sel::Input,
            message,
            fresh: true,
        };
        state.refresh();
        state
    }

    /// The folder whose children are listed, as typed (`~/code/`).
    pub fn base_text(&self) -> &str {
        split_typed(&self.input.text).0
    }

    /// Recompute the matching sub-folders after the text changed.
    pub fn refresh(&mut self) {
        let (base, prefix) = split_typed(&self.input.text);
        let dir = if base.is_empty() {
            PathBuf::from(".")
        } else {
            expand_tilde(base)
        };
        let mut names: Vec<String> = fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| n.starts_with(prefix))
                    // Dotfolders stay out of the way until you type a dot.
                    .filter(|n| prefix.starts_with('.') || !n.starts_with('.'))
                    .collect()
            })
            .unwrap_or_default();
        names.sort_by_key(|n| n.to_lowercase());
        names.truncate(MAX_CANDIDATES);
        self.dirs = names;
        self.sel = Sel::Input;
    }

    /// Tab: complete as far as is unambiguous; a single match gets a trailing slash.
    pub fn complete(&mut self) {
        if self.dirs.is_empty() {
            return;
        }
        let base = self.base_text().to_owned();
        let completed = if self.dirs.len() == 1 {
            format!("{base}{}/", self.dirs[0])
        } else {
            format!("{base}{}", common_prefix(&self.dirs))
        };
        if completed.chars().count() > self.input.text.chars().count() {
            self.input.set(&completed);
            self.refresh();
        }
    }

    /// Enter the highlighted folder's own listing.
    fn descend(&mut self, index: usize) {
        if let Some(name) = self.dirs.get(index) {
            let text = format!("{}{name}/", self.base_text());
            self.input.set(&text);
            self.refresh();
        }
    }

    /// Go to the parent of the folder being listed.
    fn ascend(&mut self) {
        let base = self.base_text().trim_end_matches(['/', '\\']).to_owned();
        let parent = match base.rfind(['/', '\\']) {
            Some(i) => base[..=i].to_string(),
            None if base.is_empty() => "../".to_owned(),
            None if base == "~" => "~/../".to_owned(),
            None => String::new(),
        };
        self.input.set(&parent);
        self.refresh();
    }

    fn step(&mut self, delta: isize) {
        let mut order = vec![Sel::Input];
        order.extend((0..self.dirs.len()).map(Sel::Dir));
        order.extend((0..self.recent.len()).map(Sel::Recent));
        let at = order.iter().position(|s| *s == self.sel).unwrap_or(0) as isize;
        let next = (at + delta).clamp(0, order.len() as isize - 1) as usize;
        self.sel = order[next];
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Outcome {
        self.message = None;
        match key.code {
            KeyCode::Esc => return Outcome::Quit,
            KeyCode::Char('c' | 'q') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Outcome::Quit;
            }
            KeyCode::Enter => {
                return Outcome::Open(match self.sel {
                    Sel::Input => self.input.text.clone(),
                    Sel::Dir(i) => format!(
                        "{}{}",
                        self.base_text(),
                        self.dirs.get(i).cloned().unwrap_or_default()
                    ),
                    Sel::Recent(i) => self
                        .recent
                        .get(i)
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                });
            }
            KeyCode::Down => self.step(1),
            KeyCode::Up => self.step(-1),
            KeyCode::PageDown => self.step(8),
            KeyCode::PageUp => self.step(-8),
            KeyCode::Tab | KeyCode::Right if matches!(self.sel, Sel::Dir(_)) => {
                if let Sel::Dir(i) = self.sel {
                    self.descend(i);
                }
            }
            KeyCode::Tab => self.complete(),
            KeyCode::Left if !matches!(self.sel, Sel::Input) => self.ascend(),
            _ => {
                // Any other key edits the path, even if the selection is elsewhere.
                self.sel = Sel::Input;
                // Typing a whole path (`/tmp/x`, `~/code`) replaces the suggested start.
                if self.fresh
                    && matches!(key.code, KeyCode::Char('/' | '~' | '.' | '\\'))
                    && !key.modifiers.contains(KeyModifiers::CONTROL)
                {
                    self.input.set("");
                }
                self.fresh = false;
                if self.input.handle_key(key) == Edited::Changed {
                    self.refresh();
                }
            }
        }
        Outcome::Pending
    }

    pub fn paste(&mut self, text: &str) {
        if self.fresh {
            self.input.set("");
            self.fresh = false;
        }
        self.input.insert_str(text.trim());
        self.refresh();
    }

    /// A recent folder as shown to the user.
    pub fn recent_label(path: &Path) -> String {
        display_path(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn typed(state: &mut PickerState, text: &str) {
        for c in text.chars() {
            state.handle_key(key(KeyCode::Char(c)));
        }
    }

    fn sample() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for d in ["alpha", "alpine", "beta", ".hidden"] {
            fs::create_dir(dir.path().join(d)).unwrap();
        }
        fs::write(dir.path().join("file.txt"), "").unwrap();
        dir
    }

    #[test]
    fn lists_matching_folders_only() {
        let dir = sample();
        let start = format!("{}/", dir.path().display());
        let mut s = PickerState::new(vec![], None, &start);
        assert_eq!(s.dirs, vec!["alpha", "alpine", "beta"]);
        typed(&mut s, "al");
        assert_eq!(s.dirs, vec!["alpha", "alpine"]);
        typed(&mut s, "x");
        assert!(s.dirs.is_empty());
    }

    #[test]
    fn dotfolders_appear_when_you_type_a_dot() {
        let dir = sample();
        let start = format!("{}/.", dir.path().display());
        let s = PickerState::new(vec![], None, &start);
        assert_eq!(s.dirs, vec![".hidden"]);
    }

    #[test]
    fn tab_completes_the_common_prefix_then_a_single_match() {
        let dir = sample();
        let start = format!("{}/a", dir.path().display());
        let mut s = PickerState::new(vec![], None, &start);
        s.handle_key(key(KeyCode::Tab));
        assert!(s.input.text.ends_with("/alp"), "got {}", s.input.text);
        typed(&mut s, "h");
        s.handle_key(key(KeyCode::Tab));
        assert!(s.input.text.ends_with("/alpha/"), "got {}", s.input.text);
    }

    #[test]
    fn arrow_keys_walk_input_then_dirs_then_recent() {
        let dir = sample();
        let start = format!("{}/", dir.path().display());
        let mut s = PickerState::new(
            vec![PathBuf::from("/r1"), PathBuf::from("/r2")],
            None,
            &start,
        );
        assert_eq!(s.sel, Sel::Input);
        s.handle_key(key(KeyCode::Down));
        assert_eq!(s.sel, Sel::Dir(0));
        for _ in 0..3 {
            s.handle_key(key(KeyCode::Down));
        }
        assert_eq!(s.sel, Sel::Recent(0));
        s.handle_key(key(KeyCode::Down));
        s.handle_key(key(KeyCode::Down));
        assert_eq!(s.sel, Sel::Recent(1), "clamped at the end");
        s.handle_key(key(KeyCode::Up));
        assert_eq!(s.sel, Sel::Recent(0));
    }

    #[test]
    fn enter_opens_what_is_selected() {
        let dir = sample();
        let start = format!("{}/", dir.path().display());
        let mut s = PickerState::new(vec![PathBuf::from("/recent/one")], None, &start);
        assert_eq!(
            s.handle_key(key(KeyCode::Enter)),
            Outcome::Open(start.clone())
        );
        s.handle_key(key(KeyCode::Down));
        assert_eq!(
            s.handle_key(key(KeyCode::Enter)),
            Outcome::Open(format!("{start}alpha"))
        );
        s.sel = Sel::Recent(0);
        assert_eq!(
            s.handle_key(key(KeyCode::Enter)),
            Outcome::Open("/recent/one".to_owned())
        );
    }

    #[test]
    fn right_descends_and_left_goes_up() {
        let dir = sample();
        let start = format!("{}/", dir.path().display());
        let mut s = PickerState::new(vec![], None, &start);
        s.handle_key(key(KeyCode::Down));
        s.handle_key(key(KeyCode::Right));
        assert_eq!(s.input.text, format!("{start}alpha/"));
        assert_eq!(s.sel, Sel::Input);
        s.handle_key(key(KeyCode::Down)); // nothing inside alpha, still on input
        s.sel = Sel::Dir(0);
        s.dirs = vec!["x".into()];
        s.handle_key(key(KeyCode::Left));
        assert_eq!(s.input.text, start);
    }

    #[test]
    fn escape_quits_and_typing_edits_the_path() {
        let mut s = PickerState::new(vec![], Some("oops".into()), "~/");
        assert_eq!(s.handle_key(key(KeyCode::Esc)), Outcome::Quit);
        let mut s = PickerState::new(vec![], Some("oops".into()), "");
        typed(&mut s, "ab");
        assert_eq!(s.input.text, "ab");
        assert!(s.message.is_none(), "message clears on the next key");
    }

    #[test]
    fn typing_a_whole_path_replaces_the_suggested_start() {
        let mut s = PickerState::new(vec![], None, "~/");
        typed(&mut s, "/tmp");
        assert_eq!(s.input.text, "/tmp");

        // Ordinary letters extend the suggestion instead.
        let mut s = PickerState::new(vec![], None, "~/");
        typed(&mut s, "code");
        assert_eq!(s.input.text, "~/code");

        // Only the very first key may replace it.
        let mut s = PickerState::new(vec![], None, "~/");
        typed(&mut s, "a/b");
        assert_eq!(s.input.text, "~/a/b");
    }

    #[test]
    fn common_prefix_works() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(common_prefix(&v(&["alpha", "alpine"])), "alp");
        assert_eq!(common_prefix(&v(&["x"])), "x");
        assert_eq!(common_prefix(&v(&["a", "b"])), "");
        assert_eq!(common_prefix(&[]), "");
    }
}
