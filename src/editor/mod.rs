//! The editing engine: everything about text, with no terminal in sight.
//!
//! Nothing in this module touches Ratatui except `view`, which only draws.

pub mod buffer;
pub mod cursor;
pub mod document;
pub mod highlight;
pub mod history;
pub mod search;
pub mod view;
