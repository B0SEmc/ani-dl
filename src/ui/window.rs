//! Windows opened over a tab.

use super::theme::Theme;
use super::{
    Keys, about, draw_frame, draw_keys, draw_list, journal, panel, picker, sheet, wrapped_height,
};
use crate::app::{App, Hit, Modal};
use crate::format;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Text};
use ratatui::widgets::{Clear, Paragraph, Wrap};

const PICK_HEIGHT: u16 = 18;

const HELP: &str = "\
# Partout
1-4, Tab      changer d'onglet      /       chercher
↑↓ ou j k     choisir               ⏎       ouvrir ou lire
i             agrandir la fiche     ,       réglages
Échap         revenir               q       quitter
A             à propos              K       clé TMDB
J             journal des messages  ← →     déplier un dossier
Souris : clic pour choisir, second clic pour ouvrir, molette pour défiler

# Fiche d'un anime
← →           changer de saison     l       changer de langue
Espace        sélectionner          a       tout sélectionner
t             télécharger           v       vu / non vu
D             supprimer la vidéo    b       ouvrir dans le navigateur
s             chercher la suite     r       réessayer
m             corriger la fiche

Épisodes :  · non vu   ▶ commencé   ✓ vu   ■ sélectionné
Un problème avec mpv ou yt-dlp ? Lance : ani-dl doctor";

const NARROW_HELP: &str = "\
# Partout
1-4, Tab  changer d'onglet
/         chercher
↑↓, j k   choisir
⏎         ouvrir ou lire
i         agrandir la fiche
,         réglages
K         clé TMDB
A         à propos
J         journal des messages
Échap     revenir
q         quitter

# Bibliothèque
← →       plier, déplier
v         vu / non vu
D         supprimer la vidéo
a         ajouter un dossier
x         retirer un dossier

# Fiche d'un anime
← →       changer de saison
l         changer de langue
Espace    sélectionner
a         tout sélectionner
t         télécharger
v         vu / non vu
D         supprimer la vidéo
b         ouvrir dans le navigateur
s         chercher la suite
r         réessayer
m         corriger la fiche

# Téléchargements
p         pause / reprendre
x         annuler

# Épisodes
·  non vu       ▶  commencé
✓  vu           ■  sélectionné

mpv ou yt-dlp en panne ?
Lance : ani-dl doctor";

const YES_NO: Keys = &[("o", "oui"), ("n", "non")];

