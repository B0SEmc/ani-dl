//! State of the interface. `update` turns a message into state changes and
//! effects; it never touches the network, the disk or the terminal.

mod info;
mod journal;
mod panel;
pub mod picker;
mod resume;
mod tree;

pub use info::{Candidate, Info, Pick, Side};
pub use journal::{Entry, Journal};
pub use panel::{Choice, PROJECT, Panel};
pub use resume::{HomeItem, Resume, Start};

use crate::downloads::{Download, Outcome, Queue, Request, Status, Transfer};
use crate::library::{Library, Links, LocalAnime, LocalEpisode};
use crate::matching::{self, Line, SourceMatch};
use crate::naming;
use crate::posters::Poster;
use crate::process::now;
use crate::progress::{EpisodeKey, Progress, State};
use crate::settings::Settings;
use crate::sources::{AnimeResult, Episode, LangProbe, SeasonInfo, Site, Video};
use crate::tmdb::{Id, Sheet, Title, Token};
use info::Tmdb;
use picker::Picker;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
pub use tree::{Branch, Kind};
use tree::{Node, Tree};

/// Ticks (100 ms each) between the last keystroke and the search.
const SEARCH_DELAY: u8 = 3;
const PAGE: isize = 10;
const RECENT: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Search,
    Library,
    Downloads,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Home, Tab::Search, Tab::Library, Tab::Downloads];

    fn shifted(self, by: usize) -> Tab {
        Self::ALL[(self as usize + by) % Self::ALL.len()]
    }
}

#[derive(Debug)]
pub enum Msg {
    Key(KeyEvent),
    /// Every 100 ms.
    Tick,
    /// Each site answers on its own.
    Searched {
        seq: u64,
        site: Site,
        result: Result<Vec<AnimeResult>, String>,
    },
    Seasons {
        slug: String,
        result: Result<Vec<SeasonInfo>, String>,
    },
    Langs {
        slug: String,
        season: String,
        result: Result<LangProbe, String>,
    },
    Episodes {
        slug: String,
        season: String,
        lang: String,
        result: Result<Vec<Episode>, String>,
    },
    Scanned(Library),
    Position {
        key: EpisodeKey,
        position: f64,
        duration: f64,
    },
    Played(Result<(), String>),
    Transfer {
        id: u64,
        transfer: Transfer,
    },
    DownloadEnded {
        id: u64,
        outcome: Outcome,
    },
    FolderChecked {
        path: PathBuf,
        exists: bool,
    },
    FolderListed {
        path: PathBuf,
        result: Result<Vec<String>, String>,
    },
    FolderCreated {
        path: PathBuf,
        result: Result<(), String>,
    },
    Trashed(Result<(), String>),
    Titles {
        seq: u64,
        result: Result<Vec<Title>, String>,
    },
    Trends(Result<Vec<Title>, String>),
    Identified {
        key: String,
        result: Result<Option<Sheet>, String>,
    },
    Sheet {
        id: Id,
        result: Result<Sheet, String>,
    },
    Poster {
        path: String,
        result: Result<Poster, String>,
    },
    SourceFound {
        id: Id,
        result: Result<SourceMatch, String>,
    },
    Picked {
        seq: u64,
        result: Result<Vec<Candidate>, String>,
    },
    KeyChecked {
        token: Token,
        result: Result<(), String>,
    },
    Click(Hit),
    Scroll {
        down: bool,
    },
    /// Place of a click: the event loop knows what was drawn there.
    Press {
        x: u16,
        y: u16,
    },
    /// Is the terminal window in front?
    Focus(bool),
    /// Something went wrong outside of a precise zone.
    Problem(String),
    Info(String),
    /// The window changed size: nothing to do but draw again.
    Resized,
}

/// What to play.
#[derive(Debug, Clone, PartialEq)]
pub enum Media {
    File(PathBuf),
    Online(Video),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Quit,
    Search {
        seq: u64,
        query: String,
    },
    LoadSeasons(AnimeResult),
    ProbeLangs {
        anime: AnimeResult,
        season: SeasonInfo,
    },
    LoadEpisodes {
        anime: AnimeResult,
        season: String,
        lang: String,
    },
    Scan(Vec<PathBuf>),
    Play {
        media: Media,
        title: String,
        key: EpisodeKey,
        start: f64,
    },
    /// A web page or a folder.
    Open(String),
    /// Page of an anime on the source, or of one of its (season, language).
    OpenPage {
        anime: AnimeResult,
        season: Option<(String, String)>,
    },
    Trash(PathBuf),
    Download(Box<Download>),
    CancelDownload(u64),
    CheckFolder(PathBuf),
    ListFolder(PathBuf),
    CreateFolder(PathBuf),
    SaveProgress,
    SaveDownloads,
    SaveLinks,
    SaveSettings,
    UseMouse(bool),
    UseImages(String),
    UseCountry(String),
    SearchTitles {
        seq: u64,
        query: String,
    },
    LoadTrends,
    /// Find the title of an anime from its name.
    Identify {
        key: String,
        name: String,
    },
    LoadSheet(Id),
    LoadPoster(String),
    /// Find a title on the source.
    FindSource(Title),
    PickSearch {
        seq: u64,
        side: Side,
        query: String,
    },
    CheckKey(Token),
    /// Save an accepted key, and use it from now on.
    UseKey(Token),
    SaveChoices,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Load<T> {
    #[default]
    Idle,
    Loading,
    Ready(T),
    Failed(String),
}

#[derive(Debug, Default)]
pub struct Search {
    pub input: String,
    pub focused: bool,
    /// Ticks left before searching.
    due: Option<u8>,
    seq: u64,
    /// Sites that have not answered yet.
    pub waiting: Vec<Site>,
    pub results: Vec<AnimeResult>,
    pub errors: Vec<(Site, String)>,
    /// At least one site has answered the query.
    pub answered: bool,
    pub titles: Vec<Title>,
    pub titles_loading: bool,
    pub titles_error: Option<String>,
    /// `results` and `titles` put together.
    pub lines: Vec<Line>,
    pub selected: usize,
    /// Nothing has answered the current query yet: the lines are older.
    stale: bool,
    /// The lines are not results, but trends to choose from.
    pub ideas: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Season {
    /// `None` for a folder unknown to the source.
    pub info: Option<SeasonInfo>,
    pub folder: String,
    pub label: String,
    pub langs: Vec<String>,
    pub unverified: bool,
    pub probe: Load<()>,
    /// Language in use; `None` while unknown or when the wanted one is missing.
    pub lang: Option<String>,
    pub episodes: HashMap<String, Load<Vec<Episode>>>,
}

#[derive(Debug)]
pub struct Detail {
    pub title: String,
    pub source: Option<AnimeResult>,
    /// Title on TMDB, when known at opening.
    pub tmdb: Option<Id>,
    /// Opened from a title: the source had to be searched.
    pub from_tmdb: bool,
    /// That search found nothing certain.
    pub missing: bool,
    /// Close results, left to the user.
    pub near: Vec<AnimeResult>,
    /// They were shown once.
    near_shown: bool,
    /// Folder of this anime in the library.
    pub folder: String,
    /// Seasons of the source.
    pub remote: Load<()>,
    pub seasons: Vec<Season>,
    pub season: usize,
    pub episode: usize,
    pub marked: BTreeSet<u32>,
}

/// One line of the episode list.
#[derive(Debug)]
pub struct Row<'a> {
    pub number: u32,
    pub remote: Option<&'a Episode>,
    pub local: Vec<&'a LocalEpisode>,
    pub state: State,
    /// Where playing would resume, in seconds.
    pub resume: f64,
    /// Watched part, from 0 to 1.
    pub ratio: f64,
}

#[derive(Debug, PartialEq)]
pub enum Modal {
    Help {
        about: bool,
        /// First line shown, when the window is too small.
        scroll: usize,
    },
    Welcome,
    AddFolder(Picker),
    RemoveFolder {
        selected: usize,
    },
    Delete(PathBuf),
    ResumeDownloads,
    Quit,
    Key {
        input: String,
        checking: bool,
        error: Option<String>,
    },
    Pick(Pick),
    Settings(Panel),
    Journal {
        selected: usize,
        /// Lines skipped, when the selected message is taller than the window.
        scroll: usize,
    },
}

#[derive(Debug)]
pub struct Playing {
    pub title: String,
    /// Name of the anime, to find it again on the source.
    name: String,
    key: EpisodeKey,
    online: bool,
}

/// What a click can touch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    /// Opens in the browser.
    Link(&'static str),
    About,
    Journal,
    Tab(Tab),
    /// Line of the current list.
    Row(usize),
    /// Mark opening a folder of the library.
    Fold(usize),
    /// Same as pressing this key.
    Key(KeyCode),
}

const KONAMI: [KeyCode; 10] = [
    KeyCode::Up,
    KeyCode::Up,
    KeyCode::Down,
    KeyCode::Down,
    KeyCode::Left,
    KeyCode::Right,
    KeyCode::Left,
    KeyCode::Right,
    KeyCode::Char('b'),
    KeyCode::Char('a'),
];

/// What was loaded from the disk at startup.
#[derive(Default)]
pub struct Setup {
    /// `None` on first launch.
    pub settings: Option<Settings>,
    pub progress: Progress,
    pub links: Links,
    pub queue: Queue,
    /// Another instance manages the downloads.
    pub downloads_locked: bool,
    pub warnings: Vec<String>,
    pub current_dir: String,
    /// There is a TMDB key.
    pub tmdb: bool,
    pub key_in_environment: bool,
    /// The terminal can show posters.
    pub images: bool,
    pub choices: matching::Choices,
    /// A Nerd Font seems to be there.
    pub nerd_font: bool,
    pub start: Start,
}

pub struct App {
    pub tab: Tab,
    pub settings: Settings,
    pub library: Library,
    /// Same videos, as the library tab shows them.
    pub tree: Tree,
    pub scanning: bool,
    pub progress: Progress,
    pub links: Links,
    pub queue: Queue,
    pub downloads_locked: bool,
    pub search: Search,
    pub home_selected: usize,
    pub library_selected: usize,
    pub download_selected: Option<u64>,
    detail: Option<(Tab, Detail)>,
    /// Seasons already loaded from the source, by slug.
    cache: HashMap<String, Vec<Season>>,
    pub modal: Option<Modal>,
    pub journal: Journal,
    pub playing: Option<Playing>,
    pub tmdb: Tmdb,
    nerd_font: bool,
    /// Settings were already changed once.
    tuned: bool,
    /// Line of the settings to go back to when the current window closes.
    back_to_panel: Option<usize>,
    /// The sheet takes the whole tab, scrolled by this number of lines.
    pub wide_sheet: Option<usize>,
    /// Furthest useful scroll of the sheet or the help, known once drawn.
    pub scroll_max: usize,
    /// First line shown by the list of the page, and by the one of the window.
    pub offsets: [usize; 2],
    /// Counts the times the secret code was typed.
    pub rains: usize,
    konami: usize,
    resumes: Vec<Resume>,
    /// Streamed episode to play as soon as its address is known.
    autoplay: Option<EpisodeKey>,
    start: Start,
    pick_seq: u64,
    current_dir: String,
}

type Effects = Vec<Effect>;

impl App {
    pub fn new(setup: Setup) -> (Self, Effects) {
        let first_launch = setup.settings.is_none();
        let settings = setup.settings.unwrap_or_default();
        let tuned = Settings {
            download_dir: settings.download_dir.clone(),
            library_dirs: settings.library_dirs.clone(),
            ..Settings::default()
        } != settings;
        let mut queue = setup.queue;
        queue.suspend();
        let modal = if first_launch {
            Some(Modal::Welcome)
        } else if queue.held() > 0 {
            Some(Modal::ResumeDownloads)
        } else {
            None
        };
        let mut journal = Journal::default();
        for warning in setup.warnings {
            journal.add(warning, true, now());
        }
        let mut effects = vec![Effect::Scan(settings.all_dirs())];
        let mut app = Self {
            tab: Tab::Home,
            settings,
            library: Library::default(),
            scanning: true,
            progress: setup.progress,
            links: setup.links,
            queue,
            downloads_locked: setup.downloads_locked,
            search: Search::default(),
            home_selected: 0,
            library_selected: 0,
            tree: Tree::default(),
            download_selected: None,
            detail: None,
            cache: HashMap::new(),
            modal,
            journal,
            playing: None,
            tmdb: Tmdb::new(
                setup.tmdb,
                setup.key_in_environment,
                setup.images,
                setup.choices,
            ),
            nerd_font: setup.nerd_font,
            tuned,
            back_to_panel: None,
            wide_sheet: None,
            scroll_max: 0,
            offsets: [0; 2],
            rains: 0,
            konami: 0,
            resumes: vec![],
            autoplay: None,
            start: setup.start,
            pick_seq: 0,
            current_dir: setup.current_dir,
        };
        app.follow_links();
        app.keep_home(|_| {});
        if app.tmdb.enabled {
            effects.extend(app.load_trends());
        }
        if let Start::Search(text) = &app.start {
            app.search.input = text.clone();
            app.tab = Tab::Search;
            effects.extend(app.search_now());
        }
        (app, effects)
    }

