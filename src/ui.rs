//! Drawing. Reads the state, never changes it.

mod about;
mod empty;
mod journal;
mod logo;
mod motion;
mod panel;
mod picker;
mod sheet;
mod theme;
mod views;
mod window;

pub use motion::{FAST, Stage};
pub use theme::{Depth, Hits, Theme, detect_icons};

use crate::app::{App, Hit, Tab};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Paragraph, Widget, Wrap};
use theme::{Icon, SAKURA};

const MIN_WIDTH: u16 = 40;
const MIN_HEIGHT: u16 = 12;
/// Below this width, the side panel is hidden.
const WIDE: u16 = 80;
const SPINNER: [&str; 8] = ["⣾", "⣽", "⣻", "⢿", "⡿", "⣟", "⣯", "⣷"];

type Keys = &'static [(&'static str, &'static str)];

pub fn draw(frame: &mut Frame, app: &App, theme: &Theme) {
    theme.offsets.set(app.offsets);
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let text = format!("Agrandis la fenêtre ({MIN_WIDTH}×{MIN_HEIGHT} minimum)");
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), area);
        return;
    }

    let [header, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(frame, header, app, theme);
    let inner = draw_frame(frame, body, &place(app), theme);
    draw_version(frame, body, theme);
    journal::draw_access(frame, body, app, theme);
    let wide_sheet = app.wide_sheet.filter(|_| app.info().is_some());
    if let Some(scroll) = wide_sheet {
        sheet::draw(frame, inner, app, theme, scroll);
    } else if let Some(detail) = app.detail() {
        views::detail(frame, inner, app, detail, theme);
    } else {
        match app.tab {
            Tab::Home => views::home(frame, inner, app, theme),
            Tab::Search => views::search(frame, inner, app, theme),
            Tab::Library => views::library(frame, inner, app, theme),
            Tab::Downloads => views::downloads(frame, inner, app, theme),
        }
    }
    if app.shows_toasts() {
        journal::draw_toasts(frame, inner, &app.journal, theme);
    }
    match &app.modal {
        // The window shows its own keys.
        Some(modal) => window::draw(frame, app, modal, theme),
        None if wide_sheet.is_some() => {
            let keys = &[("↑↓", "défiler"), ("i", "réduire"), ("?", "aide")];
            draw_keys(frame, footer, keys, theme);
        }
        None => draw_keys(frame, footer, keys(app), theme),
    }
    if let Some(since) = theme.motion.rain {
        logo::rain(frame.buffer_mut(), theme, since);
    }
}

/// Where we are, written like a path.
fn place(app: &App) -> String {
    let tab = match app.tab {
        Tab::Home => "accueil",
        Tab::Search => "recherche",
        Tab::Library => "bibliothèque",
        Tab::Downloads => "téléchargements",
    };
    match app.detail() {
        Some(detail) => format!("~/{tab}/{}", detail.title),
        None => format!("~/{tab}"),
    }
}

/// Neon frame with its title. Gives the room left inside.
fn draw_frame(frame: &mut Frame, area: Rect, title: &str, theme: &Theme) -> Rect {
    let block = Block::bordered().border_type(BorderType::Rounded);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let room = usize::from(area.width).saturating_sub(8);
    let title = cut(title, room);
    let title = logo::decode(&title, theme.motion.decoded(), theme.motion.time);
    let mut spans = vec![Span::raw(" ")];
    spans.extend(theme.gradient(&title));
    spans.push(Span::raw(" "));
    let buffer = frame.buffer_mut();
    let (right, bottom) = (area.right() - 1, area.bottom() - 1);
    // Half a turn of colors from a corner to the opposite one.
    let length = f32::from(area.width + area.height) * 2.0;
    let mut paint = |x: u16, y: u16| {
        let style = theme.neon(f32::from(x - area.x + y - area.y) / length);
        buffer[(x, y)].set_style(style);
    };
    for x in area.x..=right {
        paint(x, area.y);
        paint(x, bottom);
    }
    for y in area.y..=bottom {
        paint(area.x, y);
        paint(right, y);
    }
    buffer.set_line(area.x + 2, area.y, &Line::from(spans), area.width - 4);
    inner
}

/// Room inside the main frame.
fn inside(screen: Rect) -> Rect {
    Rect {
        x: screen.x + 1,
        y: screen.y + 2,
        width: screen.width.saturating_sub(2),
        height: screen.height.saturating_sub(4),
    }
}

