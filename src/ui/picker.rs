//! Window browsing the disk to add a folder to the library.

use super::theme::{Icon, Theme};
use super::{Keys, cut, draw_keys, draw_list, end_of, spinner, window};
use crate::app::picker::{Field, Picker, Row};
use crate::app::{App, Hit, Load};
use crate::format;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::text::{Line, Span};

const WIDTH: u16 = 76;
const HEIGHT: u16 = 20;

pub fn draw(frame: &mut Frame, app: &App, picker: &Picker, theme: &Theme) {
    let area = frame.area();
    let width = area.width.saturating_sub(4).min(WIDTH);
    let height = area.height.saturating_sub(2).min(HEIGHT);
    let inner = window::open(frame, "ajouter un dossier", width, height, theme);
    let [top, _, body, note, _, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(u16::from(inner.height > 10)),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(u16::from(inner.height > 10)),
        Constraint::Length(1),
    ])
    .areas(inner);

    let room = usize::from(inner.width);
    let dir = format::path(&picker.dir);
    let shown = match Span::raw(&dir).width() > room {
        true => format!("…{}", end_of(&dir, inner.width)),
        false => dir,
    };
    let mut title = vec![Span::styled(theme.icon(Icon::Open), theme.second())];
    title.extend(theme.gradient(&shown));
    if picker.folders == Load::Loading {
        title.push(Span::styled(format!(" {}", spinner(theme)), theme.second()));
    }
    frame.render_widget(Line::from(title), top);

    let rows = picker.rows();
    let dirs = app.settings.all_dirs();
    draw_list(frame, body, theme, rows.len(), Some(picker.selected), |i| {
        let line = match &rows[i] {
            Row::Here => Line::from("✓ choisir ce dossier").style(theme.good()),
            Row::Parent => Line::from("← dossier parent").style(theme.dim()),
            Row::Folder(name) => {
                let known = dirs.contains(&picker.dir.join(name));
                let known = if known { "  dans la bibliothèque" } else { "" };
                Line::from(vec![
                    Span::styled(theme.icon(Icon::Folder), theme.second()),
                    Span::raw(format!("{name}{}", std::path::MAIN_SEPARATOR)),
                    Span::styled(known, theme.dim()),
                ])
            }
        };
        // Not while typing: a click would send the text.
        (line, picker.field.is_none().then_some(Hit::Row(i)))
    });

    let empty = rows.iter().all(|row| !matches!(row, Row::Folder(_)));
    let line = match (&picker.error, &picker.field, &picker.folders) {
        (Some(error), ..) | (None, None, Load::Failed(error)) => {
            Line::from(cut(&format!("✗ {error}"), room)).style(theme.error())
        }
        (None, Some((field, input)), _) => {
            let name = match field {
                Field::Name => "Nouveau dossier : ",
                Field::Path => "Chemin : ",
            };
            let rest = inner.width.saturating_sub(name.chars().count() as u16);
            Line::from(vec![
                Span::styled(name, theme.second()),
                Span::raw(format!("{}█", end_of(input, rest))),
            ])
        }
        (None, None, Load::Ready(_)) if empty => Line::from("Aucun dossier ici").style(theme.dim()),
        _ => Line::default(),
    };
    frame.render_widget(line, note);
    draw_keys(frame, footer, keys(picker, &rows), theme);
}

fn keys(picker: &Picker, rows: &[Row]) -> Keys {
    match (&picker.field, rows.get(picker.selected)) {
        (Some((Field::Name, _)), _) => {
            &[("⏎", "créer"), ("Ctrl-U", "effacer"), ("Échap", "retour")]
        }
        (Some((Field::Path, _)), _) => {
            &[("⏎", "ajouter"), ("Ctrl-U", "effacer"), ("Échap", "retour")]
        }
        (None, Some(Row::Here)) => &[
            ("⏎", "choisir"),
            ("n", "nouveau"),
            ("←", "remonter"),
            ("/", "chemin"),
            (".", "cachés"),
            ("Échap", "annuler"),
        ],
        _ => &[
            ("⏎", "ouvrir"),
            ("n", "nouveau"),
            ("←", "remonter"),
            ("/", "chemin"),
            (".", "cachés"),
            ("Échap", "annuler"),
        ],
    }
}
