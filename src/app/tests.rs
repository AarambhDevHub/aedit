//! Whole-application tests: real `App`, real `ui::draw` on a test backend,
//! keys and mouse events sent in, the screen and the disk checked out.
//! No terminal and no human needed.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::*;
use crate::action::Action;
use crate::cli::Target;

struct Harness {
    app: App,
    _rx: Receiver<Event>,
    dir: tempfile::TempDir,
    _home: tempfile::TempDir,
    term: Terminal<TestBackend>,
}

fn harness_sized(files: &[(&str, &str)], open: Option<&str>, w: u16, h: u16) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    for (name, content) in files {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    let home = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let target = Target {
        root: root.clone(),
        file: open.map(|f| root.join(f)),
    };
    let (tx, rx) = channel();
    let setup = Setup {
        config: Config::default(),
        recent: Recent::default(),
        paths: Paths::under(home.path()),
        theme_override: None,
        truecolor: true,
        clipboard: Clipboard::in_memory(),
        warning: None,
    };
    let app = App::new(Launch::Open(target), setup, tx);
    let term = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut h = Harness {
        app,
        _rx: rx,
        dir,
        _home: home,
        term,
    };
    h.draw();
    h
}

fn harness(files: &[(&str, &str)], open: Option<&str>) -> Harness {
    harness_sized(files, open, 110, 32)
}

impl Harness {
    fn draw(&mut self) {
        let app = &mut self.app;
        self.term.draw(|f| crate::ui::draw(f, app)).unwrap();
    }

    fn screen(&mut self) -> String {
        self.draw();
        let buf = self.term.backend().buffer();
        let area = buf.area;
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn path(&self, name: &str) -> PathBuf {
        fs::canonicalize(self.dir.path()).unwrap().join(name)
    }

    fn event(&mut self, event: Event) {
        self.app.handle_event(event);
        self.draw();
    }

    fn press(&mut self, code: KeyCode, mods: KeyModifiers) {
        self.event(Event::Key(KeyEvent::new(code, mods)));
    }

    fn key(&mut self, code: KeyCode) {
        self.press(code, KeyModifiers::NONE);
    }

    fn ctrl(&mut self, c: char) {
        self.press(KeyCode::Char(c), KeyModifiers::CONTROL);
    }

    fn alt(&mut self, c: char) {
        self.press(KeyCode::Char(c), KeyModifiers::ALT);
    }

    fn typ(&mut self, text: &str) {
        for c in text.chars() {
            if c == '\n' {
                self.key(KeyCode::Enter);
            } else {
                self.key(KeyCode::Char(c));
            }
        }
    }

    fn mouse(&mut self, kind: MouseEventKind, x: u16, y: u16) {
        self.event(Event::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }));
    }

    fn click(&mut self, x: u16, y: u16) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        self.mouse(MouseEventKind::Up(MouseButton::Left), x, y);
    }

    fn doc_text(&self) -> String {
        self.app.tabs.active_doc().unwrap().buffer.to_string()
    }

    fn disk(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    fn explorer_row_xy(&self, name: &str) -> (u16, u16) {
        let i = self
            .app
            .explorer
            .entries
            .iter()
            .position(|e| e.name == name)
            .unwrap();
        let inner = self.app.rects.explorer_inner;
        (inner.x + 4, inner.y + (i - self.app.explorer.scroll) as u16)
    }
}

const SAMPLE: &str = "fn main() {\n    println!(\"hi\");\n}\n";

#[test]
fn launching_with_a_file_opens_it_and_focuses_the_editor() {
    let mut h = harness(
        &[("src/main.rs", SAMPLE), ("README.md", "# hi")],
        Some("src/main.rs"),
    );
    assert_eq!(h.app.focus, Focus::Editor);
    assert_eq!(h.app.tabs.docs.len(), 1);
    let s = h.screen();
    assert!(s.contains("fn main()"));
    assert!(s.contains("Rust"));
    assert!(s.contains("main.rs"));
    // The explorer revealed the file inside its folder.
    assert!(s.contains("README.md"));
}

