//! Key to action mapping, with VS Code-like defaults and user overrides.
//!
//! Terminals cannot report every key combination, so most actions have more
//! than one binding. The extra ones are listed in the palette and in the help.

use std::collections::{BTreeMap, HashMap};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::action::{Action, by_id};

type Chord = (KeyCode, KeyModifiers);

/// Make two spellings of the same chord compare equal.
///
/// With Ctrl or Alt held, `Ctrl+Shift+P` may arrive as `P` or as `p`, so letters
/// are lower-cased. Only the three modifiers we care about are kept.
fn normalize(key: KeyEvent) -> Chord {
    let mods = key.modifiers & (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
    let code = match key.code {
        KeyCode::Char(c) if mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
            KeyCode::Char(c.to_ascii_lowercase())
        }
        // Shift+Tab is its own key code, so the modifier carries no extra meaning.
        KeyCode::BackTab => return (KeyCode::BackTab, mods - KeyModifiers::SHIFT),
        other => other,
    };
    (code, mods)
}

/// Parse `"ctrl+shift+p"`, `"alt+left"`, `"f5"`, `"ctrl+`"`.
pub fn parse_key_spec(spec: &str) -> Option<Chord> {
    let mut mods = KeyModifiers::NONE;
    let mut code = None;
    for part in spec.split('+').map(str::trim) {
        // A bare "+" splits into two empty parts; treat the key itself as "+".
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => mods |= KeyModifiers::CONTROL,
            "alt" | "option" => mods |= KeyModifiers::ALT,
            "shift" => mods |= KeyModifiers::SHIFT,
            "" => code = Some(KeyCode::Char('+')),
            "tab" => code = Some(KeyCode::Tab),
            "backtab" => code = Some(KeyCode::BackTab),
            "enter" | "return" => code = Some(KeyCode::Enter),
            "esc" | "escape" => code = Some(KeyCode::Esc),
            "space" => code = Some(KeyCode::Char(' ')),
            "backspace" => code = Some(KeyCode::Backspace),
            "delete" | "del" => code = Some(KeyCode::Delete),
            "insert" => code = Some(KeyCode::Insert),
            "up" => code = Some(KeyCode::Up),
            "down" => code = Some(KeyCode::Down),
            "left" => code = Some(KeyCode::Left),
            "right" => code = Some(KeyCode::Right),
            "home" => code = Some(KeyCode::Home),
            "end" => code = Some(KeyCode::End),
            "pageup" | "pgup" => code = Some(KeyCode::PageUp),
            "pagedown" | "pgdn" => code = Some(KeyCode::PageDown),
            s if s.starts_with('f')
                && s.len() > 1
                && s[1..].chars().all(|c| c.is_ascii_digit()) =>
            {
                let n: u8 = s[1..].parse().ok()?;
                if !(1..=24).contains(&n) {
                    return None;
                }
                code = Some(KeyCode::F(n));
            }
            s if s.chars().count() == 1 => code = Some(KeyCode::Char(s.chars().next()?)),
            _ => return None,
        }
    }
    let code = code?;
    // Reuse the normalisation so a spec and a real key press meet in the middle.
    let probe = KeyEvent::new(code, mods);
    Some(normalize(probe))
}

/// The built-in bindings.
fn default_action(chord: Chord) -> Option<Action> {
    use KeyCode::*;
    let ctrl = KeyModifiers::CONTROL;
    let alt = KeyModifiers::ALT;
    let shift = KeyModifiers::SHIFT;
    let none = KeyModifiers::NONE;
    let cs = ctrl | shift;

    Some(match chord {
        (Char('q'), m) if m == ctrl => Action::Quit,
        (Char('s'), m) if m == ctrl => Action::Save,
        (Char('s'), m) if m == cs => Action::SaveAll,
        (Char('w'), m) if m == ctrl => Action::CloseTab,

        (Tab, m) if m == ctrl => Action::NextTab,
        (PageDown, m) if m == ctrl => Action::NextTab,
        (Right, m) if m == alt => Action::NextTab,
        (BackTab, m) if m == ctrl || m == none => Action::PrevTab,
        (Tab, m) if m == cs => Action::PrevTab,
        (PageUp, m) if m == ctrl => Action::PrevTab,
        (Left, m) if m == alt => Action::PrevTab,

        (Char('b'), m) if m == ctrl => Action::ToggleExplorer,
        // Ctrl+` arrives as Ctrl+Space in many terminals (both are the NUL byte).
        (Char('`'), m) if m == ctrl => Action::ToggleTerminal,
        (Char(' '), m) if m == ctrl => Action::ToggleTerminal,
        (Char('t'), m) if m == ctrl => Action::ToggleTerminal,

        (Char('p'), m) if m == ctrl => Action::QuickOpen,
        (Char('p'), m) if m == cs => Action::CommandPalette,
        (F(1), m) if m == none => Action::CommandPalette,

        (Char('f'), m) if m == ctrl => Action::Find,
        (Char('h'), m) if m == ctrl => Action::Replace,
        (Char('r'), m) if m == ctrl => Action::Replace,
        (F(3), m) if m == none => Action::FindNext,
        (F(3), m) if m == shift => Action::FindPrev,
        (Char('g'), m) if m == ctrl => Action::GoToLine,

        (Char('z'), m) if m == ctrl => Action::Undo,
        (Char('y'), m) if m == ctrl => Action::Redo,
        (Char('z'), m) if m == cs => Action::Redo,
        (Char('c'), m) if m == ctrl => Action::Copy,
        (Char('x'), m) if m == ctrl => Action::Cut,
        (Char('v'), m) if m == ctrl => Action::Paste,
        (Char('a'), m) if m == ctrl => Action::SelectAll,

        (Char('1'), m) if m == alt => Action::FocusExplorer,
        (Char('2'), m) if m == alt => Action::FocusEditor,
        (Char('3'), m) if m == alt => Action::FocusTerminal,

        (Char(']'), m) if m == alt => Action::SidebarGrow,
        (Char('['), m) if m == alt => Action::SidebarShrink,
        (Char('='), m) if m == alt => Action::TerminalGrow,
        (Char('-'), m) if m == alt => Action::TerminalShrink,
        _ => return None,
    })
}

