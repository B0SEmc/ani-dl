//! Messages in a corner of the screen, and the window that keeps them all.

use super::theme::Theme;
use super::{Keys, cut, draw_keys, window};
use crate::app::{App, Entry, Hit, Journal, Tab};
use crate::format;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

const WIDTH: u16 = 52;
/// Lines of one message. The journal has the others.
const LINES: usize = 3;
/// Columns of the time and of the mark.
const TIMES: usize = 8;
const KEYS: Keys = &[
    ("x", "supprimer"),
    ("X", "vider"),
    ("↑↓", "choisir"),
    ("Échap", "fermer"),
];

/// Text on lines of at most `width` columns, cut between words if possible.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(2);
    let columns = |text: &str| Span::raw(text.to_string()).width();
    let mut lines = vec![];
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            if !line.is_empty() && columns(&line) + 1 + columns(word) > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for letter in word.chars() {
                // Longer than a line: a path, an address.
                if columns(&line) + columns(&letter.to_string()) > width {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(letter);
            }
        }
        lines.push(line);
    }
    lines
}

fn look(entry: &Entry, theme: &Theme) -> (&'static str, Style) {
    match entry.error {
        true => ("✗", theme.error()),
        false => ("•", theme.second()),
    }
}

/// Room taken in `area`, and the lines of each message. The latest one is at
/// the bottom.
fn place(journal: &Journal, area: Rect) -> Vec<(Rect, &Entry, Vec<String>, bool)> {
    let width = WIDTH.min(area.width.saturating_sub(2));
    let mut bottom = area.bottom();
    let mut placed = vec![];
    for toast in journal.toasts.iter().rev() {
        let entry = &toast.entry;
        let room = usize::from(width).saturating_sub(4);
        let mut lines = wrap(entry.text.lines().next().unwrap_or_default(), room);
        let more = lines.len() > LINES || entry.text.lines().count() > 1;
        if lines.len() > LINES {
            lines.truncate(LINES);
            let last = format!("{} …", lines[LINES - 1]);
            lines[LINES - 1] = cut(&last, room);
        }
        let height = lines.len() as u16 + 2;
        if area.y + height > bottom {
            break;
        }
        bottom -= height;
        let x = area.right().saturating_sub(width + 1);
        placed.push((Rect::new(x, bottom, width, height), entry, lines, more));
    }
    placed
}

/// Would a message hide a part of this zone?
pub fn hides(journal: &Journal, area: Rect, zone: Rect) -> bool {
    let mut placed = place(journal, area).into_iter();
    placed.any(|(place, ..)| place.intersects(zone))
}

pub fn draw_toasts(frame: &mut Frame, area: Rect, journal: &Journal, theme: &Theme) {
    for (place, entry, lines, more) in place(journal, area) {
        let (mark, style) = look(entry, theme);
        let name = if entry.error { "erreur" } else { "info" };
        let times = match entry.count {
            1 => String::new(),
            count => format!("×{count} "),
        };
        let mut block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(style)
            .title(Line::from(format!(" {mark} {name} {times}")).style(style));
        let mut keys = vec![];
        if entry.error {
            keys.push("Échap fermer");
        }
        if more {
            keys.push("J tout lire");
        }
        if !keys.is_empty() {
            let line = Line::from(format!(" {} ", keys.join(" · "))).style(theme.dim());
            block = block.title_bottom(line.alignment(Alignment::Right));
        }
        let lines: Vec<_> = lines
            .into_iter()
            .map(|l| Line::from(format!(" {l}")))
            .collect();
        frame.render_widget(Clear, place);
        frame.render_widget(Paragraph::new(lines).block(block), place);
        theme.clickable(place, Hit::Journal);
    }
}

/// On the bottom border: how to open the journal, and the errors nobody may
/// have seen.
pub fn draw_access(frame: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let typing = app.tab == Tab::Search && app.search.focused && app.detail().is_none();
    let access = match typing {
        // The letter would be typed.
        true => "journal : Échap puis J",
        false => "J journal",
    };
    let line = match app.journal.missed {
        0 => Line::from(format!(" {access} ")).style(theme.dim()),
        1 => Line::from(format!(" ✗ 1 erreur · {access} ")).style(theme.error()),
        count => Line::from(format!(" ✗ {count} erreurs · {access} ")).style(theme.error()),
    };
    let width = (line.width() as u16).min(area.width.saturating_sub(12));
    let place = Rect::new(area.x + 2, area.bottom() - 1, width, 1);
    frame.render_widget(line, place);
    theme.clickable(place, Hit::Journal);
}