#[test]
fn typing_saving_and_the_dirty_marker() {
    let mut h = harness(&[("a.txt", "hello")], Some("a.txt"));
    h.ctrl('s'); // nothing to save yet, must not fail
    h.key(KeyCode::End);
    h.typ(" world");
    assert!(h.screen().contains("a.txt ●"));
    assert_eq!(h.doc_text(), "hello world");
    h.ctrl('s');
    assert_eq!(h.disk("a.txt"), "hello world");
    let s = h.screen();
    assert!(!s.contains("a.txt ●"));
    assert!(s.contains("Saved a.txt"));
}

#[test]
fn undo_redo_and_clipboard() {
    let mut h = harness(&[("a.txt", "one two")], Some("a.txt"));
    h.ctrl('a');
    h.ctrl('c');
    h.key(KeyCode::End);
    h.typ(" ");
    h.ctrl('v');
    assert_eq!(h.doc_text(), "one two one two");
    h.ctrl('z');
    h.ctrl('z');
    assert_eq!(h.doc_text(), "one two");
    h.ctrl('y');
    assert_eq!(h.doc_text(), "one two ");
    // Cut removes the selection and puts it on the clipboard.
    h.ctrl('a');
    h.ctrl('x');
    assert_eq!(h.doc_text(), "");
    h.ctrl('v');
    assert_eq!(h.doc_text(), "one two ");
}

#[test]
fn quitting_with_unsaved_changes_asks_first() {
    let mut h = harness(&[("a.txt", "x")], Some("a.txt"));
    h.typ("y");
    h.ctrl('q');
    assert!(!h.app.should_quit);
    assert!(h.screen().contains("unsaved changes"));
    // Cancel keeps the editor open.
    h.key(KeyCode::Esc);
    assert!(!h.app.should_quit);
    assert!(matches!(h.app.overlay, Overlay::None));
    // Save and quit.
    h.ctrl('q');
    h.typ("s");
    assert!(h.app.should_quit);
    assert_eq!(h.disk("a.txt"), "yx");
}

#[test]
fn discarding_quits_without_writing() {
    let mut h = harness(&[("a.txt", "x")], Some("a.txt"));
    h.typ("y");
    h.ctrl('q');
    h.typ("d");
    assert!(h.app.should_quit);
    assert_eq!(h.disk("a.txt"), "x");
}

#[test]
fn quitting_a_clean_editor_is_immediate() {
    let mut h = harness(&[("a.txt", "x")], Some("a.txt"));
    h.ctrl('q');
    assert!(h.app.should_quit);
}

#[test]
fn closing_tabs_with_and_without_changes() {
    let mut h = harness(&[("a.txt", "a"), ("b.txt", "b")], Some("a.txt"));
    h.ctrl('p');
    h.typ("b.txt");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.tabs.docs.len(), 2);
    assert_eq!(h.app.tabs.active_doc().unwrap().name(), "b.txt");
    h.typ("!");
    h.ctrl('w');
    assert!(matches!(h.app.overlay, Overlay::Confirm(_)));
    h.typ("c");
    assert_eq!(h.app.tabs.docs.len(), 2, "cancel keeps the tab");
    h.ctrl('w');
    h.typ("d");
    assert_eq!(h.app.tabs.docs.len(), 1);
    assert_eq!(h.disk("b.txt"), "b");
    h.ctrl('w');
    assert!(h.app.tabs.is_empty());
    assert_eq!(h.app.focus, Focus::Explorer);
    assert!(h.screen().contains("Go to file"));
}

#[test]
fn quick_open_filters_and_opens() {
    let mut h = harness(
        &[
            ("src/main.rs", SAMPLE),
            ("src/ui/editor.rs", "// ed"),
            ("Cargo.toml", ""),
        ],
        None,
    );
    assert!(h.app.tabs.is_empty());
    h.ctrl('p');
    assert!(h.screen().contains("Go to File"));
    h.typ("uied");
    assert!(h.screen().contains("src/ui/editor.rs"));
    h.key(KeyCode::Enter);
    assert!(matches!(h.app.overlay, Overlay::None));
    assert_eq!(h.app.tabs.active_doc().unwrap().name(), "editor.rs");
    assert_eq!(h.app.focus, Focus::Editor);
    // Escape closes the picker without doing anything.
    h.ctrl('p');
    h.key(KeyCode::Esc);
    assert!(matches!(h.app.overlay, Overlay::None));
}

