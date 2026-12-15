//! Drawing the pop-ups. Each one is cleared first, so it floats over the editor.

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Widget, Wrap};
use unicode_width::UnicodeWidthStr;

use super::centered;
use crate::action::COMMANDS;
use crate::app::App;
use crate::input::Input;
use crate::overlay::{Confirm, Field, FindState, ListPicker, Overlay, Prompt};
use crate::theme::Theme;

pub fn draw(frame: &mut Frame, app: &App) {
    let t = &app.theme;
    match &app.overlay {
        Overlay::None => {}
        Overlay::Picker(p) => draw_picker(frame, t, p),
        Overlay::Find(f) => draw_find(frame, t, f, app.rects.editor),
        Overlay::Prompt(p) => draw_prompt(frame, t, p),
        Overlay::Confirm(c) => draw_confirm(frame, t, c),
        Overlay::Help { scroll } => draw_help(frame, t, *scroll),
    }
}

fn popup_block<'a>(t: &Theme, title: &'a str) -> Block<'a> {
    Block::bordered()
        .title(format!(" {title} "))
        .title_style(Style::new().fg(t.fg).add_modifier(Modifier::BOLD))
        .border_style(Style::new().fg(t.border_focus))
        .style(Style::new().bg(t.popup_bg).fg(t.fg))
}

/// Draw `input` at (x, y) and return where the cursor belongs.
fn draw_input(
    frame: &mut Frame,
    input: &Input,
    x: u16,
    y: u16,
    width: usize,
    style: Style,
) -> (u16, u16) {
    // Show the end of long text, so the cursor stays visible.
    let total = UnicodeWidthStr::width(input.text.as_str());
    let cursor_cols = input.cursor_columns();
    let skip_cols = cursor_cols.saturating_sub(width.saturating_sub(1));
    let mut shown = String::new();
    let mut used = 0;
    for ch in input.text.chars() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w <= skip_cols {
            used += w;
            continue;
        }
        shown.push(ch);
    }
    let _ = total;
    frame.buffer_mut().set_stringn(x, y, &shown, width, style);
    (x + (cursor_cols - skip_cols) as u16, y)
}

fn draw_picker(frame: &mut Frame, t: &Theme, p: &ListPicker) {
    let area = frame.area();
    let width = 80.min(area.width.saturating_sub(4));
    let list_rows = 10usize.min(p.matches.len().max(1));
    let height = (list_rows + 3) as u16;
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + 2.min(area.height.saturating_sub(height)),
        width,
        height,
    );
    Clear.render(rect, frame.buffer_mut());
    let block = popup_block(t, p.title);
    let inner = block.inner(rect);
    block.render(rect, frame.buffer_mut());
    if inner.height < 2 || inner.width < 10 {
        return;
    }

    let prompt = "> ";
    frame.buffer_mut().set_stringn(
        inner.x + 1,
        inner.y,
        prompt,
        2,
        Style::new().fg(t.accent).add_modifier(Modifier::BOLD),
    );
    let (cx, cy) = draw_input(
        frame,
        &p.input,
        inner.x + 3,
        inner.y,
        inner.width as usize - 4,
        Style::new().fg(t.fg),
    );
    frame.set_cursor_position((cx, cy));

    let rows = (inner.height - 1) as usize;
    let start = if p.selected >= rows {
        p.selected + 1 - rows
    } else {
        0
    };
    let buf = frame.buffer_mut();
    if p.matches.is_empty() {
        buf.set_stringn(
            inner.x + 2,
            inner.y + 1,
            "No matches",
            inner.width as usize - 3,
            Style::new().fg(t.dim),
        );
        return;
    }
    for row in 0..rows {
        let index = start + row;
        let Some(item) = p.item(index) else { break };
        let y = inner.y + 1 + row as u16;
        let style = if index == p.selected {
            Style::new().bg(t.selection).fg(t.fg)
        } else {
            Style::new().fg(t.fg)
        };
        buf.set_style(Rect::new(inner.x, y, inner.width, 1), style);

        let detail_w = UnicodeWidthStr::width(item.detail.as_str());
        let avail = inner.width as usize - 2;
        let label_w = if detail_w > 0 && detail_w + 8 < avail {
            avail - detail_w - 2
        } else {
            avail
        };
        buf.set_stringn(inner.x + 1, y, &item.label, label_w, style);
        if detail_w > 0 && label_w < avail {
            let x = inner.x + inner.width - 1 - detail_w as u16;
            buf.set_stringn(x, y, &item.detail, detail_w, style.fg(t.dim));
        }
    }
}

