//! Actions: the vocabulary of everything the editor can do.
//!
//! Keys, mouse clicks and the command palette all produce an [`Action`], and
//! `App::update` is the one place that carries it out.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Quit,
    Save,
    SaveAll,
    CloseTab,
    NextTab,
    PrevTab,
    ToggleExplorer,
    ToggleTerminal,
    FocusExplorer,
    FocusEditor,
    FocusTerminal,
    QuickOpen,
    CommandPalette,
    Find,
    Replace,
    FindNext,
    FindPrev,
    GoToLine,
    Undo,
    Redo,
    Copy,
    Cut,
    Paste,
    SelectAll,
    NewFile,
    NewFolder,
    RenameEntry,
    DeleteEntry,
    ToggleHidden,
    ToggleTheme,
    SidebarGrow,
    SidebarShrink,
    TerminalGrow,
    TerminalShrink,
    OpenFolder,
    Help,
}

/// One entry of the command palette and of the help screen.
pub struct Command {
    /// Id used in the config file: `"ctrl+k" = "find"`.
    pub id: &'static str,
    /// Human name shown in the palette.
    pub name: &'static str,
    pub action: Action,
    /// Default keys, written the way people read them.
    pub keys: &'static str,
}

const fn cmd(id: &'static str, name: &'static str, action: Action, keys: &'static str) -> Command {
    Command {
        id,
        name,
        action,
        keys,
    }
}

pub const COMMANDS: &[Command] = &[
    cmd("quick-open", "Go to File...", Action::QuickOpen, "Ctrl+P"),
    cmd(
        "command-palette",
        "Show All Commands",
        Action::CommandPalette,
        "Ctrl+Shift+P  F1",
    ),
    cmd("save", "Save", Action::Save, "Ctrl+S"),
    cmd("save-all", "Save All", Action::SaveAll, ""),
    cmd("close-tab", "Close Tab", Action::CloseTab, "Ctrl+W"),
    cmd(
        "next-tab",
        "Next Tab",
        Action::NextTab,
        "Ctrl+Tab  Ctrl+PgDn  Alt+Right",
    ),
    cmd(
        "prev-tab",
        "Previous Tab",
        Action::PrevTab,
        "Ctrl+Shift+Tab  Ctrl+PgUp  Alt+Left",
    ),
    cmd(
        "toggle-explorer",
        "Toggle Explorer",
        Action::ToggleExplorer,
        "Ctrl+B",
    ),
    cmd(
        "toggle-terminal",
        "Toggle Terminal",
        Action::ToggleTerminal,
        "Ctrl+`  Ctrl+T",
    ),
    cmd(
        "focus-explorer",
        "Focus Explorer",
        Action::FocusExplorer,
        "Alt+1",
    ),
    cmd("focus-editor", "Focus Editor", Action::FocusEditor, "Alt+2"),
    cmd(
        "focus-terminal",
        "Focus Terminal",
        Action::FocusTerminal,
        "Alt+3",
    ),
    cmd("find", "Find in File", Action::Find, "Ctrl+F"),
    cmd(
        "replace",
        "Replace in File",
        Action::Replace,
        "Ctrl+H  Ctrl+R",
    ),
    cmd("find-next", "Find Next", Action::FindNext, "F3"),
    cmd("find-prev", "Find Previous", Action::FindPrev, "Shift+F3"),
    cmd("go-to-line", "Go to Line...", Action::GoToLine, "Ctrl+G"),
    cmd("undo", "Undo", Action::Undo, "Ctrl+Z"),
    cmd("redo", "Redo", Action::Redo, "Ctrl+Y  Ctrl+Shift+Z"),
    cmd("copy", "Copy", Action::Copy, "Ctrl+C"),
    cmd("cut", "Cut", Action::Cut, "Ctrl+X"),
    cmd("paste", "Paste", Action::Paste, "Ctrl+V"),
    cmd("select-all", "Select All", Action::SelectAll, "Ctrl+A"),
    cmd("new-file", "New File", Action::NewFile, "N (in explorer)"),
    cmd(
        "new-folder",
        "New Folder",
        Action::NewFolder,
        "Shift+N (in explorer)",
    ),
    cmd("rename", "Rename", Action::RenameEntry, "F2 (in explorer)"),
    cmd(
        "delete",
        "Delete",
        Action::DeleteEntry,
        "Delete (in explorer)",
    ),
    cmd(
        "toggle-hidden",
        "Toggle Hidden Files",
        Action::ToggleHidden,
        "H (in explorer)",
    ),
    cmd(
        "toggle-theme",
        "Toggle Dark/Light Theme",
        Action::ToggleTheme,
        "",
    ),
    cmd(
        "sidebar-grow",
        "Widen Explorer",
        Action::SidebarGrow,
        "Alt+]",
    ),
    cmd(
        "sidebar-shrink",
        "Narrow Explorer",
        Action::SidebarShrink,
        "Alt+[",
    ),
    cmd(
        "terminal-grow",
        "Taller Terminal",
        Action::TerminalGrow,
        "Alt+=",
    ),
    cmd(
        "terminal-shrink",
        "Shorter Terminal",
        Action::TerminalShrink,
        "Alt+-",
    ),
    cmd(
        "open-folder",
        "Open Another Folder...",
        Action::OpenFolder,
        "",
    ),
    cmd(
        "help",
        "Keyboard Shortcuts",
        Action::Help,
        "?  (in explorer)",
    ),
    cmd("quit", "Quit", Action::Quit, "Ctrl+Q"),
];

/// Look a command up by its config-file id.
pub fn by_id(id: &str) -> Option<Action> {
    COMMANDS.iter().find(|c| c.id == id).map(|c| c.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique() {
        let mut ids: Vec<_> = COMMANDS.iter().map(|c| c.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len());
    }

    #[test]
    fn lookup_by_id() {
        assert_eq!(by_id("find"), Some(Action::Find));
        assert_eq!(by_id("nope"), None);
    }
}
