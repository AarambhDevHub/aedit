//! The explorer panel.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, Widget};

use crate::app::{App, Focus};
use crate::theme::Theme;

/// A single-width dot whose colour hints at the file type. (Real icons need a
/// special font; a coloured dot works in every terminal.)
fn dot_color(name: &str, t: &Theme) -> Color {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "rs" => t.syntax_color(222, 140, 90),
        "toml" | "lock" | "json" | "yaml" | "yml" | "ini" => t.syntax_color(203, 190, 70),
        "md" | "txt" | "rst" => t.syntax_color(81, 154, 186),
        "py" | "rb" => t.syntax_color(100, 170, 220),
        "js" | "ts" | "jsx" | "tsx" | "mjs" => t.syntax_color(230, 200, 80),
        "go" | "c" | "cpp" | "h" | "hpp" | "java" => t.syntax_color(90, 200, 210),
        "html" | "css" | "xml" | "svg" => t.syntax_color(230, 120, 90),
        "sh" | "bash" | "zsh" | "fish" => t.syntax_color(120, 200, 120),
        _ => t.dim,
    }
}

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme.clone();
    let focused = app.focus == Focus::Explorer;
    let border = if focused { t.border_focus } else { t.border };
    let title = if focused { " EXPLORER " } else { " Explorer " };
    let block = Block::bordered()
        .title(title)
        .title_style(
            Style::new()
                .fg(if focused { t.fg } else { t.dim })
                .add_modifier(Modifier::BOLD),
        )
        .border_style(Style::new().fg(border))
        .style(Style::new().bg(t.sidebar_bg).fg(t.fg));
    let inner = block.inner(area);
    block.render(area, frame.buffer_mut());
    app.rects.explorer_inner = inner;
    if inner.height == 0 || inner.width < 4 {
        return;
    }

    if std::mem::take(&mut app.follow_explorer) {
        app.explorer.ensure_visible(inner.height as usize);
    }

    let buf = frame.buffer_mut();
    let open_paths: Vec<_> = app
        .tabs
        .docs
        .iter()
        .filter(|d| d.is_dirty())
        .map(|d| d.path.clone())
        .collect();
    let explorer = &app.explorer;

    if explorer.entries.is_empty() {
        buf.set_stringn(
            inner.x + 1,
            inner.y,
            "(empty folder)",
            inner.width as usize - 1,
            Style::new().fg(t.dim),
        );
        return;
    }

    for (row, entry) in explorer
        .entries
        .iter()
        .skip(explorer.scroll)
        .take(inner.height as usize)
        .enumerate()
    {
        let y = inner.y + row as u16;
        let index = explorer.scroll + row;
        let selected = index == explorer.selected;
        let row_bg = match (selected, focused) {
            (true, true) => t.selection,
            (true, false) => t.current_line,
            _ => t.sidebar_bg,
        };
        buf.set_style(
            Rect::new(inner.x, y, inner.width, 1),
            Style::new().bg(row_bg),
        );

        let indent = entry.depth * 2;
        let mut x = inner.x + indent.min(inner.width as usize - 2) as u16;
        let right = inner.x + inner.width;

        let (marker, marker_color) = match (entry.is_dir, entry.expanded) {
            (true, true) => ("▾", t.dim),
            (true, false) => ("▸", t.dim),
            _ => (" ", t.dim),
        };
        buf.set_stringn(x, y, marker, 1, Style::new().fg(marker_color).bg(row_bg));
        x += 2;
        if x >= right {
            continue;
        }
        let glyph_color = if entry.is_dir {
            t.syntax_color(220, 180, 90)
        } else {
            dot_color(&entry.name, &t)
        };
        buf.set_stringn(
            x,
            y,
            if entry.is_dir { "■" } else { "●" },
            1,
            Style::new().fg(glyph_color).bg(row_bg),
        );
        x += 2;
        if x >= right {
            continue;
        }
        let dirty = !entry.is_dir && open_paths.contains(&entry.path);
        let mut style = Style::new().fg(t.fg).bg(row_bg);
        if dirty {
            style = style.fg(t.warn);
        }
        let label = if dirty {
            format!("{} ●", entry.name)
        } else {
            entry.name.clone()
        };
        buf.set_stringn(x, y, label, (right - x) as usize, style);
    }
}
