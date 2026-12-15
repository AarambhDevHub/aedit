//! A single-line text input, used by the folder picker, find box, prompts and palette.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_width::UnicodeWidthStr;

use crate::editor::cursor::{next_boundary, prev_boundary, word_left, word_right};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Input {
    pub text: String,
    /// Cursor as a char index.
    pub cursor: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edited {
    /// The key means nothing to a text box.
    Ignored,
    /// The cursor moved, the text did not.
    Moved,
    /// The text changed.
    Changed,
}

impl Input {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            cursor: text.chars().count(),
        }
    }

    pub fn set(&mut self, text: &str) {
        self.text = text.to_owned();
        self.cursor = self.text.chars().count();
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn byte_index(&self, chars: usize) -> usize {
        self.text
            .char_indices()
            .nth(chars)
            .map_or(self.text.len(), |(i, _)| i)
    }

    pub fn insert_str(&mut self, s: &str) {
        // A single-line box: pasted line breaks become spaces.
        let clean: String = s
            .chars()
            .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
            .collect();
        let at = self.byte_index(self.cursor);
        self.text.insert_str(at, &clean);
        self.cursor += clean.chars().count();
    }

    fn remove_range(&mut self, from: usize, to: usize) {
        let (a, b) = (self.byte_index(from), self.byte_index(to));
        self.text.replace_range(a..b, "");
        self.cursor = from;
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Edited {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let len = self.text.chars().count();
        match key.code {
            KeyCode::Char('u') if ctrl => {
                self.remove_range(0, self.cursor);
                Edited::Changed
            }
            KeyCode::Char('a') if ctrl => {
                self.cursor = 0;
                Edited::Moved
            }
            KeyCode::Char('e') if ctrl => {
                self.cursor = len;
                Edited::Moved
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                let mut buf = [0u8; 4];
                self.insert_str(c.encode_utf8(&mut buf));
                Edited::Changed
            }
            KeyCode::Backspace if ctrl => {
                let to = word_left(&self.text, self.cursor);
                self.remove_range(to, self.cursor);
                Edited::Changed
            }
            KeyCode::Backspace => {
                if self.cursor == 0 {
                    return Edited::Ignored;
                }
                let to = prev_boundary(&self.text, self.cursor);
                self.remove_range(to, self.cursor);
                Edited::Changed
            }
            KeyCode::Delete => {
                if self.cursor >= len {
                    return Edited::Ignored;
                }
                let to = next_boundary(&self.text, self.cursor);
                self.remove_range(self.cursor, to);
                Edited::Changed
            }
            KeyCode::Left if ctrl => {
                self.cursor = word_left(&self.text, self.cursor);
                Edited::Moved
            }
            KeyCode::Right if ctrl => {
                self.cursor = word_right(&self.text, self.cursor);
                Edited::Moved
            }
            KeyCode::Left => {
                self.cursor = prev_boundary(&self.text, self.cursor);
                Edited::Moved
            }
            KeyCode::Right => {
                self.cursor = next_boundary(&self.text, self.cursor);
                Edited::Moved
            }
            KeyCode::Home => {
                self.cursor = 0;
                Edited::Moved
            }
            KeyCode::End => {
                self.cursor = len;
                Edited::Moved
            }
            _ => Edited::Ignored,
        }
    }

    /// Display columns from the start of the text to the cursor.
    pub fn cursor_columns(&self) -> usize {
        let upto: String = self.text.chars().take(self.cursor).collect();
        UnicodeWidthStr::width(upto.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    #[test]
    fn typing_and_editing() {
        let mut i = Input::default();
        for c in "héllo".chars() {
            assert_eq!(i.handle_key(key(KeyCode::Char(c))), Edited::Changed);
        }
        assert_eq!(i.text, "héllo");
        i.handle_key(key(KeyCode::Left));
        i.handle_key(key(KeyCode::Left));
        i.handle_key(key(KeyCode::Backspace));
        assert_eq!(i.text, "hélo");
        i.handle_key(key(KeyCode::Delete));
        assert_eq!(i.text, "héo");
        i.handle_key(key(KeyCode::Home));
        assert_eq!(i.handle_key(key(KeyCode::Backspace)), Edited::Ignored);
        i.handle_key(key(KeyCode::End));
        assert_eq!(i.handle_key(key(KeyCode::Delete)), Edited::Ignored);
        assert_eq!(i.cursor, 3);
    }

    #[test]
    fn control_shortcuts() {
        let mut i = Input::new("foo bar baz");
        i.handle_key(ctrl('a'));
        assert_eq!(i.cursor, 0);
        i.handle_key(ctrl('e'));
        assert_eq!(i.cursor, 11);
        i.handle_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::CONTROL));
        assert_eq!(i.text, "foo bar ");
        i.handle_key(ctrl('u'));
        assert_eq!(i.text, "");
    }

    #[test]
    fn unknown_keys_are_ignored() {
        let mut i = Input::new("x");
        assert_eq!(i.handle_key(key(KeyCode::Up)), Edited::Ignored);
        assert_eq!(i.handle_key(ctrl('q')), Edited::Ignored);
        assert_eq!(i.text, "x");
    }

    #[test]
    fn paste_flattens_newlines() {
        let mut i = Input::new("ab");
        i.cursor = 1;
        i.insert_str("1\n2");
        assert_eq!(i.text, "a1 2b");
        assert_eq!(i.cursor, 4);
    }

    #[test]
    fn cursor_columns_use_display_width() {
        let i = Input::new("日本");
        assert_eq!(i.cursor_columns(), 4);
    }
}