/// One message, with its details.
fn lines(entry: &Entry, width: usize, theme: &Theme) -> Vec<Line<'static>> {
    let (mark, style) = look(entry, theme);
    let mut text = entry.text.clone();
    if entry.count > 1 {
        let end = text.find('\n').unwrap_or(text.len());
        text.insert_str(end, &format!(" (×{})", entry.count));
    }
    let width = width.saturating_sub(TIMES);
    let summary = wrap(text.lines().next().unwrap_or_default(), width).len();
    let mut lines = vec![];
    for (i, line) in wrap(&text, width).into_iter().enumerate() {
        let mut spans = match i {
            0 => vec![
                Span::styled(format!("{} ", format::time(entry.at)), theme.dim()),
                Span::styled(format!("{mark} "), style),
            ],
            _ => vec![Span::raw(" ".repeat(TIMES))],
        };
        let style = match (i < summary, entry.error) {
            (true, true) => style,
            (true, false) => Style::new(),
            (false, _) => theme.dim(),
        };
        spans.push(Span::styled(line, style));
        lines.push(Line::from(spans));
    }
    lines
}

/// `scroll`: lines of the selected message to skip, when it is too tall.
pub fn draw(frame: &mut Frame, journal: &Journal, selected: usize, scroll: usize, theme: &Theme) {
    let area = frame.area();
    let width = area.width.saturating_sub(4).min(96);
    let mut all: Vec<(Line, Option<usize>)> = vec![];
    let mut day = format::day(crate::process::now());
    let mut chosen = 0..0;
    for (i, entry) in journal.entries.iter().enumerate() {
        if format::day(entry.at) != day {
            day = format::day(entry.at);
            all.push((Line::from(theme.gradient(&day)), None));
        }
        let start = all.len();
        let lines = lines(entry, usize::from(width.saturating_sub(4)), theme);
        all.extend(lines.into_iter().map(|line| (line, Some(i))));
        if i == selected {
            chosen = start..all.len();
        }
    }
    if all.is_empty() {
        let text = "Rien à signaler, tout va bien. 平和";
        all.push((Line::from(text).style(theme.dim()), None));
    }

    let height = (all.len().min(200) as u16 + 4).max(10).min(area.height);
    let inner = window::open(frame, "journal 記録", width, height, theme);
    let [body, _, footer] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(u16::from(inner.height > 8)),
        Constraint::Length(1),
    ])
    .areas(inner);
    let keys = if journal.entries.is_empty() {
        &KEYS[3..]
    } else {
        KEYS
    };
    draw_keys(frame, footer, keys, theme);

    let room = usize::from(body.height);
    let skipped = usize::from(theme.scrolled(scroll, chosen.len(), body.height));
    let last = all.len().saturating_sub(room);
    let first = match chosen.len() > room {
        true => chosen.start + skipped,
        // In the middle, to see what is around.
        false => ((chosen.start + chosen.end) / 2)
            .saturating_sub(room / 2)
            .min(last),
    };
    let count = all.len();
    for (y, (line, entry)) in (body.y..body.bottom()).zip(all.into_iter().skip(first)) {
        let place = Rect::new(body.x, y, body.width, 1);
        frame.render_widget(line, place);
        if let Some(entry) = entry {
            if entry == selected {
                theme.select(frame.buffer_mut(), place);
            }
            theme.clickable(place, Hit::Row(entry));
        }
    }
    if count > room && room > 2 {
        // Where we are in the journal.
        let y = body.y + (first * (room - 1) / last.max(1)) as u16;
        frame.buffer_mut()[(inner.right(), y)]
            .set_symbol("┃")
            .set_style(theme.accent());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_cut_between_words() {
        assert_eq!(wrap("un deux trois", 8), ["un deux", "trois"]);
        assert_eq!(wrap("a\n\nb", 8), ["a", "", "b"]);
        // Too long for a line.
        assert_eq!(wrap("vu /abcdefghij", 5), ["vu", "/abcd", "efghi", "j"]);
        assert_eq!(wrap("進撃の巨人", 5), ["進撃", "の巨", "人"]);
        assert_eq!(wrap("", 5), Vec::<String>::new());
    }
}
