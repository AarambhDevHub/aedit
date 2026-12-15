//! Carrying out actions. Keys, mouse and the command palette all end up here.

use super::{App, Focus};
use crate::action::{Action, COMMANDS};
use crate::cli::display_path;
use crate::explorer::ops;
use crate::overlay::{
    Choice, Confirm, ConfirmKind, FindState, Item, ListPicker, Overlay, Payload, Prompt,
    PromptKind, collect_files,
};

impl App {
    pub fn update(&mut self, action: Action) {
        self.redraw = true;
        match action {
            Action::Quit => self.request_quit(),
            Action::Save => self.save_active(),
            Action::SaveAll => {
                self.save_all();
            }
            Action::CloseTab => self.request_close_tab(self.tabs.active),
            Action::NextTab => {
                self.tabs.next();
                self.follow_cursor = true;
            }
            Action::PrevTab => {
                self.tabs.prev();
                self.follow_cursor = true;
            }
            Action::ToggleExplorer => {
                self.show_explorer = !self.show_explorer;
                self.focus = if self.show_explorer {
                    Focus::Explorer
                } else if self.focus == Focus::Explorer {
                    Focus::Editor
                } else {
                    self.focus
                };
            }
            Action::ToggleTerminal => self.toggle_terminal(),
            Action::FocusExplorer => {
                self.show_explorer = true;
                self.focus = Focus::Explorer;
                self.follow_explorer = true;
            }
            Action::FocusEditor => self.focus = Focus::Editor,
            Action::FocusTerminal => {
                self.ensure_terminal();
                if self.terminal.is_some() {
                    self.show_terminal = true;
                    self.focus = Focus::Terminal;
                }
            }
            Action::QuickOpen => {
                let items = collect_files(&self.root, self.config.show_hidden);
                self.overlay =
                    Overlay::Picker(Box::new(ListPicker::new("Go to File", items, true)));
            }
            Action::CommandPalette => {
                let items = COMMANDS
                    .iter()
                    .map(|c| Item {
                        label: c.name.to_owned(),
                        detail: c.keys.to_owned(),
                        payload: Payload::Command(c.action),
                    })
                    .collect();
                self.overlay = Overlay::Picker(Box::new(ListPicker::new("Commands", items, false)));
            }
            Action::Find => self.open_find(false),
            Action::Replace => self.open_find(true),
            Action::FindNext => self.goto_match(true),
            Action::FindPrev => self.goto_match(false),
            Action::GoToLine => {
                if !self.tabs.is_empty() {
                    self.overlay = Overlay::Prompt(Box::new(Prompt::new(PromptKind::GoToLine, "")));
                }
            }
            Action::Undo
            | Action::Redo
            | Action::Copy
            | Action::Cut
            | Action::Paste
            | Action::SelectAll => {
                self.edit_action(action);
            }
            Action::NewFile => self.prompt_new(false),
            Action::NewFolder => self.prompt_new(true),
            Action::RenameEntry => self.prompt_rename(),
            Action::DeleteEntry => self.confirm_delete(),
            Action::ToggleHidden => {
                self.explorer.toggle_hidden();
                self.config.show_hidden = self.explorer.show_hidden;
                self.sync_watcher();
            }
            Action::ToggleTheme => self.toggle_theme(),
            Action::SidebarGrow => {
                self.config.sidebar_width = (self.config.sidebar_width + 2).min(80)
            }
            Action::SidebarShrink => {
                self.config.sidebar_width = self.config.sidebar_width.saturating_sub(2).max(15)
            }
            Action::TerminalGrow => {
                self.config.terminal_height = (self.config.terminal_height + 2).min(60)
            }
            Action::TerminalShrink => {
                self.config.terminal_height = self.config.terminal_height.saturating_sub(2).max(4)
            }
            Action::OpenFolder => self.request_open_folder(),
            Action::Help => self.overlay = Overlay::Help { scroll: 0 },
        }
    }

    // ------------------------------------------------------------------
    // Terminal
    // ------------------------------------------------------------------

