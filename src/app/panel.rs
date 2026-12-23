//! The settings window: every change is applied and saved at once.

use super::{App, Effect, Effects, Load, Modal, edit, step};
use crate::settings::expand_home;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Icons,
    Animations,
    Images,
    Mouse,
    Language,
    Country,
    Parallel,
    Downloads,
    /// Extra folder of the library.
    Folder(usize),
    AddFolder,
    Key,
    About,
}

#[derive(Debug, Default, PartialEq)]
pub struct Panel {
    pub selected: usize,
    /// Text being typed for the selected line.
    pub input: Option<String>,
    pub error: Option<String>,
}

/// Page of the project.
pub const PROJECT: &str = env!("CARGO_PKG_REPOSITORY");
const LANGUAGES: [&str; 3] = ["vostfr", "vf", "va"];
const COUNTRIES: [&str; 5] = ["FR", "BE", "CH", "LU", "CA"];
const ICONS: [&str; 3] = ["auto", "nerd", "simple"];
const IMAGES: [&str; 3] = ["auto", "blocs", "non"];
const MAX_PARALLEL: usize = 6;

/// Value before or after the current one. An unknown value leads to the first.
fn cycle(values: &[&str], current: &mut String, forward: bool) {
    let last = values.len() - 1;
    let next = match values.iter().position(|v| v.eq_ignore_ascii_case(current)) {
        Some(i) if forward => (i + 1) % values.len(),
        Some(i) => i.checked_sub(1).unwrap_or(last),
        None => 0,
    };
    *current = values[next].into();
}

impl App {
    pub fn options(&self) -> Vec<Choice> {
        use Choice::*;
        let mut options = vec![
            Icons, Animations, Images, Mouse, Language, Country, Parallel, Downloads,
        ];
        options.extend((0..self.settings.library_dirs.len()).map(Folder));
        options.extend([AddFolder, Key, About]);
        options
    }

    pub(super) fn open_about(&mut self) {
        self.modal = Some(Modal::Help {
            about: true,
            scroll: 0,
        });
    }

    pub(super) fn open_panel(&mut self) {
        self.modal = Some(Modal::Settings(Panel::default()));
    }

    pub(super) fn on_panel_key(&mut self, mut panel: Panel, key: KeyEvent) -> Effects {
        let options = self.options();
        panel.selected = panel.selected.min(options.len() - 1);
        let option = options[panel.selected];
        panel.error = None;
        if let Some(mut input) = panel.input.take() {
            let mut effects = vec![];
            match key.code {
                KeyCode::Esc => {}
                KeyCode::Enter => match self.typed(option, &input) {
                    Ok(done) => effects = done,
                    Err(error) => (panel.input, panel.error) = (Some(input), Some(error)),
                },
                _ => {
                    edit(&mut input, key);
                    panel.input = Some(input);
                }
            }
            self.modal = Some(Modal::Settings(panel));
            return effects;
        }

        let mut effects = vec![];
        match (key.code, option) {
            (KeyCode::Esc | KeyCode::Char('q' | ','), _) => return vec![],
            (KeyCode::Enter, Choice::Downloads) => {
                panel.input = Some(self.settings.download_dir.display().to_string());
            }
            (KeyCode::Enter, Choice::AddFolder) => {
                self.back_to_panel = Some(panel.selected);
                self.modal = Some(Modal::AddFolder {
                    input: String::new(),
                    error: None,
                });
                return vec![];
            }
            (KeyCode::Enter, Choice::About) => {
                self.back_to_panel = Some(panel.selected);
                self.open_about();
                return vec![];
            }
            (KeyCode::Enter, Choice::Key) => {
                self.back_to_panel = Some(panel.selected);
                self.open_key();
                return vec![];
            }
            (KeyCode::Char('x') | KeyCode::Delete | KeyCode::Backspace, Choice::Folder(i)) => {
                self.settings.library_dirs.remove(i);
                effects = vec![Effect::SaveSettings];
                effects.extend(self.rescan());
            }
            (KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right, _) => {
                effects = self.change(option, true);
            }
            (KeyCode::Left, _) => effects = self.change(option, false),
            (code, _) => step(&mut panel.selected, options.len(), code),
        }
        self.modal = Some(Modal::Settings(panel));
        effects
    }

