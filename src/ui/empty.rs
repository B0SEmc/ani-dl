//! Pages with nothing to list yet: a drawing, a few words, and what to do.

use super::theme::{ACID, CYAN, Rgb, SAKURA, Theme, VIOLET};
use super::{key_code, wrapped_height};
use crate::app::Hit;
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

/// Pixels: a letter is a color, `E` an eye that blinks, `.` nothing.
pub struct Sprite {
    pixels: &'static [&'static str],
    /// Number of rows that float, from the top.
    floating: usize,
}

pub const CAT: Sprite = Sprite {
    pixels: &[
        "..VV..........VV..",
        "..VSV........VSV..",
        "..VSSVVVVVVVVSSV..",
        "..VVVVVVVVVVVVVV..",
        "CCVVVVVVVVVVVVVVCC",
        "CCVVEEVVVVVVEEVVCC",
        "CCVVEEVVVVVVEEVVCC",
        "CCVSVVVV..VVVVSVCC",
        "CCVVVVV.VV.VVVVVCC",
        "..VVVVVVVVVVVVVV..",
        "...VVVVVVVVVVVV...",
    ],
    floating: 0,
};

pub const GHOST: Sprite = Sprite {
    pixels: &[
        ".....CCCCCC.....",
        "...CCCCCCCCCC...",
        "..CCCCCCCCCCCC..",
        ".CCCEECCCCEECCC.",
        ".CCCEECCCCEECCC.",
        ".CCSCCCCCCCCSCC.",
        ".CCCCCC..CCCCCC.",
        ".CCCCCC..CCCCCC.",
        ".CCCCCCCCCCCCCC.",
        ".CCCCCCCCCCCCCC.",
        ".CCC.CCC.CCC.CC.",
        "..C...C...C...C.",
        "................",
    ],
    floating: 13,
};

pub const CHEST: Sprite = Sprite {
    pixels: &[
        ".......AA.......",
        ".......AA.......",
        ".....AAAAAA.....",
        "......AAAA......",
        ".......AA.......",
        "................",
        "SSS..........SSS",
        "SSS..........SSS",
        "SSSSSSSSSSSSSSSS",
        "SSSSEESSSSEESSSS",
        "SSSSEESSSSEESSSS",
        "SSSSSS....SSSSSS",
        "SSSSSSSSSSSSSSSS",
    ],
    floating: 5,
};

/// `actions`: a key and what it does.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    theme: &Theme,
    sprite: &Sprite,
    (japanese, title): (&str, &str),
    text: &str,
    actions: &[(&str, &str)],
) {
    let mut heading = vec![];
    if theme.icons {
        heading.push(Span::styled(format!("{japanese}  "), theme.third()));
    }
    heading.extend(theme.gradient(title));
    let text = Paragraph::new(text.to_string())
        .style(theme.dim())
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true });
    let width = area.width.min(64);
    let place = |y: u16, width: u16, height: u16| {
        let x = area.x + (area.width - width) / 2;
        Rect::new(x, y, width, height).intersection(area)
    };
    let text_height = wrapped_height(&text, width);
    let buttons = actions.len() as u16;
    let needed = 2 + text_height + 1 + buttons;
    // One more row than the pixels need, to float.
    let art = sprite.pixels.len().div_ceil(2) as u16 + 1;
    let shows_art = area.height >= needed + art;
    let height = if shows_art { needed + art } else { needed };
    let mut y = area.y + area.height.saturating_sub(height) / 2;

    if shows_art {
        let columns = sprite.pixels[0].len() as u16;
        paint(frame, place(y, columns, art), theme, sprite);
        y += art;
    }
    let heading = Line::from(heading);
    let place_of_heading = place(y, (heading.width() as u16).min(area.width), 1);
    frame.render_widget(heading, place_of_heading);
    y += if area.height >= needed { 2 } else { 1 };
    frame.render_widget(text, place(y, width, text_height));
    y += text_height + u16::from(area.height >= needed);

    // Aligned on the longest one.
    let columns = |text: &str| Span::raw(text).width();
    let keys = actions.iter().map(|(key, _)| columns(key)).max();
    let keys = keys.unwrap_or(0);
    let lines: Vec<_> = actions
        .iter()
        .map(|(key, action)| {
            let gap = " ".repeat(keys - columns(key));
            let bold = theme.second().add_modifier(Modifier::BOLD);
            Line::from(vec![
                Span::styled(format!("{gap}{key}"), bold),
                Span::styled("  ❯  ", theme.accent()),
                Span::raw(action.to_string()),
            ])
        })
        .collect();
    let width = lines.iter().map(Line::width).max().unwrap_or(0) as u16;
    for (line, (key, _)) in lines.into_iter().zip(actions) {
        let place = place(y, width.min(area.width), 1);
        frame.render_widget(line, place);
        if let Some(code) = key_code(key) {
            theme.clickable(place, Hit::Key(code));
        }
        y += 1;
    }
}

fn paint(frame: &mut Frame, area: Rect, theme: &Theme, sprite: &Sprite) {
    let motion = theme.motion;
    let up = motion.awake && motion.time % 1_600 < 800;
    let blink = motion.awake && motion.time % 4_000 < 200;
    let pixel = |x: usize, y: usize| -> Option<Rgb> {
        // Everything stands one pixel lower, to have room to float.
        let row = match y.checked_sub(1) {
            Some(row) if row >= sprite.floating => row,
            _ if up => y,
            row => row?,
        };
        if row >= sprite.floating && y == row {
            return None;
        }
        let line = sprite.pixels.get(row)?.as_bytes();
        match line.get(x)? {
            b'V' => Some(VIOLET),
            b'C' => Some(CYAN),
            b'S' => Some(SAKURA),
            b'A' => Some(ACID),
            // Closed eyes have the color of the skin next to them.
            b'E' if blink => match sprite.pixels[row].contains('V') {
                true => Some(VIOLET),
                false if sprite.pixels[row].contains('C') => Some(CYAN),
                false => Some(SAKURA),
            },
            _ => None,
        }
    };
    let buffer = frame.buffer_mut();
    for y in 0..area.height {
        for x in 0..area.width {
            let top = pixel(x.into(), usize::from(y) * 2);
            let bottom = pixel(x.into(), usize::from(y) * 2 + 1);
            let (sign, style) = match (top, bottom) {
                (None, None) => continue,
                (Some(top), None) => ("▀", theme.fg(top)),
                (None, Some(bottom)) => ("▄", theme.fg(bottom)),
                (Some(top), Some(bottom)) if top == bottom => ("█", theme.fg(top)),
                (Some(top), Some(bottom)) => {
                    let mut style = theme.fg(top);
                    style.bg = theme.color(bottom);
                    ("▀", style)
                }
            };
            // Without colors, the two halves are both drawn.
            let sign = match (top, bottom) {
                (Some(_), Some(_)) if style.bg.is_none() => "█",
                _ => sign,
            };
            buffer[(area.x + x, area.y + y)]
                .set_symbol(sign)
                .set_style(style);
        }
    }
}
