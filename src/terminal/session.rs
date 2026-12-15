//! A shell running inside a pseudo-terminal, with its screen kept in a vt100 parser.
//!
//! Three pieces cooperate:
//! - `portable-pty` starts the shell and gives us a pipe pair that behaves like a terminal
//! - a reader thread forwards whatever the shell prints to the main loop
//! - `vt100` interprets those bytes (colours, cursor moves, clears) into a screen of cells,
//!   which `tui-term` then draws as an ordinary Ratatui widget

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

use anyhow::{Context, Result};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tui_term::vt100;

use crate::event::Event;

const SCROLLBACK_LINES: usize = 2000;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub struct TerminalPane {
    /// Tags this shell's events, so a closed shell cannot disturb a new one.
    pub id: u64,
    parser: vt100::Parser,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    rows: u16,
    cols: u16,
}

/// The user's shell: `$SHELL` on Unix, `%COMSPEC%` on Windows.
fn default_shell() -> String {
    if cfg!(windows) {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_owned())
    } else {
        std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/sh".to_owned())
    }
}

impl TerminalPane {
    pub fn spawn(cwd: &Path, rows: u16, cols: u16, tx: Sender<Event>) -> Result<Self> {
        let (rows, cols) = (rows.max(2), cols.max(2));
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .context("cannot open a pseudo-terminal")?;

        let mut cmd = CommandBuilder::new(default_shell());
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        let child = pair
            .slave
            .spawn_command(cmd)
            .context("cannot start the shell")?;
        // Only the shell should hold the slave end, or we would never see it exit.
        drop(pair.slave);

        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let mut reader = pair
            .master
            .try_clone_reader()
            .context("cannot read from the terminal")?;
        let writer = pair
            .master
            .take_writer()
            .context("cannot write to the terminal")?;

        thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => {
                        let _ = tx.send(Event::PtyExit(id));
                        break;
                    }
                    Ok(n) => {
                        if tx.send(Event::PtyOutput(id, buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                }
            }
        });

        Ok(Self {
            id,
            parser: vt100::Parser::new(rows, cols, SCROLLBACK_LINES),
            writer,
            master: pair.master,
            child,
            rows,
            cols,
        })
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    /// Feed output from the shell into the screen model.
    pub fn process(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        // Some shells ask the terminal questions and wait for an answer.
        // vt100 only models the screen, so we answer the two common ones.
        if contains(bytes, b"\x1b[6n") {
            let (row, col) = self.parser.screen().cursor_position();
            let _ = self.write(format!("\x1b[{};{}R", row + 1, col + 1).as_bytes());
        }
        if contains(bytes, b"\x1b[c") || contains(bytes, b"\x1b[0c") {
            let _ = self.write(b"\x1b[?1;2c");
        }
    }

    /// Send bytes (a key press, pasted text) to the shell.
    pub fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.writer.write_all(bytes)?;
        self.writer.flush()
    }

    /// Typing jumps back to the live screen, like every terminal emulator does.
    pub fn write_input(&mut self, bytes: &[u8]) {
        self.parser.screen_mut().set_scrollback(0);
        let _ = self.write(bytes);
    }

    /// Tell the shell its window changed size, and resize our screen model.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let (rows, cols) = (rows.max(2), cols.max(2));
        if (rows, cols) == (self.rows, self.cols) {
            return;
        }
        self.rows = rows;
        self.cols = cols;
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        self.parser.screen_mut().set_size(rows, cols);
    }

    /// Scroll the history view. Positive goes back in time.
    pub fn scroll(&mut self, delta: isize) {
        let current = self.parser.screen().scrollback() as isize;
        self.parser
            .screen_mut()
            .set_scrollback((current + delta).max(0) as usize);
    }

    pub fn size(&self) -> (u16, u16) {
        (self.rows, self.cols)
    }

    pub fn application_cursor(&self) -> bool {
        self.parser.screen().application_cursor()
    }

    pub fn bracketed_paste(&self) -> bool {
        self.parser.screen().bracketed_paste()
    }
}

impl Drop for TerminalPane {
    fn drop(&mut self) {
        // Do not leave an orphaned shell behind.
        let _ = self.child.kill();
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// Drain events until `done` says the screen is what we expect, or time runs out.
    fn pump(
        pane: &mut TerminalPane,
        rx: &mpsc::Receiver<Event>,
        done: impl Fn(&TerminalPane) -> bool,
    ) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(Event::PtyOutput(_, bytes)) = rx.recv_timeout(Duration::from_millis(100)) {
                pane.process(&bytes);
            }
            if done(pane) {
                return true;
            }
        }
        false
    }

    #[test]
    fn runs_a_command_and_shows_its_output_on_screen() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        // SAFETY of env: tests in this module do not rely on other values of SHELL.
        let mut pane = TerminalPane::spawn(dir.path(), 24, 80, tx).unwrap();
        pane.write_input(b"echo aedit-$((20+22))\r");
        let ok = pump(&mut pane, &rx, |p| {
            p.screen().contents().contains("aedit-42")
        });
        assert!(ok, "screen was:\n{}", pane.screen().contents());
    }

    #[test]
    fn starts_in_the_given_folder() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let (tx, rx) = mpsc::channel();
        let mut pane = TerminalPane::spawn(dir.path(), 24, 100, tx).unwrap();
        pane.write_input(b"pwd\r");
        let ok = pump(&mut pane, &rx, |p| p.screen().contents().contains(&name));
        assert!(ok, "screen was:\n{}", pane.screen().contents());
    }

    #[test]
    fn resize_changes_the_screen_and_the_shell_view() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut pane = TerminalPane::spawn(dir.path(), 24, 80, tx).unwrap();
        pane.resize(10, 40);
        assert_eq!(pane.size(), (10, 40));
        assert_eq!(pane.screen().size(), (10, 40));
        pane.write_input(b"stty size\r");
        let ok = pump(&mut pane, &rx, |p| p.screen().contents().contains("10 40"));
        assert!(ok, "screen was:\n{}", pane.screen().contents());
    }

    #[test]
    fn exit_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut pane = TerminalPane::spawn(dir.path(), 24, 80, tx).unwrap();
        pane.write_input(b"exit\r");
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut exited = false;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::PtyExit(_)) => {
                    exited = true;
                    break;
                }
                Ok(Event::PtyOutput(_, b)) => pane.process(&b),
                _ => {}
            }
        }
        assert!(exited);
    }

    #[test]
    fn answers_cursor_position_queries() {
        assert!(contains(b"abc\x1b[6ndef", b"\x1b[6n"));
        assert!(!contains(b"abc", b"\x1b[6n"));
        assert!(!contains(b"", b"x"));
    }
}
