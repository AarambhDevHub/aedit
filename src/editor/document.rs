//! A document: one open file with its text, cursor, history and view state.
//!
//! Keeping these together means a tab is simply "a document", and closing a tab
//! cannot leave behind an orphaned cursor or undo stack.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::buffer::Buffer;
use super::cursor::{
    Cursor, Pos, col_at_display, display_col, first_non_blank, indent_of, layout_line,
    next_boundary, prev_boundary, word_left, word_right,
};
use super::highlight::HighlightCache;
use super::history::{Edit, History};
use super::search::Match;

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const BRACKET_SCAN_LIMIT: usize = 50_000;

pub struct Document {
    pub path: PathBuf,
    pub buffer: Buffer,
    pub cursor: Cursor,
    pub history: History,
    pub scroll_y: usize,
    /// Horizontal scroll in display columns.
    pub scroll_x: usize,
    /// Bumped on every change, so other code can tell when to recompute.
    pub revision: u64,
    pub highlight: HighlightCache,
    pub tab_width: usize,
    pub disk_mtime: Option<SystemTime>,
    /// Undo-stack depth at the last save. `None` once that state is unreachable.
    saved_at: Option<usize>,
}

fn mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Read a file as UTF-8 text with a message a human can act on.
fn read_text(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!(
            "{} is too large to open ({} MB)",
            path.display(),
            meta.len() / 1_000_000
        ));
    }
    let bytes = fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    String::from_utf8(bytes)
        .map_err(|_| format!("{} is not valid UTF-8 text (binary file?)", path.display()))
}

impl Document {
    pub fn open(path: &Path, tab_width: usize) -> Result<Self, String> {
        let text = read_text(path)?;
        let mut doc = Self::from_text(path, &text, tab_width);
        doc.disk_mtime = mtime(path);
        Ok(doc)
    }

    pub fn from_text(path: &Path, text: &str, tab_width: usize) -> Self {
        Self {
            path: path.to_path_buf(),
            buffer: Buffer::from_text(text),
            cursor: Cursor::default(),
            history: History::default(),
            scroll_y: 0,
            scroll_x: 0,
            revision: 0,
            highlight: HighlightCache::for_path(path),
            tab_width,
            disk_mtime: None,
            saved_at: Some(0),
        }
    }

    pub fn name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    pub fn is_dirty(&self) -> bool {
        self.saved_at != Some(self.history.undo_len())
    }

    // ------------------------------------------------------------------
    // Cursor geometry
    // ------------------------------------------------------------------

    fn cells(&self, line: usize) -> Vec<super::cursor::Cell> {
        layout_line(&self.buffer.line_text(line), self.tab_width)
    }

    /// Display column of the cursor (tabs and wide characters counted).
    pub fn display_col(&self) -> usize {
        display_col(&self.cells(self.cursor.line), self.cursor.col)
    }

    pub fn cursor_char(&self) -> usize {
        self.buffer.pos_to_char(self.cursor.line, self.cursor.col)
    }

    fn sync_want(&mut self) {
        self.cursor.want = self.display_col();
    }

    pub fn set_cursor_char(&mut self, ch: usize) {
        let (line, col) = self.buffer.char_to_pos(ch);
        self.cursor.line = line;
        self.cursor.col = col;
        self.cursor.anchor = None;
        self.sync_want();
    }

    fn selection_chars(&self) -> Option<(usize, usize)> {
        let ((sl, sc), (el, ec)) = self.cursor.selection()?;
        Some((
            self.buffer.pos_to_char(sl, sc),
            self.buffer.pos_to_char(el, ec),
        ))
    }

    pub fn selected_text(&self) -> Option<String> {
        let (s, e) = self.selection_chars()?;
        Some(self.buffer.slice(s..e))
    }

    // ------------------------------------------------------------------
    // The one place the buffer changes
    // ------------------------------------------------------------------

    /// Replace `remove_len` chars at `at` with `text`, and record it for undo.
    fn replace(
        &mut self,
        at: usize,
        remove_len: usize,
        text: &str,
        cursor_after: usize,
        joined: bool,
    ) {
        let removed = self.buffer.slice(at..at + remove_len);
        let line = self.buffer.char_to_line(at);
        let cursor_before = self.cursor_char();

        self.buffer.remove(at..at + remove_len);
        self.buffer.insert(at, text);
        self.revision += 1;
        self.highlight.invalidate_from(line);

        // If we are about to throw away the saved state's redo branch, the file is dirty for good.
        if self.saved_at.is_some_and(|s| s > self.history.undo_len()) {
            self.saved_at = None;
        }
        self.history.push(Edit {
            at,
            removed,
            inserted: text.to_owned(),
            cursor_before,
            cursor_after,
            joined,
        });
        self.set_cursor_char(cursor_after);
    }

