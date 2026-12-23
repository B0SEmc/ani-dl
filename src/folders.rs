//! Folders of the disk, for the window adding one to the library.

use std::io::ErrorKind;
use std::path::Path;

/// Names of the folders in this one, sorted.
pub fn list(dir: &Path) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| reason(&e))?;
    let folders = entries.flatten().filter(|entry| match entry.file_type() {
        Ok(kind) if kind.is_symlink() => entry.path().is_dir(),
        kind => kind.is_ok_and(|kind| kind.is_dir()),
    });
    let mut names: Vec<_> = folders
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    Ok(names)
}

pub fn create(dir: &Path) -> Result<(), String> {
    std::fs::create_dir(dir).map_err(|e| reason(&e))
}

fn reason(error: &std::io::Error) -> String {
    match error.kind() {
        ErrorKind::NotFound => "Ce dossier n'existe pas ou plus".into(),
        ErrorKind::PermissionDenied => "Accès refusé par le système".into(),
        ErrorKind::AlreadyExists => "Ce nom est déjà pris ici".into(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn only_folders_are_listed() {
        let dir = TestDir::new();
        for name in ["b", "A", ".cache"] {
            create(&dir.path().join(name)).unwrap();
        }
        std::fs::write(dir.path().join("video.mkv"), "").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("b"), dir.path().join("lien")).unwrap();
        let names = list(dir.path()).unwrap();
        assert_eq!(names[..3], [".cache", "A", "b"]);
        assert_eq!(names.len(), if cfg!(unix) { 4 } else { 3 });
    }

    #[test]
    fn nothing_is_replaced_and_failures_are_explained() {
        let dir = TestDir::new();
        let video = dir.path().join("video");
        std::fs::write(&video, "x").unwrap();
        assert!(create(&video).unwrap_err().contains("déjà pris"));
        assert_eq!(std::fs::read(&video).unwrap(), b"x");
        assert!(list(&dir.path().join("absent")).is_err());
        assert!(create(&dir.path().join("absent/x")).is_err());
    }
}
