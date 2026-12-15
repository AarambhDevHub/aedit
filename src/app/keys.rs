//! Keyboard handling: who gets a key press.
//!
//! Order of priority:
//! 1. an open overlay takes everything
//! 2. the folder-picker screen
//! 3. global shortcuts (`Keymap`), except the few the shell must keep
//! 4. the focused panel: explorer, editor or terminal

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Focus, Screen};
use crate::action::Action;
use crate::overlay::Overlay;
use crate::terminal::keys::key_to_bytes;

/// Shortcuts that still work while the shell has the keyboard. Everything
/// else (Ctrl+C, Ctrl+W, Alt+Left...) belongs to the programs in the shell.
fn works_in_terminal(action: Action) -> bool {
    matches!(
        action,
        Action::Quit
            | Action::ToggleExplorer
            | Action::ToggleTerminal
            | Action::QuickOpen
            | Action::CommandPalette
            | Action::FocusExplorer
            | Action::FocusEditor
            | Action::FocusTerminal
            | Action::SidebarGrow
            | Action::SidebarShrink
            | Action::TerminalGrow
            | Action::TerminalShrink
    )
}

impl App {
    pub(super) fn on_key(&mut self, key: KeyEvent) {
        if !matches!(self.overlay, Overlay::None) {
            self.on_overlay_key(key);
            return;
        }
        if matches!(self.screen, Screen::Picker(_)) {
            self.on_picker_key(key);
            return;
        }

        if let Some(action) = self.keymap.lookup(key)
            && (self.focus != Focus::Terminal || works_in_terminal(action))
        {
            self.update(action);
            return;
        }
        match self.focus {
            Focus::Explorer => self.on_explorer_key(key),
            Focus::Editor => self.on_editor_key(key),
            Focus::Terminal => self.on_terminal_key(key),
        }
    }

    pub(super) fn on_paste(&mut self, text: &str) {
        match &mut self.overlay {
            Overlay::Picker(p) => return p.paste(text),
            Overlay::Find(f) => {
                f.active_input().insert_str(text);
                self.find_recompute(true);
                return;
            }
            Overlay::Prompt(p) => return p.input.insert_str(text),
            Overlay::Confirm(_) | Overlay::Help { .. } => return,
            Overlay::None => {}
        }
        if let Screen::Picker(state) = &mut self.screen {
            state.paste(text);
            return;
        }
        match self.focus {
            Focus::Editor => {
                if let Some(doc) = self.tabs.active_doc_mut() {
                    doc.insert_text(text);
                    self.follow_cursor = true;
                }
            }
            Focus::Terminal => {
                if let Some(t) = &mut self.terminal {
                    // Programs that asked for it get the paste marked as a paste.
                    let bytes = if t.bracketed_paste() {
                        format!("\x1b[200~{text}\x1b[201~").into_bytes()
                    } else {
                        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
                    };
                    t.write_input(&bytes);
                }
            }
            Focus::Explorer => {}
        }
    }

    fn on_terminal_key(&mut self, key: KeyEvent) {
        let Some(t) = &mut self.terminal else {
            // The shell is gone; any key brings the focus back to the editor.
            self.focus = Focus::Editor;
            return;
        };
        // Shift+PageUp/Down scrolls the history, like a normal terminal window.
        if key.modifiers.contains(KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::PageUp | KeyCode::PageDown)
        {
            let page = t.size().0.saturating_sub(1) as isize;
            t.scroll(if key.code == KeyCode::PageUp {
                page
            } else {
                -page
            });
            return;
        }
        if let Some(bytes) = key_to_bytes(key, t.application_cursor()) {
            t.write_input(&bytes);
        }
    }

    fn on_editor_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let page = self.rects.editor.height.saturating_sub(3).max(1) as isize;
        let Some(doc) = self.tabs.active_doc_mut() else {
            if key.code == KeyCode::Esc {
                self.focus = Focus::Explorer;
            }
            return;
        };

        match key.code {
            // AltGr on Windows arrives as Ctrl+Alt and must still type characters.
            KeyCode::Char(c) if (!ctrl && !alt) || (ctrl && alt) => doc.insert_char(c),
            KeyCode::Enter => doc.newline(),
            KeyCode::Tab => doc.tab(),
            KeyCode::BackTab => doc.backtab(),
            KeyCode::Backspace if ctrl || alt => doc.delete_word_left(),
            KeyCode::Backspace => doc.backspace(),
            KeyCode::Delete if ctrl || alt => doc.delete_word_right(),
            KeyCode::Delete => doc.delete_forward(),
            KeyCode::Left if ctrl => doc.move_word_left(shift),
            KeyCode::Right if ctrl => doc.move_word_right(shift),
            KeyCode::Left => doc.move_left(shift),
            KeyCode::Right => doc.move_right(shift),
            KeyCode::Up => doc.move_vertical(-1, shift),
            KeyCode::Down => doc.move_vertical(1, shift),
            KeyCode::PageUp => doc.move_vertical(-page, shift),
            KeyCode::PageDown => doc.move_vertical(page, shift),
            KeyCode::Home if ctrl => doc.move_doc_start(shift),
            KeyCode::End if ctrl => doc.move_doc_end(shift),
            KeyCode::Home => doc.move_home(shift),
            KeyCode::End => doc.move_end(shift),
            KeyCode::Esc => doc.cursor.anchor = None,
            _ => return,
        }
        self.follow_cursor = true;
    }

    fn on_explorer_key(&mut self, key: KeyEvent) {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let page = self.rects.explorer_inner.height.max(2) as isize - 1;
        match key.code {
            KeyCode::Up => self.explorer.select_delta(-1),
            KeyCode::Down => self.explorer.select_delta(1),
            KeyCode::PageUp => self.explorer.select_delta(-page),
            KeyCode::PageDown => self.explorer.select_delta(page),
            KeyCode::Home => self.explorer.select_index(0),
            KeyCode::End => self.explorer.select_index(usize::MAX),
            KeyCode::Left => self.explorer.collapse_or_parent(),
            KeyCode::Right => {
                if let Err(e) = self.explorer.expand() {
                    self.set_error(e);
                }
                self.sync_watcher();
            }
            KeyCode::Enter | KeyCode::Char(' ') => self.activate_selected(),
            KeyCode::Delete => self.update(Action::DeleteEntry),
            KeyCode::F(2) => self.update(Action::RenameEntry),
            KeyCode::Char('n') => self.update(Action::NewFile),
            KeyCode::Char('N') => self.update(Action::NewFolder),
            KeyCode::Char('H') => self.update(Action::ToggleHidden),
            KeyCode::Char('R') if shift => self.explorer.refresh(),
            KeyCode::Char('?') => self.update(Action::Help),
            KeyCode::Esc | KeyCode::Tab if !self.tabs.is_empty() => self.focus = Focus::Editor,
            _ => return,
        }
        self.follow_explorer = true;
    }

    /// Enter or click on the selected row: open a file, or open/close a folder.
    pub(super) fn activate_selected(&mut self) {
        match self.explorer.activate() {
            Ok(Some(path)) => self.open_file(&path),
            Ok(None) => self.sync_watcher(),
            Err(e) => self.set_error(e),
        }
        self.follow_explorer = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_keeps_its_own_shortcuts() {
        assert!(works_in_terminal(Action::ToggleTerminal));
        assert!(works_in_terminal(Action::QuickOpen));
        assert!(!works_in_terminal(Action::Copy));
        assert!(!works_in_terminal(Action::CloseTab));
        assert!(!works_in_terminal(Action::Undo));
    }
}
