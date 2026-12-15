//! The file tree model.
//!
//! The tree is stored *flat*: a list of the rows that are currently visible.
//! Expanding a folder rebuilds the list. That makes drawing, scrolling and
//! "move selection down" trivial, because a row is just an index.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
}

pub struct Explorer {
    pub root: PathBuf,
    pub entries: Vec<Entry>,
    expanded: HashSet<PathBuf>,
    pub selected: usize,
    pub scroll: usize,
    pub show_hidden: bool,
}

/// List one folder: directories first, then files, each group sorted by name.
///
/// The `ignore` crate does the filtering: `.gitignore` rules (even outside a
/// git repository) and hidden files. `.git` itself is never shown.
pub fn read_children(dir: &Path, show_hidden: bool) -> io::Result<Vec<(PathBuf, String, bool)>> {
    // Fail loudly for an unreadable folder instead of showing it as empty.
    fs::read_dir(dir)?;

    let mut out = Vec::new();
    let walker = WalkBuilder::new(dir)
        .max_depth(Some(1))
        .hidden(!show_hidden)
        .require_git(false)
        .follow_links(false)
        .build();
    for entry in walker.flatten() {
        if entry.depth() != 1 {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let path = entry.into_path();
        let is_dir = path.is_dir();
        out.push((path, name, is_dir));
    }
    out.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
            .then_with(|| a.1.cmp(&b.1))
    });
    Ok(out)
}

impl Explorer {
    /// An explorer with nothing in it, for the folder-picker screen.
    pub fn empty() -> Self {
        Self {
            root: PathBuf::new(),
            entries: Vec::new(),
            expanded: HashSet::new(),
            selected: 0,
            scroll: 0,
            show_hidden: false,
        }
    }

    pub fn new(root: PathBuf, show_hidden: bool) -> Self {
        let mut explorer = Self {
            root,
            entries: Vec::new(),
            expanded: HashSet::new(),
            selected: 0,
            scroll: 0,
            show_hidden,
        };
        explorer.refresh();
        explorer
    }

    /// Rebuild the visible rows, keeping the selection on the same path.
    pub fn refresh(&mut self) {
        let keep = self.selected_entry().map(|e| e.path.clone());
        let mut entries = Vec::new();
        self.push_dir(&self.root.clone(), 0, &mut entries);
        self.entries = entries;
        self.selected = keep
            .and_then(|p| self.entries.iter().position(|e| e.path == p))
            .unwrap_or(self.selected)
            .min(self.entries.len().saturating_sub(1));
    }

    fn push_dir(&self, dir: &Path, depth: usize, out: &mut Vec<Entry>) {
        let Ok(children) = read_children(dir, self.show_hidden) else {
            return;
        };
        for (path, name, is_dir) in children {
            let expanded = is_dir && self.expanded.contains(&path);
            out.push(Entry {
                path: path.clone(),
                name,
                depth,
                is_dir,
                expanded,
            });
            if expanded {
                self.push_dir(&path, depth + 1, out);
            }
        }
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        self.entries.get(self.selected)
    }

    pub fn select_delta(&mut self, delta: isize) {
        if self.entries.is_empty() {
            return;
        }
        let last = self.entries.len() as isize - 1;
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
    }

    pub fn select_index(&mut self, index: usize) {
        if !self.entries.is_empty() {
            self.selected = index.min(self.entries.len() - 1);
        }
    }

    /// Enter or click: folders expand and collapse, files are returned to be opened.
    pub fn activate(&mut self) -> Result<Option<PathBuf>, String> {
        let Some(entry) = self.selected_entry().cloned() else {
            return Ok(None);
        };
        if !entry.is_dir {
            return Ok(Some(entry.path));
        }
        if entry.expanded {
            self.expanded.remove(&entry.path);
        } else {
            read_children(&entry.path, self.show_hidden)
                .map_err(|e| format!("Cannot read {}: {e}", entry.path.display()))?;
            self.expanded.insert(entry.path);
        }
        self.refresh();
        Ok(None)
    }

