//! File operations behind the explorer: new, rename, delete.
//!
//! Names typed by the user are validated first. A name may never climb out of
//! the folder it is created in (`..`, absolute paths), because the explorer
//! must not be a way to scribble over the rest of the disk.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// Check a user-typed name. `allow_nested` permits `sub/dir/file.rs`.
pub fn validate_name(name: &str, allow_nested: bool) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Name cannot be empty".to_owned());
    }
    if name.contains('\0') {
        return Err("Name contains an invalid character".to_owned());
    }
    let nested = name.contains('/') || name.contains('\\');
    if nested && !allow_nested {
        return Err("Name cannot contain a slash".to_owned());
    }
    for component in Path::new(&name.replace('\\', "/")).components() {
        match component {
            Component::Normal(_) => {}
            _ => return Err("Name cannot contain '..', '.' or start with a slash".to_owned()),
        }
    }
    Ok(())
}

fn join(dir: &Path, name: &str) -> PathBuf {
    dir.join(name.trim().replace('\\', "/"))
}

pub fn create_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    validate_name(name, true)?;
    let path = join(dir, name);
    if path.exists() {
        return Err(format!(
            "{} already exists",
            path.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        ));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create folder: {e}"))?;
    }
    fs::File::create(&path).map_err(|e| format!("Cannot create file: {e}"))?;
    Ok(path)
}

pub fn create_folder(dir: &Path, name: &str) -> Result<PathBuf, String> {
    validate_name(name, true)?;
    let path = join(dir, name);
    if path.exists() {
        return Err("That folder already exists".to_owned());
    }
    fs::create_dir_all(&path).map_err(|e| format!("Cannot create folder: {e}"))?;
    Ok(path)
}

pub fn rename(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    validate_name(new_name, false)?;
    let parent = path.parent().ok_or("Cannot rename the root folder")?;
    let target = parent.join(new_name.trim());
    if target == path {
        return Ok(target);
    }
    if target.exists() {
        return Err("Something with that name already exists".to_owned());
    }
    fs::rename(path, &target).map_err(|e| format!("Cannot rename: {e}"))?;
    Ok(target)
}

pub fn delete(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Cannot delete: {e}"))?;
    // A symlink to a folder is removed as a link, never followed.
    let result = if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(|e| format!("Cannot delete: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_validated() {
        assert!(validate_name("main.rs", false).is_ok());
        assert!(validate_name("a/b/c.rs", true).is_ok());
        assert!(validate_name("a/b/c.rs", false).is_err());
        assert!(validate_name("", true).is_err());
        assert!(validate_name("   ", true).is_err());
        assert!(validate_name("../evil", true).is_err());
        assert!(validate_name("a/../../evil", true).is_err());
        assert!(validate_name("/etc/passwd", true).is_err());
        assert!(validate_name("./x", true).is_err());
    }

    #[test]
    fn creates_files_with_parents_and_refuses_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let p = create_file(dir.path(), "src/deep/new.rs").unwrap();
        assert!(p.is_file());
        assert!(create_file(dir.path(), "src/deep/new.rs").is_err());
        assert!(create_file(dir.path(), "../escape.txt").is_err());
        assert!(!dir.path().parent().unwrap().join("escape.txt").exists());
    }

    #[test]
    fn creates_folders() {
        let dir = tempfile::tempdir().unwrap();
        let p = create_folder(dir.path(), "a/b").unwrap();
        assert!(p.is_dir());
        assert!(create_folder(dir.path(), "a/b").is_err());
    }

    #[test]
    fn renames_within_the_same_folder() {
        let dir = tempfile::tempdir().unwrap();
        let f = create_file(dir.path(), "old.txt").unwrap();
        let g = create_file(dir.path(), "taken.txt").unwrap();
        let new = rename(&f, "new.txt").unwrap();
        assert!(new.is_file() && !f.exists());
        assert!(rename(&new, "taken.txt").is_err());
        assert!(rename(&new, "sub/x.txt").is_err());
        assert_eq!(rename(&g, "taken.txt").unwrap(), g);
    }

    #[test]
    fn deletes_files_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let f = create_file(dir.path(), "a/b/c.txt").unwrap();
        delete(&f).unwrap();
        assert!(!f.exists());
        delete(&dir.path().join("a")).unwrap();
        assert!(!dir.path().join("a").exists());
        assert!(delete(&dir.path().join("a")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn deleting_a_symlink_keeps_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = create_folder(dir.path(), "real").unwrap();
        fs::write(target.join("keep.txt"), "x").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        delete(&link).unwrap();
        assert!(target.join("keep.txt").exists());
    }
}
