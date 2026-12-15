//! Taking over the terminal, and giving it back no matter how we exit.

use std::io::{self, stdout};
use std::sync::atomic::{AtomicBool, Ordering};

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::supports_keyboard_enhancement;

static ENHANCED_KEYS: AtomicBool = AtomicBool::new(false);

/// Raw mode, alternate screen, mouse, paste and (where supported) precise key reporting.
pub fn init() -> io::Result<DefaultTerminal> {
    // `ratatui::init` enters raw mode and the alternate screen and installs a
    // panic hook that undoes both. We chain our own hook in front of it for the
    // extras, so a crash never leaves the shell with a stuck mouse.
    let terminal = ratatui::init();

    execute!(stdout(), EnableMouseCapture, EnableBracketedPaste)?;

    // Terminals that speak the kitty keyboard protocol can tell us about
    // Ctrl+Shift+P, Ctrl+Tab and friends. Others simply ignore this.
    if supports_keyboard_enhancement().unwrap_or(false)
        && execute!(
            stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )
        .is_ok()
    {
        ENHANCED_KEYS.store(true, Ordering::SeqCst);
    }

    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_extras();
        previous(info);
    }));
    Ok(terminal)
}

pub fn restore() {
    restore_extras();
    ratatui::restore();
}

fn restore_extras() {
    if ENHANCED_KEYS.swap(false, Ordering::SeqCst) {
        let _ = execute!(stdout(), PopKeyboardEnhancementFlags);
    }
    let _ = execute!(stdout(), DisableBracketedPaste, DisableMouseCapture);
}
