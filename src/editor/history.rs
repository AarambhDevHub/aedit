//! Undo and redo.
//!
//! Every change to the buffer is recorded as an [`Edit`]: "at this position,
//! these characters were removed and these were inserted". Undo applies an edit
//! backwards, redo applies it forwards. Nothing here knows about the buffer, so
//! the logic is easy to test on its own.
//!
//! Two tricks make it feel right:
//! - **coalescing**: typing `hello` is five edits but one undo step
//! - **joined edits**: replacing a selection is a delete plus an insert that
//!   must undo together

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// Char index where the change happened.
    pub at: usize,
    pub removed: String,
    pub inserted: String,
    pub cursor_before: usize,
    pub cursor_after: usize,
    /// Part of the same undo step as the edit before it.
    pub joined: bool,
}

#[derive(Default)]
pub struct History {
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// After a save, the next edit must start a new step, so "saved" stays accurate.
    sealed: bool,
}

#[derive(PartialEq, Eq)]
enum Class {
    Word,
    Space,
    Other,
}

fn class(c: char) -> Class {
    if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else if c.is_whitespace() {
        Class::Space
    } else {
        Class::Other
    }
}

impl History {
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    #[cfg(test)]
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn seal(&mut self) {
        self.sealed = true;
    }

    /// Fix up the cursor stored on the newest edit, after a multi-edit operation.
    pub fn set_last_cursor_after(&mut self, cursor: usize) {
        if let Some(last) = self.undo.last_mut() {
            last.cursor_after = cursor;
        }
    }

    pub fn push(&mut self, edit: Edit) {
        self.redo.clear();
        if !edit.joined
            && !self.sealed
            && let Some(last) = self.undo.last_mut()
            && merge(last, &edit)
        {
            return;
        }
        self.sealed = false;
        self.undo.push(edit);
    }

    /// Take the newest undo step. The edits come back newest first, which is
    /// the order they must be reversed in.
    pub fn take_undo(&mut self) -> Vec<Edit> {
        let mut step = Vec::new();
        while let Some(edit) = self.undo.pop() {
            let start = !edit.joined;
            self.redo.push(edit.clone());
            step.push(edit);
            if start {
                break;
            }
        }
        step
    }

    /// Take the newest redo step. The edits come back oldest first.
    pub fn take_redo(&mut self) -> Vec<Edit> {
        let mut step = Vec::new();
        if let Some(first) = self.redo.pop() {
            self.undo.push(first.clone());
            step.push(first);
        }
        while self.redo.last().is_some_and(|e| e.joined) {
            let edit = self.redo.pop().expect("checked by last()");
            self.undo.push(edit.clone());
            step.push(edit);
        }
        step
    }
}