    pub fn update(&mut self, msg: Msg) -> Effects {
        let effects = self.handle(msg);
        if self.modal.is_none()
            && let Some(selected) = self.back_to_panel.take()
        {
            self.modal = Some(Modal::Settings(Panel {
                selected,
                ..Panel::default()
            }));
        }
        effects
    }

    fn handle(&mut self, msg: Msg) -> Effects {
        match msg {
            Msg::Key(key) if key.kind == KeyEventKind::Release => vec![],
            Msg::Key(key) => self.on_key(key),
            Msg::Tick => self.on_tick(),
            Msg::Searched { seq, site, result } => {
                self.on_searched(seq, site, result);
                self.check_names()
            }
            Msg::Seasons { slug, result } => {
                let mut effects = self.on_seasons(&slug, result);
                effects.extend(self.continue_autoplay());
                effects
            }
            Msg::Langs {
                slug,
                season,
                result,
            } => {
                let mut effects = self.on_langs(&slug, &season, result);
                effects.extend(self.continue_autoplay());
                effects
            }
            Msg::Episodes {
                slug,
                season,
                lang,
                result,
            } => {
                self.on_episodes(&slug, &season, lang, result);
                self.continue_autoplay()
            }
            Msg::Scanned(library) => {
                self.on_scanned(library);
                match std::mem::take(&mut self.start) {
                    Start::Continue => self.resume(0),
                    Start::Episode(key) => {
                        let index = self.resumes.iter().position(|r| r.key == key);
                        index.map_or(vec![], |index| self.resume(index))
                    }
                    _ => vec![],
                }
            }
            Msg::Position {
                key,
                position,
                duration,
            } => {
                self.keep_home(|app| {
                    app.progress.record(&key, position, duration, now());
                    if let Some(playing) = app.playing.as_ref().filter(|p| p.key == key) {
                        app.progress.describe(&key, &playing.name, &playing.title);
                    }
                });
                vec![Effect::SaveProgress]
            }
            Msg::Played(result) => {
                self.on_played(result);
                vec![]
            }
            Msg::Transfer { id, transfer } => {
                if let Some(download) = self.queue.get_mut(id) {
                    if transfer.player.is_some() {
                        download.player.clone_from(&transfer.player);
                    }
                    download.transfer = transfer;
                }
                vec![]
            }
            Msg::DownloadEnded { id, outcome } => self.on_download_ended(id, outcome),
            Msg::FolderChecked { path, exists } => self.on_folder_checked(path, exists),
            Msg::FolderListed { path, result } => {
                self.on_folder_listed(path, result);
                vec![]
            }
            Msg::FolderCreated { path, result } => self.on_folder_created(path, result),
            Msg::Trashed(Ok(())) => {
                self.inform("Vidéo mise à la corbeille");
                self.rescan()
            }
            Msg::Trashed(Err(e)) => {
                self.fail(format!("Rien n'a été supprimé : {e}"));
                vec![]
            }
            Msg::Titles { seq, result } => {
                self.on_titles(seq, result);
                self.check_names()
            }
            Msg::Trends(result) => {
                self.on_trends(result);
                vec![]
            }
            Msg::Identified { key, result } => {
                self.on_identified(key, result);
                vec![]
            }
            Msg::Sheet { id, result } => {
                self.on_sheet(id, result);
                vec![]
            }
            Msg::Poster { path, result } => {
                self.on_poster(path, result);
                vec![]
            }
            Msg::SourceFound { id, result } => self.on_source_found(id, result),
            Msg::Picked { seq, result } => {
                self.on_picked(seq, result);
                vec![]
            }
            Msg::KeyChecked { token, result } => self.on_key_checked(token, result),
            Msg::Click(hit) => self.on_click(hit),
            Msg::Scroll { down } => {
                let code = if down { KeyCode::Down } else { KeyCode::Up };
                self.on_key(code.into())
            }
            Msg::Problem(text) => {
                self.fail(text);
                vec![]
            }
            Msg::Info(text) => {
                self.inform(text);
                vec![]
            }
            Msg::Resized | Msg::Press { .. } | Msg::Focus(_) => vec![],
        }
    }

    /// Take what another window has saved.
    pub fn merge_progress(&mut self, saved: Progress) {
        self.keep_home(|app| {
            app.progress.merge(saved);
            app.follow_links();
        });
    }

    pub fn merge_links(&mut self, saved: Links) {
        self.keep_home(|app| {
            app.links.merge(saved);
            app.follow_links();
        });
    }

    /// Give positions the identity of the linked folders. `true` if some moved.
    fn follow_links(&mut self) -> bool {
        let links = &self.links;
        self.progress
            .rename(|anime, season| links.moved(anime, season))
    }

    // ---- What the interface shows ----

    /// Changes when another screen is shown.
    pub fn scene(&self) -> String {
        let title = self.detail().map_or("", |detail| &detail.title);
        let sheet = self.wide_sheet.is_some();
        format!("{:?} {title} {sheet}", self.tab)
    }

