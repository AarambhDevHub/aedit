//! Turning key presses into the bytes a terminal program expects.
//!
//! A shell inside our panel does not understand Ratatui key events. It reads
//! bytes from a pseudo-terminal, exactly as if a real terminal sent them:
//! `Ctrl+C` is the single byte 3, the up arrow is `ESC [ A`, and so on.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// xterm modifier parameter: 1 + shift(1) + alt(2) + ctrl(4).
fn modifier_param(mods: KeyModifiers) -> u8 {
    1 + u8::from(mods.contains(KeyModifiers::SHIFT))
        + 2 * u8::from(mods.contains(KeyModifiers::ALT))
        + 4 * u8::from(mods.contains(KeyModifiers::CONTROL))
}

/// `app_cursor` is the "application cursor keys" mode a program can switch on
/// (full-screen programs like `less` do), which changes how arrows are sent.
pub fn key_to_bytes(key: KeyEvent, app_cursor: bool) -> Option<Vec<u8>> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let m = modifier_param(key.modifiers);
    let mut out: Vec<u8> = Vec::new();

    // Letters after a bare `ESC` mean "Alt+letter" to a terminal program.
    let alt_prefix = |out: &mut Vec<u8>| {
        if alt {
            out.push(0x1b);
        }
    };

    match key.code {
        KeyCode::Char(c) if ctrl => {
            let byte = match c.to_ascii_lowercase() {
                l @ 'a'..='z' => l as u8 & 0x1f,
                '@' | ' ' | '`' => 0,
                '[' => 0x1b,
                '\\' => 0x1c,
                ']' => 0x1d,
                '^' => 0x1e,
                '_' | '/' => 0x1f,
                '?' => 0x7f,
                _ => return None,
            };
            alt_prefix(&mut out);
            out.push(byte);
        }
        KeyCode::Char(c) => {
            alt_prefix(&mut out);
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        KeyCode::Enter => {
            alt_prefix(&mut out);
            out.push(b'\r');
        }
        KeyCode::Tab => out.push(b'\t'),
        KeyCode::BackTab => out.extend_from_slice(b"\x1b[Z"),
        KeyCode::Backspace => {
            alt_prefix(&mut out);
            out.push(if ctrl { 0x08 } else { 0x7f });
        }
        KeyCode::Esc => out.push(0x1b),
        KeyCode::Up
        | KeyCode::Down
        | KeyCode::Right
        | KeyCode::Left
        | KeyCode::Home
        | KeyCode::End => {
            let letter = match key.code {
                KeyCode::Up => 'A',
                KeyCode::Down => 'B',
                KeyCode::Right => 'C',
                KeyCode::Left => 'D',
                KeyCode::Home => 'H',
                _ => 'F',
            };
            if m > 1 {
                out.extend_from_slice(format!("\x1b[1;{m}{letter}").as_bytes());
            } else if app_cursor {
                out.extend_from_slice(format!("\x1bO{letter}").as_bytes());
            } else {
                out.extend_from_slice(format!("\x1b[{letter}").as_bytes());
            }
        }
        KeyCode::PageUp | KeyCode::PageDown | KeyCode::Insert | KeyCode::Delete => {
            let n = match key.code {
                KeyCode::Insert => 2,
                KeyCode::Delete => 3,
                KeyCode::PageUp => 5,
                _ => 6,
            };
            if m > 1 {
                out.extend_from_slice(format!("\x1b[{n};{m}~").as_bytes());
            } else {
                out.extend_from_slice(format!("\x1b[{n}~").as_bytes());
            }
        }
        KeyCode::F(n @ 1..=4) => {
            let letter = (b'P' + n - 1) as char;
            if m > 1 {
                out.extend_from_slice(format!("\x1b[1;{m}{letter}").as_bytes());
            } else {
                out.extend_from_slice(format!("\x1bO{letter}").as_bytes());
            }
        }
        KeyCode::F(n @ 5..=12) => {
            let code = match n {
                5 => 15,
                6 => 17,
                7 => 18,
                8 => 19,
                9 => 20,
                10 => 21,
                11 => 23,
                _ => 24,
            };
            if m > 1 {
                out.extend_from_slice(format!("\x1b[{code};{m}~").as_bytes());
            } else {
                out.extend_from_slice(format!("\x1b[{code}~").as_bytes());
            }
        }
        _ => return None,
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(code: KeyCode, mods: KeyModifiers) -> Vec<u8> {
        key_to_bytes(KeyEvent::new(code, mods), false).unwrap()
    }

    #[test]
    fn plain_text_and_unicode() {
        assert_eq!(bytes(KeyCode::Char('a'), KeyModifiers::NONE), b"a");
        assert_eq!(bytes(KeyCode::Char('A'), KeyModifiers::SHIFT), b"A");
        assert_eq!(
            bytes(KeyCode::Char('é'), KeyModifiers::NONE),
            "é".as_bytes()
        );
    }

    #[test]
    fn control_keys() {
        assert_eq!(bytes(KeyCode::Char('c'), KeyModifiers::CONTROL), [3]);
        assert_eq!(bytes(KeyCode::Char('d'), KeyModifiers::CONTROL), [4]);
        assert_eq!(bytes(KeyCode::Char('l'), KeyModifiers::CONTROL), [12]);
        assert_eq!(bytes(KeyCode::Char('['), KeyModifiers::CONTROL), [27]);
        assert!(
            key_to_bytes(
                KeyEvent::new(KeyCode::Char('1'), KeyModifiers::CONTROL),
                false
            )
            .is_none()
        );
    }

    #[test]
    fn alt_adds_an_escape_prefix() {
        assert_eq!(bytes(KeyCode::Char('b'), KeyModifiers::ALT), b"\x1bb");
        assert_eq!(bytes(KeyCode::Backspace, KeyModifiers::ALT), b"\x1b\x7f");
    }

    #[test]
    fn editing_keys() {
        assert_eq!(bytes(KeyCode::Enter, KeyModifiers::NONE), b"\r");
        assert_eq!(bytes(KeyCode::Backspace, KeyModifiers::NONE), [0x7f]);
        assert_eq!(bytes(KeyCode::Tab, KeyModifiers::NONE), b"\t");
        assert_eq!(bytes(KeyCode::BackTab, KeyModifiers::SHIFT), b"\x1b[Z");
        assert_eq!(bytes(KeyCode::Esc, KeyModifiers::NONE), [0x1b]);
        assert_eq!(bytes(KeyCode::Delete, KeyModifiers::NONE), b"\x1b[3~");
        assert_eq!(bytes(KeyCode::PageUp, KeyModifiers::NONE), b"\x1b[5~");
    }

    #[test]
    fn arrows_follow_the_cursor_mode() {
        assert_eq!(bytes(KeyCode::Up, KeyModifiers::NONE), b"\x1b[A");
        assert_eq!(
            key_to_bytes(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE), true).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(bytes(KeyCode::Left, KeyModifiers::CONTROL), b"\x1b[1;5D");
        assert_eq!(
            bytes(KeyCode::Right, KeyModifiers::SHIFT | KeyModifiers::ALT),
            b"\x1b[1;4C"
        );
    }

    #[test]
    fn function_keys() {
        assert_eq!(bytes(KeyCode::F(1), KeyModifiers::NONE), b"\x1bOP");
        assert_eq!(bytes(KeyCode::F(5), KeyModifiers::NONE), b"\x1b[15~");
        assert_eq!(bytes(KeyCode::F(12), KeyModifiers::NONE), b"\x1b[24~");
        assert!(key_to_bytes(KeyEvent::new(KeyCode::F(20), KeyModifiers::NONE), false).is_none());
    }
}
