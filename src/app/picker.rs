//! Window browsing the disk to add a folder to the library.

use super::{App, Effect, Effects, Load, Modal, edit, step};
use crate::settings::expand_home;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use std::path::{Component, Path, PathBuf};

/// What is being typed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Field {
    /// A whole path, instead of browsing.
    Path,
    /// Name of a folder to create here.
    Name,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// Choose the current folder.
    Here,
    Parent,
    Folder(String),
}

#[derive(Debug, PartialEq)]
pub struct Picker {
    pub dir: PathBuf,
    /// Names of the folders inside, hidden ones included.
    pub folders: Load<Vec<String>>,
    pub selected: usize,
    pub hidden: bool,
    pub field: Option<(Field, String)>,
    pub error: Option<String>,
    /// Folder we came from, to select once its parent is known.
    from: Option<String>,
}

impl Picker {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            folders: Load::Loading,
            selected: 0,
            hidden: false,
            field: None,
            error: None,
            from: None,
        }
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = vec![Row::Here];
        if self.dir.parent().is_some() {
            rows.push(Row::Parent);
        }
        if let Load::Ready(names) = &self.folders {
            let shown = names.iter().filter(|n| self.hidden || !n.starts_with('.'));
            rows.extend(shown.cloned().map(Row::Folder));
        }
        rows
    }

    fn go(&mut self, dir: PathBuf) -> Effects {
        *self = Self {
            hidden: self.hidden,
            ..Self::new(dir.clone())
        };
        vec![Effect::ListFolder(dir)]
    }

    fn go_up(&mut self) -> Effects {
        let Some(parent) = self.dir.parent().map(Path::to_path_buf) else {
            return vec![];
        };
        let from = self.dir.file_name();
        let from = from.map(|name| name.to_string_lossy().into_owned());
        let effects = self.go(parent);
        self.from = from;
        effects
    }

    fn select(&mut self, name: &str) {
        let same = |row: &Row| matches!(row, Row::Folder(folder) if folder == name);
        self.selected = self.rows().iter().position(same).unwrap_or(0);
    }

    fn show_hidden(&mut self) {
        let current = self.rows().get(self.selected).cloned();
        self.hidden = !self.hidden;
        match current {
            Some(Row::Folder(name)) => self.select(&name),
            _ => self.selected = self.selected.min(self.rows().len() - 1),
        }
    }

    fn on_field_key(&mut self, field: Field, mut input: String, key: KeyEvent) -> Effects {
        match key.code {
            KeyCode::Esc => {
                self.error = None;
                return vec![];
            }
            KeyCode::Enter if field == Field::Path && !input.trim().is_empty() => {
                let path = self.dir.join(expand_home(&input));
                self.error = None;
                self.field = Some((field, input));
                return vec![Effect::CheckFolder(path)];
            }
            KeyCode::Enter if field == Field::Name => {
                let name = input.trim();
                let mut parts = Path::new(name).components();
                // One name, not a path leading elsewhere.
                let one = matches!(
                    (parts.next(), parts.next()),
                    (Some(Component::Normal(_)), None)
                );
                let effects = match one && !name.contains(['/', '\\']) {
                    true => vec![Effect::CreateFolder(self.dir.join(name))],
                    false => vec![],
                };
                self.error = effects
                    .is_empty()
                    .then(|| "Écris juste un nom, sans / ni ..".into());
                self.field = Some((field, input));
                return effects;
            }
            _ => {
                if edit(&mut input, key) {
                    self.error = None;
                }
            }
        }
        self.field = Some((field, input));
        vec![]
    }

    /// Add this folder, unless we already know it cannot be read.
    fn choose(&self) -> Effects {
        match self.folders {
            Load::Failed(_) => vec![],
            _ => vec![Effect::CheckFolder(self.dir.clone())],
        }
    }

    fn on_key(&mut self, key: KeyEvent) -> Effects {
        if let Some((field, input)) = self.field.take() {
            return self.on_field_key(field, input, key);
        }
        self.error = None;
        let rows = self.rows();
        match (key.code, rows.get(self.selected)) {
            (KeyCode::Enter, Some(Row::Here)) => return self.choose(),
            (KeyCode::Enter | KeyCode::Right, Some(Row::Folder(name))) => {
                return self.go(self.dir.join(name));
            }
            (KeyCode::Enter, Some(Row::Parent)) | (KeyCode::Left | KeyCode::Backspace, _) => {
                return self.go_up();
            }
            (KeyCode::Char('n'), _) => self.field = Some((Field::Name, String::new())),
            // Also how a pasted path starts.
            (KeyCode::Char(c @ ('/' | '~')), _) => self.field = Some((Field::Path, c.into())),
            (KeyCode::Char('.'), _) => self.show_hidden(),
            (code, _) => step(&mut self.selected, rows.len(), code),
        }
        vec![]
    }
}

impl App {
    /// Browse from the folder around the last one added: the next one is often
    /// next to it.
    pub(super) fn add_folder(&mut self) -> Effects {
        let near = self.settings.library_dirs.last();
        let near = near.and_then(|dir| dir.parent()).map(Path::to_path_buf);
        self.browse(near.unwrap_or_else(|| expand_home("~")))
    }

    pub(super) fn browse(&mut self, dir: PathBuf) -> Effects {
        self.modal = Some(Modal::AddFolder(Picker::new(dir.clone())));
        vec![Effect::ListFolder(dir)]
    }

    pub(super) fn on_picker_key(&mut self, mut picker: Picker, key: KeyEvent) -> Effects {
        if picker.field.is_none() && matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
            return vec![];
        }
        let effects = picker.on_key(key);
        self.modal = Some(Modal::AddFolder(picker));
        effects
    }

    pub(super) fn on_folder_listed(&mut self, path: PathBuf, result: Result<Vec<String>, String>) {
        let Some(Modal::AddFolder(picker)) = &mut self.modal else {
            return;
        };
        if picker.dir != path {
            return;
        }
        picker.folders = match result {
            Ok(names) => Load::Ready(names),
            Err(error) => Load::Failed(error),
        };
        if let Some(name) = picker.from.take() {
            picker.select(&name);
        }
    }

    pub(super) fn on_folder_created(
        &mut self,
        path: PathBuf,
        result: Result<(), String>,
    ) -> Effects {
        let Some(Modal::AddFolder(picker)) = &mut self.modal else {
            return vec![];
        };
        match result {
            Ok(()) if path.parent() == Some(&picker.dir) => picker.go(path),
            Ok(()) => vec![],
            Err(error) => {
                picker.error = Some(error);
                vec![]
            }
        }
    }
}