    fn change(&mut self, option: Choice, forward: bool) -> Effects {
        self.tuned = true;
        let settings = &mut self.settings;
        let mut effects = vec![Effect::SaveSettings];
        match option {
            Choice::Icons => cycle(&ICONS, &mut settings.icons, forward),
            Choice::Animations => settings.animations = !settings.animations,
            Choice::Mouse => {
                settings.mouse = !settings.mouse;
                effects.push(Effect::UseMouse(settings.mouse));
            }
            Choice::Images => {
                cycle(&IMAGES, &mut settings.images, forward);
                effects.push(Effect::UseImages(settings.images.clone()));
                self.tmdb.forget_posters();
            }
            Choice::Language => cycle(&LANGUAGES, &mut settings.language, forward),
            Choice::Country => {
                cycle(&COUNTRIES, &mut settings.country, forward);
                effects.push(Effect::UseCountry(settings.country.clone()));
                self.tmdb.forget_sheets();
            }
            Choice::Parallel => {
                let count = settings.parallel_downloads;
                settings.parallel_downloads = match forward {
                    true => count % MAX_PARALLEL + 1,
                    false if count <= 1 => MAX_PARALLEL,
                    false => count - 1,
                };
                if !self.downloads_locked {
                    effects.extend(self.start_downloads());
                }
            }
            Choice::Downloads
            | Choice::Folder(_)
            | Choice::AddFolder
            | Choice::Key
            | Choice::About => {
                return vec![];
            }
        }
        effects
    }

    /// A text was typed for this option.
    fn typed(&mut self, option: Choice, input: &str) -> Result<Effects, String> {
        if option != Choice::Downloads {
            return Ok(vec![]);
        }
        if input.trim().is_empty() {
            return Err("Écris un dossier, par exemple ~/Videos/ani-dl".into());
        }
        let path = PathBuf::from(&self.current_dir).join(expand_home(input));
        if path.is_relative() {
            return Err("Écris le chemin complet du dossier".into());
        }
        let settings = &mut self.settings;
        if path == settings.download_dir {
            return Ok(vec![]);
        }
        let old = std::mem::replace(&mut settings.download_dir, path.clone());
        settings.library_dirs.retain(|dir| *dir != path);
        // The videos already there must not disappear from the library.
        let files = self.library.animes.iter().flat_map(|a| &a.seasons);
        let files = files.flat_map(|s| &s.episodes).map(|e| &e.path);
        let mut files = files.chain(&self.library.loose);
        if files.any(|file| file.starts_with(&old)) && !settings.library_dirs.contains(&old) {
            settings.library_dirs.insert(0, old);
            self.inform("Rien n'est déplacé : l'ancien dossier reste dans la bibliothèque");
        }
        let mut effects = vec![Effect::SaveSettings];
        effects.extend(self.rescan());
        Ok(effects)
    }

    /// Icons in use: `auto` follows the fonts of the system.
    pub fn icons(&self) -> bool {
        match self.settings.icons.as_str() {
            "nerd" => true,
            "simple" => false,
            _ => self.nerd_font,
        }
    }

    /// First steps of a new user: what to do, its key, and whether it is done.
    pub fn quests(&self) -> [(&'static str, char, bool); 4] {
        let watched = !self.progress.is_empty() || !self.queue.sorted().is_empty();
        [
            ("Trouver un premier anime", '/', watched),
            (
                "Ajouter un dossier de vidéos",
                'a',
                !self.library.is_empty(),
            ),
            ("Invoquer les affiches TMDB", 'K', self.tmdb.enabled),
            ("Régler l'app à ton goût", ',', self.tuned),
        ]
    }

    /// Without a query, the search tab offers the trends.
    pub(super) fn suggest(&mut self) {
        if !self.search.input.trim().is_empty() {
            return;
        }
        let trends = match &self.tmdb.trends {
            Load::Ready(titles) => titles.as_slice(),
            _ => &[],
        };
        let lines = crate::matching::merge(&[], trends, &self.tmdb.choices);
        self.search.ideas = !lines.is_empty();
        self.search.lines = lines;
        self.search.selected = 0;
    }
}
