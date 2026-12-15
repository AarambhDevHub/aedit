//! What happens inside the pop-ups: picking, finding, replacing, prompting.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::App;
use crate::editor::search::{self, Match};
use crate::explorer::ops;
use crate::input::Edited;
use crate::overlay::{Field, Overlay, Payload, PickerResult, PromptKind};

impl App {
    pub(super) fn on_overlay_key(&mut self, key: KeyEvent) {
        // Take the overlay out, so handling it can freely call `&mut self` methods.
        let mut overlay = std::mem::take(&mut self.overlay);
        let keep = match &mut overlay {
            Overlay::None => false,
            Overlay::Picker(picker) => match picker.handle_key(key) {
                PickerResult::Pending => true,
                PickerResult::Cancel => false,
                PickerResult::Accept(payload) => {
                    // Close first: the action may open another overlay.
                    self.overlay = Overlay::None;
                    match payload {
                        Payload::File(path) => self.open_file(&path),
                        Payload::Command(action) => self.update(action),
                    }
                    false
                }
            },
            Overlay::Find(_) => {
                self.overlay = overlay;
                let keep = self.on_find_key(key);
                if keep {
                    return;
                }
                self.overlay = Overlay::None;
                return;
            }
            Overlay::Prompt(prompt) => match key.code {
                KeyCode::Esc => false,
                KeyCode::Enter => {
                    let kind = prompt.kind.clone();
                    let text = prompt.input.text.clone();
                    match self.submit_prompt(kind, &text) {
                        Ok(()) => false,
                        Err(message) => {
                            prompt.error = Some(message);
                            true
                        }
                    }
                }
                _ => {
                    if prompt.input.handle_key(key) == Edited::Changed {
                        prompt.error = None;
                    }
                    true
                }
            },
            Overlay::Confirm(confirm) => match confirm.handle_key(key) {
                Some(choice) => {
                    let kind = confirm.kind.clone();
                    self.overlay = Overlay::None;
                    self.resolve_confirm(kind, choice);
                    false
                }
                None => true,
            },
            Overlay::Help { scroll } => match key.code {
                KeyCode::Down | KeyCode::Char('j') => {
                    *scroll += 1;
                    true
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    *scroll = scroll.saturating_sub(1);
                    true
                }
                KeyCode::PageDown => {
                    *scroll += 10;
                    true
                }
                KeyCode::PageUp => {
                    *scroll = scroll.saturating_sub(10);
                    true
                }
                _ => false,
            },
        };
        // Only put it back if nothing opened a different overlay meanwhile.
        if keep && matches!(self.overlay, Overlay::None) {
            self.overlay = overlay;
        }
    }

