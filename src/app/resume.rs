//! Episodes started and not finished, and how to play them again.

use super::{App, Effects, Load, Msg};
use crate::library::{LOCAL, LocalAnime};
use crate::progress::EpisodeKey;
use crate::sources::AnimeResult;
use crate::tmdb::{Id, Title};
use std::collections::HashMap;
use std::path::PathBuf;

const SHOWN: usize = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Resume {
    pub key: EpisodeKey,
    pub title: String,
    /// Name of the anime; empty for a loose video.
    pub name: String,
    /// In seconds.
    pub position: f64,
    pub duration: f64,
    target: Target,
}

#[derive(Debug, Clone, PartialEq)]
enum Target {
    File(PathBuf),
    /// Streamed: its address has to be asked again.
    Source(AnimeResult),
}

/// One line of the home tab.
#[derive(Debug)]
pub enum HomeItem<'a> {
    Resume(&'a Resume),
    Recent(&'a LocalAnime),
    Trend(&'a Title),
}

#[derive(PartialEq)]
enum HomeId {
    Resume(EpisodeKey),
    Recent(String),
    Trend(Id),
}

impl HomeItem<'_> {
    fn id(&self) -> HomeId {
        match self {
            HomeItem::Resume(resume) => HomeId::Resume(resume.key.clone()),
            HomeItem::Recent(anime) => HomeId::Recent(anime.name.clone()),
            HomeItem::Trend(title) => HomeId::Trend(title.id),
        }
    }
}

impl App {
    pub fn home_items(&self) -> impl Iterator<Item = HomeItem<'_>> {
        let resumes = self.resumes.iter().map(HomeItem::Resume);
        let recent = self.recent().into_iter().map(HomeItem::Recent);
        resumes
            .chain(recent)
            .chain(self.trends().iter().map(HomeItem::Trend))
    }

    /// Change what the home tab lists. The selection stays on the same line,
    /// except at the top: a new first line is worth being selected.
    pub(super) fn keep_home(&mut self, change: impl FnOnce(&mut Self)) {
        let selected = self.home_items().nth(self.home_selected).map(|i| i.id());
        change(self);
        self.resumes = self.find_resumes();
        if self.home_selected == 0 {
            return;
        }
        let same = |item: HomeItem| Some(item.id()) == selected;
        let last = self.home_items().count().saturating_sub(1);
        let index = self.home_items().position(same);
        self.home_selected = index.unwrap_or(self.home_selected.min(last));
    }

    fn find_resumes(&self) -> Vec<Resume> {
        let started = self.progress.started();
        if started.is_empty() {
            return vec![];
        }
        let mut files: HashMap<EpisodeKey, Vec<(&LocalAnime, &str, &PathBuf)>> = HashMap::new();
        for anime in &self.library.animes {
            for season in &anime.seasons {
                let (id, season_id) = self.links.ids(&anime.name, &season.folder);
                for episode in &season.episodes {
                    let key = EpisodeKey {
                        anime: id.clone(),
                        season: season_id.clone(),
                        number: episode.number,
                    };
                    let file = (anime, episode.lang.as_str(), &episode.path);
                    files.entry(key).or_default().push(file);
                }
            }
        }
        let mut resumes = vec![];
        for (key, entry) in started {
            let lang = self.links.langs.get(&key.anime);
            let lang = lang.unwrap_or(&self.settings.language);
            let loose = |path: &&PathBuf| Self::loose_key(path) == *key;
            let file = files.get(key).and_then(|files| {
                let stem =
                    |path: &PathBuf| path.file_stem().map(|s| s.to_string_lossy().into_owned());
                let watched = |path| stem(path).as_ref() == Some(&entry.title);
                let wanted = files.iter().find(|(_, l, _)| l == lang);
                let wanted = wanted.or_else(|| files.iter().find(|(.., path)| watched(path)));
                // It was streamed: a file in another language is not the same.
                let streamed = !entry.title.is_empty() && !key.anime.starts_with(LOCAL);
                wanted.or(files.first().filter(|_| !streamed))
            });
            let (name, title, target) = if let Some((anime, _, path)) = file {
                let title = path.file_stem().unwrap_or_default().to_string_lossy();
                let target = Target::File(path.to_path_buf());
                (anime.name.clone(), title.into_owned(), target)
            } else if let Some(path) = self.library.loose.iter().find(loose) {
                let title = path.file_name().unwrap_or_default().to_string_lossy();
                (
                    String::new(),
                    title.into_owned(),
                    Target::File(path.clone()),
                )
            } else {
                // Deleted from the disk, or never there.
                let folder = || self.links.folder_of(&key.anime).unwrap_or_default();
                let name = match entry.name.as_str() {
                    "" => folder().to_string(),
                    name => name.to_string(),
                };
                if name.is_empty() || key.anime.starts_with(LOCAL) || key.number == 0 {
                    continue;
                }
                let title = match entry.title.as_str() {
                    "" => format!("{name} E{:02}", key.number),
                    title => title.to_string(),
                };
                let source = AnimeResult {
                    name: name.clone(),
                    slug: key.anime.clone(),
                };
                (name, title, Target::Source(source))
            };
            resumes.push(Resume {
                key: key.clone(),
                title,
                name,
                position: entry.position,
                duration: entry.duration,
                target,
            });
            if resumes.len() == SHOWN {
                break;
            }
        }
        resumes
    }

    pub(super) fn resume(&mut self, index: usize) -> Effects {
        let Some(resume) = self.resumes.get(index).cloned() else {
            self.inform("Rien à reprendre : aucun épisode commencé");
            return vec![];
        };
        match resume.target {
            Target::File(path) => self.play_file(&path, resume.key, resume.name),
            Target::Source(_) if self.scanning && self.library.is_empty() => {
                self.inform("Lecture de tes dossiers, puis l'épisode démarre…");
                self.start = Start::Episode(resume.key);
                vec![]
            }
            Target::Source(anime) => {
                self.autoplay = Some(resume.key);
                let mut effects = self.open_on_source(anime, None, false);
                effects.extend(self.continue_autoplay());
                effects
            }
        }
    }

    /// The user is doing something else: nothing must start by surprise.
    pub(super) fn forget_play(&mut self) {
        self.autoplay = None;
        self.start = Start::Home;
    }

    /// Season to show first for the open anime.
    pub(super) fn autoplay_season(&self, slug: &str) -> Option<usize> {
        let key = self.autoplay.as_ref().filter(|key| key.anime == slug)?;
        let (_, detail) = self.detail.as_ref()?;
        detail.season_index(&key.season)
    }

    /// Play the expected episode if it is known at last.
    pub(super) fn continue_autoplay(&mut self) -> Effects {
        let Some(key) = self.autoplay.clone() else {
            return vec![];
        };
        let Some(detail) = self.detail() else {
            return vec![];
        };
        if detail.remote == Load::Loading {
            return vec![];
        }
        let season = detail.seasons.get(detail.season);
        let id = season.and_then(|s| Some(&s.info.as_ref()?.id));
        if detail.remote == Load::Ready(()) && id != Some(&key.season) {
            self.autoplay = None;
            self.inform("Cette saison n'est plus sur la source");
            return vec![];
        }
        let failed = matches!(detail.remote, Load::Failed(_));
        match season.map(|s| (s.probe.clone(), s.lang.is_some(), s.current_episodes())) {
            Some((Load::Ready(()), true, Some(Load::Ready(_)))) => {}
            // The cause, or the choice of a language, is on screen.
            Some((Load::Ready(()), false, _)) | Some((_, _, Some(Load::Failed(_)))) => {
                self.autoplay = None;
                return vec![];
            }
            _ => {
                if failed {
                    self.autoplay = None;
                }
                return vec![];
            }
        }
        let index = self
            .rows(detail)
            .iter()
            .position(|r| r.number == key.number);
        self.autoplay = None;
        let Some(index) = index else {
            self.inform("Cet épisode n'est plus sur la source");
            return vec![];
        };
        if let Some(detail) = self.detail_mut() {
            detail.episode = index;
        }
        self.play_selected(index)
    }
}

/// What to do once the app is open.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Start {
    #[default]
    Home,
    Search(String),
    Continue,
    /// Asked before the folders were read: it may be on the disk.
    Episode(EpisodeKey),
}

impl Msg {
    /// Does it come from the user?
    pub fn is_input(&self) -> bool {
        matches!(
            self,
            Msg::Key(_) | Msg::Click(_) | Msg::Scroll { .. } | Msg::Resized
        )
    }
}
