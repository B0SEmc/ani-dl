//! The settings window.

use super::theme::{Icon, Theme};
use super::{Keys, bold, draw_keys, draw_list, end_of, window};
use crate::app::{App, Choice, Hit, Panel};
use crate::format;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

/// Columns of the names.
const NAMES: usize = 20;

pub fn draw(frame: &mut Frame, app: &App, panel: &Panel, theme: &Theme) {
    let options = app.options();
    // Either the title of a section, or the index of an option.
    let mut lines: Vec<Result<usize, Line>> = vec![];
    for (i, option) in options.iter().enumerate() {
        let section = match option {
            Choice::Icons => Some((Icon::Settings, "表示", "Affichage")),
            Choice::Language => Some((Icon::Search, "再生", "Lecture")),
            Choice::Parallel => Some((Icon::Download, "保存", "Téléchargements")),
            Choice::Folder(0) => Some((Icon::Folder, "書庫", "Autres dossiers de vidéos")),
            Choice::AddFolder if app.settings.library_dirs.is_empty() => {
                Some((Icon::Folder, "書庫", "Autres dossiers de vidéos"))
            }
            Choice::Key => Some((Icon::Key, "鍵", "TMDB")),
            Choice::About => Some((Icon::Home, "情報", "À propos")),
            _ => None,
        };
        if let Some((icon, japanese, title)) = section {
            lines.push(Err(Line::from(theme.section(icon, japanese, title))));
        }
        lines.push(Ok(i));
    }

    let area = frame.area();
    let width = area.width.saturating_sub(4).min(72);
    // Borders, explanation, keys.
    let height = (lines.len() as u16 + 6).min(area.height);
    let inner = window::open(frame, "réglages 設定", width, height, theme);
    let [list, _, about, footer] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(u16::from(inner.height > 14)),
        Constraint::Length(2),
        Constraint::Length(1),
    ])
    .areas(inner);

    let selected = panel.selected.min(options.len() - 1);
    let option = options[selected];
    let current = lines.iter().position(|line| *line == Ok(selected));
    draw_list(frame, list, theme, lines.len(), current, |i| {
        match &lines[i] {
            Err(title) => (title.clone(), None),
            Ok(i) => {
                let input = panel.input.as_deref().filter(|_| *i == selected);
                let line = option_line(app, options[*i], input, list, theme);
                (line, Some(Hit::Row(*i)))
            }
        }
    });

    let (text, style) = match &panel.error {
        Some(error) => (format!("✗ {error}"), theme.error()),
        None => (explain(option).to_string(), theme.dim()),
    };
    let text = Paragraph::new(text).style(style).wrap(Wrap { trim: true });
    frame.render_widget(text, about);
    let keys: Keys = match option {
        _ if panel.input.is_some() => &[
            ("⏎", "valider"),
            ("Ctrl-U", "effacer"),
            ("Échap", "annuler"),
        ],
        Choice::Downloads => &[("⏎", "modifier"), ("↑↓", "choisir"), ("Échap", "fermer")],
        Choice::AddFolder | Choice::Key => {
            &[("⏎", "ajouter"), ("↑↓", "choisir"), ("Échap", "fermer")]
        }
        Choice::About => &[("⏎", "à propos"), ("↑↓", "choisir"), ("Échap", "fermer")],
        Choice::Folder(_) => &[("x", "retirer"), ("↑↓", "choisir"), ("Échap", "fermer")],
        _ => &[("←→", "changer"), ("↑↓", "choisir"), ("Échap", "fermer")],
    };
    draw_keys(frame, footer, keys, theme);
}

fn option_line(
    app: &App,
    option: Choice,
    input: Option<&str>,
    area: Rect,
    theme: &Theme,
) -> Line<'static> {
    let settings = &app.settings;
    let yes_no = |on: bool| if on { "oui" } else { "non" }.to_string();
    let (name, value) = match option {
        Choice::Icons => (
            "Icônes",
            match (settings.icons.as_str(), app.icons()) {
                ("nerd", _) => "Nerd Font",
                ("simple", _) => "simples",
                (_, true) => "auto (Nerd Font)",
                (_, false) => "auto (simples)",
            }
            .to_string(),
        ),
        Choice::Animations => ("Animations", yes_no(settings.animations)),
        Choice::Images => (
            "Affiches",
            match settings.images.as_str() {
                "blocs" => "blocs de couleur",
                "non" => "non",
                _ => "auto",
            }
            .to_string(),
        ),
        Choice::Mouse => ("Souris", yes_no(settings.mouse)),
        Choice::Language => ("Langue préférée", settings.language.to_uppercase()),
        Choice::Country => ("Où regarder", settings.country.to_uppercase()),
        Choice::Parallel => ("En même temps", settings.parallel_downloads.to_string()),
        Choice::Downloads => ("Dossier", format::path(&settings.download_dir)),
        Choice::Folder(i) => {
            let path = settings.library_dirs.get(i);
            let path = path.map(|dir| format::path(dir)).unwrap_or_default();
            return Line::from(format!("  {path}"));
        }
        Choice::AddFolder => return Line::from("  + ajouter un dossier"),
        Choice::About => ("Version", env!("CARGO_PKG_VERSION").to_string()),
        Choice::Key => (
            "Clé",
            match (app.tmdb.key_in_environment, app.tmdb.enabled) {
                (true, _) => "vient de TMDB_TOKEN",
                (false, true) => "✓ ajoutée",
                (false, false) => "absente",
            }
            .to_string(),
        ),
    };
    let padding = " ".repeat(NAMES.saturating_sub(name.chars().count()));
    let mut line = vec![Span::raw(format!("  {name}{padding}"))];
    if let Some(input) = input {
        let shown = end_of(input, area.width.saturating_sub(NAMES as u16));
        line.push(Span::styled(shown, bold()));
        line.push(Span::styled("█", theme.accent()));
    } else if matches!(option, Choice::Downloads | Choice::Key | Choice::About) {
        line.push(Span::styled(value, theme.second()));
    } else {
        line.push(Span::styled("‹ ", theme.accent()));
        line.push(Span::styled(value, theme.second()));
        line.push(Span::styled(" ›", theme.accent()));
    }
    Line::from(line)
}

fn explain(option: Choice) -> &'static str {
    match option {
        Choice::Icons => "Des carrés à la place des icônes ? Choisis « simples ».",
        Choice::Animations => "Logo, transitions et mascotte. L'app se met en veille après 20 s.",
        Choice::Images => "Vraies images dans Ghostty, kitty, iTerm2 et WezTerm, blocs ailleurs.",
        Choice::Mouse => "Sans la souris, le terminal retrouve sa sélection de texte habituelle.",
        Choice::Language => "Utilisée par défaut. l la change pour un seul anime.",
        Choice::Country => "Pays des plateformes affichées dans « Où regarder ».",
        Choice::Parallel => "Nombre de téléchargements en même temps, de 1 à 6.",
        Choice::Downloads => "Pour les prochains téléchargements. Rien n'est déplacé.",
        Choice::Folder(_) => "Retirer un dossier de la bibliothèque ne supprime aucune vidéo.",
        Choice::AddFolder => "Ses vidéos apparaîtront dans la bibliothèque.",
        Choice::About => "Le projet, sa licence et l'origine des données.",
        Choice::Key => "Gratuite. Elle ajoute les fiches, les affiches et les tendances.",
    }
}
