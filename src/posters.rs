//! Posters: downloaded once, kept on the disk, made ready for the terminal.

use crate::store::write_atomic;
use anyhow::{Context, Result, anyhow, bail};
use image::DynamicImage;
use ratatui::layout::Size;
use ratatui_image::Resize;
use ratatui_image::picker::cap_parser::QueryStdioOptions;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;
use reqwest::blocking::Client as Http;
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const BASE_URL: &str = "https://image.tmdb.org/t/p/w500";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Milliseconds left to the terminal to tell what it can show.
const QUERY_TIMEOUT: i32 = 1000;
const MAX_CACHE: u64 = 200_000_000;
const MAX_POSTER: u64 = 10_000_000;
/// Room for a poster, in cells: two thirds as wide as high.
pub const SIZE: Size = Size::new(18, 13);

/// A poster encoded for this terminal.
pub struct Poster(pub Protocol);

impl fmt::Debug for Poster {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Poster")
    }
}

pub struct Posters {
    http: Http,
    base: String,
    folder: PathBuf,
    picker: Picker,
}

impl Posters {
    pub fn new(base: &str, folder: PathBuf, picker: Picker) -> Result<Self> {
        Ok(Self {
            http: Http::builder().timeout(TIMEOUT).build()?,
            base: base.trim_end_matches('/').into(),
            folder,
            picker,
        })
    }

    /// `TMDB_IMAGE_BASE_URL` replaces the real address, for tests.
    pub fn connect(folder: PathBuf, picker: Picker) -> Result<Self> {
        let base = std::env::var("TMDB_IMAGE_BASE_URL").unwrap_or_else(|_| BASE_URL.into());
        Self::new(&base, folder, picker)
    }

    /// Poster of a title. `path` is the one given by TMDB: `/name.jpg`.
    pub fn load(&self, path: &str) -> Result<Poster> {
        let name = path.strip_prefix('/').unwrap_or_default();
        let safe = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
        if name.is_empty() || name.starts_with('.') || !name.chars().all(safe) {
            bail!("Affiche inattendue : {path}");
        }
        let file = self.folder.join(name);
        let kept = fs::read(&file)
            .ok()
            .and_then(|bytes| image::load_from_memory(&bytes).ok());
        let image = match kept {
            Some(image) => {
                // The least recently used posters are removed first.
                if let Ok(file) = File::options().write(true).open(&file) {
                    let _ = file.set_modified(SystemTime::now());
                }
                image
            }
            None => self.download(name, &file)?,
        };
        let protocol = self.picker.new_protocol(image, SIZE, Resize::Fit(None))?;
        Ok(Poster(protocol))
    }

    fn download(&self, name: &str, file: &Path) -> Result<DynamicImage> {
        let answer = self
            .http
            .get(format!("{}/{name}", self.base))
            .send()
            .and_then(|answer| answer.error_for_status())
            .map_err(|e| anyhow!(e.without_url()).context("Affiche introuvable"))?;
        let mut bytes = Vec::new();
        answer.take(MAX_POSTER).read_to_end(&mut bytes)?;
        let image = image::load_from_memory(&bytes).context("Affiche illisible")?;
        // Without a cache, the poster is still shown.
        if write_atomic(file, &bytes).is_ok() {
            prune(&self.folder, MAX_CACHE);
        }
        Ok(image)
    }
}

pub fn cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(crate::settings::data_dir)
        .join("ani-dl")
        .join("posters")
}

/// How this terminal shows images; `None` if it should not.
/// `setting` is `auto`, `blocs` or `non`.
pub fn picker(setting: &str, color: bool) -> Option<Picker> {
    let picker = match setting {
        "non" => return None,
        "blocs" => Picker::halfblocks(),
        _ => {
            let options = QueryStdioOptions {
                timeout_ms: QUERY_TIMEOUT,
                ..QueryStdioOptions::default()
            };
            Picker::from_query_stdio_with_options(options).unwrap_or_else(|_| Picker::halfblocks())
        }
    };
    // Blocks are nothing but colors.
    Some(picker).filter(|p| color || p.protocol_type() != ProtocolType::Halfblocks)
}

/// Remove the oldest files until the folder holds at most `max` bytes.
fn prune(folder: &Path, max: u64) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let data = entry.metadata().ok().filter(|data| data.is_file())?;
            Some((data.modified().ok()?, data.len(), entry.path()))
        })
        .collect();
    files.sort();
    let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
    for (_, size, path) in files {
        if total <= max {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use crate::test_server::{Response, serve};
    use std::sync::{Arc, Mutex};

    fn png() -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        let image = DynamicImage::new_rgb8(200, 300);
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    fn posters(dir: &TestDir, status: u16, body: Vec<u8>) -> (Posters, Arc<Mutex<Vec<String>>>) {
        let log = Arc::<Mutex<Vec<String>>>::default();
        let seen = log.clone();
        let base = serve(move |request| {
            assert_eq!(request.header("authorization"), None);
            seen.lock().unwrap().push(request.path);
            Response::new(status, &body)
        });
        let folder = dir.path().join("posters");
        (
            Posters::new(&base, folder, Picker::halfblocks()).unwrap(),
            log,
        )
    }

    #[test]
    fn a_poster_is_downloaded_once_and_fits_its_room() {
        let dir = TestDir::new();
        let (posters, log) = posters(&dir, 200, png());
        for _ in 0..2 {
            let size = posters.load("/a1.png").unwrap().0.size();
            assert!(size.width > 10 && size.width <= SIZE.width, "{size:?}");
            assert!(size.height > 8 && size.height <= SIZE.height, "{size:?}");
        }
        assert_eq!(log.lock().unwrap()[..], ["/a1.png"]);
    }

    #[test]
    fn a_damaged_file_is_downloaded_again() {
        let dir = TestDir::new();
        let (posters, log) = posters(&dir, 200, png());
        std::fs::write(dir.file("posters/a.png"), "abîmé").unwrap();
        posters.load("/a.png").unwrap();
        assert_eq!(log.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_failure_is_reported_and_not_kept() {
        let dir = TestDir::new();
        for (status, body) in [(404, vec![]), (200, b"<html>".to_vec())] {
            let (posters, _) = posters(&dir, status, body);
            assert!(posters.load("/a.png").is_err());
            assert!(!dir.path().join("posters/a.png").exists());
        }
    }

    #[test]
    fn a_hostile_name_never_leaves_the_folder() {
        let dir = TestDir::new();
        let (posters, log) = posters(&dir, 200, png());
        for path in [
            "/../a.png",
            "/a/b.png",
            "/..",
            "",
            "/",
            "/.a",
            "/a\\b.png",
            "/C:a.png",
        ] {
            assert!(posters.load(path).is_err(), "{path}");
        }
        assert!(log.lock().unwrap().is_empty());
    }

    #[test]
    fn images_can_be_turned_off() {
        assert!(picker("non", true).is_none());
        assert!(picker("blocs", false).is_none());
        let blocks = picker("blocs", true).unwrap();
        assert_eq!(blocks.protocol_type(), ProtocolType::Halfblocks);
    }

    #[test]
    fn the_oldest_posters_go_first() {
        let dir = TestDir::new();
        for (name, age) in [("old", 30), ("used", 10), ("new", 1)] {
            let path = dir.file(name);
            fs::write(&path, [0; 100]).unwrap();
            let date = SystemTime::now() - Duration::from_secs(age);
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(date)
                .unwrap();
        }
        prune(dir.path(), 200);
        let left = |name: &str| dir.path().join(name).exists();
        assert_eq!(["old", "used", "new"].map(left), [false, true, true]);
    }
}