    fn normalize_newlines(&self, text: &str) -> String {
        let unix = text.replace("\r\n", "\n").replace('\r', "\n");
        match self.buffer.line_ending {
            super::buffer::LineEnding::Lf => unix,
            super::buffer::LineEnding::Crlf => unix.replace('\n', "\r\n"),
        }
    }

    // ------------------------------------------------------------------
    // Editing
    // ------------------------------------------------------------------

    /// Type or paste text, replacing the selection if there is one.
    pub fn insert_text(&mut self, text: &str) {
        let text = self.normalize_newlines(text);
        if text.is_empty() {
            return;
        }
        let (at, remove) = match self.selection_chars() {
            Some((s, e)) => (s, e - s),
            None => (self.cursor_char(), 0),
        };
        let after = at + text.chars().count();
        self.replace(at, remove, &text, after, false);
    }

    pub fn insert_char(&mut self, c: char) {
        let mut buf = [0u8; 4];
        self.insert_text(c.encode_utf8(&mut buf));
    }

    /// Enter: keep the indentation, and open up a bracket pair nicely.
    pub fn newline(&mut self) {
        let (at, remove, line, col) = match self.cursor.selection() {
            Some(((sl, sc), (el, ec))) => {
                let s = self.buffer.pos_to_char(sl, sc);
                let e = self.buffer.pos_to_char(el, ec);
                (s, e - s, sl, sc)
            }
            None => (self.cursor_char(), 0, self.cursor.line, self.cursor.col),
        };
        let text = self.buffer.line_text(line);
        let before: String = text.chars().take(col).collect();
        let indent = indent_of(&before);
        let prev = before.chars().last();
        let next = self.buffer.char_at(at + remove);

        let nl = self.buffer.line_ending.as_str();
        let mut out = format!("{nl}{indent}");
        let mut cursor_after;
        if matches!(prev, Some('{' | '[' | '(')) {
            out.push_str(&" ".repeat(self.tab_width));
            cursor_after = at + out.chars().count();
            let closes = matches!(
                (prev, next),
                (Some('{'), Some('}')) | (Some('['), Some(']')) | (Some('('), Some(')'))
            );
            if closes {
                out.push_str(&format!("{nl}{indent}"));
            }
        } else {
            cursor_after = at + out.chars().count();
        }
        cursor_after = cursor_after.min(at + out.chars().count());
        self.replace(at, remove, &out, cursor_after, false);
    }

    /// Tab key: indent a multi-line selection, or insert spaces up to the next tab stop.
    pub fn tab(&mut self) {
        if let Some(((sl, _), (el, _))) = self.cursor.selection()
            && sl != el
        {
            self.indent_lines();
            return;
        }
        let pad = self.tab_width - self.display_col() % self.tab_width;
        self.insert_text(&" ".repeat(pad));
    }

