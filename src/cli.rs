//! Command-line arguments and the decision between the two launch modes.

use std::fs;
use std::path::{Path, PathBuf};

use clap::Parser;

use crate::theme::ThemeName;

/// Aarambh Edit: a VS Code-style code editor that runs in your terminal.
#[derive(Parser, Debug)]
#[command(name = "aedit", version, about)]
pub struct Cli {
    /// Folder or file to open. Without it, a folder picker is shown.
    pub path: Option<PathBuf>,

    /// Colour theme (overrides the config file).
    #[arg(short, long, value_enum)]
    pub theme: Option<ThemeName>,
}

/// A folder to show in the explorer, and optionally a file to open in a tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub root: PathBuf,
    pub file: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    /// Mode 1: we know what to open.
    Open(Target),
    /// Mode 2: ask first. `message` explains why we are here when a path was bad.
    Picker { message: Option<String> },
}

pub fn resolve_launch(arg: Option<&Path>) -> Launch {
    let Some(arg) = arg else {
        return Launch::Picker { message: None };
    };
    match resolve_target(&arg.to_string_lossy()) {
        Ok(target) => Launch::Open(target),
        Err(message) => Launch::Picker {
            message: Some(message),
        },
    }
}

/// Turn user text (`~/code`, `src/main.rs`, `.`) into something we can open.
///
/// - a folder opens as the root
/// - a file opens its parent folder as the root, plus the file itself
/// - anything else is a clear error message, never a crash
pub fn resolve_target(raw: &str) -> Result<Target, String> {
    let expanded = expand_tilde(raw.trim());
    let abs = fs::canonicalize(&expanded)
        .map(strip_verbatim)
        .map_err(|_| format!("Path does not exist: {}", expanded.display()))?;

    if abs.is_dir() {
        fs::read_dir(&abs).map_err(|e| format!("Cannot read {}: {e}", abs.display()))?;
        return Ok(Target {
            root: abs,
            file: None,
        });
    }
    let parent = abs
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{} has no parent folder", abs.display()))?;
    fs::read_dir(&parent).map_err(|e| format!("Cannot read {}: {e}", parent.display()))?;
    Ok(Target {
        root: parent,
        file: Some(abs),
    })
}

/// Expand a leading `~` the way a shell would, because the picker takes raw text.
pub fn expand_tilde(raw: &str) -> PathBuf {
    let home = dirs::home_dir();
    if raw == "~" {
        return home.unwrap_or_else(|| PathBuf::from(raw));
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"))
        && let Some(home) = home
    {
        return home.join(rest);
    }
    PathBuf::from(raw)
}

/// Windows canonical paths start with `\\?\`, which looks ugly in a title bar.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(clean) => PathBuf::from(clean),
        None => path,
    }
}

/// Show a path with the home folder abbreviated to `~`.
pub fn display_path(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".to_owned()
        } else {
            format!("~/{}", rest.display())
        };
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_argument_means_picker() {
        assert_eq!(resolve_launch(None), Launch::Picker { message: None });
    }

    #[test]
    fn folder_opens_as_root() {
        let dir = tempfile::tempdir().unwrap();
        let launch = resolve_launch(Some(dir.path()));
        let Launch::Open(t) = launch else {
            panic!("expected Open")
        };
        assert!(t.file.is_none());
        assert_eq!(t.root, fs::canonicalize(dir.path()).unwrap());
    }

    #[test]
    fn file_opens_parent_and_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.rs");
        fs::write(&file, "fn main() {}").unwrap();
        let Launch::Open(t) = resolve_launch(Some(&file)) else {
            panic!("expected Open")
        };
        assert_eq!(t.root, fs::canonicalize(dir.path()).unwrap());
        assert_eq!(t.file, Some(fs::canonicalize(&file).unwrap()));
    }

    #[test]
    fn missing_path_returns_to_picker_with_message() {
        let launch = resolve_launch(Some(Path::new("/definitely/not/a/real/path")));
        match launch {
            Launch::Picker { message: Some(m) } => assert!(m.contains("does not exist")),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tilde_expands_to_home() {
        if let Some(home) = dirs::home_dir() {
            assert_eq!(expand_tilde("~"), home);
            assert_eq!(expand_tilde("~/code"), home.join("code"));
        }
        assert_eq!(
            expand_tilde("relative/path"),
            PathBuf::from("relative/path")
        );
        assert_eq!(expand_tilde("~other"), PathBuf::from("~other"));
    }

    #[test]
    fn display_path_abbreviates_home() {
        if let Some(home) = dirs::home_dir() {
            assert_eq!(display_path(&home), "~");
            assert_eq!(display_path(&home.join("a/b")), "~/a/b");
        }
    }
}
