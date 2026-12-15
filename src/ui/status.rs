//! The status bar along the bottom.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Focus, Level};

/// Text for the left side: file, position, selection, language, encoding.
pub fn left_text(app: &App) -> String {
    let Some(doc) = app.tabs.active_doc() else {
        return " Ready ".to_owned();
    };
    let dirty = if doc.is_dirty() { " ●" } else { "" };
    let selected = doc
        .selected_text()
        .map(|s| format!(" ({} selected)", s.chars().count()))
        .unwrap_or_default();
    format!(
        " {}{dirty}   Ln {}, Col {}{selected}   {}   UTF-8 {} ",
        doc.name(),
        doc.cursor.line + 1,
        doc.display_col() + 1,
        doc.highlight.language(),
        doc.buffer.line_ending.label(),
    )
}

fn focus_label(focus: Focus) -> &'static str {
    match focus {
        Focus::Explorer => "EXPLORER",
        Focus::Editor => "EDITOR",
        Focus::Terminal => "TERMINAL",
    }
}

pub fn draw(frame: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let base = Style::new().fg(t.on_accent).bg(t.accent);
    let buf = frame.buffer_mut();
    buf.set_style(area, base);

    let left = left_text(app);
    buf.set_stringn(area.x, area.y, &left, area.width as usize, base);

    // Right side: the latest message, or which panel has the keyboard.
    let (right, style) = match &app.status {
        Some(s) if s.level == Level::Error => (
            format!(" {} ", s.text),
            Style::new()
                .fg(t.on_accent)
                .bg(t.error)
                .add_modifier(Modifier::BOLD),
        ),
        Some(s) => (format!(" {} ", s.text), base.add_modifier(Modifier::BOLD)),
        None => (format!(" {} ", focus_label(app.focus)), base),
    };
    let left_w = UnicodeWidthStr::width(left.as_str());
    let right_w = UnicodeWidthStr::width(right.as_str());
    let free = (area.width as usize).saturating_sub(left_w);
    if free > 4 {
        let shown = right_w.min(free);
        let x = area.x + (area.width as usize - shown) as u16;
        buf.set_stringn(x, area.y, &right, shown, style);
    }
}
