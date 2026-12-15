//! Pop-ups that sit on top of the editor and take over the keyboard:
//! quick open, command palette, find/replace, prompts, confirmations and help.
//!
//! Only the *state* and the key handling live here. Drawing is in `ui/overlay.rs`
//! and carrying out the result is in `app`.

use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use nucleo::pattern::{CaseMatching, Normalization, Pattern};
use nucleo::{Config, Matcher};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::action::Action;
use crate::editor::search::Match;
use crate::input::{Edited, Input};

const MAX_QUICK_OPEN_FILES: usize = 30_000;

#[derive(Default)]
pub enum Overlay {
    #[default]
    None,
    Picker(Box<ListPicker>),
    Find(Box<FindState>),
    Prompt(Box<Prompt>),
    Confirm(Box<Confirm>),
    Help {
        scroll: usize,
    },
}

// ---------------------------------------------------------------------------
// A filterable list: quick open and the command palette share it.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Payload {
    File(PathBuf),
    Command(Action),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    /// Shown dimmed on the right: a shortcut, or nothing.
    pub detail: String,
    pub payload: Payload,
}

pub enum PickerResult {
    Pending,
    Cancel,
    Accept(Payload),
}

pub struct ListPicker {
    pub title: &'static str,
    pub input: Input,
    items: Vec<Item>,
    /// Indices into `items`, best match first.
    pub matches: Vec<usize>,
    pub selected: usize,
    matcher: Matcher,
}

/// Lets nucleo score a label while we keep track of which item it came from.
struct Hay<'a>(usize, &'a str);

impl AsRef<str> for Hay<'_> {
    fn as_ref(&self) -> &str {
        self.1
    }
}

impl ListPicker {
    pub fn new(title: &'static str, items: Vec<Item>, paths: bool) -> Self {
        let config = if paths {
            Config::DEFAULT.match_paths()
        } else {
            Config::DEFAULT
        };
        let mut picker = Self {
            title,
            input: Input::default(),
            items,
            matches: Vec::new(),
            selected: 0,
            matcher: Matcher::new(config),
        };
        picker.refilter();
        picker
    }

    pub fn item(&self, match_index: usize) -> Option<&Item> {
        self.matches
            .get(match_index)
            .and_then(|&i| self.items.get(i))
    }

    pub fn refilter(&mut self) {
        let query = self.input.text.trim();
        if query.is_empty() {
            self.matches = (0..self.items.len()).collect();
        } else {
            let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
            let hays = self
                .items
                .iter()
                .enumerate()
                .map(|(i, item)| Hay(i, item.label.as_str()));
            self.matches = pattern
                .match_list(hays, &mut self.matcher)
                .into_iter()
                .map(|(h, _)| h.0)
                .collect();
        }
        self.selected = 0;
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> PickerResult {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => PickerResult::Cancel,
            KeyCode::Enter => match self.item(self.selected) {
                Some(item) => PickerResult::Accept(item.payload.clone()),
                None => PickerResult::Pending,
            },
            KeyCode::Down | KeyCode::Char('n') if matches!(key.code, KeyCode::Down) || ctrl => {
                self.move_selection(1);
                PickerResult::Pending
            }
            KeyCode::Up | KeyCode::Char('p') if matches!(key.code, KeyCode::Up) || ctrl => {
                self.move_selection(-1);
                PickerResult::Pending
            }
            KeyCode::PageDown => {
                self.move_selection(8);
                PickerResult::Pending
            }
            KeyCode::PageUp => {
                self.move_selection(-8);
                PickerResult::Pending
            }
            _ => {
                if self.input.handle_key(key) == Edited::Changed {
                    self.refilter();
                }
                PickerResult::Pending
            }
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.matches.is_empty() {
            return;
        }
        let last = self.matches.len() as isize - 1;
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
    }

    pub fn paste(&mut self, text: &str) {
        self.input.insert_str(text);
        self.refilter();
    }
}

/// Every file under `root` that is not ignored, for quick open.
pub fn collect_files(root: &Path, show_hidden: bool) -> Vec<Item> {
    let walker = WalkBuilder::new(root)
        .hidden(!show_hidden)
        .require_git(false)
        .filter_entry(|e| e.file_name() != ".git")
        .sort_by_file_name(|a, b| a.cmp(b))
        .build();
    let mut items = Vec::new();
    for entry in walker.flatten() {
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let path = entry.into_path();
        let rel = path.strip_prefix(root).unwrap_or(&path);
        let label = rel.to_string_lossy().replace('\\', "/");
        items.push(Item {
            label,
            detail: String::new(),
            payload: Payload::File(path),
        });
        if items.len() >= MAX_QUICK_OPEN_FILES {
            break;
        }
    }
    items
}

// ---------------------------------------------------------------------------
// Find and replace
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Query,
    Replacement,
}

