//! The open documents and which one is active.

use std::path::{Path, PathBuf};

use crate::editor::document::Document;

#[derive(Default)]
pub struct Tabs {
    pub docs: Vec<Document>,
    pub active: usize,
}

impl Tabs {
    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    pub fn active_doc(&self) -> Option<&Document> {
        self.docs.get(self.active)
    }

    pub fn active_doc_mut(&mut self) -> Option<&mut Document> {
        self.docs.get_mut(self.active)
    }

    pub fn position(&self, path: &Path) -> Option<usize> {
        self.docs.iter().position(|d| d.path == path)
    }

    /// Open `path` in a tab, or switch to it if it is already open.
    pub fn open(&mut self, path: &Path, tab_width: usize) -> Result<usize, String> {
        if let Some(i) = self.position(path) {
            self.active = i;
            return Ok(i);
        }
        let doc = Document::open(path, tab_width)?;
        self.docs.push(doc);
        self.active = self.docs.len() - 1;
        Ok(self.active)
    }

    pub fn activate(&mut self, index: usize) {
        if index < self.docs.len() {
            self.active = index;
        }
    }

    pub fn close(&mut self, index: usize) {
        if index >= self.docs.len() {
            return;
        }
        self.docs.remove(index);
        if self.active > index || self.active >= self.docs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    pub fn next(&mut self) {
        if !self.docs.is_empty() {
            self.active = (self.active + 1) % self.docs.len();
        }
    }

    pub fn prev(&mut self) {
        if !self.docs.is_empty() {
            self.active = (self.active + self.docs.len() - 1) % self.docs.len();
        }
    }

    pub fn dirty_indices(&self) -> Vec<usize> {
        self.docs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.is_dirty())
            .map(|(i, _)| i)
            .collect()
    }

    /// A file or folder was renamed on disk: keep open tabs pointing at it.
    pub fn renamed(&mut self, old: &Path, new: &Path) {
        for doc in &mut self.docs {
            if let Ok(rest) = doc.path.strip_prefix(old) {
                doc.path = if rest.as_os_str().is_empty() {
                    new.to_path_buf()
                } else {
                    new.join(rest)
                };
            }
        }
    }

    /// Close every tab at or under `path` (it was deleted).
    pub fn close_under(&mut self, path: &Path) {
        let doomed: Vec<usize> = self
            .docs
            .iter()
            .enumerate()
            .filter(|(_, d)| d.path.starts_with(path))
            .map(|(i, _)| i)
            .collect();
        for i in doomed.into_iter().rev() {
            self.close(i);
        }
    }

    /// Parent folders of open files, for the file watcher.
    pub fn parent_dirs(&self) -> Vec<PathBuf> {
        self.docs
            .iter()
            .filter_map(|d| d.path.parent().map(Path::to_path_buf))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn setup(names: &[&str]) -> (tempfile::TempDir, Tabs) {
        let dir = tempfile::tempdir().unwrap();
        let mut tabs = Tabs::default();
        for n in names {
            let p = dir.path().join(n);
            fs::write(&p, n).unwrap();
            tabs.open(&p, 4).unwrap();
        }
        (dir, tabs)
    }

    #[test]
    fn opening_twice_switches_instead_of_duplicating() {
        let (dir, mut tabs) = setup(&["a.rs", "b.rs"]);
        assert_eq!(tabs.docs.len(), 2);
        assert_eq!(tabs.active, 1);
        tabs.open(&dir.path().join("a.rs"), 4).unwrap();
        assert_eq!(tabs.docs.len(), 2);
        assert_eq!(tabs.active, 0);
    }

    #[test]
    fn cycling_wraps_around() {
        let (_d, mut tabs) = setup(&["a", "b", "c"]);
        tabs.next();
        assert_eq!(tabs.active, 0);
        tabs.prev();
        assert_eq!(tabs.active, 2);
        let mut empty = Tabs::default();
        empty.next();
        empty.prev();
        assert_eq!(empty.active, 0);
    }

    #[test]
    fn closing_keeps_a_sensible_active_tab() {
        let (_d, mut tabs) = setup(&["a", "b", "c"]);
        tabs.activate(1);
        tabs.close(0);
        assert_eq!(tabs.docs[tabs.active].name(), "b");
        tabs.close(1);
        assert_eq!(tabs.docs[tabs.active].name(), "b");
        tabs.close(0);
        assert!(tabs.is_empty());
        assert!(tabs.active_doc().is_none());
    }

    #[test]
    fn dirty_tabs_are_listed() {
        let (_d, mut tabs) = setup(&["a", "b"]);
        assert!(tabs.dirty_indices().is_empty());
        tabs.docs[1].insert_char('x');
        assert_eq!(tabs.dirty_indices(), vec![1]);
    }

    #[test]
    fn rename_and_delete_follow_folders() {
        let (dir, mut tabs) = setup(&["a", "b"]);
        let old = dir.path().join("a");
        let new = dir.path().join("renamed");
        tabs.renamed(&old, &new);
        assert_eq!(tabs.docs[0].path, new);
        tabs.close_under(&new);
        assert_eq!(tabs.docs.len(), 1);
        assert_eq!(tabs.docs[0].name(), "b");
    }
}
