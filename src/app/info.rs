//! What TMDB tells about the anime on screen, and which title is which anime.

use super::{App, Detail, Effect, Effects, HomeItem, Load, Modal, Tab, edit, step};
use crate::library::LOCAL;
use crate::matching::{Choices, SourceMatch};
use crate::naming::{self, normalize_title};
use crate::posters::Poster;
use crate::process::now;
use crate::sources::{AnimeResult, Site};
use crate::tmdb::{CHECKED, Id, Sheet, Title, Token};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Ticks spent on an anime before asking about it: crossing a list quickly
/// sends no request.
const DELAY: u8 = 3;
const KEPT_POSTERS: usize = 40;

#[derive(Default)]
pub struct Tmdb {
    /// There is a key.
    pub enabled: bool,
    pub key_in_environment: bool,
    /// The terminal can show posters.
    pub images: bool,
    pub choices: Choices,
    pub trends: Load<Vec<Title>>,
    /// Title found for an anime of the source or a folder.
    guesses: HashMap<String, Load<Option<Id>>>,
    /// Every title received, for its summary.
    titles: HashMap<Id, Title>,
    sheets: HashMap<Id, Load<Sheet>>,
    /// Every name of these titles, normalized.
    names: HashMap<Id, HashSet<String>>,
    posters: HashMap<String, Load<Poster>>,
    focus: Option<Subject>,
    /// Ticks left before asking about `focus`.
    wait: u8,
}

/// The anime whose information is on screen.
#[derive(Debug, Clone, PartialEq)]
struct Subject {
    /// Slug, or `local:` id of a folder; `None` for a title not found on the
    /// source.
    key: Option<String>,
    name: String,
    title: Option<Id>,
}

#[derive(Debug, PartialEq)]
pub enum Info<'a> {
    Searching,
    /// No title is certain enough.
    Unknown,
    Failed(&'a str),
    Known {
        title: &'a Title,
        /// `None` as long as it is not loaded.
        sheet: Option<&'a Sheet>,
        error: Option<&'a str>,
    },
}

/// What the user is looking for in the `Pick` window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    Source,
    Title,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Candidate {
    Source(AnimeResult),
    Title(Title),
    /// No title at all.
    Nothing,
}

/// Window to correct the link between the source and TMDB.
#[derive(Debug, PartialEq)]
pub struct Pick {
    pub side: Side,
    pub input: String,
    pub candidates: Vec<Candidate>,
    pub selected: usize,
    pub loading: bool,
    pub error: Option<String>,
    seq: u64,
    due: Option<u8>,
}

impl Tmdb {
    pub fn new(enabled: bool, key_in_environment: bool, images: bool, choices: Choices) -> Self {
        Self {
            enabled,
            key_in_environment,
            images,
            choices,
            ..Self::default()
        }
    }

    fn title_of(&self, subject: &Subject) -> Load<Option<Id>> {
        let folder = || format!("{LOCAL}{}", normalize_title(&subject.name));
        let key = subject.key.as_deref();
        let choice = key.and_then(|key| {
            self.choices
                .get(key)
                .or_else(|| self.choices.get(&folder()))
        });
        match (choice, subject.title) {
            (Some(choice), _) => Load::Ready(choice.title),
            (None, Some(id)) => Load::Ready(Some(id)),
            (None, None) => key
                .and_then(|key| self.guesses.get(key).cloned())
                .unwrap_or_default(),
        }
    }

    pub(super) fn remember(&mut self, titles: &[Title]) {
        for title in titles {
            self.titles.entry(title.id).or_insert_with(|| title.clone());
        }
    }

    pub(super) fn forget_posters(&mut self) {
        self.posters.clear();
    }

    /// The offers depend on the country.
    pub(super) fn forget_sheets(&mut self) {
        self.sheets.clear();
    }

