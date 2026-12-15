//! Cursor, selection, and the text-geometry helpers they rely on.
//!
//! The cursor stores its column as a *char* index. Anything the user sees
//! (moving by arrow key, drawing, mouse clicks) goes through graphemes and
//! display widths, because `é` can be two chars, and `日` takes two cells.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub type Pos = (usize, usize);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    pub col: usize,
    /// Where the selection started, if one is active.
    pub anchor: Option<Pos>,
    /// Display column to return to when moving up and down through short lines.
    pub want: usize,
}

impl Cursor {
    pub fn pos(&self) -> Pos {
        (self.line, self.col)
    }

    /// The selection as an ordered (start, end) pair, or `None` when empty.
    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let anchor = self.anchor?;
        let pos = self.pos();
        match anchor.cmp(&pos) {
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Less => Some((anchor, pos)),
            std::cmp::Ordering::Greater => Some((pos, anchor)),
        }
    }
}

// ---------------------------------------------------------------------------
// Graphemes: what the user thinks of as "one character".
// ---------------------------------------------------------------------------

/// Char indices where a grapheme starts, plus the line length at the end.
fn boundaries(line: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut chars = 0;
    for g in line.graphemes(true) {
        out.push(chars);
        chars += g.chars().count();
    }
    out.push(chars);
    out
}

/// Column of the grapheme boundary before `col`.
pub fn prev_boundary(line: &str, col: usize) -> usize {
    boundaries(line)
        .into_iter()
        .rev()
        .find(|&b| b < col)
        .unwrap_or(0)
}

/// Column of the grapheme boundary after `col`.
pub fn next_boundary(line: &str, col: usize) -> usize {
    let len = line.chars().count();
    boundaries(line)
        .into_iter()
        .find(|&b| b > col)
        .unwrap_or(len)
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Word,
    Space,
    Other,
}

fn kind(c: char) -> Kind {
    if c.is_alphanumeric() || c == '_' {
        Kind::Word
    } else if c.is_whitespace() {
        Kind::Space
    } else {
        Kind::Other
    }
}

/// Start of the word before `col` (Ctrl+Left).
pub fn word_left(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let mut i = col.min(chars.len());
    while i > 0 && kind(chars[i - 1]) == Kind::Space {
        i -= 1;
    }
    if i > 0 {
        let k = kind(chars[i - 1]);
        while i > 0 && kind(chars[i - 1]) == k {
            i -= 1;
        }
    }
    i
}

/// Start of the next word after `col` (Ctrl+Right).
pub fn word_right(line: &str, col: usize) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let mut i = col.min(chars.len());
    if i < chars.len() && kind(chars[i]) != Kind::Space {
        let k = kind(chars[i]);
        while i < chars.len() && kind(chars[i]) == k {
            i += 1;
        }
    }
    while i < chars.len() && kind(chars[i]) == Kind::Space {
        i += 1;
    }
    i
}

