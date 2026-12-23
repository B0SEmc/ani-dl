//! User settings (`config.toml`) and the folders the app uses.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub download_dir: PathBuf,
    /// Extra folders shown in the library.
    pub library_dirs: Vec<PathBuf>,
    pub language: String,
    pub country: String,
    pub images: String,
    /// `auto`, `nerd` or `simple`.
    pub icons: String,
    pub animations: bool,
    pub mouse: bool,
    pub parallel_downloads: usize,
}

impl Default for Settings {
    fn default() -> Self {
        let videos = dirs::video_dir()
            .or_else(|| dirs::home_dir().map(|home| home.join("Videos")))
            .unwrap_or_default();
        Self {
            download_dir: videos.join("ani-dl"),
            library_dirs: Vec::new(),
            language: "vostfr".into(),
            country: "FR".into(),
            images: "auto".into(),
            icons: "auto".into(),
            animations: true,
            mouse: true,
            parallel_downloads: 3,
        }
    }
}

impl Settings {
    /// `None` when the file does not exist yet (first launch).
    pub fn load(path: &Path) -> Result<Option<Self>> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(e).with_context(|| format!("Lecture de {} impossible", path.display()));
            }
        };
        let mut settings: Self = toml::from_str(&text)
            .with_context(|| format!("Réglages invalides dans {}", path.display()))?;
        settings.parallel_downloads = settings.parallel_downloads.clamp(1, 6);
        settings.language = settings.language.to_lowercase();
        for dir in std::iter::once(&mut settings.download_dir).chain(&mut settings.library_dirs) {
            if let Some(text) = dir.to_str() {
                *dir = expand_home(text);
            }
        }
        Ok(Some(settings))
    }

    /// Carry over what changed from `before` to `after`: the rest may have
    /// been edited by hand, or by another window.
    pub fn follow(&mut self, before: &Self, after: &Self) {
        fn copy<T: PartialEq + Clone>(mine: &mut T, before: &T, after: &T) {
            if before != after {
                *mine = after.clone();
            }
        }
        copy(
            &mut self.download_dir,
            &before.download_dir,
            &after.download_dir,
        );
        copy(&mut self.language, &before.language, &after.language);
        copy(&mut self.country, &before.country, &after.country);
        copy(&mut self.images, &before.images, &after.images);
        copy(&mut self.icons, &before.icons, &after.icons);
        copy(&mut self.animations, &before.animations, &after.animations);
        copy(&mut self.mouse, &before.mouse, &after.mouse);
        copy(
            &mut self.parallel_downloads,
            &before.parallel_downloads,
            &after.parallel_downloads,
        );
        let removed =
            |dir: &PathBuf| before.library_dirs.contains(dir) && !after.library_dirs.contains(dir);
        self.library_dirs.retain(|dir| !removed(dir));
        for dir in &after.library_dirs {
            if !before.library_dirs.contains(dir) && !self.library_dirs.contains(dir) {
                self.library_dirs.push(dir.clone());
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        crate::store::write_atomic(path, toml::to_string_pretty(self)?.as_bytes())
    }
    /// Download folder first, then the library folders, without duplicates.
    pub fn all_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.download_dir.clone()];
        for dir in &self.library_dirs {
            if !dirs.contains(dir) {
                dirs.push(dir.clone());
            }
        }
        dirs
    }
}

/// Read a folder typed by the user: `~` is their home folder.
pub fn expand_home(input: &str) -> PathBuf {
    let input = input.trim();
    match (input.strip_prefix('~'), dirs::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => input.into(),
    }
}

/// `~/.config/ani-dl`, or the system's configuration folder on Windows.
pub fn config_dir() -> PathBuf {
    let base = if cfg!(windows) {
        dirs::config_dir()
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| dirs::home_dir().map(|home| home.join(".config")))
    };
    base.unwrap_or_default().join("ani-dl")
}

/// Watch history, downloads and links with the source.
pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(config_dir).join("ani-dl")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn missing_file_means_first_launch() {
        let dir = TestDir::new();
        assert_eq!(
            Settings::load(&dir.path().join("config.toml")).unwrap(),
            None
        );
    }

    #[test]
    fn saved_settings_are_read_back() {
        let dir = TestDir::new();
        let path = dir.path().join("sub/config.toml");
        let settings = Settings {
            library_dirs: vec!["/tmp/x".into()],
            ..Default::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), Some(settings));
    }

    #[test]
    fn partial_file_keeps_defaults_and_bounds_parallel_downloads() {
        let dir = TestDir::new();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "parallel_downloads = 99").unwrap();
        let settings = Settings::load(&path).unwrap().unwrap();
        assert_eq!(settings.parallel_downloads, 6);
        assert_eq!(settings.language, "vostfr");
        assert_eq!(settings.country, "FR");
        std::fs::write(&path, "parallel_downloads = 0").unwrap();
        assert_eq!(
            Settings::load(&path).unwrap().unwrap().parallel_downloads,
            1
        );
        assert_eq!(Settings::default().parallel_downloads, 3);
    }

    #[test]
    fn the_home_folder_can_be_written_as_a_tilde() {
        let dir = TestDir::new();
        let path = dir.path().join("config.toml");
        let text = "download_dir = \"~/a\"\nlibrary_dirs = [\"~/b\", \"/c\"]";
        std::fs::write(&path, text).unwrap();
        let home = dirs::home_dir().unwrap();
        let settings = Settings::load(&path).unwrap().unwrap();
        assert_eq!(
            settings.all_dirs(),
            [home.join("a"), home.join("b"), "/c".into()]
        );
    }

    #[test]
    fn invalid_file_is_reported_and_left_alone() {
        let dir = TestDir::new();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "language = [").unwrap();
        assert!(Settings::load(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "language = [");
    }

    #[test]
    fn folders_are_listed_once() {
        let settings = Settings {
            download_dir: "/a".into(),
            library_dirs: vec!["/b".into(), "/a".into(), "/b".into()],
            ..Default::default()
        };
        assert_eq!(settings.all_dirs(), [PathBuf::from("/a"), "/b".into()]);
    }

    #[test]
    fn only_what_changed_is_carried_over() {
        let before = Settings {
            library_dirs: vec!["/a".into(), "/b".into()],
            ..Default::default()
        };
        let after = Settings {
            library_dirs: vec!["/b".into(), "/c".into()],
            language: "vf".into(),
            ..before.clone()
        };
        // Meanwhile, the file was edited by hand.
        let mut file = Settings {
            library_dirs: vec!["/a".into(), "/b".into(), "/main".into()],
            country: "BE".into(),
            ..before.clone()
        };
        file.follow(&before, &after);
        assert_eq!(file.language, "vf");
        assert_eq!(file.country, "BE");
        let dirs: [PathBuf; 3] = ["/b".into(), "/main".into(), "/c".into()];
        assert_eq!(file.library_dirs, dirs);
    }
}