    fn receive_sheet(&mut self, id: Id, result: Result<Sheet, String>) {
        let sheet = match result {
            Ok(sheet) => {
                self.titles.insert(id, sheet.title.clone());
                let names = sheet.names.iter().map(|name| normalize_title(name));
                self.names.insert(id, names.collect());
                Load::Ready(sheet)
            }
            Err(error) => Load::Failed(error),
        };
        self.sheets.insert(id, sheet);
    }

    /// Names of the first titles, once all of them are known: two titles may
    /// have the same one.
    pub(super) fn names_of(&self, titles: &[Title]) -> HashMap<Id, HashSet<String>> {
        let mut found = HashMap::new();
        for title in titles.iter().take(CHECKED) {
            match (self.names.get(&title.id), self.sheets.get(&title.id)) {
                (Some(names), _) => {
                    found.insert(title.id, names.clone());
                }
                (None, Some(Load::Failed(_))) => {}
                _ => return HashMap::new(),
            }
        }
        found
    }

    pub fn poster(&self, title: &Title) -> Option<&Load<Poster>> {
        let path = title.poster.as_ref().filter(|_| self.images)?;
        let poster = self.posters.get(path).unwrap_or(&Load::Idle);
        Some(poster).filter(|poster| !matches!(poster, Load::Failed(_)))
    }
}