    /// Right arrow: expand a folder, or step into it when it is already open.
    pub fn expand(&mut self) -> Result<(), String> {
        match self.selected_entry() {
            Some(e) if e.is_dir && !e.expanded => self.activate().map(|_| ()),
            Some(e) if e.is_dir && e.expanded => {
                self.select_delta(1);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Left arrow: collapse an open folder, otherwise jump to the parent folder.
    pub fn collapse_or_parent(&mut self) {
        let Some(entry) = self.selected_entry().cloned() else {
            return;
        };
        if entry.is_dir && entry.expanded {
            self.expanded.remove(&entry.path);
            self.refresh();
        } else if entry.depth > 0
            && let Some(parent) = (0..self.selected)
                .rev()
                .find(|&i| self.entries[i].depth < entry.depth)
        {
            self.selected = parent;
        }
    }

    /// Expand every folder above `path` and select it.
    pub fn reveal(&mut self, path: &Path) {
        let Ok(rel) = path.strip_prefix(&self.root) else {
            return;
        };
        let mut dir = self.root.clone();
        let parts: Vec<_> = rel.components().collect();
        for part in parts.iter().take(parts.len().saturating_sub(1)) {
            dir.push(part);
            self.expanded.insert(dir.clone());
        }
        self.refresh();
        if let Some(i) = self.entries.iter().position(|e| e.path == path) {
            self.selected = i;
        }
    }

    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.refresh();
    }

    /// Where "New File" should create things: the selected folder, or the
    /// folder that holds the selected file.
    pub fn target_dir(&self) -> PathBuf {
        match self.selected_entry() {
            Some(e) if e.is_dir => e.path.clone(),
            Some(e) => e
                .path
                .parent()
                .map_or_else(|| self.root.clone(), Path::to_path_buf),
            None => self.root.clone(),
        }
    }

    /// Folders to watch for changes: the root and everything expanded.
    pub fn watched_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.root.clone()];
        dirs.extend(self.expanded.iter().filter(|p| p.is_dir()).cloned());
        dirs
    }

    pub fn ensure_visible(&mut self, height: usize) {
        if height == 0 {
            return;
        }
        if self.selected < self.scroll {
            self.scroll = self.selected;
        } else if self.selected >= self.scroll + height {
            self.scroll = self.selected + 1 - height;
        }
        let max_scroll = self.entries.len().saturating_sub(height);
        self.scroll = self.scroll.min(max_scroll);
    }

    pub fn scroll_by(&mut self, delta: isize, height: usize) {
        let max_scroll = self.entries.len().saturating_sub(height) as isize;
        self.scroll = (self.scroll as isize + delta).clamp(0, max_scroll.max(0)) as usize;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::create_dir_all(p.join("src/ui")).unwrap();
        fs::create_dir_all(p.join("tests")).unwrap();
        fs::create_dir_all(p.join("target/debug")).unwrap();
        fs::create_dir_all(p.join(".git")).unwrap();
        fs::write(p.join("src/main.rs"), "").unwrap();
        fs::write(p.join("src/lib.rs"), "").unwrap();
        fs::write(p.join("src/ui/mod.rs"), "").unwrap();
        fs::write(p.join("Cargo.toml"), "").unwrap();
        fs::write(p.join("README.md"), "").unwrap();
        fs::write(p.join(".env"), "").unwrap();
        fs::write(p.join(".gitignore"), "target/\n").unwrap();
        dir
    }

    fn names(e: &Explorer) -> Vec<String> {
        e.entries
            .iter()
            .map(|e| format!("{}{}", "  ".repeat(e.depth), e.name))
            .collect()
    }

