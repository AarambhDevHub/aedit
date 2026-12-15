//! The application: all state in one place, changed only by `handle_event`.
//!
//! Events come from the input thread, the shell, and the file watcher. Each one
//! becomes a change of state, then the main loop draws the new state. Nothing
//! else mutates `App`, which is what keeps a program this size easy to follow.

mod actions;
mod keys;
mod mouse;
mod overlays;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;

use crate::cli::{Launch, Target, resolve_target};
use crate::clipboard::Clipboard;
use crate::config::{Config, Paths, Recent};
use crate::editor::view::ViewInfo;
use crate::event::Event;
use crate::explorer::Explorer;
use crate::keymap::Keymap;
use crate::overlay::{Confirm, ConfirmKind, Overlay};
use crate::picker::{Outcome, PickerState};
use crate::tabs::Tabs;
use crate::terminal::TerminalPane;
use crate::theme::{Theme, ThemeName};
use crate::watch::Watcher;

#[cfg(test)]
mod tests;

const STATUS_LIFETIME: Duration = Duration::from_secs(5);
const FS_DEBOUNCE: Duration = Duration::from_millis(150);

pub enum Screen {
    /// Mode 2: no folder yet, ask for one.
    Picker(Box<PickerState>),
    Workspace,
}

/// Which panel receives the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Explorer,
    Editor,
    Terminal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Error,
}

pub struct Status {
    pub text: String,
    pub level: Level,
    pub since: Instant,
}

/// Where things were drawn last frame, for turning mouse clicks into actions.
#[derive(Clone, Debug, Default)]
pub struct Rects {
    pub explorer: Rect,
    pub explorer_inner: Rect,
    pub tab_bar: Rect,
    pub tab_hits: Vec<(Rect, usize)>,
    pub editor: Rect,
    pub terminal: Rect,
    pub terminal_inner: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drag {
    Editor,
    Sidebar,
    Terminal,
}

/// Everything `App::new` needs besides the launch mode.
pub struct Setup {
    pub config: Config,
    pub recent: Recent,
    pub paths: Paths,
    pub theme_override: Option<ThemeName>,
    pub truecolor: bool,
    pub clipboard: Clipboard,
    /// A problem found while loading settings, shown in the status bar.
    pub warning: Option<String>,
}

pub struct App {
    pub screen: Screen,
    pub root: PathBuf,
    pub config: Config,
    pub paths: Paths,
    pub recent: Recent,
    pub theme: Theme,
    truecolor: bool,
    keymap: Keymap,
    pub focus: Focus,
    pub show_explorer: bool,
    pub show_terminal: bool,
    pub explorer: Explorer,
    pub tabs: Tabs,
    pub terminal: Option<TerminalPane>,
    pub overlay: Overlay,
    pub status: Option<Status>,
    pub clipboard: Clipboard,
    pub rects: Rects,
    pub view: ViewInfo,
    pub drag: Option<Drag>,
    pub should_quit: bool,
    redraw: bool,
    /// Scroll to the cursor on the next draw (set by keys, not by the mouse wheel).
    pub follow_cursor: bool,
    pub follow_explorer: bool,
    pub last_find: Option<(String, bool)>,
    tx: Sender<Event>,
    watcher: Option<Watcher>,
    fs_pending: Option<Instant>,
}

impl App {
    pub fn new(launch: Launch, setup: Setup, tx: Sender<Event>) -> Self {
        let Setup {
            config,
            mut recent,
            paths,
            theme_override,
            truecolor,
            clipboard,
            warning,
        } = setup;
        let theme_name = theme_override.unwrap_or(config.theme);
        let (keymap, key_warnings) = Keymap::from_config(&config.keys);

        recent.prune_missing();
        let mut app = Self {
            screen: Screen::Workspace,
            root: PathBuf::new(),
            theme: Theme::new(theme_name, truecolor),
            truecolor,
            keymap,
            config,
            paths,
            recent,
            focus: Focus::Explorer,
            show_explorer: true,
            show_terminal: false,
            explorer: Explorer::empty(),
            tabs: Tabs::default(),
            terminal: None,
            overlay: Overlay::None,
            status: None,
            clipboard,
            rects: Rects::default(),
            view: ViewInfo::default(),
            drag: None,
            should_quit: false,
            redraw: true,
            follow_cursor: false,
            follow_explorer: false,
            last_find: None,
            tx,
            watcher: None,
            fs_pending: None,
        };

        match launch {
            Launch::Open(target) => app.open_workspace(target),
            Launch::Picker { message } => app.show_picker(message),
        }
        if let Some(text) = warning.or_else(|| key_warnings.into_iter().next()) {
            app.set_error(text);
        }
        app
    }