/// Column of the first character that is not a space or tab.
pub fn first_non_blank(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// Leading whitespace of a line, to copy onto the next one.
pub fn indent_of(line: &str) -> String {
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

// ---------------------------------------------------------------------------
// Layout: where each grapheme lands on screen.
// ---------------------------------------------------------------------------

/// One grapheme of a laid-out line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// Index of its first char within the line.
    pub ch_start: usize,
    pub ch_len: usize,
    /// Display column where it starts, and how many columns it takes.
    pub dcol: usize,
    pub width: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub is_tab: bool,
}

/// Lay a line out into cells. Tabs expand to the next tab stop.
pub fn layout_line(line: &str, tab_width: usize) -> Vec<Cell> {
    let tab_width = tab_width.max(1);
    let mut cells = Vec::new();
    let mut ch = 0;
    let mut dcol = 0;
    for (byte_start, g) in line.grapheme_indices(true) {
        let ch_len = g.chars().count();
        let is_tab = g == "\t";
        let width = if is_tab {
            tab_width - dcol % tab_width
        } else {
            // Control characters have no width; show them as one visible cell.
            UnicodeWidthStr::width(g)
                .max(usize::from(g.chars().next().is_some_and(char::is_control)))
        };
        cells.push(Cell {
            ch_start: ch,
            ch_len,
            dcol,
            width,
            byte_start,
            byte_end: byte_start + g.len(),
            is_tab,
        });
        ch += ch_len;
        dcol += width;
    }
    cells
}

/// Display column of char column `col`.
pub fn display_col(cells: &[Cell], col: usize) -> usize {
    match cells.iter().find(|c| c.ch_start >= col) {
        Some(cell) => cell.dcol,
        None => cells.last().map_or(0, |c| c.dcol + c.width),
    }
}

/// Char column for a display column (a mouse click, or an up/down move).
pub fn col_at_display(cells: &[Cell], dcol: usize) -> usize {
    for cell in cells {
        if dcol < cell.dcol + cell.width {
            // Clicking the right half of a wide cell puts the cursor after it.
            let right_half = cell.width > 1 && dcol >= cell.dcol + cell.width.div_ceil(2);
            return if right_half {
                cell.ch_start + cell.ch_len
            } else {
                cell.ch_start
            };
        }
    }
    cells.last().map_or(0, |c| c.ch_start + c.ch_len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_is_ordered_and_empty_means_none() {
        let mut c = Cursor {
            line: 2,
            col: 3,
            anchor: Some((1, 5)),
            want: 0,
        };
        assert_eq!(c.selection(), Some(((1, 5), (2, 3))));
        c.anchor = Some((3, 0));
        assert_eq!(c.selection(), Some(((2, 3), (3, 0))));
        c.anchor = Some((2, 3));
        assert_eq!(c.selection(), None);
        c.anchor = None;
        assert_eq!(c.selection(), None);
    }

    #[test]
    fn grapheme_moves_skip_combining_marks() {
        // "e" + combining acute accent is two chars but one grapheme.
        let line = "ae\u{301}b";
        assert_eq!(next_boundary(line, 1), 3);
        assert_eq!(prev_boundary(line, 3), 1);
        assert_eq!(next_boundary(line, 3), 4);
        assert_eq!(next_boundary(line, 4), 4);
        assert_eq!(prev_boundary(line, 0), 0);
    }

    #[test]
    fn word_motion() {
        let line = "foo_bar  baz.qux";
        assert_eq!(word_right(line, 0), 9);
        assert_eq!(word_right(line, 9), 12);
        assert_eq!(word_right(line, 12), 13);
        assert_eq!(word_left(line, 16), 13);
        assert_eq!(word_left(line, 13), 12);
        assert_eq!(word_left(line, 9), 0);
        assert_eq!(word_left(line, 0), 0);
        assert_eq!(word_right(line, 16), 16);
    }

    #[test]
    fn indentation_helpers() {
        assert_eq!(first_non_blank("    x"), 4);
        assert_eq!(first_non_blank("x"), 0);
        assert_eq!(indent_of("\t  code"), "\t  ");
    }

    #[test]
    fn layout_expands_tabs_and_wide_chars() {
        let cells = layout_line("a\tb", 4);
        assert_eq!(cells[1].width, 3);
        assert_eq!(cells[2].dcol, 4);

        let cells = layout_line("日x", 4);
        assert_eq!(cells[0].width, 2);
        assert_eq!(cells[1].dcol, 2);
        assert_eq!(display_col(&cells, 1), 2);
    }

    #[test]
    fn display_col_past_the_end() {
        let cells = layout_line("ab", 4);
        assert_eq!(display_col(&cells, 2), 2);
        assert_eq!(display_col(&cells, 50), 2);
        assert_eq!(display_col(&[], 3), 0);
    }

    #[test]
    fn clicks_map_back_to_columns() {
        let cells = layout_line("a\tb", 4);
        assert_eq!(col_at_display(&cells, 0), 0);
        assert_eq!(col_at_display(&cells, 2), 1);
        assert_eq!(col_at_display(&cells, 4), 2);
        assert_eq!(col_at_display(&cells, 99), 3);

        let cells = layout_line("日x", 4);
        assert_eq!(col_at_display(&cells, 0), 0);
        assert_eq!(col_at_display(&cells, 1), 1);
        assert_eq!(col_at_display(&cells, 2), 1);
    }
}