/// Defaults plus whatever the user put under `[keys]` in the config file.
#[derive(Default)]
pub struct Keymap {
    overrides: HashMap<Chord, Action>,
}

impl Keymap {
    /// Returns the keymap and a warning for every binding we could not understand.
    pub fn from_config(keys: &BTreeMap<String, String>) -> (Self, Vec<String>) {
        let mut overrides = HashMap::new();
        let mut warnings = Vec::new();
        for (spec, id) in keys {
            match (parse_key_spec(spec), by_id(id)) {
                (Some(chord), Some(action)) => {
                    overrides.insert(chord, action);
                }
                (None, _) => warnings.push(format!("unknown key '{spec}' in config")),
                (_, None) => warnings.push(format!("unknown command '{id}' in config")),
            }
        }
        (Self { overrides }, warnings)
    }

    pub fn lookup(&self, key: KeyEvent) -> Option<Action> {
        let chord = normalize(key);
        self.overrides
            .get(&chord)
            .copied()
            .or_else(|| default_action(chord))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, mods)
    }

    #[test]
    fn defaults_work() {
        let km = Keymap::default();
        assert_eq!(
            km.lookup(key(KeyCode::Char('s'), KeyModifiers::CONTROL)),
            Some(Action::Save)
        );
        assert_eq!(
            km.lookup(key(KeyCode::Char('q'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
        assert_eq!(km.lookup(key(KeyCode::Char('x'), KeyModifiers::NONE)), None);
    }

    #[test]
    fn ctrl_shift_p_in_either_spelling() {
        let km = Keymap::default();
        let both = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
        assert_eq!(
            km.lookup(key(KeyCode::Char('P'), both)),
            Some(Action::CommandPalette)
        );
        assert_eq!(
            km.lookup(key(KeyCode::Char('p'), both)),
            Some(Action::CommandPalette)
        );
        // The fallback key.
        assert_eq!(
            km.lookup(key(KeyCode::F(1), KeyModifiers::NONE)),
            Some(Action::CommandPalette)
        );
    }

    #[test]
    fn terminal_toggle_has_fallbacks() {
        let km = Keymap::default();
        for k in [
            key(KeyCode::Char('`'), KeyModifiers::CONTROL),
            key(KeyCode::Char(' '), KeyModifiers::CONTROL),
            key(KeyCode::Char('t'), KeyModifiers::CONTROL),
        ] {
            assert_eq!(km.lookup(k), Some(Action::ToggleTerminal));
        }
    }

    #[test]
    fn backtab_goes_to_previous_tab() {
        let km = Keymap::default();
        assert_eq!(
            km.lookup(key(
                KeyCode::BackTab,
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            Some(Action::PrevTab)
        );
    }

    #[test]
    fn parses_specs() {
        assert_eq!(
            parse_key_spec("ctrl+shift+p"),
            Some((
                KeyCode::Char('p'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            ))
        );
        assert_eq!(
            parse_key_spec("alt+left"),
            Some((KeyCode::Left, KeyModifiers::ALT))
        );
        assert_eq!(
            parse_key_spec("F5"),
            Some((KeyCode::F(5), KeyModifiers::NONE))
        );
        assert_eq!(
            parse_key_spec("ctrl+`"),
            Some((KeyCode::Char('`'), KeyModifiers::CONTROL))
        );
        assert_eq!(parse_key_spec("ctrl+nonsense"), None);
        assert_eq!(parse_key_spec("f99"), None);
        assert_eq!(parse_key_spec("ctrl"), None);
    }

    #[test]
    fn user_bindings_override_defaults_and_report_mistakes() {
        let mut cfg = BTreeMap::new();
        cfg.insert("ctrl+k".to_owned(), "find".to_owned());
        cfg.insert("ctrl+s".to_owned(), "save-all".to_owned());
        cfg.insert("ctrl+bogus".to_owned(), "find".to_owned());
        cfg.insert("ctrl+j".to_owned(), "no-such-command".to_owned());
        let (km, warnings) = Keymap::from_config(&cfg);
        assert_eq!(warnings.len(), 2);
        assert_eq!(
            km.lookup(key(KeyCode::Char('k'), KeyModifiers::CONTROL)),
            Some(Action::Find)
        );
        assert_eq!(
            km.lookup(key(KeyCode::Char('s'), KeyModifiers::CONTROL)),
            Some(Action::SaveAll)
        );
    }
}