#[test]
fn command_palette_runs_commands() {
    let mut h = harness(&[("a.txt", "x")], Some("a.txt"));
    assert_eq!(h.app.theme.name, ThemeName::Dark);
    h.key(KeyCode::F(1));
    h.typ("toggle theme");
    assert!(h.screen().contains("Toggle Dark/Light Theme"));
    h.key(KeyCode::Enter);
    assert_eq!(h.app.theme.name, ThemeName::Light);
    // The choice is saved in the config file.
    let saved = fs::read_to_string(&h.app.paths.config).unwrap();
    assert!(saved.contains("light"));
    // The palette also shows shortcuts, including fallbacks.
    h.key(KeyCode::F(1));
    h.typ("quick");
    assert!(h.screen().contains("Ctrl+P"));
}

#[test]
fn ctrl_shift_p_opens_the_palette_too() {
    let mut h = harness(&[("a.txt", "x")], Some("a.txt"));
    h.press(
        KeyCode::Char('P'),
        KeyModifiers::CONTROL | KeyModifiers::SHIFT,
    );
    assert!(h.screen().contains("Commands"));
}

#[test]
fn find_walks_through_matches_and_wraps() {
    let mut h = harness(&[("a.txt", "cat dog cat\ncow cat")], Some("a.txt"));
    h.ctrl('f');
    h.typ("cat");
    assert!(h.screen().contains("1 of 3"));
    h.key(KeyCode::Enter);
    assert!(h.screen().contains("2 of 3"));
    assert_eq!(h.app.tabs.active_doc().unwrap().cursor.pos(), (0, 11));
    h.key(KeyCode::Enter);
    h.key(KeyCode::Enter);
    assert!(h.screen().contains("1 of 3"), "wraps around");
    h.key(KeyCode::Up);
    assert!(h.screen().contains("3 of 3"));
    h.key(KeyCode::Esc);
    assert!(matches!(h.app.overlay, Overlay::None));
    // F3 still finds the next one with the box closed.
    h.key(KeyCode::F(3));
    assert_eq!(
        h.app.tabs.active_doc().unwrap().selected_text().as_deref(),
        Some("cat")
    );
}

#[test]
fn find_reports_no_results_and_case_toggle() {
    let mut h = harness(&[("a.txt", "Cat cat")], Some("a.txt"));
    h.ctrl('f');
    h.typ("CAT");
    assert!(h.screen().contains("1 of 2"));
    h.alt('c');
    assert!(h.screen().contains("No results"));
    h.alt('c');
    assert!(h.screen().contains("1 of 2"));
}

#[test]
fn replace_one_and_replace_all_with_undo() {
    let mut h = harness(&[("a.txt", "a-a-a")], Some("a.txt"));
    h.ctrl('h');
    h.typ("a");
    h.key(KeyCode::Tab);
    h.typ("bb");
    // Typing the query already selected the first match, so Enter replaces it
    // and moves on to the next one.
    h.key(KeyCode::Enter);
    assert_eq!(h.doc_text(), "bb-a-a");
    assert_eq!(
        h.app.tabs.active_doc().unwrap().selected_text().as_deref(),
        Some("a")
    );
    h.press(KeyCode::Char('a'), KeyModifiers::ALT);
    assert_eq!(h.doc_text(), "bb-bb-bb");
    assert!(h.screen().contains("Replaced"));
    h.key(KeyCode::Esc);
    h.ctrl('z');
    assert_eq!(h.doc_text(), "bb-a-a");
}

#[test]
fn go_to_line() {
    let text = (1..=100)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut h = harness(&[("a.txt", &text)], Some("a.txt"));
    h.ctrl('g');
    h.typ("42");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.tabs.active_doc().unwrap().cursor.line, 41);
    let s = h.screen();
    assert!(s.contains("line 42"));
    assert!(s.contains("Ln 42"));
    // Garbage keeps the prompt open with a message.
    h.ctrl('g');
    h.typ("abc");
    h.key(KeyCode::Enter);
    assert!(h.screen().contains("Type a line number"));
}