pub struct FindState {
    pub replace_mode: bool,
    pub query: Input,
    pub replacement: Input,
    pub field: Field,
    pub case_sensitive: bool,
    pub matches: Vec<Match>,
    /// Index of the match the cursor is on.
    pub current: Option<usize>,
    /// (document index, revision) the matches were computed for.
    pub computed_for: Option<(usize, u64)>,
}

impl FindState {
    pub fn new(replace_mode: bool, initial: &str, case_sensitive: bool) -> Self {
        Self {
            replace_mode,
            query: Input::new(initial),
            replacement: Input::default(),
            field: Field::Query,
            case_sensitive,
            matches: Vec::new(),
            current: None,
            computed_for: None,
        }
    }

    pub fn active_input(&mut self) -> &mut Input {
        match self.field {
            Field::Query => &mut self.query,
            Field::Replacement => &mut self.replacement,
        }
    }

    /// "3 of 12", "No results" or empty when nothing was typed.
    pub fn summary(&self) -> String {
        if self.query.is_empty() {
            String::new()
        } else if self.matches.is_empty() {
            "No results".to_owned()
        } else {
            format!(
                "{} of {}",
                self.current.map_or(0, |c| c + 1),
                self.matches.len()
            )
        }
    }
}

// ---------------------------------------------------------------------------
// One-line prompts and yes/no questions
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptKind {
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    GoToLine,
}

pub struct Prompt {
    pub kind: PromptKind,
    pub input: Input,
    pub error: Option<String>,
}

impl Prompt {
    pub fn new(kind: PromptKind, initial: &str) -> Self {
        Self {
            kind,
            input: Input::new(initial),
            error: None,
        }
    }