pub fn draw(frame: &mut Frame, app: &App, modal: &Modal, theme: &Theme) {
    match modal {
        Modal::Settings(panel) => return panel::draw(frame, app, panel, theme),
        Modal::AddFolder(picker) => return picker::draw(frame, app, picker, theme),
        Modal::Help {
            about: true,
            scroll,
        } => return about::draw(frame, theme, *scroll),
        Modal::Journal { selected, scroll } => {
            return journal::draw(frame, &app.journal, *selected, *scroll, theme);
        }
        _ => {}
    }
    let area = frame.area();
    let width = area.width.saturating_sub(4).min(76);
    let (title, text, keys): (_, _, Keys) = match modal {
        Modal::Help { about: false, .. } => {
            let help = if width < 74 { NARROW_HELP } else { HELP };
            let icons = match app.icons() {
                true => {
                    "Icônes : Nerd Font (\u{f015} \u{f02d} \u{f06d}). Des carrés ? Appuie sur i"
                }
                false => "Icônes : simples. i pour les icônes Nerd Font",
            };
            let keys = &[("Échap", "fermer"), ("←→", "à propos"), ("i", "icônes")];
            ("aide", format!("{help}\n{icons}"), keys)
        }
        Modal::Welcome => (
            "bienvenue ようこそ",
            format!(
                "Les vidéos téléchargées vont dans :\n{}\n\n\
                 Rien n'a été déplacé : ajoute tes anciens dossiers pour les voir dans la bibliothèque.",
                format::path(&app.settings.download_dir)
            ),
            &[("a", "ajouter un dossier"), ("⏎", "ok")],
        ),
        Modal::RemoveFolder { .. } => (
            "retirer un dossier",
            String::new(),
            &[("⏎", "retirer"), ("↑↓", "choisir"), ("Échap", "annuler")],
        ),
        Modal::Delete(path) => (
            "supprimer cette vidéo ?",
            format!("{}\n\nElle ira à la corbeille.", path.display()),
            YES_NO,
        ),
        Modal::ResumeDownloads => (
            "téléchargements interrompus",
            format!(
                "{} téléchargement(s) n'ont pas pu se terminer. Les reprendre maintenant ?",
                app.queue.held()
            ),
            YES_NO,
        ),
        Modal::Key {
            input,
            checking,
            error,
        } => (
            "clé TMDB",
            sheet::key_window(input, *checking, error.as_deref()),
            &[
                ("⏎", "vérifier"),
                ("Ctrl-U", "effacer"),
                ("Échap", "annuler"),
            ],
        ),
        // Its list is drawn below, in a window of the same height each time.
        Modal::Pick(pick) => (
            sheet::pick_title(pick.side),
            String::new(),
            &[("⏎", "valider"), ("↑↓", "choisir"), ("Échap", "fermer")],
        ),
        Modal::Settings(_) | Modal::AddFolder(_) | Modal::Help { .. } | Modal::Journal { .. } => {
            return;
        }
        Modal::Quit => {
            let mut text = String::new();
            let running = app.queue.going();
            if running > 0 {
                text += &format!(
                    "{running} téléchargement(s) en cours : tu pourras les reprendre au prochain lancement.\n"
                );
            }
            if let Some(playing) = &app.playing {
                text += &format!("La lecture de {} sera arrêtée.\n", playing.title);
            }
            if text.is_empty() {
                text = "またね ! À la prochaine.".into();
            }
            ("quitter ?", text, YES_NO)
        }
    };

    let paragraph = Paragraph::new(styled(&text, theme)).wrap(Wrap { trim: false });
    let lines = wrapped_height(&paragraph, width.saturating_sub(4));
    let height = match modal {
        Modal::Pick(_) => PICK_HEIGHT,
        Modal::RemoveFolder { .. } => (app.settings.library_dirs.len() as u16 + 6).min(16),
        // Borders, empty line, keys.
        _ => lines + 4,
    };
    let height = height.min(area.height);
    let inner = open(frame, title, width, height, theme);
    // A small window needs its lines more than some air.
    let air = u16::from(inner.height > lines + 1);
    let [body, _, footer] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(air),
        Constraint::Length(1),
    ])
    .areas(inner);
    draw_keys(frame, footer, keys, theme);
    if let Modal::Pick(pick) = modal {
        return sheet::draw_pick(frame, body, pick, theme);
    }
    if let Modal::RemoveFolder { selected } = modal {
        let info = Paragraph::new("Retirer un dossier ne supprime aucune vidéo.")
            .style(theme.dim())
            .wrap(Wrap { trim: true });
        let note_h = wrapped_height(&info, body.width).min(body.height.saturating_sub(1));
        let [list, note] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(note_h)]).areas(body);
        let dirs = &app.settings.library_dirs;
        draw_list(frame, list, theme, dirs.len(), Some(*selected), |i| {
            (Line::from(format::path(&dirs[i])), Some(Hit::Row(i)))
        });
        frame.render_widget(info, note);
        return;
    }
    // While typing, the end matters.
    let wanted = match modal {
        Modal::Help { scroll, .. } => *scroll,
        // Until then, the instructions do.
        Modal::Key { input, error, .. } if input.is_empty() && error.is_none() => 0,
        Modal::Key { .. } => usize::MAX,
        _ => 0,
    };
    let scroll = theme.scrolled(wanted, lines.into(), body.height);
    frame.render_widget(paragraph.scroll((scroll, 0)), body);
    if lines > body.height && matches!(modal, Modal::Help { .. }) {
        let more = usize::from(scroll) + usize::from(body.height) < usize::from(lines);
        let mark = Line::from(if more { "↓" } else { "↑" }).style(theme.accent());
        frame.render_widget(mark, Rect::new(body.right() - 1, footer.y, 1, 1));
    }
}

/// `# title` lines and errors have their own color.
fn styled(text: &str, theme: &Theme) -> Text<'static> {
    let lines = text.split('\n').map(|line| match line.strip_prefix("# ") {
        Some(title) => Line::from(theme.gradient(title)),
        None if line.starts_with('✗') => Line::from(line.to_string()).style(theme.error()),
        None => Line::from(line.to_string()),
    });
    lines.collect::<Vec<_>>().into()
}

/// Empty window in the middle of the screen. Gives the room inside.
pub fn open(frame: &mut Frame, title: &str, width: u16, height: u16, theme: &Theme) -> Rect {
    let area = frame.area();
    let popup = Rect::new(
        (area.width - width) / 2,
        (area.height - height) / 2,
        width,
        height,
    );
    theme.cover();
    frame.render_widget(Clear, popup);
    let inner = draw_frame(frame, popup, title, theme);
    Rect {
        x: inner.x + 1,
        width: inner.width - 2,
        ..inner
    }
}