/// Text in at most `width` columns.
fn cut(text: &str, width: usize) -> String {
    if Span::raw(text).width() <= width {
        return text.into();
    }
    let mut short = text.to_string();
    while Span::raw(&short).width() + 1 > width && short.pop().is_some() {}
    short.truncate(short.trim_end().len());
    if width > 0 {
        short.push('…');
    }
    short
}

/// On the bottom border, where it takes no room.
fn draw_version(frame: &mut Frame, area: Rect, theme: &Theme) {
    let line = Line::from(format!(" {} ", about::VERSION)).style(theme.dim());
    let width = line.width() as u16;
    let place = Rect::new(area.right() - width - 2, area.bottom() - 1, width, 1);
    frame.render_widget(line, place);
    theme.clickable(place, Hit::About);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let (face, says) = logo::mascot(app, theme.motion);
    let face_width = Span::raw(face).width() as u16 + 1;
    let wide = area.width >= WIDE;
    let mut x = area.x + 1;
    let mut put = |frame: &mut Frame, line: Line, hit: Option<Hit>| {
        let width = (line.width() as u16).min((area.right() - face_width).saturating_sub(x));
        let place = Rect::new(x, area.y, width, 1);
        frame.render_widget(line, place);
        if let Some(hit) = hit {
            theme.clickable(place, hit);
        }
        x += width;
        x
    };
    if wide {
        put(frame, Line::from(theme.gradient("ani-dl")), None);
        put(frame, Line::from("  "), None);
    }
    let mut end = 0;
    for (i, tab) in Tab::ALL.into_iter().enumerate() {
        let active = app.queue.active();
        let (icon, name) = match tab {
            Tab::Home => (Icon::Home, "Accueil"),
            Tab::Search => (Icon::Search, "Recherche"),
            Tab::Library => (Icon::Library, "Bibliothèque"),
            Tab::Downloads => (Icon::Download, "Téléchargements"),
        };
        let current = tab == app.tab;
        // In a narrow window, only the current tab has room for its name.
        let name = match () {
            _ if wide => name.to_string(),
            _ if current => name.chars().take(9).collect(),
            _ if theme.icons => String::new(),
            _ => name.chars().take(3).collect(),
        };
        let count = match tab {
            Tab::Downloads if active > 0 => format!(" ({active})"),
            _ => String::new(),
        };
        let icon = theme.icon(icon);
        // The numbers are the keys. They leave first when room is missing.
        let number = match area.width {
            90.. => format!("{} ", i + 1),
            WIDE.. if !theme.icons => format!("{} ", i + 1),
            _ => String::new(),
        };
        let label = format!("{number}{icon}{name}");
        let label = label.trim_end();
        let line = if !current {
            Line::from(format!(" {label}{count} ")).style(theme.dim())
        } else if theme.icons {
            Line::from(vec![
                Span::styled("\u{e0b6}", theme.accent()),
                Span::styled(format!("{label}{count}"), theme.badge(SAKURA)),
                Span::styled("\u{e0b4}", theme.accent()),
            ])
        } else {
            Line::from(format!(" {label}{count} ")).style(theme.badge(SAKURA))
        };
        end = put(frame, line, Some(Hit::Tab(tab)));
    }

    let mut right = vec![];
    if app.playing.is_some() {
        right.extend(equalizer(theme));
    }
    let room = usize::from(area.right().saturating_sub(end + face_width + 6));
    let says = cut(&says, room);
    if room > 3 {
        right.push(Span::styled(format!("{says} "), theme.dim()));
    }
    let style = match app.journal.shows_error() {
        true => theme.error(),
        false => theme.accent(),
    };
    right.push(Span::styled(face, style));
    let line = Line::from(right);
    let width = (line.width() as u16 + 1).min(area.width);
    let start = (area.right() - width).max(end.min(area.right() - face_width));
    frame.render_widget(line, Rect::new(start, area.y, area.right() - start, 1));
}

/// Something is playing.
fn equalizer(theme: &Theme) -> Vec<Span<'static>> {
    const BARS: [&str; 6] = ["▂", "▄", "▆", "█", "▅", "▃"];
    let step = theme.motion.time as usize / 150;
    let bars = [0, 2, 5, 3].into_iter().enumerate();
    let mut spans: Vec<_> = bars
        .map(|(i, speed)| {
            let bar = BARS[(step * (speed + 1) + i * 2) % BARS.len()];
            Span::styled(bar, theme.neon(i as f32 / 8.0))
        })
        .collect();
    spans.push(Span::raw(" "));
    spans
}