    /// Something on screen is waiting for an answer.
    pub fn busy(&self) -> bool {
        let loading = |detail: &Detail| {
            let season = detail.seasons.get(detail.season);
            detail.remote == Load::Loading
                || season.is_some_and(|s| {
                    s.probe == Load::Loading || matches!(s.current_episodes(), Some(Load::Loading))
                })
        };
        let window = match &self.modal {
            Some(Modal::Key { checking, .. }) => *checking,
            Some(Modal::Pick(pick)) => pick.loading,
            Some(Modal::AddFolder(picker)) => picker.folders == Load::Loading,
            _ => false,
        };
        let info = match self.info() {
            Some(Info::Searching) => true,
            Some(Info::Known { sheet, error, .. }) => sheet.is_none() && error.is_none(),
            _ => false,
        };
        window
            || info
            || self.scanning
            || !self.search.waiting.is_empty()
            || self.search.titles_loading
            || self.tmdb.trends == Load::Loading
            || self.queue.running() > 0
            || self.detail().is_some_and(loading)
    }

    /// Open anime of the current tab.
    pub fn detail(&self) -> Option<&Detail> {
        self.detail
            .as_ref()
            .filter(|(tab, _)| *tab == self.tab)
            .map(|(_, detail)| detail)
    }

    fn detail_mut(&mut self) -> Option<&mut Detail> {
        let tab = self.tab;
        self.detail
            .as_mut()
            .filter(|(t, _)| *t == tab)
            .map(|(_, detail)| detail)
    }

    /// Most recently added animes first.
    pub fn recent(&self) -> Vec<&LocalAnime> {
        let mut animes: Vec<_> = self.library.animes.iter().collect();
        animes.sort_by_key(|anime| std::cmp::Reverse(anime.added));
        animes.truncate(RECENT);
        animes
    }

    pub fn rows<'a>(&'a self, detail: &'a Detail) -> Vec<Row<'a>> {
        let Some(season) = detail.seasons.get(detail.season) else {
            return vec![];
        };
        let mut rows: BTreeMap<u32, (Option<&Episode>, Vec<&LocalEpisode>)> = BTreeMap::new();
        if let Some(Load::Ready(episodes)) = season.current_episodes() {
            for episode in episodes {
                rows.entry(episode.number).or_default().0 = Some(episode);
            }
        }
        let local = self
            .library
            .find(&detail.folder)
            .and_then(|anime| anime.seasons.iter().find(|s| s.folder == season.folder));
        for episode in local.into_iter().flat_map(|s| &s.episodes) {
            rows.entry(episode.number).or_default().1.push(episode);
        }
        let mut key = self.key(detail, season, 0);
        rows.into_iter()
            .map(|(number, (remote, local))| {
                key.number = number;
                Row {
                    number,
                    remote,
                    local,
                    state: self.progress.state(&key),
                    resume: self.progress.resume_at(&key),
                    ratio: self.progress.ratio(&key),
                }
            })
            .collect()
    }

    pub fn seen_count(&self, anime: &LocalAnime) -> (usize, usize) {
        let mut numbers = BTreeSet::new();
        for season in &anime.seasons {
            let (id, season_id) = self.links.ids(&anime.name, &season.folder);
            for episode in &season.episodes {
                numbers.insert(EpisodeKey {
                    anime: id.clone(),
                    season: season_id.clone(),
                    number: episode.number,
                });
            }
        }
        let seen = numbers
            .iter()
            .filter(|key| self.progress.state(key) == State::Seen)
            .count();
        (seen, numbers.len())
    }

    /// Language wanted for this anime.
    pub fn wanted_lang(&self, detail: &Detail) -> &str {
        detail
            .source
            .as_ref()
            .and_then(|source| self.links.langs.get(&source.slug))
            .unwrap_or(&self.settings.language)
    }

    pub fn loose_key(path: &Path) -> EpisodeKey {
        EpisodeKey {
            anime: "fichier".into(),
            season: path.display().to_string(),
            number: 0,
        }
    }

    fn key(&self, detail: &Detail, season: &Season, number: u32) -> EpisodeKey {
        let (anime, season) = match (&detail.source, &season.info) {
            (Some(source), Some(info)) => (source.slug.clone(), info.id.clone()),
            _ => self.links.ids(&detail.folder, &season.folder),
        };
        EpisodeKey {
            anime,
            season,
            number,
        }
    }

    // ---- Mouse ----

    /// The first click selects a line, the next one opens it.
    fn on_click(&mut self, hit: Hit) -> Effects {
        let index = match hit {
            Hit::Link(url) => return vec![Effect::Open(url.into())],
            Hit::About => {
                self.forget_play();
                self.open_about();
                return vec![];
            }
            Hit::Journal => {
                self.open_journal();
                return vec![];
            }
            Hit::Tab(tab) if self.modal.is_none() => {
                self.forget_play();
                return self.go_to(tab);
            }
            Hit::Tab(_) => return vec![],
            Hit::Key(code) => return self.on_key(code.into()),
            Hit::Fold(index) => {
                self.forget_play();
                self.library_selected = index;
                self.tree.toggle(index);
                return vec![];
            }
            Hit::Row(index) => index,
        };
        let before = self.selection();
        if index == before {
            return self.on_key(KeyCode::Enter.into());
        }
        self.forget_play();
        if let Some(Modal::Pick(pick)) = &mut self.modal {
            pick.selected = index.min(pick.candidates.len().saturating_sub(1));
        } else if let Some(Modal::Journal { selected, scroll }) = &mut self.modal {
            *selected = index.min(self.journal.entries.len().saturating_sub(1));
            *scroll = 0;
        } else if let Some(Modal::AddFolder(picker)) = &mut self.modal {
            picker.selected = index;
        } else if let Some(Modal::RemoveFolder { selected }) = &mut self.modal {
            *selected = index.min(self.settings.library_dirs.len().saturating_sub(1));
        } else if let Some(Modal::Settings(panel)) = &mut self.modal {
            *panel = Panel {
                selected: index,
                ..Panel::default()
            };
        } else if self.modal.is_some() {
            // The other windows have no list.
        } else if let Some(detail) = self.detail_mut() {
            detail.episode = index;
        } else {
            match self.tab {
                Tab::Home => self.home_selected = index,
                Tab::Search => self.search.selected = index,
                Tab::Library => self.library_selected = index,
                Tab::Downloads => {
                    self.download_selected = self.queue.sorted().get(index).map(|d| d.id);
                }
            }
        }
        vec![]
    }

    /// Selected line of the current list.
    fn selection(&self) -> usize {
        if let Some(Modal::Pick(pick)) = &self.modal {
            return pick.selected;
        }
        if let Some(Modal::AddFolder(picker)) = &self.modal {
            return picker.selected;
        }
        if let Some(Modal::RemoveFolder { selected } | Modal::Journal { selected, .. }) =
            &self.modal
        {
            return *selected;
        }
        if let Some(Modal::Settings(panel)) = &self.modal {
            return panel.selected;
        }
        if let Some(detail) = self.detail() {
            return detail.episode;
        }
        match self.tab {
            Tab::Home => self.home_selected,
            Tab::Search => self.search.selected,
            Tab::Library => self.library_selected,
            Tab::Downloads => self.download_index(),
        }
    }

    // ---- Keyboard ----

    fn on_key(&mut self, key: KeyEvent) -> Effects {
        // Answering this question is not doing something else.
        if self.modal != Some(Modal::ResumeDownloads) {
            self.forget_play();
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return match self.modal {
                Some(Modal::Quit) => self.quit(),
                _ => self.ask_quit(),
            };
        }
        if self.modal.is_some() {
            return self.on_modal_key(key);
        }
        if key.code == KeyCode::Esc && self.journal.shows_error() {
            self.journal.read();
            return vec![];
        }
        match key.code {
            KeyCode::Tab => return self.go_to(self.tab.shifted(1)),
            KeyCode::BackTab => return self.go_to(self.tab.shifted(3)),
            _ => {}
        }
        if self.tab == Tab::Search && self.search.focused && self.detail().is_none() {
            return self.on_search_input(key);
        }
        if ctrl || key.modifiers.contains(KeyModifiers::ALT) {
            return vec![];
        }
        self.konami = match key.code {
            code if code == KONAMI[self.konami] => self.konami + 1,
            KeyCode::Up if self.konami == 2 => 2,
            KeyCode::Up => 1,
            _ => 0,
        };
        // Its last two keys must not act on the anime on screen.
        if self.konami + 2 > KONAMI.len() {
            if self.konami == KONAMI.len() {
                self.konami = 0;
                self.rains += 1;
            }
            return vec![];
        }
        match key.code {
            KeyCode::Char('i') if self.wide_sheet.is_none() && self.info().is_some() => {
                self.wide_sheet = Some(0);
                vec![]
            }
            KeyCode::Char('i') | KeyCode::Esc if self.wide_sheet.is_some() => {
                self.wide_sheet = None;
                vec![]
            }
            KeyCode::Char(c @ '1'..='4') => self.go_to(Tab::ALL[c as usize - '1' as usize]),
            KeyCode::Char('/') => {
                self.go_to(Tab::Search);
                self.close_detail();
                self.search.focused = true;
                vec![]
            }
            KeyCode::Char('?') => {
                self.modal = Some(Modal::Help {
                    about: false,
                    scroll: 0,
                });
                vec![]
            }
            KeyCode::Char(',') => {
                self.open_panel();
                vec![]
            }
            KeyCode::Char('A') => {
                self.open_about();
                vec![]
            }
            KeyCode::Char('K') => {
                self.open_key();
                vec![]
            }
            KeyCode::Char('J') => {
                self.open_journal();
                vec![]
            }
            KeyCode::Char('q') => self.ask_quit(),
            code => {
                if let Some(scroll) = &mut self.wide_sheet {
                    step(scroll, self.scroll_max + 1, code);
                    if is_move(code) {
                        return vec![];
                    }
                }
                let mut effects = match code {
                    KeyCode::Char('r') => self.retry_info(),
                    _ => vec![],
                };
                effects.extend(match self.tab {
                    _ if self.detail().is_some() => self.on_detail_key(code),
                    Tab::Home => self.on_home_key(code),
                    Tab::Search => self.on_results_key(code),
                    Tab::Library => self.on_library_key(code),
                    Tab::Downloads => self.on_downloads_key(code),
                });
                effects
            }
        }
    }

