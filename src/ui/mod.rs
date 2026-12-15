//! Drawing. One function turns the whole `App` state into a frame.
//!
//! Layout, top to bottom: header, body, status bar. The body is the explorer on
//! the left and, on the right, the tab bar, the editor and the terminal panel.

mod explorer;
mod overlay;
mod picker;
mod status;
mod tabs;
mod terminal;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use crate::app::{App, Focus, Screen};
use crate::cli::display_path;
use crate::editor::view::{self, Hits, ViewInfo, gutter_width};
use crate::overlay::Overlay;
use crate::theme::Theme;

const MIN_WIDTH: u16 = 50;
const MIN_HEIGHT: u16 = 10;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    frame.render_widget(
        Block::new().style(Style::new().bg(app.theme.bg).fg(app.theme.fg)),
        area,
    );

    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let msg = format!(
            "Terminal too small ({}x{}). Need at least {MIN_WIDTH}x{MIN_HEIGHT}.",
            area.width, area.height
        );
        frame.render_widget(
            Paragraph::new(msg)
                .alignment(Alignment::Center)
                .style(Style::new().fg(app.theme.warn)),
            area,
        );
        return;
    }

    if matches!(app.screen, Screen::Picker(_)) {
        picker::draw(frame, app);
    } else {
        draw_workspace(frame, app);
    }
}

fn draw_workspace(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let [header, body, status_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);

    // Explorer on the left, unless hidden.
    let (sidebar, main) = if app.show_explorer {
        let width = app.config.sidebar_width.clamp(12, (body.width / 2).max(12));
        let [s, m] =
            Layout::horizontal([Constraint::Length(width), Constraint::Min(10)]).areas(body);
        (s, m)
    } else {
        (Rect::default(), body)
    };

    let [tab_bar, rest] = Layout::vertical([Constraint::Length(1), Constraint::Min(3)]).areas(main);

    // The terminal panel, if shown and if there is room for both.
    let (editor_area, terminal_area) = if app.show_terminal && rest.height >= 9 {
        let height = app.config.terminal_height.clamp(4, rest.height - 4);
        let [e, t] = Layout::vertical([Constraint::Min(4), Constraint::Length(height)]).areas(rest);
        (e, t)
    } else {
        (rest, Rect::default())
    };

    // Remember where everything went, for the mouse.
    app.rects.explorer = sidebar;
    app.rects.tab_bar = tab_bar;
    app.rects.editor = editor_area;
    app.rects.terminal = terminal_area;

    draw_header(frame, app, header);
    if app.show_explorer {
        explorer::draw(frame, app, sidebar);
    } else {
        app.rects.explorer_inner = Rect::default();
    }
    tabs::draw(frame, app, tab_bar);
    draw_editor(frame, app, editor_area);
    if terminal_area.height > 0 {
        terminal::draw(frame, app, terminal_area);
    } else {
        app.rects.terminal_inner = Rect::default();
    }
    status::draw(frame, app, status_area);
    overlay::draw(frame, app);
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let t = &app.theme;
    let left = Line::from(vec![
        Span::styled(
            " Aarambh Edit ",
            Style::new()
                .fg(t.on_accent)
                .bg(t.accent)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  {}", display_path(&app.root)),
            Style::new().fg(t.dim),
        ),
    ]);
    frame.render_widget(
        Paragraph::new(left).style(Style::new().bg(t.sidebar_bg)),
        area,
    );
    let hint = "Ctrl+P files · F1 commands · Ctrl+T terminal ";
    if area.width as usize > hint.chars().count() + 40 {
        frame.render_widget(
            Paragraph::new(hint)
                .alignment(Alignment::Right)
                .style(Style::new().fg(t.dim).bg(t.sidebar_bg)),
            area,
        );
    }
}

fn draw_editor(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focus == Focus::Editor && matches!(app.overlay, Overlay::None);
    let theme = app.theme.clone();

    let index = app.tabs.active;
    let follow = std::mem::take(&mut app.follow_cursor);
    let (matches, current) = match &app.overlay {
        Overlay::Find(f) => (f.matches.clone(), f.current),
        _ => (Vec::new(), None),
    };

    let Some(doc) = app.tabs.docs.get_mut(index) else {
        app.view = ViewInfo::default();
        draw_welcome(frame, area, &theme, focused);
        return;
    };

    if follow {
        // Do this with the real viewport size, so the cursor is never half hidden.
        let rows = area.height.saturating_sub(2) as usize;
        let cols =
            area.width
                .saturating_sub(2 + gutter_width(doc.buffer.len_lines()) + 1) as usize;
        doc.ensure_cursor_visible(rows, cols);
    }
    let hits = Hits {
        matches: &matches,
        current,
    };
    let info = view::render(frame.buffer_mut(), area, doc, &theme, focused, &hits);
    app.view = info;
    if let Some(pos) = info.cursor {
        frame.set_cursor_position(pos);
    }
}

/// Shown in place of the editor when no file is open.
fn draw_welcome(frame: &mut Frame, area: Rect, t: &Theme, focused: bool) {
    let border = if focused { t.border_focus } else { t.border };
    let block = Block::bordered()
        .border_style(Style::new().fg(border))
        .style(Style::new().bg(t.bg));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let key = |k: &'static str| {
        Span::styled(
            format!("{k:<16}"),
            Style::new().fg(t.accent).add_modifier(Modifier::BOLD),
        )
    };
    let lines = vec![
        Line::styled(
            "Aarambh Edit",
            Style::new().fg(t.fg).add_modifier(Modifier::BOLD),
        ),
        Line::raw(""),
        Line::from(vec![key("Ctrl+P"), Span::raw("Go to file")]),
        Line::from(vec![key("F1"), Span::raw("Show all commands")]),
        Line::from(vec![key("Ctrl+T"), Span::raw("Toggle terminal")]),
        Line::from(vec![key("Ctrl+B"), Span::raw("Toggle explorer")]),
        Line::from(vec![key("Ctrl+Q"), Span::raw("Quit")]),
    ];
    let height = lines.len() as u16;
    if inner.height >= height && inner.width >= 34 {
        let top = inner.y + (inner.height - height) / 2;
        let rect = Rect::new(
            inner.x + (inner.width.saturating_sub(34)) / 2,
            top,
            34.min(inner.width),
            height,
        );
        frame.render_widget(Paragraph::new(lines).style(Style::new().fg(t.dim)), rect);
    }
}

/// A centred rectangle of at most `width` by `height` inside `area`.
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_stays_inside() {
        let area = Rect::new(0, 0, 100, 40);
        assert_eq!(centered(area, 20, 10), Rect::new(40, 15, 20, 10));
        assert_eq!(centered(area, 500, 500), area);
        assert_eq!(
            centered(Rect::new(5, 5, 10, 4), 6, 2),
            Rect::new(7, 6, 6, 2)
        );
    }
}
