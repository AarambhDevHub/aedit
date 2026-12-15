//! The terminal panel: a vt100 screen drawn with tui-term.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Block;
use tui_term::widget::{Cursor, PseudoTerminal};

use crate::app::{App, Focus};
use crate::overlay::Overlay;

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme.clone();
    let focused = app.focus == Focus::Terminal;
    let border = if focused { t.border_focus } else { t.border };
    let title = if focused { " TERMINAL " } else { " Terminal " };
    let block = Block::bordered()
        .title(title)
        .title_style(
            Style::new()
                .fg(if focused { t.fg } else { t.dim })
                .add_modifier(Modifier::BOLD),
        )
        .border_style(Style::new().fg(border))
        .style(Style::new().bg(t.bg).fg(t.fg));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    app.rects.terminal_inner = inner;
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let Some(pane) = &mut app.terminal else {
        return;
    };
    // The shell must always know the size of the panel it lives in.
    pane.resize(inner.height, inner.width);

    let screen = pane.screen();
    // The real terminal cursor is drawn by the host terminal, so hide the widget's own.
    let widget = PseudoTerminal::new(screen).cursor(Cursor::default().visibility(false));
    frame.render_widget(widget, inner);

    let overlay_free = matches!(app.overlay, Overlay::None);
    if focused && overlay_free && !screen.hide_cursor() && screen.scrollback() == 0 {
        let (row, col) = screen.cursor_position();
        if row < inner.height && col < inner.width {
            frame.set_cursor_position((inner.x + col, inner.y + row));
        }
    }
}