    fn go_to(&mut self, tab: Tab) -> Effects {
        self.tab = tab;
        self.wide_sheet = None;
        self.search.focused = tab == Tab::Search && self.search.input.is_empty();
        if tab == Tab::Search && self.search.lines.is_empty() {
            self.suggest();
        }
        vec![]
    }

    fn on_modal_key(&mut self, key: KeyEvent) -> Effects {
        let yes = matches!(key.code, KeyCode::Char('o' | 'O'));
        let no = matches!(key.code, KeyCode::Char('n' | 'N') | KeyCode::Esc);
        match self.modal.take() {
            Some(Modal::Help { about, scroll }) => {
                let mut effects = vec![];
                let (mut about, mut scroll) = (about, scroll);
                match key.code {
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?' | 'q') => return effects,
                    KeyCode::Left | KeyCode::Right | KeyCode::Tab => {
                        (about, scroll) = (!about, 0);
                    }
                    KeyCode::Char('b') if about => {
                        effects.push(Effect::Open(PROJECT.into()));
                    }
                    KeyCode::Char('i') if !about => {
                        let icons = if self.icons() { "simple" } else { "nerd" };
                        self.settings.icons = icons.into();
                        effects.push(Effect::SaveSettings);
                    }
                    code => step(&mut scroll, self.scroll_max + 1, code),
                }
                self.modal = Some(Modal::Help { about, scroll });
                effects
            }
            Some(Modal::Journal { selected, scroll }) => {
                self.on_journal_key(selected, scroll, key.code);
                vec![]
            }
            Some(Modal::Key {
                input, checking, ..
            }) => self.on_key_input(input, checking, key),
            Some(Modal::Pick(pick)) => self.on_pick_key(pick, key),
            Some(Modal::Settings(panel)) => self.on_panel_key(panel, key),
            Some(Modal::Welcome) => match key.code {
                KeyCode::Enter | KeyCode::Esc => {
                    self.modal = self.pending_downloads_modal();
                    vec![Effect::SaveSettings]
                }
                KeyCode::Char('a') => {
                    let mut effects = vec![Effect::SaveSettings];
                    effects.extend(self.browse(self.current_dir.clone().into()));
                    effects
                }
                _ => {
                    self.modal = Some(Modal::Welcome);
                    vec![]
                }
            },
            Some(Modal::AddFolder(picker)) => self.on_picker_key(picker, key),
            Some(Modal::RemoveFolder { mut selected }) => {
                let len = self.settings.library_dirs.len();
                if len == 0 {
                    return vec![];
                }
                selected = selected.min(len - 1);
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => return vec![],
                    KeyCode::Enter | KeyCode::Char('x') | KeyCode::Delete | KeyCode::Backspace => {
                        let removed = self.settings.library_dirs.remove(selected);
                        self.inform(format!(
                            "Dossier retiré de la bibliothèque : {}",
                            crate::format::path(&removed)
                        ));
                        let mut effects = vec![Effect::SaveSettings];
                        effects.extend(self.rescan());
                        return effects;
                    }
                    code => step(&mut selected, len, code),
                }
                self.modal = Some(Modal::RemoveFolder { selected });
                vec![]
            }
            Some(Modal::Delete(path)) if yes => vec![Effect::Trash(path)],
            Some(Modal::ResumeDownloads) if yes => {
                self.queue.release();
                // An episode asked at startup is about to play: do not leave it.
                let playing = matches!(self.start, Start::Continue | Start::Episode(_));
                if !playing && self.autoplay.is_none() {
                    self.go_to(Tab::Downloads);
                }
                self.start_downloads()
            }
            Some(Modal::Quit) if yes => self.quit(),
            modal => {
                if !no {
                    self.modal = modal;
                }
                vec![]
            }
        }
    }

    fn pending_downloads_modal(&self) -> Option<Modal> {
        (self.queue.held() > 0).then_some(Modal::ResumeDownloads)
    }