    fn toggle_terminal(&mut self) {
        if self.show_terminal && self.focus == Focus::Terminal {
            // Pressing the shortcut again from inside the terminal hides it.
            self.show_terminal = false;
            self.focus = if self.tabs.is_empty() {
                Focus::Explorer
            } else {
                Focus::Editor
            };
        } else if self.show_terminal {
            self.focus = Focus::Terminal;
        } else {
            self.ensure_terminal();
            if self.terminal.is_some() {
                self.show_terminal = true;
                self.focus = Focus::Terminal;
            }
        }
    }

    // ------------------------------------------------------------------
    // Editing commands from the palette and shortcuts
    // ------------------------------------------------------------------

    fn edit_action(&mut self, action: Action) {
        if self.tabs.is_empty() {
            return;
        }
        self.focus = Focus::Editor;
        let Some(doc) = self.tabs.docs.get_mut(self.tabs.active) else {
            return;
        };
        match action {
            Action::Undo => {
                doc.undo();
            }
            Action::Redo => {
                doc.redo();
            }
            Action::Copy => {
                if let Some(text) = doc.selected_text() {
                    self.clipboard.set_text(&text);
                    self.status = None;
                }
            }
            Action::Cut => {
                if let Some(text) = doc.selected_text() {
                    self.clipboard.set_text(&text);
                    doc.delete_selection();
                }
            }
            Action::Paste => {
                let text = self.clipboard.get_text();
                doc.insert_text(&text);
            }
            Action::SelectAll => doc.select_all(),
            _ => {}
        }
        self.follow_cursor = true;
    }

    // ------------------------------------------------------------------
    // Saving, closing, quitting
    // ------------------------------------------------------------------

    fn save_active(&mut self) {
        let Some(doc) = self.tabs.docs.get_mut(self.tabs.active) else {
            return;
        };
        let name = doc.name();
        match doc.save() {
            Ok(()) => self.set_status(format!("Saved {name}")),
            Err(e) => self.set_error(format!("Cannot save {name}: {e}")),
        }
    }

    /// Save every modified file. Returns false if any save failed.
    pub(super) fn save_all(&mut self) -> bool {
        let mut saved = 0;
        let mut failed = None;
        for doc in &mut self.tabs.docs {
            if doc.is_dirty() {
                match doc.save() {
                    Ok(()) => saved += 1,
                    Err(e) => failed = Some(format!("Cannot save {}: {e}", doc.name())),
                }
            }
        }
        match failed {
            Some(message) => {
                self.set_error(message);
                false
            }
            None => {
                if saved > 0 {
                    self.set_status(format!(
                        "Saved {saved} file{}",
                        if saved == 1 { "" } else { "s" }
                    ));
                }
                true
            }
        }
    }

    fn unsaved_message(&self) -> String {
        let names: Vec<String> = self
            .tabs
            .dirty_indices()
            .iter()
            .map(|&i| self.tabs.docs[i].name())
            .collect();
        format!("These files have unsaved changes:\n{}", names.join(", "))
    }

    fn request_quit(&mut self) {
        if self.tabs.dirty_indices().is_empty() {
            self.should_quit = true;
        } else {
            let message = self.unsaved_message();
            self.overlay = Overlay::Confirm(Box::new(Confirm::unsaved(
                ConfirmKind::Quit,
                "Quit Aarambh Edit?",
                message,
            )));
        }
    }

    fn request_open_folder(&mut self) {
        if self.tabs.dirty_indices().is_empty() {
            self.show_picker(None);
        } else {
            let message = self.unsaved_message();
            self.overlay = Overlay::Confirm(Box::new(Confirm::unsaved(
                ConfirmKind::OpenFolder,
                "Open another folder?",
                message,
            )));
        }
    }

    fn request_close_tab(&mut self, index: usize) {
        let Some(doc) = self.tabs.docs.get(index) else {
            return;
        };
        if doc.is_dirty() {
            let message = format!("Save changes to {}?", doc.name());
            self.overlay = Overlay::Confirm(Box::new(Confirm::unsaved(
                ConfirmKind::CloseTab(index),
                "Unsaved changes",
                message,
            )));
        } else {
            self.close_tab(index);
        }
    }

