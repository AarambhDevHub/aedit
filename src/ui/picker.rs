//! The welcome screen shown when `aedit` starts without a folder.

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Widget};

use super::centered;
use crate::app::{App, Screen};
use crate::picker::{PickerState, Sel};

/// First row to show so that `selected` is inside a window of `rows`.
fn window_start(selected: Option<usize>, rows: usize) -> usize {
    match selected {
        Some(s) if rows > 0 && s >= rows => s + 1 - rows,
        _ => 0,
    }
}

pub fn draw(frame: &mut Frame, app: &mut App) {
    let t = app.theme.clone();
    let Screen::Picker(state) = &app.screen else {
        return;
    };
    let area = frame.area();
    let boxed = centered(area, 68, 26);

    let block = Block::bordered()
        .border_style(Style::new().fg(t.border_focus))
        .style(Style::new().bg(t.popup_bg).fg(t.fg));
    let inner = block.inner(boxed);
    block.render(boxed, frame.buffer_mut());
    if inner.height < 8 || inner.width < 30 {
        return;
    }

    let title = Style::new().fg(t.accent).add_modifier(Modifier::BOLD);
    let dim = Style::new().fg(t.dim);
    let sel = Style::new().bg(t.selection).fg(t.fg);
    let x = inner.x + 2;
    let w = inner.width.saturating_sub(4) as usize;

    let mut y = inner.y + 1;
    centered_line(frame, inner, y, "Aarambh Edit", title);
    y += 1;
    centered_line(frame, inner, y, "Open a folder to get started", dim);
    y += 2;

    // The path box.
    let label = "Path:  ";
    let buf = frame.buffer_mut();
    buf.set_stringn(x, y, label, w, dim);
    let input_x = x + label.len() as u16;
    buf.set_stringn(
        input_x,
        y,
        &state.input.text,
        w.saturating_sub(label.len()),
        Style::new().fg(t.fg).add_modifier(Modifier::BOLD),
    );
    let cursor =
        (state.sel == Sel::Input).then(|| (input_x + state.input.cursor_columns() as u16, y));
    y += 2;

    // Fixed rows: dirs header, blank, recent header, blank, message, hint.
    let remaining = (inner.y + inner.height).saturating_sub(y).saturating_sub(6) as usize;
    let dir_rows = remaining.div_ceil(2).min(8);
    let recent_rows = remaining.saturating_sub(dir_rows).min(6);

    buf.set_stringn(x, y, "Folders here", w, title);
    y += 1;
    let dir_sel = match state.sel {
        Sel::Dir(i) => Some(i),
        _ => None,
    };
    if state.dirs.is_empty() {
        buf.set_stringn(x + 2, y, "(no matching folders)", w, dim);
        y += 1;
    } else {
        let start = window_start(dir_sel, dir_rows);
        for (i, name) in state.dirs.iter().enumerate().skip(start).take(dir_rows) {
            let style = if dir_sel == Some(i) {
                sel
            } else {
                Style::new().fg(t.fg)
            };
            buf.set_style(Rect::new(inner.x + 1, y, inner.width - 2, 1), style);
            buf.set_stringn(x, y, format!("▸ {name}/"), w, style);
            y += 1;
        }
    }
    y += 1;

    buf.set_stringn(x, y, "Recent", w, title);
    y += 1;
    let recent_sel = match state.sel {
        Sel::Recent(i) => Some(i),
        _ => None,
    };
    if state.recent.is_empty() {
        buf.set_stringn(x + 2, y, "(nothing opened yet)", w, dim);
    } else {
        let start = window_start(recent_sel, recent_rows);
        for (i, path) in state
            .recent
            .iter()
            .enumerate()
            .skip(start)
            .take(recent_rows)
        {
            let style = if recent_sel == Some(i) {
                sel
            } else {
                Style::new().fg(t.fg)
            };
            buf.set_style(Rect::new(inner.x + 1, y, inner.width - 2, 1), style);
            buf.set_stringn(
                x,
                y,
                format!("> {}", PickerState::recent_label(path)),
                w,
                style,
            );
            y += 1;
        }
    }

    // Bottom lines: message and key hints.
    let bottom = inner.y + inner.height - 1;
    if let Some(message) = &state.message {
        buf.set_stringn(
            x,
            bottom - 1,
            message,
            w,
            Style::new().fg(t.error).add_modifier(Modifier::BOLD),
        );
    }
    centered_line(
        frame,
        inner,
        bottom,
        "Enter open · Tab complete/descend · ↑↓ choose · Esc quit",
        dim,
    );

    if let Some(pos) = cursor {
        frame.set_cursor_position(pos);
    }
}

fn centered_line(frame: &mut Frame, inner: Rect, y: u16, text: &str, style: Style) {
    let line = ratatui::text::Line::styled(text.to_owned(), style).alignment(Alignment::Center);
    frame.render_widget(line, Rect::new(inner.x, y, inner.width, 1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_follows_the_selection() {
        assert_eq!(window_start(None, 5), 0);
        assert_eq!(window_start(Some(2), 5), 0);
        assert_eq!(window_start(Some(5), 5), 1);
        assert_eq!(window_start(Some(9), 5), 5);
        assert_eq!(window_start(Some(3), 0), 0);
    }
}
