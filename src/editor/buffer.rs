//! The text buffer: a rope with line-oriented helpers.
//!
//! A rope stores text as a balanced tree of chunks, so inserting in the middle
//! of a huge file costs O(log n) instead of moving every byte after it.
//!
//! Positions come in two flavours:
//! - a *char index* counts characters from the start of the buffer
//! - a *(line, col)* pair counts characters from the start of a line
//!
//! Neither counts bytes, and neither counts graphemes: moving the cursor by
//! grapheme is done in `cursor.rs`, on top of char columns.

use std::ops::Range;

use ropey::Rope;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    Crlf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::Crlf => "CRLF",
        }
    }
}

#[derive(Clone)]
pub struct Buffer {
    rope: Rope,
    pub line_ending: LineEnding,
}

impl Buffer {
    pub fn from_text(text: &str) -> Self {
        let line_ending = if text.contains("\r\n") {
            LineEnding::Crlf
        } else {
            LineEnding::Lf
        };
        Self {
            rope: Rope::from_str(text),
            line_ending,
        }
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    /// Number of lines. A trailing newline starts a new, empty line, which is
    /// exactly where an editor wants the cursor to be able to go.
    pub fn len_lines(&self) -> usize {
        self.rope.len_lines()
    }

    pub fn last_line(&self) -> usize {
        self.len_lines() - 1
    }

    /// Char index where `line` starts.
    pub fn line_start(&self, line: usize) -> usize {
        self.rope.line_to_char(line.min(self.last_line()))
    }

    /// Length of the line break that ends `line` (0 for the last line).
    pub fn newline_len(&self, line: usize) -> usize {
        if line >= self.last_line() {
            return 0;
        }
        let slice = self.rope.line(line);
        let n = slice.len_chars();
        if n >= 2 && slice.char(n - 2) == '\r' && slice.char(n - 1) == '\n' {
            2
        } else {
            1
        }
    }

    /// Characters in `line`, not counting its line break.
    pub fn line_len(&self, line: usize) -> usize {
        if line > self.last_line() {
            return 0;
        }
        self.rope.line(line).len_chars() - self.newline_len(line)
    }

    /// The text of `line` without its line break.
    pub fn line_text(&self, line: usize) -> String {
        if line > self.last_line() {
            return String::new();
        }
        self.rope
            .line(line)
            .slice(..self.line_len(line))
            .to_string()
    }

    pub fn char_to_line(&self, ch: usize) -> usize {
        self.rope.char_to_line(ch.min(self.len_chars()))
    }

    /// Convert a position to a char index, clamping to the end of the line.
    pub fn pos_to_char(&self, line: usize, col: usize) -> usize {
        let line = line.min(self.last_line());
        self.line_start(line) + col.min(self.line_len(line))
    }

    pub fn char_to_pos(&self, ch: usize) -> (usize, usize) {
        let ch = ch.min(self.len_chars());
        let line = self.rope.char_to_line(ch);
        (line, ch - self.rope.line_to_char(line))
    }

    pub fn insert(&mut self, at: usize, text: &str) {
        self.rope.insert(at.min(self.len_chars()), text);
    }

    pub fn remove(&mut self, range: Range<usize>) {
        let end = range.end.min(self.len_chars());
        if range.start < end {
            self.rope.remove(range.start..end);
        }
    }

    pub fn slice(&self, range: Range<usize>) -> String {
        let end = range.end.min(self.len_chars());
        let start = range.start.min(end);
        self.rope.slice(start..end).to_string()
    }

    pub fn char_at(&self, idx: usize) -> Option<char> {
        (idx < self.len_chars()).then(|| self.rope.char(idx))
    }

    /// Chars going forward from `idx`.
    pub fn chars_from(&self, idx: usize) -> impl Iterator<Item = char> + '_ {
        self.rope.chars_at(idx.min(self.len_chars()))
    }

    /// Chars going backward from just before `idx`.
    pub fn chars_before(&self, idx: usize) -> impl Iterator<Item = char> + '_ {
        let mut chars = self.rope.chars_at(idx.min(self.len_chars()));
        chars.reverse();
        chars
    }
}

impl std::fmt::Display for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for chunk in self.rope.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_lines_like_an_editor() {
        assert_eq!(Buffer::from_text("").len_lines(), 1);
        assert_eq!(Buffer::from_text("a").len_lines(), 1);
        assert_eq!(Buffer::from_text("a\n").len_lines(), 2);
        assert_eq!(Buffer::from_text("a\nb").len_lines(), 2);
    }

    #[test]
    fn line_text_drops_the_line_break() {
        let b = Buffer::from_text("one\ntwo\r\nthree");
        assert_eq!(b.line_text(0), "one");
        assert_eq!(b.line_text(1), "two");
        assert_eq!(b.line_text(2), "three");
        assert_eq!(b.line_len(1), 3);
        assert_eq!(b.newline_len(0), 1);
        assert_eq!(b.newline_len(1), 2);
        assert_eq!(b.newline_len(2), 0);
        assert_eq!(b.line_ending, LineEnding::Crlf);
    }

    #[test]
    fn positions_round_trip() {
        let b = Buffer::from_text("héllo\nwörld\n");
        let idx = b.pos_to_char(1, 2);
        assert_eq!(b.char_at(idx), Some('r'));
        assert_eq!(b.char_to_pos(idx), (1, 2));
        // Out-of-range columns clamp to the end of the line.
        assert_eq!(b.pos_to_char(0, 99), 5);
        assert_eq!(b.pos_to_char(99, 0), b.len_chars());
    }

    #[test]
    fn insert_and_remove() {
        let mut b = Buffer::from_text("hello world");
        b.insert(5, ",");
        assert_eq!(b.to_string(), "hello, world");
        b.remove(5..6);
        assert_eq!(b.to_string(), "hello world");
        assert_eq!(b.slice(6..11), "world");
        // Out-of-range removes are harmless.
        b.remove(100..200);
        assert_eq!(b.to_string(), "hello world");
    }

    #[test]
    fn chars_walk_both_ways() {
        let b = Buffer::from_text("abc");
        assert_eq!(b.chars_from(1).collect::<String>(), "bc");
        assert_eq!(b.chars_before(2).collect::<String>(), "ba");
    }
}