    fn on_search_input(&mut self, key: KeyEvent) -> Effects {
        match key.code {
            KeyCode::Esc => self.search.focused = false,
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                return self.on_results_key(key.code);
            }
            KeyCode::Enter if self.search.due.is_some() => return self.search_now(),
            KeyCode::Enter => return self.on_results_key(key.code),
            _ => {
                if edit(&mut self.search.input, key) {
                    self.search.due = Some(SEARCH_DELAY);
                }
            }
        }
        vec![]
    }

    fn on_results_key(&mut self, code: KeyCode) -> Effects {
        match code {
            // The list still shows the previous search.
            KeyCode::Enter if self.search.stale || self.search.due.is_some() => {
                self.inform("Recherche en cours…");
                vec![]
            }
            KeyCode::Enter => match self.search.lines.get(self.search.selected).cloned() {
                Some(Line {
                    source: Some(anime),
                    title,
                }) => self.open_on_source(anime, title.map(|t| t.id), false),
                Some(Line {
                    title: Some(title), ..
                }) => self.open_title(title),
                _ => vec![],
            },
            KeyCode::Char('r')
                if !self.search.errors.is_empty() || self.search.titles_error.is_some() =>
            {
                self.search_now()
            }
            _ => {
                step(&mut self.search.selected, self.search.lines.len(), code);
                vec![]
            }
        }
    }

    fn on_home_key(&mut self, code: KeyCode) -> Effects {
        if code == KeyCode::Char('a') {
            return self.add_folder();
        }
        if code != KeyCode::Enter {
            let len = self.home_items().count();
            step(&mut self.home_selected, len, code);
            return vec![];
        }
        let item = self.home_items().nth(self.home_selected);
        let title = match item {
            Some(HomeItem::Resume(_)) => return self.resume(self.home_selected),
            Some(HomeItem::Recent(anime)) => {
                let name = anime.name.clone();
                self.open_local(name);
                return vec![];
            }
            Some(HomeItem::Trend(title)) => title.clone(),
            None => return vec![],
        };
        self.open_title(title)
    }

    fn on_library_key(&mut self, code: KeyCode) -> Effects {
        match code {
            KeyCode::Char('a') => return self.add_folder(),
            KeyCode::Char('x') | KeyCode::Delete | KeyCode::Backspace => {
                if self.settings.library_dirs.is_empty() {
                    self.inform(
                        "Aucun dossier ajouté à retirer (dossier principal dans les réglages : ,)",
                    );
                } else {
                    self.modal = Some(Modal::RemoveFolder { selected: 0 });
                }
                return vec![];
            }
            KeyCode::Char('r') => return self.rescan(),
            _ => {}
        }
        let index = self.library_selected;
        let lines = self.tree.lines();
        let len = lines.len();
        let Some(line) = lines.get(index) else {
            return vec![];
        };
        let (node, open, parent) = (line.node, line.open, line.parent);
        match code {
            KeyCode::Enter => match &node.kind {
                Kind::Anime(name) => {
                    let name = name.clone();
                    self.open_local(name);
                }
                Kind::Video(_) => {
                    let name = line.anime.unwrap_or_default().to_string();
                    let (path, key) = (node.path.clone(), self.tree_keys(line).pop_first());
                    return key.map_or(vec![], |key| self.play_file(&path, key, name));
                }
                Kind::Folder | Kind::Season => self.tree.toggle(index),
            },
            // Into the folder, or out of it.
            KeyCode::Right if open => self.library_selected += 1,
            KeyCode::Right => self.tree.toggle(index),
            KeyCode::Left if open => self.tree.toggle(index),
            KeyCode::Left => self.library_selected = parent.unwrap_or(index),
            KeyCode::Char('v') => {
                if !matches!(node.kind, Kind::Season | Kind::Video(_)) {
                    self.inform("Choisis une saison ou une vidéo à marquer");
                    return vec![];
                }
                let keys = self.tree_keys(line);
                return self.toggle_all_seen(keys);
            }
            KeyCode::Char('D') if node.is_video() => {
                self.modal = Some(Modal::Delete(node.path.clone()));
            }
            KeyCode::Char('D') => self.inform("Choisis une vidéo à supprimer"),
            _ => step(&mut self.library_selected, len, code),
        }
        vec![]
    }

    /// Everything that can be watched in a line of the library.
    fn tree_keys(&self, line: &Branch) -> BTreeSet<EpisodeKey> {
        let mut keys = BTreeSet::new();
        self.add_tree_keys(line.node, line.anime, line.season, &mut keys);
        keys
    }

    fn add_tree_keys(
        &self,
        node: &Node,
        anime: Option<&str>,
        season: Option<&str>,
        keys: &mut BTreeSet<EpisodeKey>,
    ) {
        let season = match node.kind {
            Kind::Season => Some(node.name.as_str()),
            _ => season,
        };
        if let Kind::Video(None) = node.kind {
            keys.insert(Self::loose_key(&node.path));
        }
        // Once for the whole season: these ids are not free.
        let ids = anime.zip(season).map(|(a, s)| self.links.ids(a, s));
        let mut add = |node: &Node| {
            if let (Kind::Video(Some((number, _))), Some((anime, season))) = (&node.kind, &ids) {
                keys.insert(EpisodeKey {
                    anime: anime.clone(),
                    season: season.clone(),
                    number: *number,
                });
            }
        };
        add(node);
        node.children.iter().for_each(&mut add);
        for child in &node.children {
            if !matches!(child.kind, Kind::Video(Some(_))) {
                self.add_tree_keys(child, anime, season, keys);
            }
        }
    }

    /// Videos seen in a line of the library, and all of them.
    pub fn seen_in(&self, line: &Branch) -> (usize, usize) {
        let keys = self.tree_keys(line);
        let seen = |key: &&EpisodeKey| self.progress.state(key) == State::Seen;
        (keys.iter().filter(seen).count(), keys.len())
    }

    /// State of a video of the library.
    pub fn state_in(&self, line: &Branch) -> State {
        let key = self.tree_keys(line).pop_first();
        key.map_or(State::New, |key| self.progress.state(&key))
    }

    fn on_downloads_key(&mut self, code: KeyCode) -> Effects {
        let ids: Vec<u64> = self.queue.sorted().iter().map(|d| d.id).collect();
        let mut index = self.download_index();
        let Some(download) = ids.get(index).and_then(|id| self.queue.get(*id)).cloned() else {
            return vec![];
        };
        let id = download.id;
        match code {
            KeyCode::Enter => match (&download.status, &download.file) {
                (Status::Done, Some(file)) => {
                    let name = self.links.folder_of(&download.key.anime);
                    let name = name.unwrap_or_default().to_string();
                    return self.play_file(file, download.key.clone(), name);
                }
                _ => self.inform("Cette vidéo n'est pas encore disponible"),
            },
            KeyCode::Char('r') => {
                if self.downloads_locked {
                    return vec![];
                }
                if download.is_active() && download.paused {
                    self.queue.resume(id);
                } else if download.held {
                    self.queue.release();
                } else if !self.queue.retry(id) {
                    self.inform("Cet épisode est déjà en cours de téléchargement");
                    return vec![];
                }
                return self.start_downloads();
            }
            KeyCode::Char('p') => {
                if self.downloads_locked {
                    return vec![];
                }
                if !download.is_active() {
                    self.inform("Ce téléchargement est terminé : rien à mettre en pause");
                    return vec![];
                }
                // Selected even if it was only the first one: it will move.
                self.download_selected = Some(id);
                if download.paused || download.held {
                    self.queue.resume(id);
                    return self.start_downloads();
                }
                let mut effects = vec![];
                if self.queue.pause(id) {
                    effects.push(Effect::CancelDownload(id));
                }
                effects.push(Effect::SaveDownloads);
                return effects;
            }
            KeyCode::Char('x') => match download.status {
                Status::Running => {
                    self.queue.abandon(id);
                    return vec![Effect::CancelDownload(id)];
                }
                Status::Queued => {
                    self.queue.finish(id, Outcome::Cancelled, now());
                    return vec![Effect::SaveDownloads];
                }
                _ => {}
            },
            KeyCode::Char('o') => return vec![Effect::Open(download.dir.display().to_string())],
            KeyCode::Char('d') if download.is_active() => {
                self.inform("Annule d'abord ce téléchargement avec x");
            }
            KeyCode::Char('d') => {
                self.queue.remove(id);
                self.download_selected = ids
                    .get(index + 1)
                    .or(ids.get(index.wrapping_sub(1)))
                    .copied();
                return vec![Effect::SaveDownloads];
            }
            _ => {
                step(&mut index, ids.len(), code);
                self.download_selected = ids.get(index).copied();
            }
        }
        vec![]
    }

    /// Selected line in the sorted list. The selection follows a download
    /// when it moves from one section to another.
    pub fn download_index(&self) -> usize {
        let list = self.queue.sorted();
        list.iter()
            .position(|d| Some(d.id) == self.download_selected)
            .unwrap_or(0)
    }

    fn on_detail_key(&mut self, code: KeyCode) -> Effects {
        let Some(detail) = self.detail() else {
            return vec![];
        };
        let rows = self.rows(detail);
        let len = rows.len();
        let selected = detail.episode.min(len.saturating_sub(1));
        let number = rows.get(selected).map(|row| row.number);
        match code {
            KeyCode::Esc | KeyCode::Backspace => self.close_detail(),
            KeyCode::Enter => return self.play_selected(selected),
            KeyCode::Left | KeyCode::Right => {
                let count = detail.seasons.len();
                if count > 0 {
                    let by = if code == KeyCode::Right { 1 } else { count - 1 };
                    let season = (detail.season + by) % count;
                    return self.select_season(season);
                }
            }
            KeyCode::Char('t') => return self.download_selected_episodes(selected),
            KeyCode::Char('l') => return self.next_lang(),
            KeyCode::Char('r') => return self.reload(),
            KeyCode::Char('s') => return self.look_on_source(),
            KeyCode::Char('m') => return self.open_pick(),
            KeyCode::Char('b') => {
                if let Some(episode) = rows.get(selected).and_then(|row| row.remote) {
                    return vec![Effect::Open(episode.video.address().into())];
                }
                // Refused to the app, the list may be visible in a browser.
                let Some(anime) = detail.source.clone() else {
                    self.inform("Cet anime n'est pas associé à la source (s pour le chercher)");
                    return vec![];
                };
                let info = detail
                    .seasons
                    .get(detail.season)
                    .and_then(|s| s.info.as_ref());
                let season = info.map(|i| (i.id.clone(), self.current_lang(detail).to_string()));
                return vec![Effect::OpenPage { anime, season }];
            }
            KeyCode::Char('v') => return self.toggle_seen(number),
            KeyCode::Char('D') => {
                let lang = self.current_lang(detail);
                let file = rows
                    .get(selected)
                    .and_then(|row| row.file(lang))
                    .map(|e| e.path.clone());
                match file {
                    Some(path) => self.modal = Some(Modal::Delete(path)),
                    None => self.inform("Cet épisode n'est pas sur le disque"),
                }
            }
            KeyCode::Char('a') => {
                let all: BTreeSet<u32> = rows.iter().map(|row| row.number).collect();
                if let Some(detail) = self.detail_mut() {
                    detail.marked = if detail.marked == all {
                        BTreeSet::new()
                    } else {
                        all
                    };
                }
            }
            KeyCode::Char(' ') => {
                if let (Some(detail), Some(number)) = (self.detail_mut(), number) {
                    if !detail.marked.remove(&number) {
                        detail.marked.insert(number);
                    }
                    detail.episode = (selected + 1).min(len - 1);
                }
            }
            _ => {
                if let Some(detail) = self.detail_mut() {
                    detail.episode = selected;
                    step(&mut detail.episode, len, code);
                }
            }
        }
        vec![]
    }

    // ---- Search ----

    fn on_tick(&mut self) -> Effects {
        if self.shows_toasts() {
            self.journal.tick();
        }
        let mut effects = self.complete_info();
        effects.extend(self.tick_pick());
        self.show_near();
        match self.search.due {
            Some(ticks) if ticks > 1 => self.search.due = Some(ticks - 1),
            Some(_) => effects.extend(self.search_now()),
            None => {}
        }
        effects
    }

    fn search_now(&mut self) -> Effects {
        let search = &mut self.search;
        // Answers to previous searches are now outdated.
        *search = Search {
            seq: search.seq + 1,
            input: std::mem::take(&mut search.input),
            focused: search.focused,
            lines: std::mem::take(&mut search.lines),
            selected: search.selected,
            stale: true,
            ..Search::default()
        };
        let (seq, query) = (search.seq, search.input.trim().to_string());
        if query.is_empty() {
            search.stale = false;
            self.suggest();
            return vec![];
        }
        search.waiting = Site::ALL.to_vec();
        search.titles_loading = self.tmdb.enabled;
        let mut effects = vec![Effect::Search {
            seq,
            query: query.clone(),
        }];
        if self.tmdb.enabled {
            effects.push(Effect::SearchTitles { seq, query });
        }
        effects
    }

    fn on_searched(&mut self, seq: u64, site: Site, result: Result<Vec<AnimeResult>, String>) {
        let search = &mut self.search;
        if seq != search.seq {
            return;
        }
        search.waiting.retain(|other| *other != site);
        match result {
            Ok(results) => {
                search.answered = true;
                search.results.extend(results);
                search.results.sort_by_key(AnimeResult::site);
            }
            Err(error) => {
                search.errors.push((site, error));
                // The other one may still answer: keep the previous lines.
                if !search.waiting.is_empty() {
                    return;
                }
            }
        }
        self.refresh_lines();
    }

    fn on_titles(&mut self, seq: u64, result: Result<Vec<Title>, String>) {
        let search = &mut self.search;
        if seq != search.seq {
            return;
        }
        search.titles_loading = false;
        match result {
            Ok(titles) => {
                self.tmdb.remember(&titles);
                search.titles = titles;
            }
            Err(error) => search.titles_error = Some(error),
        }
        self.refresh_lines();
    }

    /// Put both answers together. The selection stays on the same anime.
    fn refresh_lines(&mut self) {
        if self.search.ideas {
            return;
        }
        let search = &mut self.search;
        let selected = match std::mem::take(&mut search.stale) {
            true => None,
            false => search.lines.get(search.selected).cloned(),
        };
        search.lines = matching::merge(
            &search.results,
            &search.titles,
            &self.tmdb.names_of(&search.titles),
            &self.tmdb.choices,
        );
        let same = |line: &Line| {
            selected.as_ref().is_some_and(|old| {
                let title = |line: &Line| line.title.as_ref().map(|t| t.id);
                (old.source.is_some() && old.source == line.source)
                    || (title(old).is_some() && title(old) == title(line))
            })
        };
        // An untouched selection stays on the first line.
        search.selected = match search.selected {
            0 => 0,
            _ => search.lines.iter().position(same).unwrap_or(0),
        };
    }

    // ---- Detail ----

    fn open_on_source(&mut self, anime: AnimeResult, tmdb: Option<Id>, from_tmdb: bool) -> Effects {
        let autoplay = self.autoplay.take();
        self.close_detail();
        self.autoplay = autoplay;
        let folder = self.folder_for(&anime);
        let cached = self.cache.get(&anime.slug).cloned();
        let detail = Detail {
            title: anime.name.clone(),
            source: Some(anime.clone()),
            tmdb,
            from_tmdb,
            missing: false,
            near: vec![],
            near_shown: false,
            folder,
            remote: if cached.is_some() {
                Load::Ready(())
            } else {
                Load::Loading
            },
            seasons: cached.clone().unwrap_or_default(),
            season: 0,
            episode: 0,
            marked: BTreeSet::new(),
        };
        self.detail = Some((self.tab, detail));
        self.sync_local_seasons();
        if cached.is_some() {
            let season = self.autoplay_season(&anime.slug).unwrap_or(0);
            return self.select_season(season);
        }
        vec![Effect::LoadSeasons(anime)]
    }

    /// Existing folder of this anime, or the name it will have.
    fn folder_for(&self, anime: &AnimeResult) -> String {
        if let Some(name) = self.links.folder_of(&anime.slug) {
            return match self.library.find(name) {
                Some(local) => local.name.clone(),
                None => naming::anime_folder(name),
            };
        }
        let folder = naming::anime_folder(&anime.name);
        match self.links.slug(&folder) {
            // Same title, but another anime.
            Some(slug) if slug != anime.slug => {
                let marked = format!("{folder} ({})", anime.site().name());
                match anime.site() {
                    Site::VoirAnime if self.links.slug(&marked).is_none() => marked,
                    _ => format!("{folder} ({})", naming::anime_folder(&anime.slug)),
                }
            }
            _ => self
                .library
                .find(&folder)
                .map_or(folder, |local| local.name.clone()),
        }
    }

    fn open_local(&mut self, name: String) {
        self.close_detail();
        let source = self.links.slug(&name).map(|slug| AnimeResult {
            name: name.clone(),
            slug: slug.into(),
        });
        let detail = Detail {
            title: name.clone(),
            source,
            tmdb: None,
            from_tmdb: false,
            missing: false,
            near: vec![],
            near_shown: false,
            folder: name,
            remote: Load::Idle,
            seasons: vec![],
            season: 0,
            episode: 0,
            marked: BTreeSet::new(),
        };
        self.detail = Some((self.tab, detail));
        self.sync_local_seasons();
    }

    fn close_detail(&mut self) {
        self.wide_sheet = None;
        self.autoplay = None;
        // Keep what the source sent, to avoid asking again.
        if let Some((_, detail)) = self.detail.take()
            && let (Some(source), Load::Ready(())) = (detail.source, detail.remote)
        {
            let mut seasons = detail.seasons;
            seasons.retain(|season| season.info.is_some());
            for season in &mut seasons {
                season.forget_unfinished();
            }
            self.cache.insert(source.slug, seasons);
        }
    }

    /// Show local folders the source does not know, and drop the empty ones.
    fn sync_local_seasons(&mut self) {
        let Some((_, detail)) = &mut self.detail else {
            return;
        };
        let local: Vec<&str> = self
            .library
            .find(&detail.folder)
            .map(|anime| anime.seasons.iter().map(|s| s.folder.as_str()).collect())
            .unwrap_or_default();
        let current = detail.seasons.get(detail.season).map(|s| s.folder.clone());
        detail
            .seasons
            .retain(|s| s.info.is_some() || local.contains(&s.folder.as_str()));
        for folder in local {
            if !detail.seasons.iter().any(|s| s.folder == folder) {
                detail.seasons.push(Season::local(folder));
            }
        }
        detail.season = current
            .and_then(|folder| detail.seasons.iter().position(|s| s.folder == folder))
            .unwrap_or(0);
    }

    fn on_scanned(&mut self, library: Library) {
        self.scanning = false;
        self.keep_home(|app| app.library = library);
        self.sync_local_seasons();
        let path = |app: &Self| {
            let lines = app.tree.lines();
            lines.get(app.library_selected).map(|l| l.node.path.clone())
        };
        let selected = path(self);
        self.tree.fill(&self.library, &self.settings.all_dirs());
        // The same line, or the one that took its place.
        let lines = self.tree.lines();
        let same = lines
            .iter()
            .position(|l| Some(&l.node.path) == selected.as_ref());
        let last = lines.len().saturating_sub(1);
        self.library_selected = same.unwrap_or(self.library_selected.min(last));
        let empty =
            |(_, d): &(Tab, Detail)| d.remote == Load::Idle && d.seasons.is_empty() && !d.from_tmdb;
        if self.detail.as_ref().is_some_and(empty) {
            self.detail = None;
        }
    }

    /// The open anime, if it is the one the source is talking about.
    fn detail_of(&mut self, slug: &str) -> Option<&mut Detail> {
        self.detail
            .as_mut()
            .map(|(_, detail)| detail)
            .filter(|detail| detail.source.as_ref().is_some_and(|s| s.slug == slug))
    }

    fn on_seasons(&mut self, slug: &str, result: Result<Vec<SeasonInfo>, String>) -> Effects {
        let Some(detail) = self.detail_of(slug) else {
            return vec![];
        };
        let infos = match result {
            Ok(infos) => infos,
            Err(error) => {
                detail.remote = Load::Failed(error);
                return vec![];
            }
        };
        let current = detail.seasons.get(detail.season).map(|s| s.folder.clone());
        detail.remote = Load::Ready(());
        detail.seasons.clear();
        for info in infos {
            let mut folder = naming::season_folder(&info.id, &info.label);
            if detail.seasons.iter().any(|s| s.folder == folder) {
                folder = format!("{folder} ({})", naming::season_folder("", &info.id));
            }
            detail.seasons.push(Season {
                folder,
                label: info.label.clone(),
                langs: info.langs.clone(),
                info: Some(info),
                ..Season::default()
            });
        }
        let folder = detail.folder.clone();
        let mut effects = vec![];
        if self.library.find(&folder).is_some() {
            effects = self.link_detail();
        }
        self.sync_local_seasons();
        let current = self.autoplay_season(slug).map_or(current, |index| {
            let (_, detail) = self.detail.as_ref()?;
            Some(detail.seasons.get(index)?.folder.clone())
        });
        let season = self
            .detail_of(slug)
            .and_then(|d| {
                d.seasons
                    .iter()
                    .position(|s| Some(&s.folder) == current.as_ref())
            })
            .unwrap_or(0);
        effects.extend(self.select_season(season));
        effects
    }

    /// Remember which folder holds this anime; positions follow.
    fn link_detail(&mut self) -> Effects {
        let Some((_, detail)) = &self.detail else {
            return vec![];
        };
        let Some(source) = &detail.source else {
            return vec![];
        };
        let seasons: Vec<(String, String)> = detail
            .seasons
            .iter()
            .filter_map(|s| Some((s.folder.clone(), s.info.as_ref()?.id.clone())))
            .collect();
        let before = self.links.clone();
        self.links.link(&detail.folder, &source.slug, &seasons);
        let mut effects = vec![];
        if self.links != before {
            effects.push(Effect::SaveLinks);
        }
        if self.follow_links() {
            effects.push(Effect::SaveProgress);
        }
        effects
    }

    fn select_season(&mut self, index: usize) -> Effects {
        let Some((_, detail)) = &mut self.detail else {
            return vec![];
        };
        if index != detail.season {
            detail.marked.clear();
            detail.episode = 0;
        }
        detail.season = index;
        let (Some(anime), Some(season)) = (detail.source.clone(), detail.seasons.get_mut(index))
        else {
            return vec![];
        };
        let Some(info) = season.info.clone() else {
            return vec![];
        };
        if season.probe == Load::Idle {
            season.probe = Load::Loading;
            return vec![Effect::ProbeLangs {
                anime,
                season: info,
            }];
        }
        self.load_episodes(index)
    }

    fn on_langs(&mut self, slug: &str, id: &str, result: Result<LangProbe, String>) -> Effects {
        let Some(detail) = self.detail_of(slug) else {
            return vec![];
        };
        let Some(index) = detail.season_index(id) else {
            return vec![];
        };
        let current = detail.season == index;
        let season = &mut detail.seasons[index];
        season.probe = Load::Ready(());
        match result {
            Ok(probe) => {
                season.langs = probe.langs;
                season.unverified = probe.unverified;
            }
            // The languages announced by the page are still usable.
            Err(_) => season.unverified = true,
        }
        // The user may have moved on: do not load a season nobody looks at.
        if current {
            self.load_episodes(index)
        } else {
            vec![]
        }
    }

    fn load_episodes(&mut self, index: usize) -> Effects {
        let Some((_, detail)) = &self.detail else {
            return vec![];
        };
        let wanted = self.wanted_lang(detail).to_string();
        let offered = self.offered_langs(detail, &detail.seasons[index]);
        let Some((_, detail)) = &mut self.detail else {
            return vec![];
        };
        let Some(anime) = detail.source.clone() else {
            return vec![];
        };
        let season = &mut detail.seasons[index];
        let Some(info) = &season.info else {
            return vec![];
        };
        if season.probe != Load::Ready(()) {
            return vec![];
        }
        season.lang = offered.contains(&wanted).then_some(wanted);
        // A language found only on the disk has nothing to load.
        let Some(lang) = season.lang.clone().filter(|l| season.langs.contains(l)) else {
            return vec![];
        };
        let episodes = season.episodes.entry(lang.clone()).or_default();
        if *episodes != Load::Idle {
            return vec![];
        }
        *episodes = Load::Loading;
        vec![Effect::LoadEpisodes {
            anime,
            season: info.id.clone(),
            lang,
        }]
    }

    fn on_episodes(
        &mut self,
        slug: &str,
        id: &str,
        lang: String,
        result: Result<Vec<Episode>, String>,
    ) {
        if let Some(detail) = self.detail_of(slug)
            && let Some(index) = detail.season_index(id)
        {
            let state = match result {
                Ok(episodes) => Load::Ready(episodes),
                Err(error) => Load::Failed(error),
            };
            detail.seasons[index].episodes.insert(lang, state);
        }
    }

    fn next_lang(&mut self) -> Effects {
        let Some(detail) = self.detail() else {
            return vec![];
        };
        let index = detail.season;
        let Some(season) = detail.seasons.get(index) else {
            return vec![];
        };
        let offered = self.offered_langs(detail, season);
        let on_source = season.info.is_some();
        // Without the source, playing falls back on any local file.
        let current = match on_source {
            true => season.lang.as_deref(),
            false => Some(self.current_lang(detail)),
        };
        let next = match offered.iter().position(|l| Some(l.as_str()) == current) {
            Some(i) => offered.get((i + 1) % offered.len()),
            None => offered.first(),
        };
        let next = next.filter(|l| Some(l.as_str()) != current).cloned();
        let unverified = season.unverified;
        let Some(lang) = next.filter(|_| on_source || offered.len() > 1) else {
            self.inform(if unverified {
                "Autres langues : vérification impossible"
            } else {
                "Pas d'autre langue pour cette saison"
            });
            return vec![];
        };
        let mut effects = vec![];
        if let Some(detail) = self.detail_mut() {
            detail.marked.clear();
            detail.seasons[index].lang = Some(lang.clone());
            if let Some(slug) = detail.source.as_ref().map(|s| s.slug.clone()) {
                self.links.langs.insert(slug, lang);
                effects.push(Effect::SaveLinks);
            }
        }
        effects.extend(self.load_episodes(index));
        effects
    }

    /// Languages of a season on the source, then those found on the disk only.
    pub fn offered_langs(&self, detail: &Detail, season: &Season) -> Vec<String> {
        let mut langs = season.langs.clone();
        let local = self
            .library
            .find(&detail.folder)
            .and_then(|anime| anime.seasons.iter().find(|s| s.folder == season.folder));
        for episode in local.into_iter().flat_map(|s| &s.episodes) {
            if !langs.contains(&episode.lang) {
                langs.push(episode.lang.clone());
            }
        }
        langs
    }

    /// Try again whatever failed.
    fn reload(&mut self) -> Effects {
        let Some(detail) = self.detail_mut() else {
            return vec![];
        };
        let index = detail.season;
        if let (Load::Failed(_), Some(source)) = (&detail.remote, detail.source.clone()) {
            detail.remote = Load::Loading;
            return vec![Effect::LoadSeasons(source)];
        }
        if matches!(detail.remote, Load::Failed(_)) {
            return self.find_source_again();
        }
        let Some(season) = detail.seasons.get_mut(index) else {
            return vec![];
        };
        if season.unverified || matches!(season.current_episodes(), Some(Load::Failed(_))) {
            season.probe = Load::Idle;
            season.unverified = false;
            season.forget_unfinished();
            return self.select_season(index);
        }
        vec![]
    }

    /// Look for the other episodes of a local anime.
    fn look_on_source(&mut self) -> Effects {
        let Some(detail) = self.detail_mut() else {
            return vec![];
        };
        if detail.remote != Load::Idle {
            return vec![];
        }
        if let Some(source) = detail.source.clone() {
            detail.remote = Load::Loading;
            return vec![Effect::LoadSeasons(source)];
        }
        if detail.from_tmdb {
            return self.open_pick();
        }
        self.search.input = detail.title.clone();
        self.tab = Tab::Search;
        self.search.focused = false;
        self.search_now()
    }

    // ---- Playing ----

    fn current_lang<'a>(&'a self, detail: &'a Detail) -> &'a str {
        detail
            .seasons
            .get(detail.season)
            .and_then(|s| s.lang.as_deref())
            .unwrap_or_else(|| self.wanted_lang(detail))
    }

    fn play_selected(&mut self, selected: usize) -> Effects {
        let Some(detail) = self.detail() else {
            return vec![];
        };
        let rows = self.rows(detail);
        let (Some(row), Some(season)) = (rows.get(selected), detail.seasons.get(detail.season))
        else {
            return vec![];
        };
        let key = self.key(detail, season, row.number);
        let name = match &detail.source {
            Some(source) => source.name.clone(),
            None => detail.title.clone(),
        };
        let lang = self.current_lang(detail);
        // A file in another language is only a fallback.
        let file = row.local.iter().find(|e| e.lang == lang);
        let file = file.or(row.local.first().filter(|_| row.remote.is_none()));
        if let Some(file) = file {
            let path = file.path.clone();
            return self.play_file(&path, key, name);
        }
        let Some(video) = row.remote.map(|e| e.video.clone()) else {
            return vec![];
        };
        if !video.is_playable() {
            let host = video.host();
            self.fail(format!(
                "Hébergeur non pris en charge ({host}). b : ouvrir dans le navigateur"
            ));
            return vec![];
        }
        let title = naming::file_stem(&detail.folder, &season.folder, row.number, lang);
        self.play(
            Media::Online(video),
            Playing {
                title,
                name,
                key,
                online: true,
            },
        )
    }

    fn play_file(&mut self, path: &Path, key: EpisodeKey, name: String) -> Effects {
        let title = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.play(
            Media::File(path.into()),
            Playing {
                title,
                name,
                key,
                online: false,
            },
        )
    }

    fn play(&mut self, media: Media, playing: Playing) -> Effects {
        if let Some(current) = &self.playing {
            let text = format!("Une lecture est déjà en cours : {}", current.title);
            self.inform(text);
            return vec![];
        }
        let (title, key) = (playing.title.clone(), playing.key.clone());
        self.playing = Some(playing);
        let start = self.progress.resume_at(&key);
        vec![Effect::Play {
            media,
            title,
            key,
            start,
        }]
    }

    fn on_played(&mut self, result: Result<(), String>) {
        let playing = self.playing.take();
        if let Err(error) = result {
            let online = playing.is_some_and(|p| p.online);
            let hint = if online {
                " · b : ouvrir dans le navigateur"
            } else {
                ""
            };
            self.fail(format!("{error}{hint}"));
        }
    }

    fn toggle_seen(&mut self, number: Option<u32>) -> Effects {
        let Some(detail) = self.detail() else {
            return vec![];
        };
        let (Some(number), Some(season)) = (number, detail.seasons.get(detail.season)) else {
            return vec![];
        };
        let numbers = if detail.marked.is_empty() {
            BTreeSet::from([number])
        } else {
            detail.marked.clone()
        };
        let keys: BTreeSet<_> = numbers
            .into_iter()
            .map(|n| self.key(detail, season, n))
            .collect();
        self.toggle_all_seen(keys)
    }

    fn toggle_all_seen(&mut self, keys: BTreeSet<EpisodeKey>) -> Effects {
        // A mixed selection becomes entirely seen.
        let all_seen = keys
            .iter()
            .all(|key| self.progress.state(key) == State::Seen);
        self.keep_home(|app| {
            for key in &keys {
                if all_seen || app.progress.state(key) != State::Seen {
                    app.progress.toggle_seen(key, now());
                }
            }
        });
        if let Some(detail) = self.detail_mut() {
            detail.marked.clear();
        }
        vec![Effect::SaveProgress]
    }

    // ---- Downloads ----

    fn download_selected_episodes(&mut self, selected: usize) -> Effects {
        if self.downloads_locked {
            self.fail("Les téléchargements sont gérés par une autre fenêtre d'ani-dl".into());
            return vec![];
        }
        let Some(detail) = self.detail() else {
            return vec![];
        };
        let Some(season) = detail.seasons.get(detail.season) else {
            return vec![];
        };
        let lang = self.current_lang(detail).to_string();
        let mut requests = vec![];
        let (mut present, mut unavailable) = (0, 0);
        for (i, row) in self.rows(detail).iter().enumerate() {
            let chosen = match detail.marked.is_empty() {
                true => i == selected,
                false => detail.marked.contains(&row.number),
            };
            if !chosen {
                continue;
            }
            match row.remote {
                _ if row.local.iter().any(|e| e.lang == lang) => present += 1,
                Some(episode) if episode.video.is_playable() => requests.push(Request {
                    title: naming::file_stem(&detail.folder, &season.folder, row.number, &lang),
                    key: self.key(detail, season, row.number),
                    lang: lang.clone(),
                    video: episode.video.clone(),
                    dir: self
                        .settings
                        .download_dir
                        .join(&detail.folder)
                        .join(&season.folder),
                }),
                _ => unavailable += 1,
            }
        }

        let mut added = 0;
        for request in requests {
            if self.queue.add(request) {
                added += 1;
            } else {
                present += 1;
            }
        }
        let mut parts = vec![format!("{added} ajouté(s) aux téléchargements")];
        if present > 0 {
            parts.push(format!("{present} déjà présent(s)"));
        }
        if unavailable > 0 {
            parts.push(format!("{unavailable} non téléchargeable(s)"));
        }
        self.inform(parts.join(", "));
        if added == 0 {
            return vec![];
        }
        if let Some(detail) = self.detail_mut() {
            detail.marked.clear();
        }
        let mut effects = self.link_detail();
        effects.extend(self.start_downloads());
        effects
    }

    fn start_downloads(&mut self) -> Effects {
        let started = self.queue.start_next(self.settings.parallel_downloads);
        let mut effects = vec![Effect::SaveDownloads];
        effects.extend(started.into_iter().map(|d| Effect::Download(Box::new(d))));
        effects
    }

    fn on_download_ended(&mut self, id: u64, outcome: Outcome) -> Effects {
        let title = self
            .queue
            .get(id)
            .map(|d| d.title.clone())
            .unwrap_or_default();
        let done = matches!(outcome, Outcome::Done { .. });
        if self.tab != Tab::Downloads {
            match &outcome {
                Outcome::Done { .. } => self.inform(format!("{title} est téléchargé")),
                Outcome::Failed(reason) => self.fail(format!("{title} : {reason}")),
                Outcome::Cancelled => {}
            }
        }
        self.queue.finish(id, outcome, now());
        let mut effects = self.start_downloads();
        if done {
            effects.extend(self.rescan());
        }
        effects
    }

    // ---- Others ----

    fn on_folder_checked(&mut self, path: PathBuf, exists: bool) -> Effects {
        let Some(Modal::AddFolder(picker)) = &mut self.modal else {
            return vec![];
        };
        if !exists {
            picker.error = Some(format!("{} n'est pas un dossier", path.display()));
            return vec![];
        }
        self.modal = self.pending_downloads_modal();
        if self.settings.all_dirs().contains(&path) {
            self.inform("Ce dossier est déjà dans la bibliothèque");
            return vec![];
        }
        let added = crate::format::path(&path);
        self.inform(format!("Dossier ajouté à la bibliothèque : {added}"));
        self.settings.library_dirs.push(path);
        let mut effects = vec![Effect::SaveSettings];
        effects.extend(self.rescan());
        effects
    }

    fn rescan(&mut self) -> Effects {
        self.scanning = true;
        vec![Effect::Scan(self.settings.all_dirs())]
    }

    fn ask_quit(&mut self) -> Effects {
        if self.queue.going() > 0 || self.playing.is_some() {
            self.modal = Some(Modal::Quit);
            return vec![];
        }
        self.quit()
    }

    pub fn quit(&mut self) -> Effects {
        self.queue.suspend();
        vec![Effect::SaveDownloads, Effect::Quit]
    }

    fn inform(&mut self, text: impl Into<String>) {
        self.log(text.into(), false);
    }

    fn fail(&mut self, text: String) {
        self.log(text, true);
    }

    fn log(&mut self, text: String, error: bool) {
        let before = self.journal.entries.len();
        self.journal.add(text, error, now());
        if let Some(Modal::Journal { selected, .. }) = &mut self.modal
            && before > 0
        {
            // The same message stays selected.
            *selected += self.journal.entries.len() - before;
        }
    }

    fn on_journal_key(&mut self, mut selected: usize, mut scroll: usize, code: KeyCode) {
        let before = selected;
        match code {
            KeyCode::Esc | KeyCode::Char('J' | 'q') => return,
            KeyCode::Char('x') | KeyCode::Delete | KeyCode::Backspace => {
                self.journal.remove(selected);
                scroll = 0;
            }
            KeyCode::Char('X') => self.journal.clear(),
            // First, the rest of a message taller than the window.
            KeyCode::Down | KeyCode::Char('j') if scroll < self.scroll_max => scroll += 1,
            KeyCode::Up | KeyCode::Char('k') if scroll > 0 => scroll -= 1,
            _ => step(&mut selected, self.journal.entries.len(), code),
        }
        selected = selected.min(self.journal.entries.len().saturating_sub(1));
        if selected != before {
            scroll = 0;
        }
        self.modal = Some(Modal::Journal { selected, scroll });
    }

    fn open_journal(&mut self) {
        self.journal.read();
        self.modal = Some(Modal::Journal {
            selected: 0,
            scroll: 0,
        });
    }

    /// Messages on screen. They wait behind the windows.
    pub fn shows_toasts(&self) -> bool {
        self.modal.is_none() && !self.journal.toasts.is_empty()
    }
}

