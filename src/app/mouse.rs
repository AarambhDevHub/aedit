//! Mouse handling: clicks, drags and the wheel.
//!
//! The draw step records where each panel was put (`Rects`). Here we do the
//! reverse: take a screen cell and find out what is under it.

use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use super::{App, Drag, Focus, Overlay};
use crate::editor::view::pos_at;

const WHEEL_STEP: isize = 3;

fn contains(rect: Rect, x: u16, y: u16) -> bool {
    rect.width > 0 && rect.height > 0 && rect.contains(Position::new(x, y))
}

impl App {
    pub(super) fn on_mouse(&mut self, mouse: MouseEvent) {
        // Ignore the mouse while a pop-up or the folder picker has the screen.
        if !self.in_workspace() || !matches!(self.overlay, Overlay::None) {
            return;
        }
        let (x, y) = (mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => self.mouse_down(x, y, mouse.modifiers),
            MouseEventKind::Drag(MouseButton::Left) => self.mouse_drag(x, y),
            MouseEventKind::Up(MouseButton::Left) => self.drag = None,
            MouseEventKind::ScrollUp => self.mouse_wheel(x, y, -WHEEL_STEP),
            MouseEventKind::ScrollDown => self.mouse_wheel(x, y, WHEEL_STEP),
            // Plain movement is not interesting and must not cause redraws.
            _ => return,
        }
        self.request_redraw();
    }

    fn mouse_down(&mut self, x: u16, y: u16, mods: KeyModifiers) {
        let rects = self.rects.clone();

        if let Some((_, index)) = rects.tab_hits.iter().find(|(r, _)| contains(*r, x, y)) {
            self.tabs.activate(*index);
            self.focus = Focus::Editor;
            self.follow_cursor = true;
            return;
        }

        // The borders between panels can be dragged to resize them.
        if self.show_explorer
            && rects.explorer.width > 0
            && x + 1 == rects.explorer.right()
            && contains(rects.explorer, x, y)
        {
            self.drag = Some(Drag::Sidebar);
            return;
        }
        if self.show_terminal && contains(rects.terminal, x, y) && y == rects.terminal.y {
            self.drag = Some(Drag::Terminal);
            return;
        }

        if contains(rects.explorer_inner, x, y) {
            self.focus = Focus::Explorer;
            let row = self.explorer.scroll + (y - rects.explorer_inner.y) as usize;
            if row < self.explorer.entries.len() {
                self.explorer.select_index(row);
                self.activate_selected();
            }
            return;
        }

        if contains(rects.editor, x, y) {
            self.focus = Focus::Editor;
            let info = self.view;
            if let Some(doc) = self.tabs.docs.get_mut(self.tabs.active)
                && info.text.width > 0
                && y >= info.text.y
                && y < info.text.bottom()
            {
                let (line, col) = pos_at(doc, &info, x, y);
                doc.move_to(line, col, mods.contains(KeyModifiers::SHIFT));
                self.drag = Some(Drag::Editor);
            }
            return;
        }

        if contains(rects.terminal, x, y) && self.show_terminal {
            self.focus = Focus::Terminal;
        }
    }

    fn mouse_drag(&mut self, x: u16, y: u16) {
        match self.drag {
            Some(Drag::Editor) => {
                let info = self.view;
                let Some(doc) = self.tabs.docs.get_mut(self.tabs.active) else {
                    return;
                };
                if info.text.height == 0 {
                    return;
                }
                // Dragging past the top or bottom edge scrolls while selecting.
                let top = info.text.y;
                let bottom = info.text.bottom() - 1;
                let clamped_y = y.clamp(top, bottom);
                if y < top {
                    doc.scroll_by(-1);
                } else if y > bottom {
                    doc.scroll_by(1);
                }
                let (line, col) = pos_at(doc, &info, x, clamped_y);
                doc.move_to(line, col, true);
            }
            Some(Drag::Sidebar) => {
                let width = x.saturating_sub(self.rects.explorer.x) + 1;
                self.config.sidebar_width = width.clamp(15, 80);
            }
            Some(Drag::Terminal) => {
                let bottom = self.rects.terminal.bottom();
                self.config.terminal_height = bottom.saturating_sub(y).clamp(4, 60);
            }
            None => {}
        }
    }

    fn mouse_wheel(&mut self, x: u16, y: u16, delta: isize) {
        if contains(self.rects.editor, x, y) {
            if let Some(doc) = self.tabs.docs.get_mut(self.tabs.active) {
                doc.scroll_by(delta);
            }
        } else if contains(self.rects.explorer, x, y) {
            let height = self.rects.explorer_inner.height as usize;
            self.explorer.scroll_by(delta, height);
        } else if self.show_terminal
            && contains(self.rects.terminal, x, y)
            && let Some(t) = &mut self.terminal
        {
            // Wheel up goes back in the history.
            t.scroll(-delta);
        }
    }
}