impl App {
    /// Information about the selected or open anime; `None` when there is
    /// nothing to tell.
    pub fn info(&self) -> Option<Info<'_>> {
        if !self.tmdb.enabled {
            return None;
        }
        let subject = self.subject()?;
        let id = match self.tmdb.title_of(&subject) {
            Load::Ready(Some(id)) => id,
            Load::Ready(None) => return Some(Info::Unknown),
            Load::Idle | Load::Loading => return Some(Info::Searching),
            Load::Failed(_) => {
                let guess = self.tmdb.guesses.get(subject.key.as_ref()?)?;
                return match guess {
                    Load::Failed(error) => Some(Info::Failed(error)),
                    _ => None,
                };
            }
        };
        let (sheet, error) = match self.tmdb.sheets.get(&id) {
            Some(Load::Ready(sheet)) => (Some(sheet), None),
            Some(Load::Failed(error)) => (None, Some(error.as_str())),
            _ => (None, None),
        };
        Some(match (self.tmdb.titles.get(&id), error) {
            (Some(title), error) => Info::Known {
                title,
                sheet,
                error,
            },
            (None, Some(error)) => Info::Failed(error),
            (None, None) => Info::Searching,
        })
    }

    fn subject(&self) -> Option<Subject> {
        if let Some(detail) = self.detail() {
            return Some(self.subject_of(detail));
        }
        match self.tab {
            Tab::Home => Some(match self.home_items().nth(self.home_selected)? {
                HomeItem::Resume(resume) if resume.name.is_empty() => return None,
                HomeItem::Resume(resume) => Subject {
                    key: Some(resume.key.anime.clone()),
                    name: resume.name.clone(),
                    title: None,
                },
                HomeItem::Recent(anime) => self.folder_subject(&anime.name),
                HomeItem::Trend(title) => Subject {
                    key: None,
                    name: title.name.clone(),
                    title: Some(title.id),
                },
            }),
            Tab::Search => {
                let line = self.search.lines.get(self.search.selected)?;
                let title = line.title.as_ref();
                Some(match &line.source {
                    Some(anime) => Subject {
                        key: Some(anime.slug.clone()),
                        name: anime.name.clone(),
                        title: title.map(|t| t.id),
                    },
                    None => Subject {
                        key: None,
                        name: title?.name.clone(),
                        title: Some(title?.id),
                    },
                })
            }
            Tab::Library => {
                let lines = self.tree.lines();
                Some(self.folder_subject(lines.get(self.library_selected)?.anime?))
            }
            _ => None,
        }
    }

    fn folder_subject(&self, name: &str) -> Subject {
        Subject {
            key: Some(self.links.ids(name, "").0),
            name: name.into(),
            title: None,
        }
    }

    fn subject_of(&self, detail: &Detail) -> Subject {
        let folder = self.folder_subject(&detail.folder);
        let key = match &detail.source {
            Some(source) => Some(source.slug.clone()),
            None => folder.key.filter(|_| !detail.from_tmdb),
        };
        Subject {
            key,
            name: detail.title.clone(),
            title: detail.tmdb,
        }
    }

    pub fn trends(&self) -> &[Title] {
        match &self.tmdb.trends {
            Load::Ready(titles) => titles,
            _ => &[],
        }
    }

    pub(super) fn load_trends(&mut self) -> Effects {
        self.tmdb.trends = Load::Loading;
        vec![Effect::LoadTrends]
    }

    pub(super) fn on_trends(&mut self, result: Result<Vec<Title>, String>) {
        let trends = match result {
            Ok(titles) => {
                self.tmdb.remember(&titles);
                Load::Ready(titles)
            }
            Err(error) => Load::Failed(error),
        };
        self.keep_home(|app| app.tmdb.trends = trends);
        if self.search.lines.is_empty() || self.search.ideas {
            self.suggest();
        }
    }

    /// Ask for what is missing about the anime on screen.
    pub(super) fn complete_info(&mut self) -> Effects {
        if !self.tmdb.enabled {
            return vec![];
        }
        let subject = self.subject();
        let doubt = subject.as_ref().is_some_and(|s| self.has_twin(s));
        let tmdb = &mut self.tmdb;
        if subject != tmdb.focus {
            tmdb.focus = subject;
            tmdb.wait = DELAY;
        }
        tmdb.wait = tmdb.wait.saturating_sub(1);
        let Some(subject) = tmdb.focus.clone().filter(|_| tmdb.wait == 0) else {
            return vec![];
        };
        let id = match (tmdb.title_of(&subject), subject.key) {
            (Load::Ready(Some(id)), _) => id,
            (Load::Idle, Some(key)) if doubt => {
                tmdb.guesses.insert(key, Load::Ready(None));
                return vec![];
            }
            (Load::Idle, Some(key)) => {
                tmdb.guesses.insert(key.clone(), Load::Loading);
                let name = naming::bare_title(&subject.name).to_string();
                return vec![Effect::Identify { key, name }];
            }
            _ => return vec![],
        };
        let mut effects = vec![];
        let sheet = tmdb.sheets.entry(id).or_default();
        if *sheet == Load::Idle {
            *sheet = Load::Loading;
            effects.push(Effect::LoadSheet(id));
        }
        let poster = tmdb.titles.get(&id).and_then(|t| t.poster.clone());
        if let Some(path) = poster.filter(|path| tmdb.images && !tmdb.posters.contains_key(path)) {
            tmdb.posters.insert(path.clone(), Load::Loading);
            effects.push(Effect::LoadPoster(path));
        }
        effects
    }

    /// Does the same site have another anime with this name?
    fn has_twin(&self, subject: &Subject) -> bool {
        let name = normalize_title(&subject.name);
        self.search.results.iter().any(|anime| {
            let key = subject.key.as_ref();
            key.is_some_and(|key| *key != anime.slug && Site::of(key) == anime.site())
                && normalize_title(&anime.name) == name
        }) && subject
            .key
            .as_ref()
            .is_some_and(|key| !key.starts_with(LOCAL))
    }

    pub(super) fn on_identified(&mut self, key: String, result: Result<Option<Sheet>, String>) {
        let guess = match result {
            Ok(Some(sheet)) => {
                let id = sheet.title.id;
                self.tmdb.receive_sheet(id, Ok(sheet));
                Load::Ready(Some(id))
            }
            Ok(None) => Load::Ready(None),
            Err(error) => Load::Failed(error),
        };
        self.tmdb.guesses.insert(key, guess);
    }

    pub(super) fn on_sheet(&mut self, id: Id, result: Result<Sheet, String>) {
        self.tmdb.receive_sheet(id, result);
        // Its names may be those of a result.
        if !self.search.stale {
            self.refresh_lines();
        }
    }

    /// Ask for the other names of the titles, if a result still has none.
    pub(super) fn check_names(&mut self) -> Effects {
        let search = &self.search;
        let mut lines = search.lines.iter();
        if search.stale || !lines.any(|l| l.source.is_some() && l.title.is_none()) {
            return vec![];
        }
        let mut effects = vec![];
        for title in search.titles.iter().take(CHECKED) {
            let sheet = self.tmdb.sheets.entry(title.id).or_default();
            if *sheet == Load::Idle && !self.tmdb.names.contains_key(&title.id) {
                *sheet = Load::Loading;
                effects.push(Effect::LoadSheet(title.id));
            }
        }
        effects
    }

    pub(super) fn on_poster(&mut self, path: String, result: Result<Poster, String>) {
        let current = match self.info() {
            Some(Info::Known { title, .. }) => title.poster.clone(),
            _ => None,
        };
        let posters = &mut self.tmdb.posters;
        if posters.len() >= KEPT_POSTERS {
            // They are still on the disk.
            posters.retain(|path, poster| {
                Some(path) == current.as_ref() || matches!(poster, Load::Loading)
            });
        }
        let poster = match result {
            Ok(poster) => Load::Ready(poster),
            Err(error) => Load::Failed(error),
        };
        posters.insert(path, poster);
    }

    /// `r`: failed requests are sent again.
    pub(super) fn retry_info(&mut self) -> Effects {
        let tmdb = &mut self.tmdb;
        tmdb.guesses.retain(|_, l| !matches!(l, Load::Failed(_)));
        tmdb.sheets.retain(|_, l| !matches!(l, Load::Failed(_)));
        tmdb.posters.retain(|_, l| !matches!(l, Load::Failed(_)));
        match tmdb.trends {
            Load::Failed(_) => self.load_trends(),
            _ => vec![],
        }
    }

    // ---- Opening a title ----

    /// Open a title found on TMDB, and look for it on the source.
    pub(super) fn open_title(&mut self, title: Title) -> Effects {
        self.tmdb.remember(std::slice::from_ref(&title));
        if let Some(anime) = self.tmdb.choices.source_of(title.id) {
            return self.open_on_source(anime, Some(title.id), true);
        }
        self.close_detail();
        let mut folder = naming::anime_folder(&title.name);
        if !self.may_be(&folder, title.id) {
            folder += &format!(" (TMDB {})", title.id.id);
        }
        let detail = Detail {
            title: title.name.clone(),
            source: None,
            tmdb: Some(title.id),
            from_tmdb: true,
            missing: false,
            near: vec![],
            near_shown: false,
            folder,
            remote: Load::Loading,
            seasons: vec![],
            season: 0,
            episode: 0,
            marked: BTreeSet::new(),
        };
        self.detail = Some((self.tab, detail));
        self.sync_local_seasons();
        vec![Effect::FindSource(title)]
    }

    /// Can the videos of this folder be those of this title? A folder linked to
    /// an anime of the source may hold a namesake.
    fn may_be(&self, folder: &str, title: Id) -> bool {
        match self.tmdb.title_of(&self.folder_subject(folder)) {
            Load::Ready(known) => known == Some(title),
            _ => self.links.slug(folder).is_none(),
        }
    }

    /// Search the source again for the open title.
    pub(super) fn find_source_again(&mut self) -> Effects {
        let Some(detail) = self.detail_mut() else {
            return vec![];
        };
        let Some(id) = detail.tmdb else {
            return vec![];
        };
        detail.remote = Load::Loading;
        let title = self.tmdb.titles.get(&id).cloned();
        title.map(Effect::FindSource).into_iter().collect()
    }

    pub(super) fn on_source_found(
        &mut self,
        id: Id,
        result: Result<SourceMatch, String>,
    ) -> Effects {
        let Some((tab, detail)) = &mut self.detail else {
            return vec![];
        };
        if detail.tmdb != Some(id) || detail.source.is_some() || detail.remote != Load::Loading {
            return vec![];
        }
        let tab = *tab;
        let mut found = match result {
            Ok(found) => found,
            Err(error) => {
                detail.remote = Load::Failed(error);
                return vec![];
            }
        };
        let choice = found
            .exact
            .as_ref()
            .and_then(|anime| self.tmdb.choices.get(&anime.slug));
        if choice.is_some_and(|choice| choice.title != Some(id)) {
            found.doubt();
        }
        if let Some(anime) = found.exact {
            let effects = self.open_on_source(anime, Some(id), true);
            // The user may be looking at another tab.
            if let Some((detail_tab, _)) = &mut self.detail {
                *detail_tab = tab;
            }
            return effects;
        }
        detail.remote = Load::Idle;
        detail.missing = true;
        detail.near = found.near;
        self.show_near();
        vec![]
    }

    /// Offer the close results as soon as the user is looking at the anime.
    pub(super) fn show_near(&mut self) {
        if self.modal.is_some() {
            return;
        }
        let Some(detail) = self.detail_mut() else {
            return;
        };
        if !detail.near.is_empty() && !detail.near_shown {
            detail.near_shown = true;
            self.modal = self.near_window();
        }
    }

    fn near_window(&self) -> Option<Modal> {
        let detail = self.detail().filter(|d| !d.near.is_empty())?;
        let candidates = detail.near.iter().cloned().map(Candidate::Source);
        Some(Modal::Pick(Pick {
            candidates: candidates.collect(),
            ..Pick::new(Side::Source, detail.title.clone())
        }))
    }

    // ---- Correcting a link ----

    /// `m`: from the source or the library, choose the title; from TMDB,
    /// choose the anime of the source.
    pub(super) fn open_pick(&mut self) -> Effects {
        let Some(detail) = self.detail() else {
            return vec![];
        };
        let side = match detail.from_tmdb {
            true => Side::Source,
            false => Side::Title,
        };
        if side == Side::Title && !self.tmdb.enabled {
            self.inform("Il faut d'abord une clé TMDB : K pour l'ajouter");
            return vec![];
        }
        if let Some(window) = self.near_window() {
            self.modal = Some(window);
            return vec![];
        }
        let mut pick = Pick::new(side, detail.title.clone());
        let effects = self.search_candidates(&mut pick);
        self.modal = Some(Modal::Pick(pick));
        effects
    }

    fn search_candidates(&mut self, pick: &mut Pick) -> Effects {
        pick.due = None;
        pick.error = None;
        self.pick_seq += 1;
        pick.seq = self.pick_seq;
        let query = pick.input.trim().to_string();
        pick.loading = !query.is_empty();
        if query.is_empty() {
            pick.candidates.clear();
            return vec![];
        }
        vec![Effect::PickSearch {
            seq: pick.seq,
            side: pick.side,
            query,
        }]
    }

    pub(super) fn on_pick_key(&mut self, mut pick: Pick, key: KeyEvent) -> Effects {
        let mut effects = vec![];
        match key.code {
            KeyCode::Esc => return vec![],
            KeyCode::Enter if pick.due.is_some() => effects = self.search_candidates(&mut pick),
            KeyCode::Enter if !pick.loading => {
                if let Some(candidate) = pick.candidates.get(pick.selected) {
                    return self.choose(candidate.clone());
                }
            }
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                step(&mut pick.selected, pick.candidates.len(), key.code);
            }
            _ => {
                if edit(&mut pick.input, key) {
                    pick.due = Some(super::SEARCH_DELAY);
                }
            }
        }
        self.modal = Some(Modal::Pick(pick));
        effects
    }

    pub(super) fn tick_pick(&mut self) -> Effects {
        let Some(Modal::Pick(Pick { due: Some(due), .. })) = &mut self.modal else {
            return vec![];
        };
        *due = due.saturating_sub(1);
        if *due > 0 {
            return vec![];
        }
        let Some(Modal::Pick(mut pick)) = self.modal.take() else {
            return vec![];
        };
        let effects = self.search_candidates(&mut pick);
        self.modal = Some(Modal::Pick(pick));
        effects
    }

    pub(super) fn on_picked(&mut self, seq: u64, result: Result<Vec<Candidate>, String>) {
        let Some(Modal::Pick(pick)) = &mut self.modal else {
            return;
        };
        if pick.seq != seq {
            return;
        }
        pick.loading = false;
        pick.selected = 0;
        pick.candidates.clear();
        match result {
            Ok(candidates) => pick.candidates = candidates,
            Err(error) => pick.error = Some(error),
        }
        if pick.side == Side::Title {
            pick.candidates.push(Candidate::Nothing);
        }
    }

    fn choose(&mut self, candidate: Candidate) -> Effects {
        let Some(detail) = self.detail() else {
            return vec![];
        };
        let subject = self.subject_of(detail);
        let mut effects = vec![Effect::SaveChoices];
        let title = match candidate {
            Candidate::Source(anime) => {
                let Some(id) = detail.tmdb else {
                    return vec![];
                };
                self.tmdb.choices.assign(&anime, id, now());
                effects.extend(self.open_on_source(anime, Some(id), true));
                None
            }
            Candidate::Title(title) => {
                self.tmdb.remember(std::slice::from_ref(&title));
                Some(Some(title.id))
            }
            Candidate::Nothing => Some(None),
        };
        if let (Some(title), Some(key)) = (title, subject.key) {
            let choices = &mut self.tmdb.choices;
            choices.set(&key, &subject.name, title, now());
        }
        self.refresh_lines();
        effects
    }

    // ---- Key ----

    pub(super) fn open_key(&mut self) {
        if self.tmdb.key_in_environment {
            return self.inform("La clé TMDB vient de la variable TMDB_TOKEN : change-la là-bas");
        }
        self.modal = Some(Modal::Key {
            input: String::new(),
            checking: false,
            error: None,
        });
    }

    pub(super) fn on_key_input(
        &mut self,
        mut input: String,
        checking: bool,
        key: KeyEvent,
    ) -> Effects {
        if key.code == KeyCode::Esc {
            return vec![];
        }
        let (mut checking, mut error, mut effects) = (checking, None, vec![]);
        if !checking {
            if key.code == KeyCode::Enter {
                match Token::parse(&input) {
                    Ok(token) => {
                        checking = true;
                        effects.push(Effect::CheckKey(token));
                    }
                    Err(e) => error = Some(e.to_string()),
                }
            } else {
                edit(&mut input, key);
            }
        }
        self.modal = Some(Modal::Key {
            input,
            checking,
            error,
        });
        effects
    }

    pub(super) fn on_key_checked(&mut self, token: Token, result: Result<(), String>) -> Effects {
        // Closed meanwhile: the user gave up.
        let Some(Modal::Key {
            input,
            checking: checking @ true,
            error,
        }) = &mut self.modal
        else {
            return vec![];
        };
        // Answer about a key typed before.
        if Token::parse(input).ok().as_ref() != Some(&token) {
            return vec![];
        }
        *checking = false;
        if let Err(reason) = result {
            *error = Some(reason);
            return vec![];
        }
        self.modal = None;
        self.tmdb.enabled = true;
        self.inform("Clé TMDB enregistrée");
        let mut effects = vec![Effect::UseKey(token)];
        self.retry_info();
        effects.extend(self.load_trends());
        if !self.search.input.is_empty() {
            effects.extend(self.search_now());
        }
        effects
    }
}

impl Pick {
    fn new(side: Side, input: String) -> Self {
        Self {
            side,
            input,
            candidates: vec![],
            selected: 0,
            loading: false,
            error: None,
            seq: 0,
            due: None,
        }
    }
}
