//! Syntax highlighting with syntect, cached line by line.
//!
//! syntect parses one line at a time and carries a *state* from the end of one
//! line to the start of the next (am I inside a block comment? a string?).
//! We keep that state after every line we have processed, so:
//!
//! - drawing only parses the lines on screen (and the ones above, once)
//! - editing line N throws away the cache from N down; lines above are untouched
//! - typing at the top of a long file re-parses only what is visible

use std::path::Path;
use std::sync::OnceLock;

use syntect::highlighting::{FontStyle, HighlightIterator, HighlightState, Highlighter, ThemeSet};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};

use super::buffer::Buffer;
use crate::theme::ThemeName;

/// Very long lines (minified files) are drawn plain, so they cannot freeze the UI.
const MAX_HIGHLIGHT_LINE: usize = 4000;

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(two_face::syntax::extra_newlines)
}

fn themes() -> &'static ThemeSet {
    static SET: OnceLock<ThemeSet> = OnceLock::new();
    SET.get_or_init(ThemeSet::load_defaults)
}

/// A run of characters that share one style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub len: usize,
    pub fg: (u8, u8, u8),
    pub bold: bool,
    pub italic: bool,
}

/// Extension aliases: a few common extensions the syntax pack does not list.
const ALIASES: &[(&str, &str)] = &[
    ("lock", "toml"),
    ("mjs", "js"),
    ("cjs", "js"),
    ("jsx", "js"),
];

pub fn detect(path: &Path) -> Option<&'static SyntaxReference> {
    let set = syntaxes();
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if let Some(s) = set.find_syntax_by_extension(&ext) {
        return Some(s);
    }
    ALIASES
        .iter()
        .find(|(from, _)| *from == ext)
        .and_then(|(_, to)| set.find_syntax_by_extension(to))
}

#[derive(Default)]
pub struct HighlightCache {
    syntax: Option<&'static SyntaxReference>,
    theme: Option<ThemeName>,
    lines: Vec<Vec<Span>>,
    /// `states[i]` is the parser state *before* line `i`.
    states: Vec<(ParseState, HighlightState)>,
}

impl HighlightCache {
    pub fn for_path(path: &Path) -> Self {
        Self {
            syntax: detect(path),
            ..Self::default()
        }
    }