fn draw_find(frame: &mut Frame, t: &Theme, f: &FindState, editor: Rect) {
    if editor.width < 34 || editor.height < 5 {
        return;
    }
    let width = 56.min(editor.width - 4);
    let height = if f.replace_mode { 4 } else { 3 };
    let rect = Rect::new(
        editor.x + editor.width - width - 2,
        editor.y + 1,
        width,
        height,
    );
    Clear.render(rect, frame.buffer_mut());
    let block = popup_block(
        t,
        if f.replace_mode {
            "Find and Replace"
        } else {
            "Find"
        },
    );
    let inner = block.inner(rect);
    block.render(rect, frame.buffer_mut());

    // Right-hand status: "3 of 12" and the case-sensitivity switch.
    let summary = f.summary();
    let case = if f.case_sensitive { " Aa " } else { " aa " };
    let case_style = if f.case_sensitive {
        Style::new()
            .fg(t.on_accent)
            .bg(t.accent)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(t.dim)
    };
    let side = UnicodeWidthStr::width(summary.as_str()) + 4 + 2;
    let label_w = if f.replace_mode { 9 } else { 6 };

    let buf = frame.buffer_mut();
    let right = inner.x + inner.width;
    buf.set_stringn(right - 4, inner.y, case, 4, case_style);
    buf.set_stringn(
        right.saturating_sub(side as u16),
        inner.y,
        &summary,
        side,
        Style::new().fg(t.dim),
    );
    buf.set_stringn(inner.x + 1, inner.y, "Find", 4, Style::new().fg(t.dim));
    if f.replace_mode {
        buf.set_stringn(
            inner.x + 1,
            inner.y + 1,
            "Replace",
            7,
            Style::new().fg(t.dim),
        );
    }

    let field_w = (inner.width as usize)
        .saturating_sub(label_w as usize + side + 1)
        .max(4);
    let q = draw_input(
        frame,
        &f.query,
        inner.x + label_w,
        inner.y,
        field_w,
        Style::new().fg(t.fg),
    );
    let mut cursor = q;
    if f.replace_mode {
        let r_w = (inner.width as usize)
            .saturating_sub(label_w as usize + 1)
            .max(4);
        let r = draw_input(
            frame,
            &f.replacement,
            inner.x + label_w,
            inner.y + 1,
            r_w,
            Style::new().fg(t.fg),
        );
        if f.field == Field::Replacement {
            cursor = r;
        }
    }
    frame.set_cursor_position(cursor);
}

fn draw_prompt(frame: &mut Frame, t: &Theme, p: &Prompt) {
    let area = frame.area();
    let rect = centered(area, 64.min(area.width.saturating_sub(4)), 6);
    Clear.render(rect, frame.buffer_mut());
    let block = popup_block(t, p.title());
    let inner = block.inner(rect);
    block.render(rect, frame.buffer_mut());
    if inner.width < 8 || inner.height < 3 {
        return;
    }
    let w = inner.width as usize - 2;
    let buf = frame.buffer_mut();
    buf.set_stringn(inner.x + 1, inner.y, p.hint(), w, Style::new().fg(t.dim));
    let (cx, cy) = draw_input(
        frame,
        &p.input,
        inner.x + 1,
        inner.y + 1,
        w,
        Style::new().fg(t.fg).add_modifier(Modifier::BOLD),
    );
    frame.set_cursor_position((cx, cy));
    let buf = frame.buffer_mut();
    match &p.error {
        Some(e) => {
            buf.set_stringn(
                inner.x + 1,
                inner.y + 2,
                e,
                w,
                Style::new().fg(t.error).add_modifier(Modifier::BOLD),
            );
        }
        None => {
            buf.set_stringn(
                inner.x + 1,
                inner.y + 2,
                "Enter confirm · Esc cancel",
                w,
                Style::new().fg(t.dim),
            );
        }
    }
}

fn draw_confirm(frame: &mut Frame, t: &Theme, c: &Confirm) {
    let area = frame.area();
    let width = 62.min(area.width.saturating_sub(4));
    let lines = c.message.lines().count() as u16;
    let rect = centered(area, width, lines + 5);
    Clear.render(rect, frame.buffer_mut());
    let block = popup_block(t, &c.title);
    let inner = block.inner(rect);
    block.render(rect, frame.buffer_mut());
    if inner.height < 3 {
        return;
    }
    let text_area = Rect::new(
        inner.x + 1,
        inner.y,
        inner.width.saturating_sub(2),
        inner.height - 2,
    );
    Paragraph::new(c.message.clone())
        .wrap(Wrap { trim: false })
        .style(Style::new().fg(t.fg))
        .render(text_area, frame.buffer_mut());

    let mut spans = Vec::new();
    for (i, (_, label, hot)) in c.buttons.iter().enumerate() {
        let style = if i == 0 {
            Style::new()
                .fg(t.on_accent)
                .bg(t.accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(t.fg).bg(t.selection)
        };
        spans.push(Span::styled(
            format!(" {} ({}) ", label, hot.to_ascii_uppercase()),
            style,
        ));
        spans.push(Span::raw("  "));
    }
    let row = Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1);
    Paragraph::new(Line::from(spans))
        .alignment(Alignment::Center)
        .render(row, frame.buffer_mut());
}

fn draw_help(frame: &mut Frame, t: &Theme, scroll: usize) {
    let area = frame.area();
    let rect = centered(
        area,
        78.min(area.width.saturating_sub(2)),
        (COMMANDS.len() as u16 + 4).min(area.height),
    );
    Clear.render(rect, frame.buffer_mut());
    let block = popup_block(t, "Keyboard shortcuts  (Esc to close)");
    let inner = block.inner(rect);
    block.render(rect, frame.buffer_mut());
    if inner.height == 0 || inner.width < 20 {
        return;
    }
    let rows = inner.height as usize;
    let max_scroll = COMMANDS.len().saturating_sub(rows);
    let scroll = scroll.min(max_scroll);
    let buf = frame.buffer_mut();
    for (row, cmd) in COMMANDS.iter().skip(scroll).take(rows).enumerate() {
        let y = inner.y + row as u16;
        buf.set_stringn(inner.x + 1, y, cmd.name, 28, Style::new().fg(t.fg));
        let keys = if cmd.keys.is_empty() {
            "(palette only)"
        } else {
            cmd.keys
        };
        let color = if cmd.keys.is_empty() { t.dim } else { t.accent };
        buf.set_stringn(
            inner.x + 30,
            y,
            keys,
            inner.width as usize - 31,
            Style::new().fg(color),
        );
    }
}