    // ------------------------------------------------------------------
    // Small helpers
    // ------------------------------------------------------------------

    /// Returns true once per batch of changes, so idle time costs no drawing.
    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.redraw)
    }

    pub fn request_redraw(&mut self) {
        self.redraw = true;
    }

    pub fn set_status(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            level: Level::Info,
            since: Instant::now(),
        });
        self.redraw = true;
    }

    pub fn set_error(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            level: Level::Error,
            since: Instant::now(),
        });
        self.redraw = true;
    }

    pub fn in_workspace(&self) -> bool {
        matches!(self.screen, Screen::Workspace)
    }

    fn save_recent(&self) {
        if let Err(e) = self.recent.save_to(&self.paths.recent) {
            tracing::warn!("cannot save recent folders: {e:#}");
        }
    }

    fn save_config(&self) {
        if let Err(e) = self.config.save_to(&self.paths.config) {
            tracing::warn!("cannot save config: {e:#}");
        }
    }

    // ------------------------------------------------------------------
    // Opening and closing workspaces
    // ------------------------------------------------------------------

    fn picker_start_text() -> &'static str {
        if dirs::home_dir().is_some() {
            "~/"
        } else {
            "./"
        }
    }

    pub fn show_picker(&mut self, message: Option<String>) {
        self.recent.prune_missing();
        self.screen = Screen::Picker(Box::new(PickerState::new(
            self.recent.folders.clone(),
            message,
            Self::picker_start_text(),
        )));
        self.redraw = true;
    }

    pub fn open_workspace(&mut self, target: Target) {
        self.terminal = None;
        self.show_terminal = false;
        self.overlay = Overlay::None;
        self.tabs = Tabs::default();
        self.root = target.root.clone();
        self.explorer = Explorer::new(target.root.clone(), self.config.show_hidden);
        self.screen = Screen::Workspace;
        self.focus = Focus::Explorer;
        self.recent.push(&target.root);
        self.save_recent();
        self.sync_watcher();
        if let Some(file) = target.file {
            self.open_file(&file);
        }
        self.redraw = true;
    }

    pub fn open_file(&mut self, path: &Path) {
        match self.tabs.open(path, self.config.tab_width) {
            Ok(_) => {
                self.focus = Focus::Editor;
                self.follow_cursor = true;
                self.explorer.reveal(path);
                self.follow_explorer = true;
                self.sync_watcher();
            }
            Err(message) => self.set_error(message),
        }
        self.redraw = true;
    }

    /// Point the file watcher at the folders we care about right now.
    pub fn sync_watcher(&mut self) {
        if self.watcher.is_none() {
            match Watcher::new(self.tx.clone()) {
                Ok(w) => self.watcher = Some(w),
                Err(e) => {
                    tracing::warn!("file watching unavailable: {e}");
                    return;
                }
            }
        }
        let mut wanted: HashSet<PathBuf> = HashSet::new();
        if self.in_workspace() && !self.root.as_os_str().is_empty() {
            wanted.extend(self.explorer.watched_dirs());
            wanted.extend(self.tabs.parent_dirs());
        }
        if let Some(w) = &mut self.watcher {
            w.sync(wanted);
        }
    }

    // ------------------------------------------------------------------
    // The one entry point for everything that happens
    // ------------------------------------------------------------------

    pub fn handle_event(&mut self, event: Event) {
        match event {
            Event::Key(key) => {
                self.redraw = true;
                self.on_key(key);
                self.refresh_find_if_stale();
            }
            Event::Mouse(mouse) => self.on_mouse(mouse),
            Event::Paste(text) => {
                self.redraw = true;
                self.on_paste(&text);
            }
            Event::Resize => self.redraw = true,
            Event::Tick => self.on_tick(),
            Event::PtyOutput(id, bytes) => {
                if let Some(t) = self.terminal.as_mut().filter(|t| t.id == id) {
                    t.process(&bytes);
                    self.redraw |= self.show_terminal;
                }
            }
            Event::PtyExit(id) => {
                if self.terminal.as_ref().is_some_and(|t| t.id == id) {
                    self.terminal = None;
                    self.show_terminal = false;
                    if self.focus == Focus::Terminal {
                        self.focus = Focus::Editor;
                    }
                    self.set_status("Shell exited");
                }
            }
            Event::FsChanged => {
                self.fs_pending.get_or_insert_with(Instant::now);
            }
        }
    }

    fn on_tick(&mut self) {
        if self
            .status
            .as_ref()
            .is_some_and(|s| s.since.elapsed() > STATUS_LIFETIME)
        {
            self.status = None;
            self.redraw = true;
        }
        if self.fs_pending.is_some_and(|t| t.elapsed() >= FS_DEBOUNCE) {
            self.fs_pending = None;
            self.process_fs_changes();
            self.redraw = true;
        }
    }

    /// Something changed on disk: refresh the tree and look for edited files.
    fn process_fs_changes(&mut self) {
        if !self.in_workspace() {
            return;
        }
        self.explorer.refresh();
        self.sync_watcher();

        let changed: Vec<usize> = self
            .tabs
            .docs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.changed_on_disk())
            .map(|(i, _)| i)
            .collect();
        for i in changed {
            let name = self.tabs.docs[i].name();
            if self.tabs.docs[i].is_dirty() {
                // The file changed and so did our copy: only the user can decide.
                if matches!(self.overlay, Overlay::None) {
                    self.overlay = Overlay::Confirm(Box::new(Confirm::yes_no(
                        ConfirmKind::Reload(i),
                        "File changed on disk",
                        format!(
                            "{name} was changed by another program.\nReload it and lose your unsaved edits?"
                        ),
                    )));
                }
            } else {
                match self.tabs.docs[i].reload() {
                    Ok(()) => self.set_status(format!("Reloaded {name} (changed on disk)")),
                    Err(e) => self.set_error(e),
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // The folder-picker screen
    // ------------------------------------------------------------------

    fn on_picker_key(&mut self, key: ratatui::crossterm::event::KeyEvent) {
        let Screen::Picker(state) = &mut self.screen else {
            return;
        };
        match state.handle_key(key) {
            Outcome::Pending => {}
            Outcome::Quit => self.should_quit = true,
            Outcome::Open(raw) => match resolve_target(&raw) {
                Ok(target) => self.open_workspace(target),
                Err(message) => {
                    if let Screen::Picker(state) = &mut self.screen {
                        state.message = Some(message);
                    }
                }
            },
        }
    }

    // ------------------------------------------------------------------
    // Terminal panel
    // ------------------------------------------------------------------

    /// Start the shell on first use. It lives until the shell exits.
    pub fn ensure_terminal(&mut self) {
        if self.terminal.is_some() {
            return;
        }
        let inner = self.rects.terminal_inner;
        let (rows, cols) = if inner.width > 0 && inner.height > 0 {
            (inner.height, inner.width)
        } else {
            (12, 80)
        };
        match TerminalPane::spawn(&self.root, rows, cols, self.tx.clone()) {
            Ok(pane) => self.terminal = Some(pane),
            Err(e) => self.set_error(format!("Cannot start the terminal: {e:#}")),
        }
    }

    pub fn toggle_theme(&mut self) {
        self.config.theme = self.theme.name.toggled();
        self.theme = Theme::new(self.config.theme, self.truecolor);
        self.save_config();
    }
}
