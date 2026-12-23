//! The "à propos" window: version, project, and where the data comes from.

use super::theme::{Icon, Theme};
use super::{Keys, bold, draw_keys, logo, window, wrapped_height};
use crate::app::{Hit, PROJECT};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

pub const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const TMDB: &str = "https://www.themoviedb.org";
const JUSTWATCH: &str = "https://www.justwatch.com";
/// Columns of the names.
const NAMES: usize = 13;
/// The letters only, without the motto.
const LOGO: u16 = 4;
const KEYS: Keys = &[
    ("b", "page du projet"),
    ("←→", "touches"),
    ("Échap", "fermer"),
];

fn system() -> String {
    let name = match std::env::consts::OS {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    };
    format!("{name} {}", std::env::consts::ARCH)
}

fn lines(theme: &Theme) -> Vec<(Line<'static>, Option<Hit>)> {
    let text = |line: Line<'static>| (line, None);
    let named = |name: &str| Span::styled(format!("  {name:<NAMES$}"), theme.dim());
    let fact = |name, value: &'static str| text(Line::from(vec![named(name), Span::raw(value)]));
    let link = |name, site: &'static str, url: &'static str| {
        let style = theme.second().add_modifier(Modifier::UNDERLINED);
        let line = Line::from(vec![named(name), Span::raw(site), Span::styled(url, style)]);
        (line, Some(Hit::Link(url)))
    };
    let mut version = theme.gradient(&format!("ani-dl {VERSION}"));
    let more = format!("  ·  {}  ·  GPL-3.0", system());
    version.push(Span::styled(more, theme.dim()));
    vec![
        text(Line::from(version)),
        text(Line::from("Des animes en VF et VOSTFR, sans quitter le terminal.").style(bold())),
        text(Line::default()),
        text(Line::from(theme.section(Icon::Home, "開発", "Projet"))),
        link("Code", "", PROJECT),
        fact("Créé par", "B0SE, et tous ceux qui y contribuent"),
        fact("Merci à", "ani-cli (l'idée), S3nda (le premier scraper)"),
        text(Line::default()),
        text(Line::from(theme.section(Icon::Library, "情報", "Sources"))),
        fact(
            "Épisodes",
            "voiranime et anime-sama (ani-dl n'héberge rien)",
        ),
        link("Fiches", "TMDB  ", TMDB),
        link("Où regarder", "JustWatch  ", JUSTWATCH),
        text(
            Line::from("This product uses the TMDB API but is not endorsed or certified by TMDB.")
                .style(theme.dim()),
        ),
    ]
}

pub fn draw(frame: &mut Frame, theme: &Theme, scroll: usize) {
    let area = frame.area();
    let width = area.width.saturating_sub(4).min(76);
    let lines: Vec<_> = lines(theme)
        .into_iter()
        .map(|(line, hit)| {
            let line = Paragraph::new(line).wrap(Wrap { trim: false });
            let height = wrapped_height(&line, width.saturating_sub(4)).max(1);
            (line, height, hit)
        })
        .collect();
    let height: u16 = lines.iter().map(|(_, height, _)| height).sum();
    // Borders and keys, then an empty line above the keys if there is room.
    let needed = height + 3;
    let shows_logo = area.height > needed + LOGO && width > logo::WIDTH + 4;
    let logo_height = if shows_logo { LOGO + 1 } else { 0 };
    let window = (needed + 1 + logo_height).min(area.height);
    let inner = window::open(frame, "à propos 自己紹介", width, window, theme);
    let [top, body, footer] = Layout::vertical([
        Constraint::Length(logo_height),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(inner);
    draw_keys(frame, footer, KEYS, theme);
    if shows_logo {
        let place = Rect {
            height: LOGO,
            ..top
        };
        logo::draw(frame.buffer_mut(), place, theme);
    }

    let mut skipped = theme.scrolled(scroll, height.into(), body.height);
    let more = height.saturating_sub(skipped) > body.height;
    if height > body.height {
        let mark = Line::from(if more { "↓" } else { "↑" }).style(theme.accent());
        frame.render_widget(mark, Rect::new(footer.right() - 1, footer.y, 1, 1));
    }
    let mut y = body.y;
    for (line, height, hit) in lines {
        if skipped >= height {
            skipped -= height;
            continue;
        }
        let place = Rect {
            y,
            height: height - skipped,
            ..body
        }
        .intersection(body);
        if place.is_empty() {
            break;
        }
        frame.render_widget(line.scroll((skipped, 0)), place);
        if let Some(hit) = hit {
            theme.clickable(place, hit);
        }
        skipped = 0;
        y += place.height;
    }
}