    #[test]
    fn folders_first_and_hidden_things_stay_hidden() {
        let dir = sample();
        let e = Explorer::new(dir.path().to_path_buf(), false);
        // target/ is ignored by .gitignore, .git and dotfiles are hidden.
        assert_eq!(names(&e), vec!["src", "tests", "Cargo.toml", "README.md"]);
    }

    #[test]
    fn hidden_toggle_shows_dotfiles_but_never_dot_git() {
        let dir = sample();
        let mut e = Explorer::new(dir.path().to_path_buf(), false);
        e.toggle_hidden();
        let n = names(&e);
        assert!(n.contains(&".env".to_owned()));
        assert!(n.contains(&".gitignore".to_owned()));
        assert!(!n.contains(&".git".to_owned()));
        assert!(!n.contains(&"target".to_owned()), "gitignore still applies");
    }

    #[test]
    fn expand_collapse_and_selection_follow_the_path() {
        let dir = sample();
        let mut e = Explorer::new(dir.path().to_path_buf(), false);
        assert_eq!(e.activate().unwrap(), None); // expand src
        assert_eq!(names(&e)[..4], ["src", "  ui", "  lib.rs", "  main.rs"]);
        e.select_delta(1);
        e.activate().unwrap(); // expand src/ui
        assert_eq!(names(&e)[1..3], ["  ui", "    mod.rs"]);
        // Left on a file jumps to its parent, Left on an open folder closes it.
        e.select_delta(1);
        e.collapse_or_parent();
        assert_eq!(e.selected_entry().unwrap().name, "ui");
        e.collapse_or_parent();
        assert_eq!(names(&e)[..3], ["src", "  ui", "  lib.rs"]);
        // Refresh keeps the selection on the same path.
        e.refresh();
        assert_eq!(e.selected_entry().unwrap().name, "ui");
    }

    #[test]
    fn activating_a_file_returns_it() {
        let dir = sample();
        let mut e = Explorer::new(dir.path().to_path_buf(), false);
        e.select_index(2);
        let opened = e.activate().unwrap();
        assert_eq!(opened, Some(dir.path().join("Cargo.toml")));
    }

    #[test]
    fn reveal_expands_ancestors() {
        let dir = sample();
        let mut e = Explorer::new(dir.path().to_path_buf(), false);
        let target = dir.path().join("src/ui/mod.rs");
        e.reveal(&target);
        assert_eq!(e.selected_entry().unwrap().path, target);
        assert!(names(&e).contains(&"    mod.rs".to_owned()));
        // A path outside the root is ignored.
        e.reveal(Path::new("/elsewhere/file.rs"));
        assert_eq!(e.selected_entry().unwrap().path, target);
    }

    #[test]
    fn target_dir_for_new_files() {
        let dir = sample();
        let mut e = Explorer::new(dir.path().to_path_buf(), false);
        assert_eq!(e.target_dir(), dir.path().join("src"));
        e.activate().unwrap();
        e.select_index(2); // src/lib.rs
        assert_eq!(e.target_dir(), dir.path().join("src"));
    }

    #[test]
    fn selection_clamps_and_scrolls() {
        let dir = sample();
        let mut e = Explorer::new(dir.path().to_path_buf(), false);
        e.select_delta(-5);
        assert_eq!(e.selected, 0);
        e.select_delta(50);
        assert_eq!(e.selected, 3);
        e.ensure_visible(2);
        assert_eq!(e.scroll, 2);
        e.scroll_by(-10, 2);
        assert_eq!(e.scroll, 0);
    }

    #[test]
    fn unreadable_folder_is_an_error_not_a_crash() {
        let err = read_children(Path::new("/definitely/not/here"), false);
        assert!(err.is_err());
    }

    #[test]
    fn watched_dirs_include_root_and_expanded() {
        let dir = sample();
        let mut e = Explorer::new(dir.path().to_path_buf(), false);
        e.activate().unwrap();
        let w = e.watched_dirs();
        assert!(w.contains(&dir.path().to_path_buf()));
        assert!(w.contains(&dir.path().join("src")));
    }
}