impl Season {
    fn local(folder: &str) -> Self {
        let label = match naming::folder_number(folder) {
            Some(n) => format!("Saison {n}"),
            None => folder.into(),
        };
        Self {
            folder: folder.into(),
            label,
            ..Self::default()
        }
    }

    pub fn current_episodes(&self) -> Option<&Load<Vec<Episode>>> {
        self.episodes.get(self.lang.as_ref()?)
    }

    /// Requests that failed or were abandoned must be sent again.
    fn forget_unfinished(&mut self) {
        self.episodes
            .retain(|_, episodes| matches!(episodes, Load::Ready(_)));
        if self.probe == Load::Loading {
            self.probe = Load::Idle;
        }
    }
}

impl Detail {
    fn season_index(&self, id: &str) -> Option<usize> {
        self.seasons
            .iter()
            .position(|s| s.info.as_ref().is_some_and(|info| info.id == id))
    }
}

impl<'a> Row<'a> {
    /// The local file, in this language if possible.
    pub fn file(&self, lang: &str) -> Option<&'a LocalEpisode> {
        self.local
            .iter()
            .find(|e| e.lang == lang)
            .or(self.local.first())
            .copied()
    }
}

/// Move a selection with the arrows, `j`/`k`, the page keys, Home and End.
fn step(selected: &mut usize, len: usize, code: KeyCode) {
    let by = match code {
        KeyCode::Down | KeyCode::Char('j') => 1,
        KeyCode::Up | KeyCode::Char('k') => -1,
        KeyCode::PageDown => PAGE,
        KeyCode::PageUp => -PAGE,
        KeyCode::Home => isize::MIN,
        KeyCode::End => isize::MAX,
        _ => return,
    };
    *selected = selected
        .saturating_add_signed(by)
        .min(len.saturating_sub(1));
}

fn is_move(code: KeyCode) -> bool {
    let (mut middle, start) = (1, 1);
    step(&mut middle, 3, code);
    middle != start
}

/// Edit a text field. `true` if the text changed.
fn edit(input: &mut String, key: KeyEvent) -> bool {
    // Windows reports AltGr as Ctrl+Alt: that is a character, not a shortcut.
    let ctrl =
        key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Char('u') if ctrl => {
            let changed = !input.is_empty();
            input.clear();
            changed
        }
        KeyCode::Char(c) if !ctrl => {
            input.push(c);
            true
        }
        KeyCode::Backspace => input.pop().is_some(),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
