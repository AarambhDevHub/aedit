//! Watching folders for changes made outside the editor.
//!
//! We watch a handful of folders non-recursively (the root, the folders open in
//! the explorer, and the folders of open files) instead of the whole tree.
//! Recursive watching of something like `target/` can exhaust the operating
//! system's watch limit.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::Sender;

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::event::Event;

pub struct Watcher {
    inner: RecommendedWatcher,
    watched: HashSet<PathBuf>,
}

impl Watcher {
    pub fn new(tx: Sender<Event>) -> notify::Result<Self> {
        let inner = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
            let Ok(event) = result else { return };
            // Reading a file also produces "access" events; those are not changes.
            if matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
            ) {
                let _ = tx.send(Event::FsChanged);
            }
        })?;
        Ok(Self {
            inner,
            watched: HashSet::new(),
        })
    }

    /// Make the set of watched folders equal to `wanted`.
    pub fn sync(&mut self, wanted: HashSet<PathBuf>) {
        for gone in self
            .watched
            .difference(&wanted)
            .cloned()
            .collect::<Vec<_>>()
        {
            let _ = self.inner.unwatch(&gone);
            self.watched.remove(&gone);
        }
        for new in wanted.difference(&self.watched.clone()) {
            if self.inner.watch(new, RecursiveMode::NonRecursive).is_ok() {
                self.watched.insert(new.clone());
            }
        }
    }

    #[cfg(test)]
    pub fn watched_count(&self) -> usize {
        self.watched.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    #[test]
    fn reports_changes_in_a_watched_folder_and_stops_after_unwatch() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let mut w = Watcher::new(tx).unwrap();
        w.sync([dir.path().to_path_buf()].into_iter().collect());
        assert_eq!(w.watched_count(), 1);

        fs::write(dir.path().join("a.txt"), "hi").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut seen = false;
        while Instant::now() < deadline && !seen {
            if let Ok(Event::FsChanged) = rx.recv_timeout(Duration::from_millis(100)) {
                seen = true;
            }
        }
        assert!(seen, "expected a change event");

        w.sync(HashSet::new());
        assert_eq!(w.watched_count(), 0);
    }
}