    pub fn backtab(&mut self) {
        self.dedent_lines();
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((s, e)) = self.selection_chars() else {
            return false;
        };
        self.replace(s, e - s, "", s, false);
        true
    }

    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        let (line, col) = self.cursor.pos();
        let here = self.cursor_char();
        if here == 0 {
            return;
        }
        if col == 0 {
            let n = self.buffer.newline_len(line - 1);
            self.replace(here - n, n, "", here - n, false);
            return;
        }
        let text = self.buffer.line_text(line);
        // Inside leading spaces, step back one indent level at a time.
        let target = if text.chars().take(col).all(|c| c == ' ') {
            ((col - 1) / self.tab_width) * self.tab_width
        } else {
            prev_boundary(&text, col)
        };
        let start = here - (col - target);
        self.replace(start, col - target, "", start, false);
    }

    pub fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let (line, col) = self.cursor.pos();
        let here = self.cursor_char();
        if here >= self.buffer.len_chars() {
            return;
        }
        let len = self.buffer.line_len(line);
        let n = if col >= len {
            self.buffer.newline_len(line)
        } else {
            next_boundary(&self.buffer.line_text(line), col) - col
        };
        self.replace(here, n, "", here, false);
    }

    pub fn delete_word_left(&mut self) {
        if self.delete_selection() {
            return;
        }
        let (line, col) = self.cursor.pos();
        if col == 0 {
            self.backspace();
            return;
        }
        let target = word_left(&self.buffer.line_text(line), col);
        let here = self.cursor_char();
        self.replace(
            here - (col - target),
            col - target,
            "",
            here - (col - target),
            false,
        );
    }

    pub fn delete_word_right(&mut self) {
        if self.delete_selection() {
            return;
        }
        let (line, col) = self.cursor.pos();
        if col >= self.buffer.line_len(line) {
            self.delete_forward();
            return;
        }
        let target = word_right(&self.buffer.line_text(line), col);
        let here = self.cursor_char();
        self.replace(here, target - col, "", here, false);
    }

    fn selected_line_range(&self) -> (usize, usize) {
        match self.cursor.selection() {
            Some(((sl, _), (el, ec))) => (sl, if ec == 0 && el > sl { el - 1 } else { el }),
            None => (self.cursor.line, self.cursor.line),
        }
    }

    /// Add one indent level to every selected line.
    pub fn indent_lines(&mut self) {
        let (first, last) = self.selected_line_range();
        let pad = " ".repeat(self.tab_width);
        let (anchor, pos) = (self.cursor.anchor, self.cursor.pos());
        let mut applied = false;
        let mut touched = Vec::new();
        for line in (first..=last).rev() {
            if self.buffer.line_len(line) == 0 {
                continue;
            }
            let at = self.buffer.line_start(line);
            let cursor_after = self.cursor_char();
            self.replace(at, 0, &pad, cursor_after, applied);
            applied = true;
            touched.push(line);
        }
        let shift = |(l, c): Pos| {
            if touched.contains(&l) {
                (l, c + self.tab_width)
            } else {
                (l, c)
            }
        };
        self.restore_selection(anchor.map(shift), shift(pos));
    }

    /// Remove one indent level from every selected line.
    pub fn dedent_lines(&mut self) {
        let (first, last) = self.selected_line_range();
        let (anchor, pos) = (self.cursor.anchor, self.cursor.pos());
        let mut applied = false;
        let mut removed_per_line = Vec::new();
        for line in (first..=last).rev() {
            let text = self.buffer.line_text(line);
            let n = if text.starts_with('\t') {
                1
            } else {
                text.chars()
                    .take(self.tab_width)
                    .take_while(|c| *c == ' ')
                    .count()
            };
            if n == 0 {
                continue;
            }
            let at = self.buffer.line_start(line);
            let cursor_after = self.cursor_char();
            self.replace(at, n, "", cursor_after, applied);
            applied = true;
            removed_per_line.push((line, n));
        }
        let shift = |(l, c): Pos| {
            let n = removed_per_line
                .iter()
                .find(|(rl, _)| *rl == l)
                .map_or(0, |(_, n)| *n);
            (l, c.saturating_sub(n))
        };
        self.restore_selection(anchor.map(shift), shift(pos));
    }

    /// Put the cursor and selection back after a multi-line edit moved the text.
    fn restore_selection(&mut self, anchor: Option<Pos>, pos: Pos) {
        self.cursor.line = pos.0.min(self.buffer.last_line());
        self.cursor.col = pos.1.min(self.buffer.line_len(self.cursor.line));
        self.cursor.anchor = anchor.map(|(l, c)| {
            let l = l.min(self.buffer.last_line());
            (l, c.min(self.buffer.line_len(l)))
        });
        self.sync_want();
        let ch = self.cursor_char();
        self.history.set_last_cursor_after(ch);
    }

    // ------------------------------------------------------------------
    // Undo and redo
    // ------------------------------------------------------------------

    pub fn undo(&mut self) -> bool {
        let step = self.history.take_undo();
        let Some(oldest) = step.last() else {
            return false;
        };
        let cursor = oldest.cursor_before;
        let mut first_line = usize::MAX;
        // `take_undo` gives newest first, which is the order to reverse them in.
        for edit in &step {
            let n = edit.inserted.chars().count();
            self.buffer.remove(edit.at..edit.at + n);
            self.buffer.insert(edit.at, &edit.removed);
            first_line = first_line.min(self.buffer.char_to_line(edit.at));
        }
        self.after_history_change(first_line, cursor);
        true
    }

    pub fn redo(&mut self) -> bool {
        let step = self.history.take_redo();
        let Some(newest) = step.last() else {
            return false;
        };
        let cursor = newest.cursor_after;
        let mut first_line = usize::MAX;
        for edit in &step {
            let n = edit.removed.chars().count();
            self.buffer.remove(edit.at..edit.at + n);
            self.buffer.insert(edit.at, &edit.inserted);
            first_line = first_line.min(self.buffer.char_to_line(edit.at));
        }
        self.after_history_change(first_line, cursor);
        true
    }

    fn after_history_change(&mut self, first_line: usize, cursor: usize) {
        self.revision += 1;
        self.highlight.invalidate_from(first_line);
        // Whatever is typed next must not merge into an older step.
        self.history.seal();
        self.set_cursor_char(cursor);
    }

    // ------------------------------------------------------------------
    // Movement
    // ------------------------------------------------------------------

    fn begin_move(&mut self, extend: bool) {
        if extend {
            self.cursor.anchor.get_or_insert(self.cursor.pos());
        } else {
            self.cursor.anchor = None;
        }
    }

    /// Jump to a position, clamped to the text.
    pub fn move_to(&mut self, line: usize, col: usize, extend: bool) {
        self.begin_move(extend);
        let line = line.min(self.buffer.last_line());
        self.cursor.line = line;
        self.cursor.col = col.min(self.buffer.line_len(line));
        self.sync_want();
    }

    pub fn move_left(&mut self, extend: bool) {
        if !extend && let Some((start, _)) = self.cursor.selection() {
            self.cursor.anchor = None;
            self.cursor.line = start.0;
            self.cursor.col = start.1;
            self.sync_want();
            return;
        }
        let (line, col) = self.cursor.pos();
        if col > 0 {
            let to = prev_boundary(&self.buffer.line_text(line), col);
            self.move_to(line, to, extend);
        } else if line > 0 {
            self.move_to(line - 1, usize::MAX, extend);
        } else {
            self.move_to(0, 0, extend);
        }
    }

    pub fn move_right(&mut self, extend: bool) {
        if !extend && let Some((_, end)) = self.cursor.selection() {
            self.cursor.anchor = None;
            self.cursor.line = end.0;
            self.cursor.col = end.1;
            self.sync_want();
            return;
        }
        let (line, col) = self.cursor.pos();
        if col < self.buffer.line_len(line) {
            let to = next_boundary(&self.buffer.line_text(line), col);
            self.move_to(line, to, extend);
        } else if line < self.buffer.last_line() {
            self.move_to(line + 1, 0, extend);
        } else {
            self.move_to(line, col, extend);
        }
    }

    /// Up (negative) or down (positive), remembering the wanted display column.
    pub fn move_vertical(&mut self, delta: isize, extend: bool) {
        self.begin_move(extend);
        let want = self.cursor.want;
        let target = self.cursor.line as isize + delta;
        if target < 0 {
            self.cursor.line = 0;
            self.cursor.col = 0;
            self.sync_want();
        } else if target as usize > self.buffer.last_line() {
            self.cursor.line = self.buffer.last_line();
            self.cursor.col = self.buffer.line_len(self.cursor.line);
            self.sync_want();
        } else {
            let line = target as usize;
            let col = col_at_display(&self.cells(line), want);
            self.cursor.line = line;
            self.cursor.col = col.min(self.buffer.line_len(line));
            // `want` stays: the cursor springs back after passing a short line.
        }
    }

    pub fn move_word_left(&mut self, extend: bool) {
        let (line, col) = self.cursor.pos();
        if col == 0 {
            self.move_left(extend);
        } else {
            let to = word_left(&self.buffer.line_text(line), col);
            self.move_to(line, to, extend);
        }
    }

    pub fn move_word_right(&mut self, extend: bool) {
        let (line, col) = self.cursor.pos();
        if col >= self.buffer.line_len(line) {
            self.move_right(extend);
        } else {
            let to = word_right(&self.buffer.line_text(line), col);
            self.move_to(line, to, extend);
        }
    }

    /// Home: first non-blank character, then column 0 on the second press.
    pub fn move_home(&mut self, extend: bool) {
        let line = self.cursor.line;
        let first = first_non_blank(&self.buffer.line_text(line));
        let to = if self.cursor.col == first { 0 } else { first };
        self.move_to(line, to, extend);
    }

    pub fn move_end(&mut self, extend: bool) {
        self.move_to(self.cursor.line, usize::MAX, extend);
    }

    pub fn move_doc_start(&mut self, extend: bool) {
        self.move_to(0, 0, extend);
    }

    pub fn move_doc_end(&mut self, extend: bool) {
        self.move_to(self.buffer.last_line(), usize::MAX, extend);
    }

    pub fn select_all(&mut self) {
        self.cursor.anchor = Some((0, 0));
        self.cursor.line = self.buffer.last_line();
        self.cursor.col = self.buffer.line_len(self.cursor.line);
        self.sync_want();
    }

    /// Select from `start` to `end` with the cursor at the end (used by find).
    pub fn select(&mut self, start: Pos, end: Pos) {
        self.cursor.anchor = Some(start);
        self.cursor.line = end.0.min(self.buffer.last_line());
        self.cursor.col = end.1.min(self.buffer.line_len(self.cursor.line));
        self.sync_want();
    }

    /// 1-based, like the status bar shows it.
    pub fn go_to_line(&mut self, number: usize) {
        self.move_to(number.saturating_sub(1), 0, false);
    }

    // ------------------------------------------------------------------
    // Find and replace
    // ------------------------------------------------------------------

    pub fn replace_match(&mut self, m: Match, with: &str) {
        let at = self.buffer.pos_to_char(m.line, m.start);
        let len = m.end - m.start;
        self.replace(at, len, with, at + with.chars().count(), false);
    }

    /// Replace every match as one undo step. Returns how many were replaced.
    pub fn replace_all(&mut self, matches: &[Match], with: &str) -> usize {
        // Back to front, so earlier positions stay valid.
        let mut applied = false;
        for m in matches.iter().rev() {
            let at = self.buffer.pos_to_char(m.line, m.start);
            self.replace(
                at,
                m.end - m.start,
                with,
                at + with.chars().count(),
                applied,
            );
            applied = true;
        }
        if let Some(first) = matches.first() {
            let at = self.buffer.pos_to_char(first.line, first.start);
            self.set_cursor_char(at);
            self.history.set_last_cursor_after(at);
        }
        matches.len()
    }

    // ------------------------------------------------------------------
    // Brackets
    // ------------------------------------------------------------------

    /// The bracket next to the cursor and its partner, if both exist.
    pub fn matching_bracket(&self) -> Option<(Pos, Pos)> {
        let here = self.cursor_char();
        let candidates = [Some(here), here.checked_sub(1)];
        for idx in candidates.into_iter().flatten() {
            let Some(c) = self.buffer.char_at(idx) else {
                continue;
            };
            let Some((open, close, forward)) = bracket_info(c) else {
                continue;
            };
            let mut depth = 0i32;
            if forward {
                for (i, ch) in self
                    .buffer
                    .chars_from(idx)
                    .enumerate()
                    .take(BRACKET_SCAN_LIMIT)
                {
                    if ch == open {
                        depth += 1;
                    } else if ch == close {
                        depth -= 1;
                        if depth == 0 {
                            return Some((
                                self.buffer.char_to_pos(idx),
                                self.buffer.char_to_pos(idx + i),
                            ));
                        }
                    }
                }
            } else {
                // `chars_before(idx + 1)` starts at the bracket itself and walks backwards.
                for (i, ch) in self
                    .buffer
                    .chars_before(idx + 1)
                    .enumerate()
                    .take(BRACKET_SCAN_LIMIT)
                {
                    if ch == close {
                        depth += 1;
                    } else if ch == open {
                        depth -= 1;
                        if depth == 0 {
                            return Some((
                                self.buffer.char_to_pos(idx - i),
                                self.buffer.char_to_pos(idx),
                            ));
                        }
                    }
                }
            }
        }
        None
    }

    // ------------------------------------------------------------------
    // Scrolling
    // ------------------------------------------------------------------

    /// Scroll just enough to show the cursor in a `rows` by `cols` viewport.
    pub fn ensure_cursor_visible(&mut self, rows: usize, cols: usize) {
        if rows > 0 {
            if self.cursor.line < self.scroll_y {
                self.scroll_y = self.cursor.line;
            } else if self.cursor.line >= self.scroll_y + rows {
                self.scroll_y = self.cursor.line + 1 - rows;
            }
        }
        if cols > 0 {
            let dcol = self.display_col();
            if dcol < self.scroll_x {
                self.scroll_x = dcol;
            } else if dcol >= self.scroll_x + cols {
                self.scroll_x = dcol + 1 - cols;
            }
        }
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let max = self.buffer.last_line() as isize;
        self.scroll_y = (self.scroll_y as isize + delta).clamp(0, max) as usize;
    }

    // ------------------------------------------------------------------
    // Disk
    // ------------------------------------------------------------------

    pub fn save(&mut self) -> io::Result<()> {
        fs::write(&self.path, self.buffer.to_string())?;
        self.disk_mtime = mtime(&self.path);
        self.saved_at = Some(self.history.undo_len());
        self.history.seal();
        Ok(())
    }

    /// Has the file changed on disk since we last read or wrote it?
    pub fn changed_on_disk(&self) -> bool {
        match (mtime(&self.path), self.disk_mtime) {
            (Some(now), Some(then)) => now != then,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }

    /// Keep our version of the text and stop reporting the disk change.
    pub fn accept_disk_state(&mut self) {
        self.disk_mtime = mtime(&self.path);
    }

    /// Throw away the in-memory text and read the file again.
    pub fn reload(&mut self) -> Result<(), String> {
        let text = read_text(&self.path)?;
        self.buffer = Buffer::from_text(&text);
        self.history = History::default();
        self.saved_at = Some(0);
        self.disk_mtime = mtime(&self.path);
        self.highlight.clear();
        self.revision += 1;
        let line = self.cursor.line.min(self.buffer.last_line());
        let col = self.cursor.col.min(self.buffer.line_len(line));
        self.cursor = Cursor {
            line,
            col,
            anchor: None,
            want: 0,
        };
        self.sync_want();
        self.scroll_y = self.scroll_y.min(self.buffer.last_line());
        Ok(())
    }
}

