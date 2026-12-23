//! What TMDB tells about an anime, and the windows about it.

use super::theme::{CYAN, Icon};
use super::{Theme, WIDE, draw_list, end_of, journal, message, spinner, wrapped_height};
use crate::app::{App, Candidate, Hit, Info, Load, Pick, Side};
use crate::posters;
use crate::tmdb::{Kind, Sheet, Title};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui_image::Image;

/// Columns left for the text next to a poster.
const BESIDE: u16 = 15;
/// Lines left for the text under a poster.
const UNDER: u16 = 4;
/// Masked characters shown while typing the key.
const MASKED: usize = 40;

/// Room for the list and for the sheet: side by side, or one line under the
/// list in a narrow window.
pub fn split(area: Rect, sheet: bool) -> (Rect, Rect) {
    let [list, side] = if !sheet {
        [area, Rect::default()]
    } else if area.width + 2 >= WIDE {
        Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)])
            .spacing(2)
            .areas(area)
    } else {
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area)
    };
    (list, side)
}

/// `scroll`: lines of the synopsis to skip.
pub fn draw(frame: &mut Frame, area: Rect, app: &App, theme: &Theme, scroll: usize) {
    let Some(info) = app.info().filter(|_| area.width > 0) else {
        return;
    };
    let spinner = spinner(theme);
    let (title, sheet, error) = match info {
        Info::Known {
            title,
            sheet,
            error,
        } => (title, sheet, error),
        Info::Searching => return message(frame, area, format!("{spinner} Fiche TMDB…")),
        Info::Unknown => {
            let text = "Pas de fiche TMDB certaine. Ouvre l'anime, puis m pour la choisir.";
            return message(frame, area, Line::from(text).style(theme.dim()));
        }
        Info::Failed(error) => {
            let text = format!("✗ {error}  (r : réessayer)");
            return message(frame, area, Text::from(text).style(theme.error()));
        }
    };
    if area.height == 1 {
        let mut line = facts(title, sheet, theme);
        for i in (1..line.len()).rev() {
            line.insert(i, Span::raw("  "));
        }
        return frame.render_widget(Line::from(line), area);
    }

    let mut header = vec![Line::from(theme.gradient(&title.name))];
    if title.original_name != title.name {
        header.push(Line::from(title.original_name.clone()).style(theme.dim()));
    }
    header.extend(facts(title, sheet, theme).into_iter().map(Line::from));
    let mut body = vec![];
    match (sheet, error) {
        (Some(sheet), _) => body.extend(offers(sheet).map(Line::from)),
        (None, Some(error)) => {
            body.push(Line::from(format!("✗ {error}  (r : réessayer)")).style(theme.error()));
        }
        (None, None) => body.push(Line::from(format!("{spinner} Suite de la fiche…"))),
    }
    body.push(Line::default());
    let overview = match title.overview.as_str() {
        "" => "Pas de synopsis.",
        text => text,
    };
    body.extend(overview.lines().map(|line| Line::from(line.to_string())));

    let size = posters::SIZE;
    let poster = app.tmdb.poster(title);
    let fits = area.width >= size.width + BESIDE && area.height >= size.height + UNDER;
    let beside = poster.is_some() && fits;
    if app.wide_sheet.is_some() && !beside {
        // In a small window, the header may take all the room.
        header.append(&mut body);
        (header, body) = (vec![], header);
    }
    let header = Paragraph::new(header).wrap(Wrap { trim: true });
    let body = Paragraph::new(body).wrap(Wrap { trim: true });
    let mut top = area;
    if beside {
        top.height = size.height;
        let [left, _, right] = Layout::horizontal([
            Constraint::Length(size.width),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .areas(top);
        // Some terminals would draw the image over the window or the message.
        let hidden = app.modal.is_some()
            || theme.motion.rain.is_some()
            || journal::hides(&app.journal, super::inside(frame.area()), left);
        if let (Some(Load::Ready(poster)), false) = (poster, hidden) {
            frame.render_widget(Image::new(&poster.0), left);
        }
        frame.render_widget(header, right);
    } else {
        top.height = wrapped_height(&header, area.width).min(area.height);
        frame.render_widget(header, top);
    }
    let rest = Rect {
        y: top.bottom(),
        height: area.height - top.height,
        ..area
    };
    if app.wide_sheet.is_none() {
        return frame.render_widget(body, rest);
    }
    let lines = wrapped_height(&body, rest.width).into();
    let scroll = theme.scrolled(scroll, lines, rest.height);
    frame.render_widget(body.scroll((scroll, 0)), rest);
}

/// Year, genres and score.
fn facts(title: &Title, sheet: Option<&Sheet>, theme: &Theme) -> Vec<Span<'static>> {
    let mut facts = vec![];
    if title.score > 0.0 {
        let score = format!("★ {:.1}", title.score).replace('.', ",");
        facts.push(Span::styled(score, theme.warning()));
    }
    let kind = match title.id.kind {
        Kind::Tv => "série",
        Kind::Movie => "film",
    };
    let year = title.year.as_deref().unwrap_or("date inconnue");
    let icon = theme.icon(Icon::Calendar);
    facts.push(Span::styled(
        format!("{icon}{year} · {kind}"),
        theme.fg(CYAN),
    ));
    let genres = sheet.map(|sheet| sheet.genres.join(", "));
    let icon = theme.icon(Icon::Tag);
    let genres = genres.filter(|text| !text.is_empty());
    facts.extend(genres.map(|text| Span::styled(format!("{icon}{text}"), theme.third())));
    facts
}

/// TMDB asks to name JustWatch next to its data.
fn offers(sheet: &Sheet) -> impl Iterator<Item = String> {
    let list = |label: &str, names: &[String]| {
        (!names.is_empty()).then(|| format!("{label} : {} (source : JustWatch)", names.join(", ")))
    };
    let nothing = sheet.streaming.is_empty() && sheet.purchase.is_empty();
    [
        list("Où regarder", &sheet.streaming),
        list("À louer ou acheter", &sheet.purchase).filter(|_| sheet.streaming.is_empty()),
        nothing.then(|| "Où regarder : rien de connu (source : JustWatch)".into()),
    ]
    .into_iter()
    .flatten()
}

pub fn title_line(title: &Title, theme: &Theme) -> Line<'static> {
    let year = title.year.clone().unwrap_or_default();
    Line::from(vec![
        Span::raw(title.name.clone()),
        Span::styled(format!("  {year}"), theme.dim()),
    ])
}

