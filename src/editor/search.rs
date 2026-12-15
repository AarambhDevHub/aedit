//! Find and replace inside one document.
//!
//! Matches never span lines. Case-insensitive search folds ASCII only; that
//! keeps every match the same length as the query, so columns stay exact.

use super::buffer::Buffer;
use super::cursor::Pos;

const MAX_MATCHES: usize = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub line: usize,
    /// Char columns, `end` exclusive.
    pub start: usize,
    pub end: usize,
}

impl Match {
    pub fn start_pos(&self) -> Pos {
        (self.line, self.start)
    }

    pub fn end_pos(&self) -> Pos {
        (self.line, self.end)
    }
}

fn same(a: char, b: char, case_sensitive: bool) -> bool {
    if case_sensitive {
        a == b
    } else {
        a.eq_ignore_ascii_case(&b)
    }
}

pub fn find_all(buffer: &Buffer, query: &str, case_sensitive: bool) -> Vec<Match> {
    let needle: Vec<char> = query.chars().collect();
    if needle.is_empty() || query.contains('\n') {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in 0..buffer.len_lines() {
        let hay: Vec<char> = buffer.line_text(line).chars().collect();
        if hay.len() < needle.len() {
            continue;
        }
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            if hay[i..i + needle.len()]
                .iter()
                .zip(&needle)
                .all(|(a, b)| same(*a, *b, case_sensitive))
            {
                out.push(Match {
                    line,
                    start: i,
                    end: i + needle.len(),
                });
                if out.len() >= MAX_MATCHES {
                    return out;
                }
                i += needle.len();
            } else {
                i += 1;
            }
        }
    }
    out
}

/// Index of the first match that starts at or after `from`, wrapping around.
pub fn next_index(matches: &[Match], from: Pos) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(
        matches
            .iter()
            .position(|m| m.start_pos() >= from)
            .unwrap_or(0),
    )
}

/// Index of the last match that starts before `from`, wrapping around.
pub fn prev_index(matches: &[Match], from: Pos) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(
        matches
            .iter()
            .rposition(|m| m.start_pos() < from)
            .unwrap_or(matches.len() - 1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_match_on_every_line() {
        let b = Buffer::from_text("foo bar foo\nbaz\nfoofoo\n");
        let m = find_all(&b, "foo", true);
        assert_eq!(m.len(), 4);
        assert_eq!(
            m[0],
            Match {
                line: 0,
                start: 0,
                end: 3
            }
        );
        assert_eq!(
            m[1],
            Match {
                line: 0,
                start: 8,
                end: 11
            }
        );
        assert_eq!(
            m[3],
            Match {
                line: 2,
                start: 3,
                end: 6
            }
        );
    }

    #[test]
    fn case_sensitivity() {
        let b = Buffer::from_text("Foo fOO foo");
        assert_eq!(find_all(&b, "foo", true).len(), 1);
        assert_eq!(find_all(&b, "foo", false).len(), 3);
    }

    #[test]
    fn empty_or_multiline_queries_match_nothing() {
        let b = Buffer::from_text("abc");
        assert!(find_all(&b, "", true).is_empty());
        assert!(find_all(&b, "a\nb", true).is_empty());
    }

    #[test]
    fn columns_are_chars_not_bytes() {
        let b = Buffer::from_text("héllo wörld");
        let m = find_all(&b, "wörld", true);
        assert_eq!(
            m,
            vec![Match {
                line: 0,
                start: 6,
                end: 11
            }]
        );
    }

    #[test]
    fn next_and_previous_wrap() {
        let b = Buffer::from_text("a a a");
        let m = find_all(&b, "a", true);
        assert_eq!(next_index(&m, (0, 0)), Some(0));
        assert_eq!(next_index(&m, (0, 1)), Some(1));
        assert_eq!(next_index(&m, (0, 5)), Some(0));
        assert_eq!(prev_index(&m, (0, 4)), Some(1));
        assert_eq!(prev_index(&m, (0, 0)), Some(2));
        assert_eq!(next_index(&[], (0, 0)), None);
    }
}