fn bracket_info(c: char) -> Option<(char, char, bool)> {
    Some(match c {
        '(' => ('(', ')', true),
        ')' => ('(', ')', false),
        '[' => ('[', ']', true),
        ']' => ('[', ']', false),
        '{' => ('{', '}', true),
        '}' => ('{', '}', false),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Document {
        Document::from_text(Path::new("test.rs"), text, 4)
    }

    fn type_str(d: &mut Document, s: &str) {
        for c in s.chars() {
            if c == '\n' {
                d.newline()
            } else {
                d.insert_char(c)
            }
        }
    }

    #[test]
    fn typing_inserts_at_the_cursor() {
        let mut d = doc("");
        type_str(&mut d, "hello");
        assert_eq!(d.buffer.to_string(), "hello");
        assert_eq!(d.cursor.pos(), (0, 5));
        assert!(d.is_dirty());
    }

    #[test]
    fn typing_replaces_the_selection() {
        let mut d = doc("hello world");
        d.select((0, 0), (0, 5));
        d.insert_text("bye");
        assert_eq!(d.buffer.to_string(), "bye world");
        assert!(d.undo());
        assert_eq!(d.buffer.to_string(), "hello world");
    }

    #[test]
    fn undo_and_redo_restore_text_and_cursor() {
        let mut d = doc("");
        type_str(&mut d, "abc");
        d.insert_char(' ');
        type_str(&mut d, "def");
        assert_eq!(d.buffer.to_string(), "abc def");
        assert!(d.undo());
        assert_eq!(d.buffer.to_string(), "abc ");
        assert!(d.undo());
        assert!(d.undo());
        assert_eq!(d.buffer.to_string(), "");
        assert!(!d.undo());
        assert!(d.redo());
        assert_eq!(d.buffer.to_string(), "abc");
        assert_eq!(d.cursor.pos(), (0, 3));
        assert!(d.redo());
        assert!(d.redo());
        assert_eq!(d.buffer.to_string(), "abc def");
        assert!(!d.redo());
    }

    #[test]
    fn dirty_flag_follows_undo_back_to_saved_state() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one").unwrap();
        let mut d = Document::open(&path, 4).unwrap();
        assert!(!d.is_dirty());
        d.move_doc_end(false);
        type_str(&mut d, "!");
        assert!(d.is_dirty());
        d.undo();
        assert!(!d.is_dirty());
        d.redo();
        assert!(d.is_dirty());
        d.save().unwrap();
        assert!(!d.is_dirty());
        assert_eq!(fs::read_to_string(&path).unwrap(), "one!");
        // Typing after a save must not merge into the saved edit and look clean.
        type_str(&mut d, "?");
        assert!(d.is_dirty());
        d.undo();
        assert!(!d.is_dirty());
    }

    #[test]
    fn dirty_stays_true_when_saved_state_is_unreachable() {
        let mut d = doc("");
        type_str(&mut d, "ab");
        d.save_state_for_test();
        d.insert_char(' ');
        d.undo();
        d.undo();
        d.insert_char('x');
        d.insert_char(' ');
        assert!(d.is_dirty());
    }

    impl Document {
        fn save_state_for_test(&mut self) {
            self.saved_at = Some(self.history.undo_len());
            self.history.seal();
        }
    }

    #[test]
    fn enter_keeps_indentation() {
        let mut d = doc("    let x = 1;");
        d.move_doc_end(false);
        d.newline();
        assert_eq!(d.buffer.to_string(), "    let x = 1;\n    ");
        assert_eq!(d.cursor.pos(), (1, 4));
    }

    #[test]
    fn enter_between_braces_opens_a_block() {
        let mut d = doc("fn main() {}");
        d.move_to(0, 11, false);
        d.newline();
        assert_eq!(d.buffer.to_string(), "fn main() {\n    \n}");
        assert_eq!(d.cursor.pos(), (1, 4));
    }

    #[test]
    fn enter_after_open_brace_indents_one_level() {
        let mut d = doc("if x {");
        d.move_doc_end(false);
        d.newline();
        assert_eq!(d.buffer.to_string(), "if x {\n    ");
    }

    #[test]
    fn backspace_joins_lines_and_steps_over_indent() {
        let mut d = doc("ab\ncd");
        d.move_to(1, 0, false);
        d.backspace();
        assert_eq!(d.buffer.to_string(), "abcd");
        assert_eq!(d.cursor.pos(), (0, 2));

        let mut d = doc("        x");
        d.move_to(0, 8, false);
        d.backspace();
        assert_eq!(d.buffer.to_string(), "    x");
    }

    #[test]
    fn delete_key_joins_lines() {
        let mut d = doc("ab\ncd");
        d.move_to(0, 2, false);
        d.delete_forward();
        assert_eq!(d.buffer.to_string(), "abcd");
        d.move_doc_end(false);
        d.delete_forward();
        assert_eq!(d.buffer.to_string(), "abcd");
    }

    #[test]
    fn crlf_files_stay_crlf() {
        let mut d = doc("a\r\nb");
        d.move_to(0, 1, false);
        d.newline();
        assert_eq!(d.buffer.to_string(), "a\r\n\r\nb");
        d.insert_text("x\ny");
        assert!(d.buffer.to_string().contains("x\r\ny"));
        d.move_to(2, 0, false);
        d.backspace();
        assert!(!d.buffer.to_string().contains("\r\r"));
    }

    #[test]
    fn grapheme_aware_backspace() {
        let mut d = doc("ae\u{301}");
        d.move_doc_end(false);
        d.backspace();
        assert_eq!(d.buffer.to_string(), "a");
    }

    #[test]
    fn up_down_remember_the_wanted_column() {
        let mut d = doc("long line here\nx\nanother long one");
        d.move_to(0, 10, false);
        d.move_vertical(1, false);
        assert_eq!(d.cursor.pos(), (1, 1));
        d.move_vertical(1, false);
        assert_eq!(d.cursor.pos(), (2, 10));
        d.move_vertical(-5, false);
        assert_eq!(d.cursor.pos(), (0, 0));
        d.move_vertical(99, false);
        assert_eq!(d.cursor.pos(), (2, 16));
    }

    #[test]
    fn shift_movement_extends_the_selection() {
        let mut d = doc("hello");
        d.move_right(true);
        d.move_right(true);
        assert_eq!(d.selected_text().as_deref(), Some("he"));
        d.move_left(true);
        assert_eq!(d.selected_text().as_deref(), Some("h"));
        // Plain Left collapses to the start of the selection.
        d.move_right(true);
        d.move_left(false);
        assert_eq!(d.cursor.pos(), (0, 0));
        assert!(d.cursor.selection().is_none());
    }

    #[test]
    fn smart_home_toggles() {
        let mut d = doc("    code");
        d.move_to(0, 8, false);
        d.move_home(false);
        assert_eq!(d.cursor.col, 4);
        d.move_home(false);
        assert_eq!(d.cursor.col, 0);
        d.move_home(false);
        assert_eq!(d.cursor.col, 4);
    }

    #[test]
    fn word_delete() {
        let mut d = doc("foo bar baz");
        d.move_doc_end(false);
        d.delete_word_left();
        assert_eq!(d.buffer.to_string(), "foo bar ");
        d.move_to(0, 0, false);
        d.delete_word_right();
        assert_eq!(d.buffer.to_string(), "bar ");
    }

    #[test]
    fn tab_inserts_to_the_next_stop() {
        let mut d = doc("ab");
        d.move_to(0, 2, false);
        d.tab();
        assert_eq!(d.buffer.to_string(), "ab  ");
    }

    #[test]
    fn indent_and_dedent_a_selection() {
        let mut d = doc("a\nb\nc");
        d.select((0, 0), (2, 1));
        d.indent_lines();
        assert_eq!(d.buffer.to_string(), "    a\n    b\n    c");
        assert_eq!(d.cursor.anchor, Some((0, 4)));
        assert_eq!(d.cursor.pos(), (2, 5));
        d.dedent_lines();
        assert_eq!(d.buffer.to_string(), "a\nb\nc");
        // One undo step per operation.
        d.undo();
        assert_eq!(d.buffer.to_string(), "    a\n    b\n    c");
        d.undo();
        assert_eq!(d.buffer.to_string(), "a\nb\nc");
    }

    #[test]
    fn dedent_handles_tabs_and_partial_indent() {
        let mut d = doc("\tx\n  y\nz");
        d.select((0, 0), (2, 1));
        d.dedent_lines();
        assert_eq!(d.buffer.to_string(), "x\ny\nz");
    }

    #[test]
    fn select_all_and_delete() {
        let mut d = doc("one\ntwo");
        d.select_all();
        assert_eq!(d.selected_text().as_deref(), Some("one\ntwo"));
        d.backspace();
        assert_eq!(d.buffer.to_string(), "");
    }

    #[test]
    fn replace_all_is_one_undo_step() {
        let mut d = doc("a b a b a");
        let matches = crate::editor::search::find_all(&d.buffer, "a", true);
        assert_eq!(d.replace_all(&matches, "xyz"), 3);
        assert_eq!(d.buffer.to_string(), "xyz b xyz b xyz");
        d.undo();
        assert_eq!(d.buffer.to_string(), "a b a b a");
    }

    #[test]
    fn bracket_matching_both_directions() {
        let mut d = doc("fn f(a: (u8, u8)) { x }");
        d.move_to(0, 4, false);
        assert_eq!(d.matching_bracket(), Some(((0, 4), (0, 16))));
        d.move_to(0, 17, false);
        assert_eq!(d.matching_bracket(), Some(((0, 4), (0, 16))));
        d.move_to(0, 0, false);
        assert_eq!(d.matching_bracket(), None);
        d.move_to(0, 18, false);
        assert_eq!(d.matching_bracket(), Some(((0, 18), (0, 22))));
    }

    #[test]
    fn scrolling_follows_the_cursor() {
        let text = (0..100)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut d = doc(&text);
        d.move_to(50, 0, false);
        d.ensure_cursor_visible(10, 40);
        assert_eq!(d.scroll_y, 41);
        d.move_to(5, 0, false);
        d.ensure_cursor_visible(10, 40);
        assert_eq!(d.scroll_y, 5);
        d.scroll_by(-100);
        assert_eq!(d.scroll_y, 0);
        d.scroll_by(1000);
        assert_eq!(d.scroll_y, 99);
    }

    #[test]
    fn horizontal_scroll_counts_display_columns() {
        let mut d = doc(&"x".repeat(200));
        d.move_to(0, 150, false);
        d.ensure_cursor_visible(10, 40);
        assert_eq!(d.scroll_x, 111);
    }

    #[test]
    fn detects_external_changes_and_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "v1").unwrap();
        let mut d = Document::open(&path, 4).unwrap();
        assert!(!d.changed_on_disk());
        // Make sure the modification time visibly differs.
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(&path, "version two").unwrap();
        assert!(d.changed_on_disk());
        d.reload().unwrap();
        assert_eq!(d.buffer.to_string(), "version two");
        assert!(!d.changed_on_disk());
        assert!(!d.is_dirty());
    }

    #[test]
    fn binary_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob.bin");
        fs::write(&path, [0xff, 0xfe, 0x00, 0x01]).unwrap();
        let err = Document::open(&path, 4).err().unwrap();
        assert!(err.contains("UTF-8"));
        assert!(Document::open(&dir.path().join("missing"), 4).is_err());
    }
}
