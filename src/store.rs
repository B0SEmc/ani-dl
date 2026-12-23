//! JSON files written atomically; unreadable ones are set aside, never lost.

use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::fs;
use std::path::{Path, PathBuf};

/// Load a file, or the default value. The message is meant for the user.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> (T, Option<String>) {
    let problem = match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(value) => return (value, None),
            Err(e) => e.to_string(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (T::default(), None),
        Err(e) => e.to_string(),
    };
    let kept = set_aside(path);
    let name = |path: &Path| path.file_name().unwrap_or_default().display().to_string();
    let outcome = match fs::rename(path, &kept) {
        Ok(()) => format!("mis de côté sous {}", name(&kept)),
        Err(e) => format!("impossible de le mettre de côté ({e})"),
    };
    let message = format!(
        "{} est illisible : {outcome}\nCause : {problem}\nFichier : {}",
        name(path),
        path.display()
    );
    (T::default(), Some(message))
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

/// Write next to the target then rename, so a crash never leaves half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = with_suffix(path, &format!(".{}.tmp", std::process::id()));
        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, path)
    };
    write().with_context(|| format!("Écriture de {} impossible", path.display()))
}

fn set_aside(path: &Path) -> PathBuf {
    (1..)
        .map(|n| match n {
            1 => with_suffix(path, ".corrompu"),
            n => with_suffix(path, &format!(".corrompu{n}")),
        })
        .find(|candidate| !candidate.exists())
        .expect("unbounded range")
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn values_are_read_back() {
        let dir = TestDir::new();
        let path = dir.path().join("deep/x.json");
        save(&path, &vec![1, 2]).unwrap();
        save(&path, &vec![3]).unwrap();
        let (value, warning) = load::<Vec<i32>>(&path);
        assert_eq!((value, warning), (vec![3], None));
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }

    #[test]
    fn missing_file_is_not_a_problem() {
        let dir = TestDir::new();
        let (value, warning) = load::<Vec<i32>>(&dir.path().join("x.json"));
        assert_eq!((value, warning), (vec![], None));
    }

    #[test]
    fn corrupt_file_is_kept_aside_every_time() {
        let dir = TestDir::new();
        let path = dir.path().join("x.json");
        for content in ["{oops", "{again"] {
            std::fs::write(&path, content).unwrap();
            let (value, warning) = load::<Vec<i32>>(&path);
            assert_eq!(value, Vec::<i32>::new());
            let warning = warning.unwrap();
            // The details come after a short summary.
            let (summary, details) = warning.split_once('\n').unwrap();
            assert!(summary.starts_with("x.json est illisible : mis de côté sous x.json.corrompu"));
            assert!(!summary.contains('/') && details.contains(path.to_str().unwrap()));
            assert!(!path.exists());
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