    /// A prompt was confirmed. `Err` keeps it open with a message.
    fn submit_prompt(&mut self, kind: PromptKind, text: &str) -> Result<(), String> {
        match kind {
            PromptKind::NewFile(dir) => {
                let path = ops::create_file(&dir, text)?;
                self.explorer.refresh();
                self.open_file(&path);
                self.set_status(format!("Created {}", text.trim()));
            }
            PromptKind::NewFolder(dir) => {
                let path = ops::create_folder(&dir, text)?;
                self.explorer.reveal(&path.join("x"));
                self.explorer.refresh();
                self.follow_explorer = true;
                self.sync_watcher();
                self.set_status(format!("Created folder {}", text.trim()));
            }
            PromptKind::Rename(path) => {
                let new = ops::rename(&path, text)?;
                self.tabs.renamed(&path, &new);
                self.explorer.refresh();
                self.explorer.reveal(&new);
                self.follow_explorer = true;
                self.sync_watcher();
                self.set_status(format!("Renamed to {}", text.trim()));
            }
            PromptKind::GoToLine => {
                let number: usize = text
                    .trim()
                    .parse()
                    .map_err(|_| "Type a line number".to_owned())?;
                if let Some(doc) = self.tabs.active_doc_mut() {
                    doc.go_to_line(number);
                    self.follow_cursor = true;
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Find and replace
    // ------------------------------------------------------------------

    /// Returns false when the find box should close.
    fn on_find_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let Overlay::Find(f) = &mut self.overlay else {
            return false;
        };

        match key.code {
            KeyCode::Esc => return false,
            KeyCode::Enter if f.field == Field::Replacement => {
                self.replace_current();
            }
            KeyCode::Enter | KeyCode::Down if !(shift && key.code == KeyCode::Enter) => {
                self.goto_match(true)
            }
            KeyCode::Enter | KeyCode::Up => self.goto_match(false),
            KeyCode::F(3) => self.goto_match(!shift),
            KeyCode::Tab | KeyCode::BackTab if f.replace_mode => {
                f.field = if f.field == Field::Query {
                    Field::Replacement
                } else {
                    Field::Query
                };
            }
            KeyCode::Char('c') if alt => {
                f.case_sensitive = !f.case_sensitive;
                self.find_recompute(true);
            }
            KeyCode::Char('a') if alt => self.replace_all(),
            KeyCode::Char('h' | 'r') if ctrl => {
                f.replace_mode = true;
                f.field = Field::Replacement;
            }
            KeyCode::Char('f') if ctrl => f.field = Field::Query,
            _ => {
                let field = f.field;
                if f.active_input().handle_key(key) == Edited::Changed && field == Field::Query {
                    self.find_recompute(true);
                }
            }
        }
        true
    }

    /// Recompute the matches for the active document. With `jump`, select the
    /// first one at or after the cursor.
    pub(super) fn find_recompute(&mut self, jump: bool) {
        let index = self.tabs.active;
        let (Overlay::Find(f), Some(doc)) = (&mut self.overlay, self.tabs.docs.get_mut(index))
        else {
            return;
        };
        f.matches = search::find_all(&doc.buffer, &f.query.text, f.case_sensitive);
        f.computed_for = Some((index, doc.revision));
        self.last_find = Some((f.query.text.clone(), f.case_sensitive));

        let start = doc.cursor.selection().map_or(doc.cursor.pos(), |(s, _)| s);
        f.current = if jump {
            search::next_index(&f.matches, start)
        } else {
            f.matches.iter().position(|m| m.start_pos() == start)
        };
        if jump && let Some(m) = f.current.map(|i| f.matches[i]) {
            doc.select(m.start_pos(), m.end_pos());
            self.follow_cursor = true;
        }
    }

    /// The document changed under an open find box: update the hit list.
    pub(super) fn refresh_find_if_stale(&mut self) {
        let index = self.tabs.active;
        let Overlay::Find(f) = &self.overlay else {
            return;
        };
        let current = self.tabs.docs.get(index).map(|d| (index, d.revision));
        if f.computed_for != current {
            self.find_recompute(false);
        }
    }

    /// Select the next or previous match. Works with the find box closed too.
    pub(super) fn goto_match(&mut self, forward: bool) {
        let (query, case) = match (&self.overlay, &self.last_find) {
            (Overlay::Find(f), _) => (f.query.text.clone(), f.case_sensitive),
            (_, Some((q, c))) => (q.clone(), *c),
            _ => {
                self.set_status("Nothing to find yet. Press Ctrl+F");
                return;
            }
        };
        let Some(doc) = self.tabs.docs.get_mut(self.tabs.active) else {
            return;
        };
        let matches = search::find_all(&doc.buffer, &query, case);
        let from = match (doc.cursor.selection(), forward) {
            (Some((_, end)), true) => end,
            (Some((start, _)), false) => start,
            (None, _) => doc.cursor.pos(),
        };
        let index = if forward {
            search::next_index(&matches, from)
        } else {
            search::prev_index(&matches, from)
        };
        match index.map(|i| (i, matches[i])) {
            Some((i, m)) => {
                doc.select(m.start_pos(), m.end_pos());
                let revision = doc.revision;
                self.follow_cursor = true;
                if let Overlay::Find(f) = &mut self.overlay {
                    f.matches = matches;
                    f.current = Some(i);
                    f.computed_for = Some((self.tabs.active, revision));
                }
            }
            None => self.set_status(format!("No results for \"{query}\"")),
        }
    }

    fn selected_match(doc: &crate::editor::document::Document, matches: &[Match]) -> Option<Match> {
        let (start, end) = doc.cursor.selection()?;
        matches
            .iter()
            .copied()
            .find(|m| m.start_pos() == start && m.end_pos() == end)
    }

    /// Replace the selected match, then move on to the next.
    fn replace_current(&mut self) {
        let (with, query, case) = match &self.overlay {
            Overlay::Find(f) => (
                f.replacement.text.clone(),
                f.query.text.clone(),
                f.case_sensitive,
            ),
            _ => return,
        };
        let Some(doc) = self.tabs.docs.get_mut(self.tabs.active) else {
            return;
        };
        let matches = search::find_all(&doc.buffer, &query, case);
        match Self::selected_match(doc, &matches) {
            Some(m) => {
                doc.replace_match(m, &with);
                self.find_recompute(false);
                self.goto_match(true);
            }
            // Nothing selected yet: the first press just selects a match.
            None => self.goto_match(true),
        }
    }

    fn replace_all(&mut self) {
        let (with, query, case) = match &self.overlay {
            Overlay::Find(f) => (
                f.replacement.text.clone(),
                f.query.text.clone(),
                f.case_sensitive,
            ),
            _ => return,
        };
        let Some(doc) = self.tabs.docs.get_mut(self.tabs.active) else {
            return;
        };
        let matches = search::find_all(&doc.buffer, &query, case);
        let n = doc.replace_all(&matches, &with);
        self.follow_cursor = true;
        self.find_recompute(false);
        self.set_status(format!(
            "Replaced {n} occurrence{}",
            if n == 1 { "" } else { "s" }
        ));
    }
}