    pub(super) fn close_tab(&mut self, index: usize) {
        self.tabs.close(index);
        self.sync_watcher();
        if self.tabs.is_empty() && self.focus == Focus::Editor {
            self.focus = Focus::Explorer;
            self.show_explorer = true;
        }
        self.follow_cursor = true;
    }

    /// Act on the answer to a confirmation question.
    pub(super) fn resolve_confirm(&mut self, kind: ConfirmKind, choice: Choice) {
        if choice == Choice::Cancel || choice == Choice::No {
            if let ConfirmKind::Reload(i) = kind {
                // Keep our version, and stop asking about this disk change.
                if let Some(doc) = self.tabs.docs.get_mut(i) {
                    doc.accept_disk_state();
                }
            }
            return;
        }
        match kind {
            ConfirmKind::Quit => {
                if choice == Choice::Discard || self.save_all() {
                    self.should_quit = true;
                }
            }
            ConfirmKind::OpenFolder => {
                if choice == Choice::Discard || self.save_all() {
                    self.show_picker(None);
                }
            }
            ConfirmKind::CloseTab(i) => {
                if choice == Choice::Save {
                    let Some(doc) = self.tabs.docs.get_mut(i) else {
                        return;
                    };
                    if let Err(e) = doc.save() {
                        let message = format!("Cannot save {}: {e}", doc.name());
                        self.set_error(message);
                        return;
                    }
                }
                self.close_tab(i);
            }
            ConfirmKind::Delete(path) => match ops::delete(&path) {
                Ok(()) => {
                    self.tabs.close_under(&path);
                    self.explorer.refresh();
                    self.sync_watcher();
                    self.set_status(format!("Deleted {}", display_path(&path)));
                }
                Err(e) => self.set_error(e),
            },
            ConfirmKind::Reload(i) => {
                if let Some(doc) = self.tabs.docs.get_mut(i) {
                    match doc.reload() {
                        Ok(()) => {
                            let name = doc.name();
                            self.set_status(format!("Reloaded {name}"));
                        }
                        Err(e) => self.set_error(e),
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Explorer operations
    // ------------------------------------------------------------------

    fn prompt_new(&mut self, folder: bool) {
        self.show_explorer = true;
        let dir = self.explorer.target_dir();
        let kind = if folder {
            PromptKind::NewFolder(dir)
        } else {
            PromptKind::NewFile(dir)
        };
        self.overlay = Overlay::Prompt(Box::new(Prompt::new(kind, "")));
    }

    fn prompt_rename(&mut self) {
        let Some(entry) = self.explorer.selected_entry() else {
            return;
        };
        let (path, name) = (entry.path.clone(), entry.name.clone());
        self.overlay = Overlay::Prompt(Box::new(Prompt::new(PromptKind::Rename(path), &name)));
    }

    fn confirm_delete(&mut self) {
        let Some(entry) = self.explorer.selected_entry() else {
            return;
        };
        let what = if entry.is_dir {
            "folder and everything in it"
        } else {
            "file"
        };
        let message = format!("Delete the {what}\n{}?\nThis cannot be undone.", entry.name);
        let kind = ConfirmKind::Delete(entry.path.clone());
        self.overlay = Overlay::Confirm(Box::new(Confirm::yes_no(kind, "Delete", message)));
    }

    // ------------------------------------------------------------------
    // Find
    // ------------------------------------------------------------------

    fn open_find(&mut self, replace_mode: bool) {
        let Some(doc) = self.tabs.active_doc() else {
            return;
        };
        let initial = match doc.selected_text() {
            Some(t) if !t.contains('\n') && !t.is_empty() && t.chars().count() < 200 => t,
            _ => self
                .last_find
                .as_ref()
                .map(|(q, _)| q.clone())
                .unwrap_or_default(),
        };
        let case = self.last_find.as_ref().is_some_and(|(_, c)| *c);
        self.focus = Focus::Editor;
        self.overlay = Overlay::Find(Box::new(FindState::new(replace_mode, &initial, case)));
        self.find_recompute(true);
    }
}
