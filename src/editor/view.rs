//! Drawing a document: gutter, highlighted text, selection, search hits, scrollbar.
//!
//! This is a custom widget in the plainest sense. We write cells straight into
//! Ratatui's buffer, and we only ever touch the lines that are on screen, so a
//! file with a million lines draws as fast as one with fifty.

use ratatui::buffer::Buffer as Screen;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{
    Block, Scrollbar, ScrollbarOrientation, ScrollbarState, StatefulWidget, Widget,
};

use super::cursor::{Pos, layout_line};
use super::document::Document;
use super::search::Match;
use crate::theme::Theme;

/// What the draw step learned, which the app needs for mouse clicks and cursor placement.
#[derive(Clone, Copy, Debug, Default)]
pub struct ViewInfo {
    /// Where the text itself starts (right of the gutter).
    pub text: Rect,
    /// Screen position for the real terminal cursor, if it is visible.
    pub cursor: Option<(u16, u16)>,
}

pub fn gutter_width(line_count: usize) -> u16 {
    (line_count.to_string().len().max(3) + 2) as u16
}

/// Search hits to paint: all of them, and which one is current.
pub struct Hits<'a> {
    pub matches: &'a [Match],
    pub current: Option<usize>,
}

pub fn render(
    screen: &mut Screen,
    area: Rect,
    doc: &mut Document,
    theme: &Theme,
    focused: bool,
    hits: &Hits<'_>,
) -> ViewInfo {
    let border = if focused {
        theme.border_focus
    } else {
        theme.border
    };
    let block = Block::bordered()
        .border_style(Style::new().fg(border))
        .style(Style::new().bg(theme.bg).fg(theme.fg));
    let inner = block.inner(area);
    block.render(area, screen);

    let gutter = gutter_width(doc.buffer.len_lines());
    if inner.height == 0 || inner.width <= gutter + 2 {
        return ViewInfo::default();
    }
    let rows = inner.height as usize;
    let text = Rect::new(
        inner.x + gutter,
        inner.y,
        inner.width - gutter - 1,
        inner.height,
    );
    let text_w = text.width as usize;

    doc.highlight
        .ensure(&doc.buffer, doc.scroll_y + rows, theme.name);

    let selection = doc.cursor.selection();
    let bracket = if focused {
        doc.matching_bracket()
    } else {
        None
    };
    let cursor_line = doc.cursor.line;
    let line_count = doc.buffer.len_lines();
    let tab = doc.tab_width;

    // Hits are sorted by line, so the visible ones form one slice.
    let first_hit = hits.matches.partition_point(|m| m.line < doc.scroll_y);

    for row in 0..rows {
        let line = doc.scroll_y + row;
        let y = inner.y + row as u16;
        if line >= line_count {
            break;
        }
        let on_cursor_line = line == cursor_line && focused;
        let row_bg = if on_cursor_line {
            theme.current_line
        } else {
            theme.bg
        };

        // Row background, then the line number.
        screen.set_style(
            Rect::new(inner.x, y, inner.width, 1),
            Style::new().bg(row_bg),
        );
        let number_style = Style::new()
            .fg(if line == cursor_line {
                theme.gutter_active
            } else {
                theme.gutter
            })
            .bg(row_bg);
        let number = format!("{:>width$} ", line + 1, width = gutter as usize - 1);
        screen.set_stringn(inner.x, y, &number, gutter as usize, number_style);

        let line_text = doc.buffer.line_text(line);
        let cells = layout_line(&line_text, tab);

        // One style per char, from the syntax highlighter.
        let default_style = Style::new().fg(theme.fg).bg(row_bg);
        let mut char_styles: Vec<Style> = Vec::new();
        if let Some(spans) = doc.highlight.line(line) {
            for span in spans {
                let mut style =
                    default_style.fg(theme.syntax_color(span.fg.0, span.fg.1, span.fg.2));
                if span.bold {
                    style = style.add_modifier(Modifier::BOLD);
                }
                if span.italic {
                    style = style.add_modifier(Modifier::ITALIC);
                }
                char_styles.extend(std::iter::repeat_n(style, span.len));
            }
        }

        // Selection on this line, in char columns.
        let line_len = doc.buffer.line_len(line);
        let sel = selection.and_then(|((sl, sc), (el, ec))| {
            if line < sl || line > el {
                return None;
            }
            let from = if line == sl { sc } else { 0 };
            let to = if line == el { ec } else { line_len };
            Some((from, to, line < el))
        });
        let line_hits: Vec<(usize, usize, bool)> = hits.matches[first_hit..]
            .iter()
            .enumerate()
            .take_while(|(_, m)| m.line <= line)
            .filter(|(_, m)| m.line == line)
            .map(|(i, m)| (m.start, m.end, hits.current == Some(first_hit + i)))
            .collect();
        let brackets: Vec<usize> = bracket
            .into_iter()
            .flat_map(|(a, b)| [a, b])
            .filter(|(l, _)| *l == line)
            .map(|(_, c)| c)
            .collect();

        let mut end_dcol = 0;
        for cell in &cells {
            end_dcol = cell.dcol + cell.width;
            // Skip what is scrolled off to the left, and stop at the right edge.
            if cell.dcol < doc.scroll_x {
                continue;
            }
            let rel = cell.dcol - doc.scroll_x;
            if rel + cell.width > text_w {
                break;
            }
            let mut style = char_styles
                .get(cell.ch_start)
                .copied()
                .unwrap_or(default_style);
            let ch = cell.ch_start;
            if let Some((_, _, current)) = line_hits.iter().find(|(s, e, _)| ch >= *s && ch < *e) {
                style = style.bg(if *current {
                    theme.find_current
                } else {
                    theme.find_match
                });
            }
            if brackets.contains(&ch) {
                style = style.bg(theme.bracket).add_modifier(Modifier::BOLD);
            }
            if sel.is_some_and(|(from, to, _)| ch >= from && ch < to) {
                style = style.bg(theme.selection);
            }
            let x = text.x + rel as u16;
            if cell.is_tab {
                screen.set_stringn(x, y, " ".repeat(cell.width), cell.width, style);
            } else {
                let symbol = &line_text[cell.byte_start..cell.byte_end];
                if symbol.chars().next().is_some_and(char::is_control) {
                    screen.set_stringn(x, y, "·", 1, style.fg(theme.dim));
                } else {
                    screen.set_stringn(x, y, symbol, cell.width.max(1), style);
                }
            }
        }

        // A selected line break shows up as one extra highlighted cell.
        if sel.is_some_and(|(_, _, newline)| newline)
            && end_dcol >= doc.scroll_x
            && end_dcol - doc.scroll_x < text_w
        {
            let x = text.x + (end_dcol - doc.scroll_x) as u16;
            screen.set_stringn(x, y, " ", 1, Style::new().bg(theme.selection));
        }
    }

    if line_count > rows {
        let mut state = ScrollbarState::new(line_count.saturating_sub(rows) + 1)
            .position(doc.scroll_y)
            .viewport_content_length(rows);
        let bar_area = Rect::new(inner.x + inner.width - 1, inner.y, 1, inner.height);
        Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some(" "))
            .style(Style::new().fg(theme.dim).bg(theme.bg))
            .render(bar_area, screen, &mut state);
    }

    // Real cursor position, when it is inside the viewport.
    let dcol = doc.display_col();
    let cursor = (focused
        && cursor_line >= doc.scroll_y
        && cursor_line < doc.scroll_y + rows
        && dcol >= doc.scroll_x
        && dcol - doc.scroll_x < text_w + 1)
        .then(|| {
            (
                text.x + (dcol - doc.scroll_x) as u16,
                inner.y + (cursor_line - doc.scroll_y) as u16,
            )
        });

    ViewInfo { text, cursor }
}

