//! The system clipboard, with an in-editor fallback.
//!
//! On a server, over SSH, or without a display, the system clipboard is not
//! available. The editor must still copy and paste *inside itself* then, so we
//! always remember the last copied text as well.

pub struct Clipboard {
    system: Option<arboard::Clipboard>,
    fallback: String,
}

impl Clipboard {
    pub fn new() -> Self {
        Self {
            system: arboard::Clipboard::new().ok(),
            fallback: String::new(),
        }
    }

    /// A clipboard that never touches the system. Used by tests.
    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            system: None,
            fallback: String::new(),
        }
    }

    pub fn set_text(&mut self, text: &str) {
        self.fallback = text.to_owned();
        if let Some(system) = &mut self.system
            && system.set_text(text.to_owned()).is_err()
        {
            // The clipboard went away (display closed); stop trying.
            self.system = None;
        }
    }

    pub fn get_text(&mut self) -> String {
        if let Some(system) = &mut self.system
            && let Ok(text) = system.get_text()
        {
            return text;
        }
        self.fallback.clone()
    }

    #[cfg(test)]
    pub fn is_system(&self) -> bool {
        self.system.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_memory_clipboard_round_trips() {
        let mut c = Clipboard::in_memory();
        assert_eq!(c.get_text(), "");
        c.set_text("hello\nworld");
        assert_eq!(c.get_text(), "hello\nworld");
        assert!(!c.is_system());
    }
}