#[test]
fn explorer_keyboard_navigation_and_opening() {
    let mut h = harness(
        &[
            ("src/main.rs", SAMPLE),
            ("src/lib.rs", ""),
            ("Cargo.toml", "x"),
        ],
        None,
    );
    assert_eq!(h.app.focus, Focus::Explorer);
    h.key(KeyCode::Enter); // expands src
    h.key(KeyCode::Down);
    h.key(KeyCode::Down);
    assert_eq!(h.app.explorer.selected_entry().unwrap().name, "main.rs");
    h.key(KeyCode::Enter);
    assert_eq!(h.app.tabs.active_doc().unwrap().name(), "main.rs");
    assert_eq!(h.app.focus, Focus::Editor);
    h.alt('1');
    assert_eq!(h.app.focus, Focus::Explorer);
    h.key(KeyCode::Left); // main.rs is a file, so Left jumps to its folder
    assert_eq!(h.app.explorer.selected_entry().unwrap().name, "src");
}

#[test]
fn explorer_creates_renames_and_deletes() {
    let mut h = harness(&[("a.txt", "x")], None);
    // New file.
    h.key(KeyCode::Char('n'));
    h.typ("notes/todo.md");
    h.key(KeyCode::Enter);
    assert!(h.path("notes/todo.md").is_file());
    assert_eq!(h.app.tabs.active_doc().unwrap().name(), "todo.md");
    // Name clash keeps the prompt open.
    h.alt('1');
    h.key(KeyCode::Char('n'));
    h.typ("../escape");
    h.key(KeyCode::Enter);
    assert!(h.screen().contains("'..'"));
    h.key(KeyCode::Esc);
    // Rename the selected entry; open tabs follow.
    let i = h
        .app
        .explorer
        .entries
        .iter()
        .position(|e| e.name == "todo.md")
        .unwrap();
    h.app.explorer.select_index(i);
    h.key(KeyCode::F(2));
    h.ctrl('u');
    h.typ("done.md");
    h.key(KeyCode::Enter);
    assert!(h.path("notes/done.md").is_file());
    assert_eq!(h.app.tabs.active_doc().unwrap().name(), "done.md");
    // Delete asks first, then closes the tab.
    h.key(KeyCode::Delete);
    assert!(h.screen().contains("cannot be undone") || h.screen().contains("cannot be"));
    h.typ("n");
    assert!(h.path("notes/done.md").exists());
    h.key(KeyCode::Delete);
    h.typ("y");
    assert!(!h.path("notes/done.md").exists());
    assert!(h.app.tabs.is_empty());
}

#[test]
fn hidden_files_toggle() {
    let mut h = harness(&[(".env", "x"), ("a.txt", "")], None);
    assert!(!h.screen().contains(".env"));
    h.key(KeyCode::Char('H'));
    assert!(h.screen().contains(".env"));
}

#[test]
fn mouse_clicks_open_files_and_place_the_cursor() {
    let mut h = harness(
        &[
            ("a.txt", "first line\nsecond line\nthird"),
            ("b.txt", "bee"),
        ],
        None,
    );
    let (x, y) = h.explorer_row_xy("a.txt");
    h.click(x, y);
    assert_eq!(h.app.tabs.active_doc().unwrap().name(), "a.txt");
    assert_eq!(h.app.focus, Focus::Editor);

    // Click on the second line, a few characters in.
    let text = h.app.view.text;
    h.click(text.x + 3, text.y + 1);
    assert_eq!(h.app.tabs.active_doc().unwrap().cursor.pos(), (1, 3));

    // Open a second file, then click back on the first tab.
    let (x, y) = h.explorer_row_xy("b.txt");
    h.click(x, y);
    assert_eq!(h.app.tabs.docs.len(), 2);
    let hit = h.app.rects.tab_hits[0].0;
    h.click(hit.x + 2, hit.y);
    assert_eq!(h.app.tabs.active, 0);
}