/// The most useful keys first: a narrow window shows only these.
fn keys(app: &App) -> Keys {
    if app.detail().is_some() {
        return &[
            ("⏎", "lire"),
            ("Échap", "retour"),
            ("t", "télécharger"),
            ("←→", "saison"),
            ("l", "langue"),
            ("Espace", "choisir"),
            ("v", "vu"),
            ("i", "fiche"),
            ("b", "navigateur"),
            ("m", "corriger"),
            ("?", "aide"),
        ];
    }
    match app.tab {
        Tab::Search if app.search.focused => &[
            ("⏎", "ouvrir"),
            ("↑↓", "choisir"),
            ("Échap", "quitter le champ"),
            ("Tab", "onglet"),
        ],
        Tab::Library if !app.library.is_empty() => &[
            ("⏎", "ouvrir"),
            ("←→", "déplier"),
            ("a", "ajouter"),
            ("x", "retirer un dossier"),
            ("v", "vu"),
            ("D", "supprimer"),
            ("r", "actualiser"),
            ("/", "chercher"),
            ("?", "aide"),
        ],
        Tab::Library if !app.settings.library_dirs.is_empty() => &[
            ("⏎", "ouvrir"),
            ("a", "ajouter"),
            ("x", "retirer un dossier"),
            ("r", "actualiser"),
            ("/", "chercher"),
            ("q", "quitter"),
            ("?", "aide"),
        ],
        Tab::Library => &[
            ("⏎", "ouvrir"),
            ("a", "ajouter un dossier"),
            ("r", "actualiser"),
            ("/", "chercher"),
            ("q", "quitter"),
            ("?", "aide"),
        ],
        Tab::Downloads if app.queue.sorted().is_empty() => &[
            ("/", "chercher"),
            (",", "réglages"),
            ("Tab", "onglet"),
            ("q", "quitter"),
            ("?", "aide"),
        ],
        Tab::Downloads => match app.queue.sorted().get(app.download_index()) {
            Some(download) if download.is_active() => match download.paused || download.held {
                true => &[
                    ("p", "reprendre"),
                    ("x", "annuler"),
                    ("o", "ouvrir le dossier"),
                    ("↑↓", "choisir"),
                    ("?", "aide"),
                ],
                false => &[
                    ("p", "pause"),
                    ("x", "annuler"),
                    ("o", "ouvrir le dossier"),
                    ("↑↓", "choisir"),
                    ("?", "aide"),
                ],
            },
            _ => &[
                ("⏎", "lire"),
                ("r", "réessayer"),
                ("o", "ouvrir le dossier"),
                ("d", "retirer"),
                ("?", "aide"),
            ],
        },
        Tab::Home | Tab::Search => &[
            ("⏎", "ouvrir"),
            ("/", "chercher"),
            ("↑↓", "choisir"),
            ("i", "fiche"),
            (",", "réglages"),
            ("Tab", "onglet"),
            ("q", "quitter"),
            ("?", "aide"),
        ],
    }
}

fn key_code(name: &str) -> Option<KeyCode> {
    let mut letters = name.chars();
    match (name, letters.next(), letters.next()) {
        ("⏎", ..) => Some(KeyCode::Enter),
        ("Échap", ..) => Some(KeyCode::Esc),
        ("Tab", ..) => Some(KeyCode::Tab),
        ("Espace", ..) => Some(KeyCode::Char(' ')),
        ("←→", ..) => Some(KeyCode::Right),
        ("←", ..) => Some(KeyCode::Left),
        ("↑↓", ..) => Some(KeyCode::Down),
        (_, Some(letter), None) => Some(KeyCode::Char(letter)),
        _ => None,
    }
}

/// Keys that can also be clicked. The last one is always shown.
fn draw_keys(frame: &mut Frame, area: Rect, keys: &[(&str, &str)], theme: &Theme) {
    let key_style = theme.second().add_modifier(Modifier::BOLD);
    let line = |(key, action): &(&str, &str)| {
        Line::from(vec![
            Span::styled(format!(" {key}"), key_style),
            Span::styled(format!(" {action} "), theme.dim()),
        ])
    };
    let last = keys.last().map_or(0, |key| line(key).width() as u16);
    let mut x = area.x;
    for (i, key) in keys.iter().enumerate() {
        let shown = line(key);
        let width = shown.width() as u16;
        let kept = if i + 1 < keys.len() { last } else { 0 };
        if x + width + kept > area.right() {
            continue;
        }
        let place = Rect::new(x, area.y, width, 1);
        frame.render_widget(shown, place);
        if let Some(code) = key_code(key.0) {
            theme.clickable(place, Hit::Key(code));
        }
        x += width;
    }
}