/// Which document position is under a click at screen cell (`x`, `y`)?
pub fn pos_at(doc: &Document, info: &ViewInfo, x: u16, y: u16) -> Pos {
    use super::cursor::col_at_display;
    let row = y.saturating_sub(info.text.y) as usize;
    let line = (doc.scroll_y + row).min(doc.buffer.last_line());
    let dcol = x.saturating_sub(info.text.x) as usize + doc.scroll_x;
    let cells = layout_line(&doc.buffer.line_text(line), doc.tab_width);
    (line, col_at_display(&cells, dcol))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeName;
    use std::path::Path;

    fn draw(doc: &mut Document, w: u16, h: u16, hits: &Hits<'_>) -> (Screen, ViewInfo) {
        let theme = Theme::new(ThemeName::Dark, true);
        let area = Rect::new(0, 0, w, h);
        let mut screen = Screen::empty(area);
        let info = render(&mut screen, area, doc, &theme, true, hits);
        (screen, info)
    }

    fn row_text(screen: &Screen, y: u16, w: u16) -> String {
        (0..w)
            .map(|x| screen[(x, y)].symbol().to_owned())
            .collect::<String>()
    }

    fn no_hits() -> Hits<'static> {
        Hits {
            matches: &[],
            current: None,
        }
    }

    #[test]
    fn draws_line_numbers_and_text() {
        let mut doc = Document::from_text(Path::new("a.txt"), "hello\nworld", 4);
        let (screen, info) = draw(&mut doc, 30, 6, &no_hits());
        assert!(row_text(&screen, 1, 30).contains("  1 hello"));
        assert!(row_text(&screen, 2, 30).contains("  2 world"));
        assert_eq!(info.cursor, Some((info.text.x, 1)));
    }

    #[test]
    fn only_visible_lines_are_highlighted() {
        let text = (0..5000)
            .map(|i| format!("let x{i} = {i};"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut doc = Document::from_text(Path::new("big.rs"), &text, 4);
        doc.scroll_y = 100;
        let _ = draw(&mut doc, 40, 8, &no_hits());
        assert!(doc.highlight.line(104).is_some());
        assert!(doc.highlight.line(4000).is_none());
    }

    #[test]
    fn scrolled_view_shows_the_right_lines() {
        let text = (1..=50)
            .map(|i| format!("line{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut doc = Document::from_text(Path::new("a.txt"), &text, 4);
        doc.scroll_y = 20;
        let (screen, info) = draw(&mut doc, 30, 6, &no_hits());
        assert!(row_text(&screen, 1, 30).contains("21 line21"));
        assert_eq!(info.cursor, None, "cursor is off screen");
    }

    #[test]
    fn tabs_and_horizontal_scroll() {
        let mut doc = Document::from_text(Path::new("a.txt"), "\tindented", 4);
        let (screen, info) = draw(&mut doc, 30, 4, &no_hits());
        let x = info.text.x;
        assert_eq!(screen[(x + 4, 1)].symbol(), "i");
        doc.scroll_x = 4;
        let (screen, _) = draw(&mut doc, 30, 4, &no_hits());
        assert_eq!(screen[(x, 1)].symbol(), "i");
    }

    #[test]
    fn selection_and_search_hits_get_their_own_background() {
        let theme = Theme::new(ThemeName::Dark, true);
        let mut doc = Document::from_text(Path::new("a.txt"), "foo bar foo", 4);
        doc.select((0, 4), (0, 7));
        let matches = [
            Match {
                line: 0,
                start: 0,
                end: 3,
            },
            Match {
                line: 0,
                start: 8,
                end: 11,
            },
        ];
        let hits = Hits {
            matches: &matches,
            current: Some(1),
        };
        let (screen, info) = draw(&mut doc, 30, 4, &hits);
        let x = info.text.x;
        assert_eq!(screen[(x, 1)].bg, theme.find_match);
        assert_eq!(screen[(x + 8, 1)].bg, theme.find_current);
        assert_eq!(screen[(x + 5, 1)].bg, theme.selection);
        assert_ne!(screen[(x + 3, 1)].bg, theme.selection);
    }

    #[test]
    fn wide_characters_take_two_cells() {
        let mut doc = Document::from_text(Path::new("a.txt"), "日本x", 4);
        let (screen, info) = draw(&mut doc, 30, 4, &no_hits());
        let x = info.text.x;
        assert_eq!(screen[(x, 1)].symbol(), "日");
        assert_eq!(screen[(x + 4, 1)].symbol(), "x");
    }

    #[test]
    fn click_positions_map_back_to_the_document() {
        let text = "ab\n\tcd\nxyz";
        let mut doc = Document::from_text(Path::new("a.txt"), text, 4);
        let (_, info) = draw(&mut doc, 30, 6, &no_hits());
        assert_eq!(pos_at(&doc, &info, info.text.x + 1, 1), (0, 1));
        // Second line starts with a tab four columns wide.
        assert_eq!(pos_at(&doc, &info, info.text.x + 5, 2), (1, 2));
        // Below the last line clamps to it.
        assert_eq!(pos_at(&doc, &info, info.text.x, 5), (2, 0));
    }

    #[test]
    fn tiny_areas_do_not_panic() {
        let mut doc = Document::from_text(Path::new("a.txt"), "x", 4);
        for (w, h) in [(0, 0), (1, 1), (5, 2), (8, 3)] {
            let _ = draw(&mut doc, w, h, &no_hits());
        }
    }
}
