//! Everything that can wake the main loop, and the thread that reads the keyboard.

use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use ratatui::crossterm::event::{self, Event as TermEvent, KeyEvent, KeyEventKind, MouseEvent};

/// How often the input thread wakes up when nothing happens.
pub const TICK: Duration = Duration::from_millis(250);

pub enum Event {
    Key(KeyEvent),
    Mouse(MouseEvent),
    /// Text pasted through the terminal's own paste (bracketed paste).
    Paste(String),
    Resize,
    /// Nothing happened for a while. Used for timers: message expiry, debounce.
    Tick,
    /// Bytes printed by the shell running in the terminal panel. The number
    /// identifies which shell, so output of a closed one is never mixed in.
    PtyOutput(u64, Vec<u8>),
    /// The shell process ended.
    PtyExit(u64),
    /// Something changed on disk in a folder we watch.
    FsChanged,
}

/// Forward terminal input to the main loop until the channel closes.
pub fn spawn_input(tx: Sender<Event>) {
    thread::spawn(move || {
        loop {
            let event = match event::poll(TICK) {
                Ok(true) => match event::read() {
                    // Windows also reports key releases; ignore them.
                    Ok(TermEvent::Key(key)) if key.kind != KeyEventKind::Release => Event::Key(key),
                    Ok(TermEvent::Mouse(m)) => Event::Mouse(m),
                    Ok(TermEvent::Paste(text)) => Event::Paste(text),
                    Ok(TermEvent::Resize(..)) => Event::Resize,
                    Ok(_) => continue,
                    Err(_) => break,
                },
                Ok(false) => Event::Tick,
                Err(_) => break,
            };
            if tx.send(event).is_err() {
                break;
            }
        }
    });
}