    pub fn title(&self) -> &'static str {
        match self.kind {
            PromptKind::NewFile(_) => "New file",
            PromptKind::NewFolder(_) => "New folder",
            PromptKind::Rename(_) => "Rename",
            PromptKind::GoToLine => "Go to line",
        }
    }

    pub fn hint(&self) -> String {
        match &self.kind {
            PromptKind::NewFile(dir) | PromptKind::NewFolder(dir) => {
                format!("in {}", dir.display())
            }
            PromptKind::Rename(path) => format!("{}", path.display()),
            PromptKind::GoToLine => "Type a line number".to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Save,
    Discard,
    Cancel,
    Yes,
    No,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmKind {
    CloseTab(usize),
    Quit,
    Delete(PathBuf),
    Reload(usize),
    OpenFolder,
}

pub struct Confirm {
    pub title: String,
    pub message: String,
    pub kind: ConfirmKind,
    /// (choice, label, hot key)
    pub buttons: Vec<(Choice, &'static str, char)>,
}

impl Confirm {
    pub fn unsaved(kind: ConfirmKind, title: &str, message: String) -> Self {
        Self {
            title: title.to_owned(),
            message,
            kind,
            buttons: vec![
                (Choice::Save, "Save", 's'),
                (Choice::Discard, "Don't save", 'd'),
                (Choice::Cancel, "Cancel", 'c'),
            ],
        }
    }

    pub fn yes_no(kind: ConfirmKind, title: &str, message: String) -> Self {
        Self {
            title: title.to_owned(),
            message,
            kind,
            buttons: vec![(Choice::Yes, "Yes", 'y'), (Choice::No, "No", 'n')],
        }
    }

    /// `Some(choice)` when the key picked a button. Esc always cancels.
    pub fn handle_key(&self, key: KeyEvent) -> Option<Choice> {
        match key.code {
            KeyCode::Esc => Some(self.buttons.last().map_or(Choice::Cancel, |b| b.0)),
            // Enter takes the first, safest-to-read button: Save or Yes.
            KeyCode::Enter => self.buttons.first().map(|b| b.0),
            KeyCode::Char(c) => {
                let c = c.to_ascii_lowercase();
                self.buttons.iter().find(|b| b.2 == c).map(|b| b.0)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::COMMANDS;
    use std::fs;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn command_items() -> Vec<Item> {
        COMMANDS
            .iter()
            .map(|c| Item {
                label: c.name.to_owned(),
                detail: c.keys.to_owned(),
                payload: Payload::Command(c.action),
            })
            .collect()
    }

    #[test]
    fn empty_query_lists_everything_in_order() {
        let p = ListPicker::new("Commands", command_items(), false);
        assert_eq!(p.matches.len(), COMMANDS.len());
        assert_eq!(p.item(0).unwrap().label, COMMANDS[0].name);
    }

    #[test]
    fn fuzzy_query_ranks_the_best_match_first() {
        let mut p = ListPicker::new("Commands", command_items(), false);
        for c in "togter".chars() {
            p.handle_key(key(KeyCode::Char(c)));
        }
        let top = p.item(0).unwrap();
        assert!(top.label.contains("Toggle"), "top was {}", top.label);
        assert!(p.matches.len() < COMMANDS.len());
    }

    #[test]
    fn no_match_means_enter_does_nothing() {
        let mut p = ListPicker::new("Commands", command_items(), false);
        for c in "zzzzqq".chars() {
            p.handle_key(key(KeyCode::Char(c)));
        }
        assert!(p.matches.is_empty());
        assert!(matches!(
            p.handle_key(key(KeyCode::Enter)),
            PickerResult::Pending
        ));
        assert!(matches!(
            p.handle_key(key(KeyCode::Esc)),
            PickerResult::Cancel
        ));
    }

    #[test]
    fn arrows_move_and_enter_accepts() {
        let mut p = ListPicker::new("Commands", command_items(), false);
        p.handle_key(key(KeyCode::Down));
        p.handle_key(key(KeyCode::Down));
        assert_eq!(p.selected, 2);
        p.handle_key(key(KeyCode::Up));
        assert_eq!(p.selected, 1);
        p.handle_key(key(KeyCode::Up));
        p.handle_key(key(KeyCode::Up));
        assert_eq!(p.selected, 0);
        match p.handle_key(key(KeyCode::Enter)) {
            PickerResult::Accept(Payload::Command(a)) => assert_eq!(a, COMMANDS[0].action),
            _ => panic!("expected accept"),
        }
    }

    #[test]
    fn quick_open_finds_files_by_fuzzy_path() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src/ui")).unwrap();
        fs::create_dir_all(dir.path().join("target")).unwrap();
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join("src/main.rs"), "").unwrap();
        fs::write(dir.path().join("src/ui/editor.rs"), "").unwrap();
        fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        fs::write(dir.path().join(".git/config"), "").unwrap();
        fs::write(dir.path().join(".gitignore"), "target\n").unwrap();
        fs::write(dir.path().join("target/junk.o"), "").unwrap();

        let items = collect_files(dir.path(), false);
        let labels: Vec<_> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["Cargo.toml", "src/main.rs", "src/ui/editor.rs"]
        );

        let mut p = ListPicker::new("Go to file", items, true);
        for c in "uied".chars() {
            p.handle_key(key(KeyCode::Char(c)));
        }
        assert_eq!(p.item(0).unwrap().label, "src/ui/editor.rs");
    }

    #[test]
    fn find_summary() {
        let mut f = FindState::new(false, "", false);
        assert_eq!(f.summary(), "");
        f.query.set("x");
        assert_eq!(f.summary(), "No results");
        f.matches = vec![
            Match {
                line: 0,
                start: 0,
                end: 1
            };
            4
        ];
        f.current = Some(1);
        assert_eq!(f.summary(), "2 of 4");
    }

    #[test]
    fn confirm_hotkeys_and_escape() {
        let c = Confirm::unsaved(ConfirmKind::Quit, "t", "m".into());
        assert_eq!(c.handle_key(key(KeyCode::Char('S'))), Some(Choice::Save));
        assert_eq!(c.handle_key(key(KeyCode::Char('d'))), Some(Choice::Discard));
        assert_eq!(c.handle_key(key(KeyCode::Enter)), Some(Choice::Save));
        assert_eq!(c.handle_key(key(KeyCode::Esc)), Some(Choice::Cancel));
        assert_eq!(c.handle_key(key(KeyCode::Char('x'))), None);
        let y = Confirm::yes_no(ConfirmKind::Quit, "t", "m".into());
        assert_eq!(y.handle_key(key(KeyCode::Char('n'))), Some(Choice::No));
        assert_eq!(y.handle_key(key(KeyCode::Esc)), Some(Choice::No));
    }

    #[test]
    fn prompt_titles() {
        let p = Prompt::new(PromptKind::GoToLine, "");
        assert_eq!(p.title(), "Go to line");
        let p = Prompt::new(PromptKind::NewFile(PathBuf::from("/x")), "");
        assert!(p.hint().contains("/x"));
    }
}
