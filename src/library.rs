//! Videos already on disk, and their link with the source.

use crate::naming::{folder_number, normalize_title, parse_stem, season_id};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq)]
pub struct LocalEpisode {
    pub number: u32,
    pub lang: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalSeason {
    pub folder: String,
    pub episodes: Vec<LocalEpisode>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LocalAnime {
    pub name: String,
    pub seasons: Vec<LocalSeason>,
    /// Date of the most recent file.
    pub added: SystemTime,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Library {
    /// Sorted by name.
    pub animes: Vec<LocalAnime>,
    /// Videos that do not follow the app's layout.
    pub loose: Vec<PathBuf>,
}

const VIDEO_EXTENSIONS: &[&str] = &["mkv", "mp4", "webm", "avi", "mov"];
const MAX_DEPTH: usize = 8;

pub fn scan(dirs: &[PathBuf]) -> Library {
    let mut library = Library::default();
    let mut known = HashSet::new();
    let mut others = Vec::new();
    // Normalized title -> position: searching the list for each file would
    // take seconds in a large library.
    let mut positions = HashMap::new();
    for root in dirs {
        let mut files = Vec::new();
        find_videos(root, 0, &mut files);
        for path in files {
            let identity = path.canonicalize().unwrap_or_else(|_| path.clone());
            if known.contains(&identity) {
                continue;
            }
            if library.add_episode(root, &path, &mut positions) {
                known.insert(identity);
            } else {
                others.push((identity, path));
            }
        }
    }
    // Only now: another folder may have recognised the same file.
    for (identity, path) in others {
        if known.insert(identity) {
            library.loose.push(path);
        }
    }

    let sort_name = |path: &PathBuf| path.file_name().map(|n| n.to_string_lossy().to_lowercase());
    library.loose.sort_by_cached_key(sort_name);
    library
        .animes
        .sort_by_cached_key(|anime| normalize_title(&anime.name));
    for anime in &mut library.animes {
        // S1, S2... S10, then the named groups.
        anime.seasons.sort_by_cached_key(|s| {
            (
                folder_number(&s.folder).unwrap_or(u32::MAX),
                s.folder.clone(),
            )
        });
        for season in &mut anime.seasons {
            season
                .episodes
                .sort_by(|a, b| (a.number, &a.lang).cmp(&(b.number, &b.lang)));
        }
    }
    library
}

/// Linked folders are not followed, so that a loop cannot trap the scan.
fn find_videos(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if depth < MAX_DEPTH {
                find_videos(&path, depth + 1, found);
            }
        } else if is_video(&path) && path.is_file() {
            found.push(path);
        }
    }
}

fn is_video(path: &Path) -> bool {
    let known = path
        .extension()
        .is_some_and(|e| VIDEO_EXTENSIONS.contains(&e.to_string_lossy().to_lowercase().as_str()));
    // `yt-dlp` working files: `name.f137.mp4`, `name.temp.mp4`.
    let partial = path
        .file_stem()
        .map(Path::new)
        .and_then(Path::extension)
        .is_some_and(|e| {
            let e = e.to_string_lossy();
            e == "temp"
                || e.strip_prefix('f')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        });
    known && !partial
}

impl Library {
    /// Add a file laid out as `Name/S1/Name S1E02.ext`; `false` if it is not.
    fn add_episode(
        &mut self,
        root: &Path,
        path: &Path,
        positions: &mut HashMap<String, usize>,
    ) -> bool {
        let Ok(relative) = path.strip_prefix(root) else {
            return false;
        };
        let parts: Vec<_> = relative.iter().map(|p| p.to_string_lossy()).collect();
        let [name, folder, _] = parts.as_slice() else {
            return false;
        };
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let Some((number, lang)) = parse_stem(name, folder, &stem) else {
            return false;
        };

        let modified = path
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let index = *positions.entry(normalize_title(name)).or_insert_with(|| {
            self.animes.push(LocalAnime {
                name: name.to_string(),
                seasons: Vec::new(),
                added: modified,
            });
            self.animes.len() - 1
        });
        let anime = &mut self.animes[index];
        anime.added = anime.added.max(modified);

        let episode = LocalEpisode {
            number,
            lang,
            path: path.into(),
        };
        match anime.seasons.iter_mut().find(|s| s.folder == *folder) {
            Some(season) => season.episodes.push(episode),
            None => anime.seasons.push(LocalSeason {
                folder: folder.to_string(),
                episodes: vec![episode],
            }),
        }
        true
    }