#[test]
fn mouse_drag_selects_text_and_wheel_scrolls() {
    let text = (1..=80)
        .map(|i| format!("line number {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut h = harness(&[("a.txt", &text)], Some("a.txt"));
    let t = h.app.view.text;
    h.mouse(MouseEventKind::Down(MouseButton::Left), t.x + 5, t.y);
    h.mouse(MouseEventKind::Drag(MouseButton::Left), t.x + 4, t.y + 2);
    h.mouse(MouseEventKind::Up(MouseButton::Left), t.x + 4, t.y + 2);
    let doc = h.app.tabs.active_doc().unwrap();
    assert_eq!(doc.cursor.anchor, Some((0, 5)));
    assert_eq!(doc.cursor.pos(), (2, 4));
    assert!(
        doc.selected_text()
            .unwrap()
            .starts_with("number 1\nline number 2\nline")
    );

    h.mouse(MouseEventKind::ScrollDown, t.x + 2, t.y + 2);
    assert_eq!(h.app.tabs.active_doc().unwrap().scroll_y, 3);
    h.mouse(MouseEventKind::ScrollUp, t.x + 2, t.y + 2);
    h.mouse(MouseEventKind::ScrollUp, t.x + 2, t.y + 2);
    assert_eq!(h.app.tabs.active_doc().unwrap().scroll_y, 0);
    // The cursor is not dragged along by the wheel.
    assert_eq!(h.app.tabs.active_doc().unwrap().cursor.pos(), (2, 4));
}

#[test]
fn dragging_the_panel_borders_resizes_them() {
    let mut h = harness(&[("a.txt", "x")], Some("a.txt"));
    let border_x = h.app.rects.explorer.right() - 1;
    let y = h.app.rects.explorer.y + 3;
    let before = h.app.config.sidebar_width;
    h.mouse(MouseEventKind::Down(MouseButton::Left), border_x, y);
    h.mouse(MouseEventKind::Drag(MouseButton::Left), border_x + 10, y);
    h.mouse(MouseEventKind::Up(MouseButton::Left), border_x + 10, y);
    assert_eq!(h.app.config.sidebar_width, before + 10);
    assert_eq!(h.app.rects.explorer.width, before + 10);

    // Keyboard resizing works too.
    h.alt('[');
    assert_eq!(h.app.config.sidebar_width, before + 8);
}

#[test]
fn toggling_panels_and_focus() {
    let mut h = harness(&[("a.txt", "x")], Some("a.txt"));
    h.ctrl('b');
    assert!(!h.app.show_explorer);
    assert!(h.app.rects.explorer_inner.width == 0);
    h.ctrl('b');
    assert!(h.app.show_explorer);
    assert_eq!(h.app.focus, Focus::Explorer);
    h.alt('2');
    assert_eq!(h.app.focus, Focus::Editor);
}

#[cfg(unix)]
#[test]
fn integrated_terminal_runs_a_shell_in_the_folder() {
    let mut h = harness(&[("marker_file.txt", "x")], None);
    h.ctrl('t');
    assert!(h.app.show_terminal);
    assert_eq!(h.app.focus, Focus::Terminal);
    h.typ("ls\n");
    // Shell output arrives as events from the reader thread.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut seen = false;
    while std::time::Instant::now() < deadline && !seen {
        if let Ok(ev) = h._rx.recv_timeout(Duration::from_millis(100)) {
            h.event(ev);
        }
        seen = h.screen().matches("marker_file.txt").count() >= 2; // explorer + ls output
    }
    assert!(seen, "screen:\n{}", h.screen());
    // Editor shortcuts do not leak into the shell, but the toggle still works.
    h.ctrl('t');
    assert!(!h.app.show_terminal);
    assert_eq!(h.app.focus, Focus::Explorer);
}

#[cfg(unix)]
#[test]
fn shell_exit_closes_the_panel() {
    let mut h = harness(&[("a.txt", "x")], None);
    h.ctrl('t');
    h.typ("exit\n");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while h.app.terminal.is_some() && std::time::Instant::now() < deadline {
        if let Ok(ev) = h._rx.recv_timeout(Duration::from_millis(100)) {
            h.event(ev);
        }
    }
    assert!(h.app.terminal.is_none());
    assert!(!h.app.show_terminal);
    assert!(h.screen().contains("Shell exited"));
}

#[test]
fn unchanged_files_reload_silently_and_edited_ones_ask() {
    let mut h = harness(&[("a.txt", "v1"), ("b.txt", "b1")], Some("a.txt"));
    h.ctrl('p');
    h.typ("b.txt");
    h.key(KeyCode::Enter);
    h.typ("EDIT");
    std::thread::sleep(Duration::from_millis(30));
    fs::write(h.path("a.txt"), "v2 from outside").unwrap();
    fs::write(h.path("b.txt"), "b2 from outside").unwrap();

    h.event(Event::FsChanged);
    std::thread::sleep(Duration::from_millis(200));
    h.event(Event::Tick);

    // a.txt had no edits: reloaded. b.txt did: the user is asked.
    assert_eq!(h.app.tabs.docs[0].buffer.to_string(), "v2 from outside");
    assert!(matches!(h.app.overlay, Overlay::Confirm(_)));
    assert!(h.screen().contains("changed by another program"));
    h.typ("n");
    assert_eq!(h.app.tabs.docs[1].buffer.to_string(), "EDITb1");
    // Answering "no" stops the nagging.
    h.event(Event::FsChanged);
    std::thread::sleep(Duration::from_millis(200));
    h.event(Event::Tick);
    assert!(matches!(h.app.overlay, Overlay::None));
}

#[test]
fn explorer_follows_files_created_outside() {
    let mut h = harness(&[("a.txt", "")], None);
    assert!(!h.screen().contains("new_from_outside.txt"));
    fs::write(h.path("new_from_outside.txt"), "").unwrap();
    h.event(Event::FsChanged);
    std::thread::sleep(Duration::from_millis(200));
    h.event(Event::Tick);
    assert!(h.screen().contains("new_from_outside.txt"));
}

#[test]
fn folder_picker_opens_a_typed_path_and_remembers_it() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("hello.txt"), "hi").unwrap();
    let home = tempfile::tempdir().unwrap();
    let (tx, _rx) = channel();
    let setup = Setup {
        config: Config::default(),
        recent: Recent::default(),
        paths: Paths::under(home.path()),
        theme_override: None,
        truecolor: true,
        clipboard: Clipboard::in_memory(),
        warning: None,
    };
    let mut app = App::new(
        Launch::Picker {
            message: Some("Path does not exist: /nope".into()),
        },
        setup,
        tx,
    );
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
    assert!(matches!(app.screen, Screen::Picker(_)));

    let text: String = term
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect();
    assert!(text.contains("Open a folder to get started"));
    assert!(text.contains("Path does not exist"));

    // A bad path shows an error and stays on the picker.
    for c in "/definitely/missing".chars() {
        app.handle_event(Event::Key(KeyEvent::new(
            KeyCode::Char(c),
            KeyModifiers::NONE,
        )));
    }
    app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));
    assert!(matches!(app.screen, Screen::Picker(_)));

    // Replace it with a real one.
    for _ in 0.."/definitely/missing".len() {
        app.handle_event(Event::Key(KeyEvent::new(
            KeyCode::Backspace,
            KeyModifiers::NONE,
        )));
    }
    for c in dir.path().display().to_string().chars() {
        app.handle_event(Event::Key(KeyEvent::new(
            KeyCode::Char(c),
            KeyModifiers::NONE,
        )));
    }
    app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));
    assert!(matches!(app.screen, Screen::Workspace));
    assert_eq!(app.root, fs::canonicalize(dir.path()).unwrap());
    assert_eq!(
        app.recent.folders,
        vec![fs::canonicalize(dir.path()).unwrap()]
    );
    assert!(app.paths.recent.exists(), "recent folders are saved");

    // "Open another folder" goes back to the picker.
    app.update(Action::OpenFolder);
    assert!(matches!(app.screen, Screen::Picker(_)));
}