pub fn key_window(input: &str, checking: bool, error: Option<&str>) -> String {
    let count = input.chars().count();
    let state = match (checking, error) {
        (true, _) => "\n\nVérification…".to_string(),
        (false, Some(error)) => format!("\n\n✗ {error}"),
        (false, None) => String::new(),
    };
    format!(
        "Elle ajoute les fiches, les affiches, les tendances et « Où regarder ». Elle est gratuite :\n\
         1. crée un compte sur https://www.themoviedb.org\n\
         2. Paramètres → API : demande une clé\n\
         3. copie le « jeton d'accès en lecture à l'API » et colle-le ici\n\n\
         {}█  ({count} caractères){state}",
        "•".repeat(count.min(MASKED)),
    )
}

pub fn draw_pick(frame: &mut Frame, area: Rect, pick: &Pick, theme: &Theme) {
    let spinner = spinner(theme);
    let [input, list] = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(area);
    let mut field = vec![
        Span::styled("❯ ", theme.accent()),
        Span::raw(format!("{}█", end_of(&pick.input, input.width))),
    ];
    if pick.loading {
        field.push(Span::raw(format!(" {spinner}")));
    }
    frame.render_widget(Line::from(field), input);

    let error = pick.error.as_ref().map(|error| format!("✗ {error}"));
    let error = Paragraph::new(error.unwrap_or_default())
        .style(theme.error())
        .wrap(Wrap { trim: true });
    let height = wrapped_height(&error, list.width).min(list.height / 2);
    let [top, list] =
        Layout::vertical([Constraint::Length(height), Constraint::Min(0)]).areas(list);
    frame.render_widget(error, top);
    if pick.candidates.is_empty() && !pick.loading && pick.error.is_none() {
        return message(frame, list, "Aucun résultat. Essaie un autre titre.");
    }
    let len = pick.candidates.len();
    draw_list(frame, list, theme, len, Some(pick.selected), |i| {
        let line = match &pick.candidates[i] {
            Candidate::Source(anime) => Line::from(vec![
                Span::raw(anime.name.clone()),
                Span::styled(format!("  {}", anime.site().name()), theme.dim()),
            ]),
            Candidate::Title(title) => title_line(title, theme),
            Candidate::Nothing => Line::from("Aucune fiche pour cet anime".italic()),
        };
        (line, Some(Hit::Row(i)))
    });
}

pub fn pick_title(side: Side) -> &'static str {
    match side {
        Side::Source => "quel anime sur la source ?",
        Side::Title => "quelle fiche TMDB ?",
    }
}