    pub fn language(&self) -> &'static str {
        self.syntax.map_or("Plain Text", |s| s.name.as_str())
    }

    #[cfg(test)]
    pub fn has_syntax(&self) -> bool {
        self.syntax.is_some()
    }

    /// An edit starting on `line` makes that line and everything below stale.
    pub fn invalidate_from(&mut self, line: usize) {
        self.lines.truncate(line);
        self.states.truncate(line + 1);
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.states.clear();
    }

    /// Highlight lines up to and including `upto`.
    pub fn ensure(&mut self, buffer: &Buffer, upto: usize, theme_name: ThemeName) {
        let Some(syntax) = self.syntax else { return };
        if self.theme != Some(theme_name) {
            self.theme = Some(theme_name);
            self.clear();
        }
        let set = syntaxes();
        let theme = themes()
            .themes
            .get(theme_name.syntect_name())
            .or_else(|| themes().themes.values().next())
            .expect("syntect ships default themes");
        let highlighter = Highlighter::new(theme);

        if self.states.is_empty() {
            self.states.push((
                ParseState::new(syntax),
                HighlightState::new(&highlighter, ScopeStack::new()),
            ));
        }

        let last = upto.min(buffer.last_line());
        while self.lines.len() <= last {
            let idx = self.lines.len();
            let (mut parse, mut hl) = self.states[idx].clone();
            let text = buffer.line_text(idx);

            let spans = if text.chars().count() > MAX_HIGHLIGHT_LINE {
                Vec::new()
            } else {
                // The "newlines" syntax pack expects every line to end in \n.
                let with_nl = format!("{text}\n");
                match parse.parse_line(&with_nl, set) {
                    Ok(ops) => HighlightIterator::new(&mut hl, &ops, &with_nl, &highlighter)
                        .filter(|(_, piece)| !piece.is_empty())
                        .map(|(style, piece)| Span {
                            len: piece.chars().count(),
                            fg: (style.foreground.r, style.foreground.g, style.foreground.b),
                            bold: style.font_style.contains(FontStyle::BOLD),
                            italic: style.font_style.contains(FontStyle::ITALIC),
                        })
                        .collect(),
                    Err(_) => Vec::new(),
                }
            };
            self.lines.push(spans);
            self.states.push((parse, hl));
        }
    }

    /// Spans for `line`, if it has been highlighted.
    pub fn line(&self, line: usize) -> Option<&[Span]> {
        self.lines.get(line).map(Vec::as_slice)
    }

    #[cfg(test)]
    fn cached_lines(&self) -> usize {
        self.lines.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache_for(name: &str) -> HighlightCache {
        HighlightCache::for_path(Path::new(name))
    }

    #[test]
    fn detects_languages_and_aliases() {
        assert_eq!(cache_for("main.rs").language(), "Rust");
        assert_eq!(cache_for("app.py").language(), "Python");
        assert!(cache_for("Cargo.toml").has_syntax());
        assert!(cache_for("index.ts").has_syntax());
        assert_eq!(cache_for("notes.unknownext").language(), "Plain Text");
        assert_eq!(cache_for("noextension").language(), "Plain Text");
    }

    #[test]
    fn highlights_only_what_is_asked_for() {
        let buffer = Buffer::from_text("fn a() {}\nfn b() {}\nfn c() {}\nfn d() {}\n");
        let mut cache = cache_for("x.rs");
        cache.ensure(&buffer, 1, ThemeName::Dark);
        assert_eq!(cache.cached_lines(), 2);
        assert!(cache.line(0).is_some());
        assert!(cache.line(2).is_none());
    }

    #[test]
    fn spans_cover_every_char_of_the_line() {
        let buffer = Buffer::from_text("let x = \"hi\"; // note\n");
        let mut cache = cache_for("x.rs");
        cache.ensure(&buffer, 0, ThemeName::Dark);
        let total: usize = cache.line(0).unwrap().iter().map(|s| s.len).sum();
        // The highlighter also covers the "\n" we appended for the parser.
        assert!(total >= buffer.line_len(0));
        assert!(cache.line(0).unwrap().len() > 1, "expected several styles");
    }

    #[test]
    fn invalidation_keeps_lines_above_the_edit() {
        let mut buffer = Buffer::from_text("a\nb\nc\nd\n");
        let mut cache = cache_for("x.rs");
        cache.ensure(&buffer, 3, ThemeName::Dark);
        assert_eq!(cache.cached_lines(), 4);
        cache.invalidate_from(2);
        assert_eq!(cache.cached_lines(), 2);
        buffer.insert(0, "x");
        cache.ensure(&buffer, 3, ThemeName::Dark);
        assert_eq!(cache.cached_lines(), 4);
    }

    #[test]
    fn block_comment_state_carries_across_lines() {
        let buffer = Buffer::from_text("/* start\nstill comment\n*/ let x = 1;\n");
        let mut cache = cache_for("x.rs");
        cache.ensure(&buffer, 2, ThemeName::Dark);
        let first = cache.line(0).unwrap()[0].fg;
        let second = cache.line(1).unwrap()[0].fg;
        assert_eq!(first, second, "both lines are comment-coloured");
    }

    #[test]
    fn switching_theme_resets_the_cache() {
        let buffer = Buffer::from_text("fn a() {}\n");
        let mut cache = cache_for("x.rs");
        cache.ensure(&buffer, 0, ThemeName::Dark);
        let dark = cache.line(0).unwrap().to_vec();
        cache.ensure(&buffer, 0, ThemeName::Light);
        assert_ne!(dark, cache.line(0).unwrap());
    }

    #[test]
    fn plain_text_is_left_alone() {
        let buffer = Buffer::from_text("hello\n");
        let mut cache = cache_for("notes.zzz");
        cache.ensure(&buffer, 0, ThemeName::Dark);
        assert!(cache.line(0).is_none());
    }
}