#[test]
fn picker_escape_quits() {
    let home = tempfile::tempdir().unwrap();
    let (tx, _rx) = channel();
    let setup = Setup {
        config: Config::default(),
        recent: Recent::default(),
        paths: Paths::under(home.path()),
        theme_override: None,
        truecolor: false,
        clipboard: Clipboard::in_memory(),
        warning: None,
    };
    let mut app = App::new(Launch::Picker { message: None }, setup, tx);
    app.handle_event(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
    assert!(app.should_quit);
}

#[test]
fn config_warnings_and_custom_keys() {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), "x").unwrap();
    let mut config = Config::default();
    config.keys.insert("ctrl+k".into(), "go-to-line".into());
    config.keys.insert("ctrl+bad+".into(), "find".into());
    let (tx, _rx) = channel();
    let setup = Setup {
        config,
        recent: Recent::default(),
        paths: Paths::under(home.path()),
        theme_override: Some(ThemeName::Light),
        truecolor: true,
        clipboard: Clipboard::in_memory(),
        warning: None,
    };
    let target = Target {
        root: fs::canonicalize(dir.path()).unwrap(),
        file: Some(fs::canonicalize(dir.path().join("a.txt")).unwrap()),
    };
    let mut app = App::new(Launch::Open(target), setup, tx);
    assert_eq!(app.theme.name, ThemeName::Light);
    assert!(app.status.as_ref().is_some_and(|s| s.level == Level::Error));
    app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Char('k'),
        KeyModifiers::CONTROL,
    )));
    assert!(matches!(app.overlay, Overlay::Prompt(_)));
}