/// Try to fold `new` into `last`. Returns true if it was absorbed.
fn merge(last: &mut Edit, new: &Edit) -> bool {
    let new_ins = new.inserted.chars().count();
    let new_rem = new.removed.chars().count();

    // Typing: one more character right after the previous insertion.
    if last.removed.is_empty()
        && new.removed.is_empty()
        && new_ins == 1
        && !new.inserted.contains('\n')
        && !last.inserted.is_empty()
        && !last.inserted.contains('\n')
        && new.at == last.at + last.inserted.chars().count()
        && last.inserted.chars().last().map(class) == new.inserted.chars().next().map(class)
    {
        last.inserted.push_str(&new.inserted);
        last.cursor_after = new.cursor_after;
        return true;
    }

    // Backspace: one more character right before the previous deletion.
    if last.inserted.is_empty()
        && new.inserted.is_empty()
        && new_rem == 1
        && !new.removed.contains('\n')
        && !last.removed.contains('\n')
        && new.at + 1 == last.at
        && last.removed.chars().next().map(class) == new.removed.chars().next().map(class)
    {
        last.removed.insert_str(0, &new.removed);
        last.at = new.at;
        last.cursor_after = new.cursor_after;
        return true;
    }

    // Delete key: one more character at the same spot.
    if last.inserted.is_empty()
        && new.inserted.is_empty()
        && new_rem == 1
        && !new.removed.contains('\n')
        && !last.removed.contains('\n')
        && new.at == last.at
        && last.removed.chars().last().map(class) == new.removed.chars().next().map(class)
    {
        last.removed.push_str(&new.removed);
        last.cursor_after = new.cursor_after;
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(at: usize, c: &str) -> Edit {
        Edit {
            at,
            removed: String::new(),
            inserted: c.to_owned(),
            cursor_before: at,
            cursor_after: at + c.chars().count(),
            joined: false,
        }
    }

    fn deleted(at: usize, c: &str, cursor_after: usize) -> Edit {
        Edit {
            at,
            removed: c.to_owned(),
            inserted: String::new(),
            cursor_before: at + 1,
            cursor_after,
            joined: false,
        }
    }

    #[test]
    fn typing_a_word_is_one_step() {
        let mut h = History::default();
        for (i, c) in "hello".chars().enumerate() {
            h.push(typed(i, &c.to_string()));
        }
        assert_eq!(h.undo_len(), 1);
        let step = h.take_undo();
        assert_eq!(step.len(), 1);
        assert_eq!(step[0].inserted, "hello");
        assert_eq!(step[0].cursor_after, 5);
    }

    #[test]
    fn a_space_starts_a_new_step() {
        let mut h = History::default();
        for (i, c) in "ab c".chars().enumerate() {
            h.push(typed(i, &c.to_string()));
        }
        // "ab", " ", "c"
        assert_eq!(h.undo_len(), 3);
    }

    #[test]
    fn newline_never_merges() {
        let mut h = History::default();
        h.push(typed(0, "a"));
        h.push(typed(1, "\n"));
        h.push(typed(2, "b"));
        assert_eq!(h.undo_len(), 3);
    }

    #[test]
    fn backspacing_merges_backwards() {
        let mut h = History::default();
        h.push(deleted(4, "o", 4));
        h.push(deleted(3, "l", 3));
        h.push(deleted(2, "l", 2));
        assert_eq!(h.undo_len(), 1);
        let step = h.take_undo();
        assert_eq!(step[0].at, 2);
        assert_eq!(step[0].removed, "llo");
    }

    #[test]
    fn delete_key_merges_forwards() {
        let mut h = History::default();
        h.push(deleted(2, "l", 2));
        h.push(deleted(2, "l", 2));
        h.push(deleted(2, "o", 2));
        assert_eq!(h.undo_len(), 1);
        assert_eq!(h.take_undo()[0].removed, "llo");
    }

    #[test]
    fn joined_edits_undo_and_redo_together() {
        let mut h = History::default();
        h.push(deleted(0, "abc", 0));
        let mut ins = typed(0, "X");
        ins.joined = true;
        h.push(ins);
        assert_eq!(h.undo_len(), 2);

        let step = h.take_undo();
        assert_eq!(step.len(), 2);
        // Newest first: the insert is reversed before the delete.
        assert_eq!(step[0].inserted, "X");
        assert_eq!(step[1].removed, "abc");
        assert!(h.can_redo());

        let step = h.take_redo();
        assert_eq!(step.len(), 2);
        // Oldest first on the way back.
        assert_eq!(step[0].removed, "abc");
        assert_eq!(step[1].inserted, "X");
        assert_eq!(h.undo_len(), 2);
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut h = History::default();
        h.push(typed(0, "a"));
        h.take_undo();
        assert!(h.can_redo());
        h.push(typed(0, "b"));
        assert!(!h.can_redo());
    }

    #[test]
    fn sealing_prevents_merging_into_saved_state() {
        let mut h = History::default();
        h.push(typed(0, "a"));
        h.seal();
        h.push(typed(1, "b"));
        assert_eq!(h.undo_len(), 2);
    }
}