    pub fn is_empty(&self) -> bool {
        self.animes.is_empty() && self.loose.is_empty()
    }

    pub fn find(&self, title: &str) -> Option<&LocalAnime> {
        let same_name = |anime: &&LocalAnime| anime.name == title;
        // Nearly always the exact name of a folder.
        self.animes.iter().find(same_name).or_else(|| {
            let title = normalize_title(title);
            let same = |anime: &&LocalAnime| normalize_title(&anime.name) == title;
            self.animes.iter().find(same)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Link {
    slug: String,
    /// Name of the folder, which its normalized title cannot give back.
    #[serde(default)]
    folder: String,
    /// Season folder -> season id on the source.
    seasons: HashMap<String, String>,
}

/// Which local folder matches which anime on the source, and the language
/// last chosen for each anime.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Links {
    animes: HashMap<String, Link>,
    pub langs: HashMap<String, String>,
}

/// Start of the ids made from folder names, for lack of a link.
pub const LOCAL: &str = "local:";

fn unlinked_season(folder: &str) -> String {
    season_id(folder).unwrap_or_else(|| format!("{LOCAL}{}", normalize_title(folder)))
}

/// (anime id, season id)
pub type Ids = (String, String);

impl Links {
    /// Identity of a season, used to store what has been watched.
    pub fn ids(&self, anime: &str, season_folder: &str) -> Ids {
        let name = normalize_title(anime);
        let link = self.animes.get(&name);
        let season = link
            .and_then(|link| link.seasons.get(season_folder).cloned())
            .unwrap_or_else(|| unlinked_season(season_folder));
        let anime = link.map_or_else(|| format!("{LOCAL}{name}"), |link| link.slug.clone());
        (anime, season)
    }

    /// New identity of a season stored before its folder was linked.
    pub fn moved(&self, anime: &str, season: &str) -> Option<Ids> {
        let local = anime.strip_prefix(LOCAL);
        let link = match local {
            Some(name) => self.animes.get(name)?,
            None => self.animes.values().find(|link| link.slug == anime)?,
        };
        // On the source, only an id made from a folder can be outdated.
        let id = link
            .seasons
            .iter()
            .filter(|_| local.is_some() || season.starts_with(LOCAL))
            .find(|(folder, _)| unlinked_season(folder) == season)
            .map_or(season, |(_, id)| id);
        ((link.slug.as_str(), id) != (anime, season)).then(|| (link.slug.clone(), id.into()))
    }

    pub fn slug(&self, anime: &str) -> Option<&str> {
        self.animes
            .get(&normalize_title(anime))
            .map(|link| link.slug.as_str())
    }

    /// Name of the folder linked to this anime.
    pub fn folder_of(&self, slug: &str) -> Option<&str> {
        let (name, link) = self.animes.iter().find(|(_, link)| link.slug == slug)?;
        Some(if link.folder.is_empty() {
            name
        } else {
            &link.folder
        })
    }

    /// Link a folder to the source.
    pub fn link(&mut self, anime: &str, slug: &str, seasons: &[(String, String)]) {
        let link = self
            .animes
            .entry(normalize_title(anime))
            .or_insert_with(|| Link {
                slug: String::new(),
                folder: String::new(),
                seasons: HashMap::new(),
            });
        link.slug = slug.into();
        link.folder = anime.into();
        link.seasons.extend(seasons.iter().cloned());
    }

    /// Add what another window has saved. Our own choices win.
    pub fn merge(&mut self, saved: Links) {
        for (name, link) in saved.animes {
            match self.animes.get_mut(&name) {
                Some(mine) if mine.slug == link.slug => {
                    for (folder, id) in link.seasons {
                        mine.seasons.entry(folder).or_insert(id);
                    }
                }
                Some(_) => {}
                None => {
                    self.animes.insert(name, link);
                }
            }
        }
        for (slug, lang) in saved.langs {
            self.langs.entry(slug).or_insert(lang);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    #[test]
    fn the_layout_written_by_the_app_is_recognised() {
        let dir = TestDir::new();
        for f in [
            "Naruto/S10/Naruto S10E01.mkv",
            "Naruto/S2/Naruto S2E02.mp4",
            "Naruto/S2/Naruto S2E01 VF.MP4",
            "Naruto/S2/Naruto S2E03.mp4.part",
            "Naruto/Films/Naruto Films E01.mkv",
            "Naruto/S2/notes.txt",
            "Vacances.mp4",
            "Naruto/S2/bonus.mkv",
            "Naruto/S2/Naruto S2E04.f137.mp4",
            "A/B/C/profond.mkv",
        ] {
            dir.file(f);
        }
        let library = scan(&[dir.path().into()]);
        assert_eq!(library.animes.len(), 1);
        let naruto = &library.animes[0];
        let folders: Vec<_> = naruto.seasons.iter().map(|s| s.folder.as_str()).collect();
        assert_eq!(folders, ["S2", "S10", "Films"]);
        let s2: Vec<_> = naruto.seasons[0]
            .episodes
            .iter()
            .map(|e| (e.number, e.lang.as_str()))
            .collect();
        assert_eq!(s2, [(1, "vf"), (2, "vostfr")]);
        let loose: Vec<_> = library
            .loose
            .iter()
            .map(|p| p.file_name().unwrap().to_str().unwrap())
            .collect();
        assert_eq!(loose, ["bonus.mkv", "profond.mkv", "Vacances.mp4"]);
    }

    #[cfg(unix)]
    #[test]
    fn same_title_in_two_folders_is_one_anime() {
        let (a, b) = (TestDir::new(), TestDir::new());
        a.file("Re-Zero/S1/Re-Zero S1E01.mkv");
        b.file("Re:Zero/S1/Re:Zero S1E02.mkv");
        let library = scan(&[a.path().into(), b.path().into()]);
        assert_eq!(library.animes.len(), 1);
        assert_eq!(library.animes[0].seasons[0].episodes.len(), 2);
    }

    #[test]
    fn overlapping_folders_do_not_duplicate_videos() {
        let dir = TestDir::new();
        dir.file("Naruto/S1/Naruto S1E01.mkv");
        dir.file("x.mkv");
        let library = scan(&[dir.path().into(), dir.path().into()]);
        assert_eq!(library.animes[0].seasons[0].episodes.len(), 1);
        assert_eq!(library.loose.len(), 1);
    }

    #[test]
    fn a_folder_can_be_added_after_its_parent() {
        let dir = TestDir::new();
        dir.file("anime/Naruto/S1/Naruto S1E01.mkv");
        dir.file("x.mkv");
        let library = scan(&[dir.path().into(), dir.path().join("anime")]);
        assert_eq!((library.animes.len(), library.loose.len()), (1, 1));
    }

    #[test]
    fn a_missing_folder_is_ignored() {
        assert_eq!(scan(&["/nulle/part".into()]), Library::default());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loops_do_not_hang() {
        let dir = TestDir::new();
        dir.file("a/x.mkv");
        std::os::unix::fs::symlink(dir.path(), dir.path().join("a/loop")).unwrap();
        assert_eq!(scan(&[dir.path().into()]).loose.len(), 1);
    }

    #[test]
    fn linking_a_folder_gives_new_identities() {
        let mut links = Links::default();
        assert_eq!(
            links.ids("Naruto", "S1"),
            ("local:naruto".into(), "saison1".into())
        );
        assert_eq!(
            links.ids("Naruto", "Films"),
            ("local:naruto".into(), "local:films".into())
        );
        let seasons = [
            ("S1".to_string(), "saison1".to_string()),
            ("Films".into(), "film".into()),
        ];
        links.link("Naruto", "naruto", &seasons);
        assert_eq!(
            links.moved("local:naruto", "local:films"),
            Some(("naruto".into(), "film".into()))
        );
        assert_eq!(
            links.moved("local:naruto", "saison3"),
            Some(("naruto".into(), "saison3".into()))
        );
        assert_eq!(
            links.ids("naruto", "Films"),
            ("naruto".into(), "film".into())
        );
        assert_eq!(links.slug("Naruto"), Some("naruto"));
        assert_eq!(links.moved("naruto", "film"), None);
        assert_eq!(links.moved("local:bleach", "saison1"), None);
    }
}