#[test]
fn tiny_terminal_shows_a_message_instead_of_crashing() {
    let mut h = harness_sized(&[("a.txt", "x")], Some("a.txt"), 30, 8);
    assert!(h.screen().contains("too small"));
    for (w, hgt) in [(0, 0), (1, 1), (50, 10), (60, 12), (200, 60)] {
        let mut h = harness_sized(
            &[("a.txt", "hello world")],
            Some("a.txt"),
            w.max(1),
            hgt.max(1),
        );
        h.ctrl('t');
        h.ctrl('f');
        let _ = h.screen();
    }
}

#[test]
fn status_bar_shows_position_selection_and_language() {
    let mut h = harness(&[("main.rs", "fn main() {}\nlet x = 1;")], Some("main.rs"));
    h.press(KeyCode::Down, KeyModifiers::NONE);
    h.key(KeyCode::End);
    let s = h.screen();
    assert!(s.contains("Ln 2, Col 11"), "{s}");
    assert!(s.contains("Rust"));
    assert!(s.contains("UTF-8 LF"));
    h.press(KeyCode::Left, KeyModifiers::SHIFT);
    h.press(KeyCode::Left, KeyModifiers::SHIFT);
    assert!(h.screen().contains("(2 selected)"));
}

#[test]
fn binary_files_report_an_error_instead_of_opening() {
    let mut h = harness(&[("a.txt", "x")], None);
    fs::write(h.path("blob.bin"), [0xffu8, 0xfe, 0x00]).unwrap();
    h.app.open_file(&h.path("blob.bin"));
    assert!(h.app.tabs.is_empty());
    assert!(h.screen().contains("not valid UTF-8"));
}

#[test]
fn help_lists_shortcuts_and_closes() {
    let mut h = harness(&[("a.txt", "x")], None);
    h.key(KeyCode::Char('?'));
    let s = h.screen();
    assert!(s.contains("Keyboard shortcuts"));
    assert!(s.contains("Ctrl+P"));
    h.key(KeyCode::Esc);
    assert!(matches!(h.app.overlay, Overlay::None));
}

#[test]
fn no_redraw_when_nothing_changes() {
    let mut h = harness(&[("a.txt", "x")], Some("a.txt"));
    assert!(h.app.take_redraw());
    assert!(!h.app.take_redraw());
    h.app.handle_event(Event::Tick);
    assert!(!h.app.take_redraw(), "an idle tick must not cause a redraw");
    h.app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Moved,
        column: 3,
        row: 3,
        modifiers: KeyModifiers::NONE,
    }));
    assert!(
        !h.app.take_redraw(),
        "mouse movement must not cause a redraw"
    );
    h.app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Char('a'),
        KeyModifiers::NONE,
    )));
    assert!(h.app.take_redraw());
}
