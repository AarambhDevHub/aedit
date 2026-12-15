//! User settings and the list of recently opened folders.
//!
//! Both live in small TOML files. Setting `AEDIT_HOME` moves them somewhere
//! else, which is handy for demos and tests.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::theme::ThemeName;

const MAX_RECENT: usize = 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeName,
    pub tab_width: usize,
    pub show_hidden: bool,
    pub sidebar_width: u16,
    pub terminal_height: u16,
    /// Extra key bindings: `"ctrl+shift+f" = "find"` (command ids come from the palette).
    pub keys: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: ThemeName::Dark,
            tab_width: 4,
            show_hidden: false,
            sidebar_width: 30,
            terminal_height: 12,
            keys: BTreeMap::new(),
        }
    }
}

impl Config {
    /// A missing file means defaults; a broken file is an error the caller can show.
    pub fn load_from(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => {
                let mut cfg: Config = toml::from_str(&text)
                    .with_context(|| format!("invalid config file {}", path.display()))?;
                cfg.tab_width = cfg.tab_width.clamp(1, 16);
                cfg.sidebar_width = cfg.sidebar_width.clamp(15, 80);
                cfg.terminal_height = cfg.terminal_height.clamp(4, 60);
                Ok(cfg)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        write_toml(path, self)
    }
}

/// Most recently used folders, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recent {
    pub folders: Vec<PathBuf>,
}

impl Recent {
    pub fn load_from(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        write_toml(path, self)
    }

    /// Move `folder` to the front, dropping duplicates and anything past the limit.
    pub fn push(&mut self, folder: &Path) {
        self.folders.retain(|f| f != folder);
        self.folders.insert(0, folder.to_path_buf());
        self.folders.truncate(MAX_RECENT);
    }

    /// Forget folders that no longer exist.
    pub fn prune_missing(&mut self) {
        self.folders.retain(|f| f.is_dir());
    }
}

/// Where the files live.
#[derive(Clone, Debug)]
pub struct Paths {
    pub config: PathBuf,
    pub recent: PathBuf,
    pub log_dir: PathBuf,
}

impl Paths {
    pub fn discover() -> Self {
        if let Some(home) = std::env::var_os("AEDIT_HOME") {
            return Self::under(Path::new(&home));
        }
        let config_dir = dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("aedit");
        let data_dir = dirs::data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("aedit");
        Self {
            config: config_dir.join("config.toml"),
            recent: data_dir.join("recent.toml"),
            log_dir: data_dir,
        }
    }

    pub fn under(dir: &Path) -> Self {
        Self {
            config: dir.join("config.toml"),
            recent: dir.join("recent.toml"),
            log_dir: dir.to_path_buf(),
        }
    }
}

fn write_toml<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, toml::to_string_pretty(value)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::load_from(&dir.path().join("nope.toml")).unwrap();
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn partial_config_fills_in_defaults_and_clamps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "theme = \"light\"\ntab_width = 99\n[keys]\n\"ctrl+k\" = \"find\"\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path).unwrap();
        assert_eq!(cfg.theme, ThemeName::Light);
        assert_eq!(cfg.tab_width, 16);
        assert_eq!(cfg.sidebar_width, 30);
        assert_eq!(cfg.keys.get("ctrl+k").map(String::as_str), Some("find"));
    }

    #[test]
    fn broken_config_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "theme = [").unwrap();
        assert!(Config::load_from(&path).is_err());
    }

    #[test]
    fn config_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b/config.toml");
        let cfg = Config {
            show_hidden: true,
            ..Config::default()
        };
        cfg.save_to(&path).unwrap();
        assert_eq!(Config::load_from(&path).unwrap(), cfg);
    }

    #[test]
    fn recent_keeps_newest_first_without_duplicates() {
        let mut r = Recent::default();
        r.push(Path::new("/a"));
        r.push(Path::new("/b"));
        r.push(Path::new("/a"));
        assert_eq!(r.folders, vec![PathBuf::from("/a"), PathBuf::from("/b")]);
        for i in 0..20 {
            r.push(Path::new(&format!("/x{i}")));
        }
        assert_eq!(r.folders.len(), MAX_RECENT);
        assert_eq!(r.folders[0], PathBuf::from("/x19"));
    }

    #[test]
    fn recent_round_trips_and_prunes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recent.toml");
        let mut r = Recent::default();
        r.push(dir.path());
        r.push(Path::new("/definitely/not/here"));
        r.save_to(&path).unwrap();
        let mut loaded = Recent::load_from(&path);
        assert_eq!(loaded, r);
        loaded.prune_missing();
        assert_eq!(loaded.folders, vec![dir.path().to_path_buf()]);
    }
}
