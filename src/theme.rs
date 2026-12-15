//! Colours. Two built-in themes, with a 256-colour fallback for terminals
//! that cannot show true colour.

use ratatui::style::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum ThemeName {
    #[default]
    Dark,
    Light,
}

impl ThemeName {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    /// Name of the matching theme inside syntect's built-in theme set.
    pub fn syntect_name(self) -> &'static str {
        match self {
            Self::Dark => "base16-ocean.dark",
            Self::Light => "InspiredGitHub",
        }
    }
}

/// Every colour the UI uses, named by meaning, not by value.
#[derive(Clone, Debug)]
pub struct Theme {
    pub name: ThemeName,
    truecolor: bool,
    pub bg: Color,
    pub sidebar_bg: Color,
    pub popup_bg: Color,
    pub fg: Color,
    pub dim: Color,
    pub border: Color,
    pub border_focus: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub tab_active: Color,
    pub tab_inactive: Color,
    pub selection: Color,
    pub current_line: Color,
    pub find_match: Color,
    pub find_current: Color,
    pub bracket: Color,
    pub gutter: Color,
    pub gutter_active: Color,
    pub error: Color,
    pub warn: Color,
}

impl Theme {
    pub fn new(name: ThemeName, truecolor: bool) -> Self {
        let p = |r, g, b| paint(truecolor, r, g, b);
        match name {
            // Inspired by VS Code Dark+.
            ThemeName::Dark => Self {
                name,
                truecolor,
                bg: p(30, 30, 30),
                sidebar_bg: p(37, 37, 38),
                popup_bg: p(37, 37, 38),
                fg: p(212, 212, 212),
                dim: p(133, 133, 133),
                border: p(62, 62, 66),
                border_focus: p(0, 122, 204),
                accent: p(0, 122, 204),
                on_accent: p(255, 255, 255),
                tab_active: p(30, 30, 30),
                tab_inactive: p(45, 45, 45),
                selection: p(38, 79, 120),
                current_line: p(42, 45, 46),
                find_match: p(81, 92, 106),
                find_current: p(150, 90, 0),
                bracket: p(70, 70, 70),
                gutter: p(110, 110, 110),
                gutter_active: p(200, 200, 200),
                error: p(244, 71, 71),
                warn: p(205, 151, 49),
            },
            ThemeName::Light => Self {
                name,
                truecolor,
                bg: p(255, 255, 255),
                sidebar_bg: p(243, 243, 243),
                popup_bg: p(243, 243, 243),
                fg: p(51, 51, 51),
                dim: p(128, 128, 128),
                border: p(200, 200, 200),
                border_focus: p(0, 102, 184),
                accent: p(0, 102, 184),
                on_accent: p(255, 255, 255),
                tab_active: p(255, 255, 255),
                tab_inactive: p(236, 236, 236),
                selection: p(173, 214, 255),
                current_line: p(240, 240, 240),
                find_match: p(234, 220, 160),
                find_current: p(255, 190, 90),
                bracket: p(210, 210, 210),
                gutter: p(150, 150, 150),
                gutter_active: p(60, 60, 60),
                error: p(205, 49, 49),
                warn: p(149, 100, 0),
            },
        }
    }

    /// Convert a syntax-highlighter colour with the same true-colour rule.
    pub fn syntax_color(&self, r: u8, g: u8, b: u8) -> Color {
        paint(self.truecolor, r, g, b)
    }
}

/// True colour when the terminal says it supports it, a 256-colour index otherwise.
fn paint(truecolor: bool, r: u8, g: u8, b: u8) -> Color {
    if truecolor {
        Color::Rgb(r, g, b)
    } else {
        Color::Indexed(rgb_to_ansi256(r, g, b))
    }
}

/// Map an RGB colour onto the xterm 256-colour palette.
pub fn rgb_to_ansi256(r: u8, g: u8, b: u8) -> u8 {
    if r == g && g == b {
        // The palette has a 24-step grey ramp (232..=255) plus pure black and white.
        return match r {
            0..=7 => 16,
            249..=255 => 231,
            v => 232 + ((v as u16 - 8) * 24 / 241) as u8,
        };
    }
    let level = |v: u8| ((v as u16 * 5 + 127) / 255) as u8;
    16 + 36 * level(r) + 6 * level(g) + level(b)
}

/// Does the terminal advertise 24-bit colour?
pub fn truecolor_supported() -> bool {
    std::env::var("COLORTERM")
        .map(|v| {
            let v = v.to_ascii_lowercase();
            v.contains("truecolor") || v.contains("24bit")
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greys_map_to_the_grey_ramp() {
        assert_eq!(rgb_to_ansi256(0, 0, 0), 16);
        assert_eq!(rgb_to_ansi256(255, 255, 255), 231);
        let mid = rgb_to_ansi256(128, 128, 128);
        assert!((232..=255).contains(&mid));
    }

    #[test]
    fn colours_map_into_the_cube() {
        assert_eq!(rgb_to_ansi256(255, 0, 0), 196);
        assert_eq!(rgb_to_ansi256(0, 255, 0), 46);
        assert_eq!(rgb_to_ansi256(0, 0, 255), 21);
    }

    #[test]
    fn fallback_theme_uses_indexed_colours() {
        let t = Theme::new(ThemeName::Dark, false);
        assert!(matches!(t.bg, Color::Indexed(_)));
        let t = Theme::new(ThemeName::Dark, true);
        assert!(matches!(t.bg, Color::Rgb(30, 30, 30)));
    }

    #[test]
    fn toggle_flips_between_themes() {
        assert_eq!(ThemeName::Dark.toggled(), ThemeName::Light);
        assert_eq!(ThemeName::Light.toggled(), ThemeName::Dark);
    }
}