fn spinner(theme: &Theme) -> &'static str {
    SPINNER[theme.motion.time as usize / 100 % SPINNER.len()]
}

/// A list keeping the selected line visible. Only the visible lines are built.
/// Gives the first one.
fn draw_list(
    frame: &mut Frame,
    area: Rect,
    theme: &Theme,
    len: usize,
    selected: Option<usize>,
    line: impl Fn(usize) -> (Line<'static>, Option<Hit>),
) -> usize {
    let height = usize::from(area.height);
    // With the first line that can be selected, show the titles above it.
    let first = selected.filter(|i| *i >= height || (0..*i).any(|i| line(i).1.is_some()));
    let offset = theme.offset(first.unwrap_or(0), len, height);
    let shown = (offset..len)
        .take(height)
        .take(theme.motion.revealed(height));
    for (y, i) in (area.y..).zip(shown) {
        let (mut line, hit) = line(i);
        let place = Rect {
            y,
            height: 1,
            ..area
        };
        let current = selected == Some(i);
        let mark = Span::styled(if current { "▸ " } else { "  " }, theme.accent());
        line.spans.insert(0, mark);
        // The last column is for the scroll mark.
        let text = Rect {
            width: place.width - u16::from(len > height),
            ..place
        };
        frame.render_widget(line, text);
        if current {
            theme.select(frame.buffer_mut(), place);
        }
        if let Some(hit) = hit {
            theme.clickable(place, hit);
        }
    }
    if len > height && height > 2 {
        // Where we are in the list.
        let y = area.y + (offset * (height - 1) / (len - height)) as u16;
        let x = area.right() - 1;
        frame.buffer_mut()[(x, y)]
            .set_symbol("┃")
            .set_style(theme.accent());
    }
    offset
}

/// `━━━━━─────`, in neon.
fn bar(ratio: f64, width: usize, theme: &Theme) -> Vec<Span<'static>> {
    let full = (ratio.clamp(0.0, 1.0) * width as f64) as usize;
    let mut spans: Vec<_> = (0..full)
        .map(|i| Span::styled("━", theme.neon(i as f32 / width as f32 / 2.0)))
        .collect();
    spans.push(Span::styled("─".repeat(width - full), theme.dim()));
    spans
}

/// While a download gets ready: a light goes back and forth along its bar.
fn waiting_bar(width: usize, room: usize, theme: &Theme) -> Vec<Span<'static>> {
    const LIGHT: usize = 5;
    let text = Span::raw(" préparation…");
    if !theme.motion.awake || width + text.width() > room {
        return vec![Span::raw(format!("{}{}", spinner(theme), text.content))];
    }
    let last = width - LIGHT;
    let step = theme.motion.time as usize / 80 % (2 * last);
    let start = step.min(2 * last - step);
    let mut spans = vec![Span::styled("─".repeat(start), theme.dim())];
    spans.extend((start..start + LIGHT).map(|i| {
        let style = theme.neon(i as f32 / width as f32 / 2.0);
        Span::styled("━", style)
    }));
    spans.push(Span::styled("─".repeat(last - start), theme.dim()));
    spans.push(text);
    spans
}

fn message(frame: &mut Frame, area: Rect, text: impl Into<Text<'static>>) {
    frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), area);
}

/// Title line, then the rest.
fn titled(frame: &mut Frame, area: Rect, title: Line) -> Rect {
    let [top, rest] = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(area);
    frame.render_widget(title, top);
    rest
}

/// End of a text being typed, when it is too long for its field.
fn end_of(text: &str, width: u16) -> String {
    let room = usize::from(width).saturating_sub(6);
    let skipped = text.chars().count().saturating_sub(room);
    text.chars().skip(skipped).collect()
}

/// Height of a wrapped paragraph, measured by drawing it off screen.
fn wrapped_height(paragraph: &Paragraph, width: u16) -> u16 {
    let area = Rect::new(0, 0, width.max(1), 80);
    let mut buffer = Buffer::empty(area);
    paragraph.render(area, &mut buffer);
    let used = |y: &u16| (0..area.width).any(|x| buffer[(x, *y)].symbol() != " ");
    (0..area.height).rev().find(used).map_or(0, |y| y + 1)
}

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

#[cfg(test)]
mod tests;
