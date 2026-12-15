//! The tab bar above the editor.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_width::UnicodeWidthStr;

use crate::app::App;

const MAX_LABEL: usize = 26;

fn label(name: &str, dirty: bool) -> String {
    let mut name: String = name.chars().take(MAX_LABEL).collect();
    if name.chars().count() == MAX_LABEL {
        name.pop();
        name.push('…');
    }
    if dirty {
        format!(" {name} ● ")
    } else {
        format!(" {name}  ")
    }
}

/// First tab to draw so that the active one fits on screen.
pub fn first_visible(widths: &[usize], active: usize, available: usize) -> usize {
    let mut start = 0;
    while start < active && widths[start..=active].iter().sum::<usize>() > available {
        start += 1;
    }
    start
}

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    let t = app.theme.clone();
    app.rects.tab_hits.clear();
    let buf = frame.buffer_mut();
    buf.set_style(area, Style::new().bg(t.tab_inactive));

    let labels: Vec<String> = app
        .tabs
        .docs
        .iter()
        .map(|d| label(&d.name(), d.is_dirty()))
        .collect();
    let widths: Vec<usize> = labels
        .iter()
        .map(|l| UnicodeWidthStr::width(l.as_str()))
        .collect();
    if labels.is_empty() {
        return;
    }
    let start = first_visible(&widths, app.tabs.active, area.width as usize);

    let mut x = area.x;
    for i in start..labels.len() {
        let w = widths[i] as u16;
        if x + w > area.x + area.width {
            break;
        }
        let active = i == app.tabs.active;
        let style = if active {
            Style::new()
                .fg(t.fg)
                .bg(t.tab_active)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(t.dim).bg(t.tab_inactive)
        };
        buf.set_stringn(x, area.y, &labels[i], w as usize, style);
        if active {
            // An accent underline-ish marker on the left edge of the active tab.
            buf.set_stringn(
                x,
                area.y,
                "▎",
                1,
                Style::new().fg(t.accent).bg(t.tab_active),
            );
        }
        app.rects.tab_hits.push((Rect::new(x, area.y, w, 1), i));
        x += w;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_shortened_and_marked() {
        assert_eq!(label("a.rs", false), " a.rs  ");
        assert_eq!(label("a.rs", true), " a.rs ● ");
        let long = "x".repeat(40);
        assert_eq!(label(&long, false).chars().count(), MAX_LABEL + 3);
        assert!(label(&long, false).contains('…'));
    }

    #[test]
    fn scrolls_to_keep_the_active_tab_visible() {
        let widths = [10, 10, 10, 10];
        assert_eq!(first_visible(&widths, 0, 25), 0);
        assert_eq!(first_visible(&widths, 1, 25), 0);
        assert_eq!(first_visible(&widths, 3, 25), 2);
        assert_eq!(first_visible(&widths, 3, 100), 0);
        assert_eq!(first_visible(&widths, 3, 5), 3);
    }
}
