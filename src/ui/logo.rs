//! The soul of the app: logo, mottos, mascot, and a surprise.

use super::motion::Motion;
use super::theme::Theme;
use crate::app::{App, Tab};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Span;

/// Two rows of pixels make a row of text.
const LOGO: [&str; 8] = [
    "..............##...........##.##",
    "...........................##.##",
    ".####..#####..##........#####.##",
    "....##.##..##.##.......##..##.##",
    ".#####.##..##.##..####.##..##.##",
    "##..##.##..##.##..####.##..##.##",
    "##..##.##..##.##.......##..##.##",
    ".#####.##..##.##........#####.##",
];
pub const WIDTH: u16 = 35;
/// Logo, motto, and an empty line.
pub const HEIGHT: u16 = 6;

const MOTTOS: [&str; 10] = [
    "un épisode et au lit. promis.",
    "sudo dormir : permission refusée",
    "404 : sommeil introuvable",
    "le générique ne se saute pas",
    "en fait, c'est une série de 24 épisodes",
    "encore un épisode ? [O/o]",
    "zéro spoiler, garanti ou crashé",
    "nakama@terminal:~$ regarder --tout",
    "ce n'est pas un arc filler",
    "plus ultra, moins de souris",
];

/// Same number for the same place and time: drawing keeps no state.
fn noise(x: u32, y: u32, seed: u32) -> u32 {
    let mut n = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263) ^ seed.wrapping_mul(97);
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    n ^ (n >> 16)
}

/// One column wide, unlike the usual katakanas.
fn katakana(noise: u32) -> char {
    char::from_u32(0xFF71 + noise % 45).unwrap_or('0')
}

/// Text appearing letter by letter from random signs.
pub fn decode(text: &str, ratio: f32, time: u32) -> String {
    let count = text.chars().count() as f32;
    let letters = text.chars().enumerate();
    letters
        .map(|(i, c)| match c {
            c if c == ' ' || (i as f32) < count * ratio => c,
            // Signs of another width would move the rest of the line.
            c if Span::raw(c.to_string()).width() != 1 => c,
            _ => katakana(noise(i as u32, 0, time / 40)),
        })
        .collect()
}

pub fn draw(buffer: &mut Buffer, area: Rect, theme: &Theme) {
    let motion = theme.motion;
    let time = motion.time;
    // Twice a minute or so, a line slips for an instant.
    let slip = (motion.awake && time > 3_000 && time % 9_000 < 120).then_some(time / 40 % 4);
    // A light crosses the logo.
    let light = match motion.awake {
        true => (time % 5_000) as f32 / 25.0,
        false => -99.0,
    };
    for y in 0..4u16.min(area.height) {
        let (top, bottom) = (LOGO[usize::from(y) * 2], LOGO[usize::from(y) * 2 + 1]);
        let shift = u16::from(slip == Some(u32::from(y)));
        let pixels = top.bytes().zip(bottom.bytes()).enumerate();
        for (x, pair) in pixels {
            let sign = match pair {
                (b'#', b'#') => '█',
                (b'#', _) => '▀',
                (_, b'#') => '▄',
                _ => continue,
            };
            let x = x as u16;
            let hidden = time < 150 + u32::from(x) * 20 + noise(x.into(), y.into(), 1) % 120;
            let sign = match hidden {
                true => katakana(noise(x.into(), y.into(), time / 50)),
                false => sign,
            };
            let place = f32::from(x) / 64.0 + f32::from(y) / 20.0 - time as f32 / 12_000.0;
            let distance = (f32::from(x) + f32::from(y) - light).abs();
            let style = match hidden {
                true => theme.good(),
                false => theme.glow(place, 0.8 - distance / 4.0),
            };
            put(buffer, area, x + shift, y, sign, style);
        }
    }
    // The cursor never sleeps, except when you do.
    if !motion.awake || (time / 500).is_multiple_of(2) {
        for x in 33..35 {
            put(buffer, area, x, 3, '▄', theme.accent());
        }
    }
    let motto = MOTTOS[motion.seed as usize % MOTTOS.len()];
    let typed = (time.saturating_sub(300) / 18) as usize;
    let motto: String = motto.chars().take(typed).collect();
    if area.height > 4 {
        let text = format!("> {motto}");
        let width = usize::from(area.width);
        buffer.set_stringn(area.x, area.y + 4, text, width, theme.dim());
    }
}

fn put(buffer: &mut Buffer, area: Rect, x: u16, y: u16, sign: char, style: ratatui::style::Style) {
    if x < area.width && y < area.height {
        buffer[(area.x + x, area.y + y)]
            .set_char(sign)
            .set_style(style);
    }
}

/// Face of the mascot, and what she is busy with.
pub fn mascot(app: &App, motion: Motion) -> (&'static str, String) {
    let error = app.notice.as_ref().is_some_and(|notice| notice.error);
    let running = app.queue.running();
    let blink = motion.awake && motion.time % 4_000 < 150;
    if error {
        ("(╥_╥)", String::new())
    } else if let Some(playing) = &app.playing {
        ("(⌐■_■)", playing.title.clone())
    } else if running > 0 {
        ("(ò_ó)", format!("{running} en cours"))
    } else if app.busy() {
        ("(o_O)", "je cherche…".into())
    } else if app.notice.is_some() {
        ("(^o^)", String::new())
    } else if !motion.awake {
        ("(-_-)", "zZ".into())
    } else if app.tab == Tab::Search && app.search.focused && app.detail().is_none() {
        ("(•_•)", "j'écoute".into())
    } else if blink {
        ("(-‿-)", String::new())
    } else {
        ("(◕‿◕)", String::new())
    }
}

/// Falling katakanas over the whole screen.
pub fn rain(buffer: &mut Buffer, theme: &Theme, since: u32) {
    const TAIL: u32 = 10;
    let area = buffer.area;
    for x in 0..area.width {
        let random = noise(x.into(), 7, 3);
        if random.is_multiple_of(3) {
            continue;
        }
        let speed = 40 + random % 60;
        let fallen = (since / speed).checked_sub(random % 30);
        let Some(head) = fallen else { continue };
        for back in 0..TAIL {
            let Some(y) = head.checked_sub(back) else {
                break;
            };
            let y = y % (u32::from(area.height) + 25);
            if y >= u32::from(area.height) {
                continue;
            }
            let sign = katakana(noise(x.into(), y, since / 200));
            let style = theme.glow(0.35 + back as f32 / 40.0, 0.9 - back as f32 / 2.0);
            put(buffer, area, x, y as u16, sign, style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::Depth;

    fn drawn(motion: Motion) -> Vec<String> {
        let area = Rect::new(0, 0, WIDTH, HEIGHT);
        let mut buffer = Buffer::empty(area);
        draw(&mut buffer, area, &Theme::new(Depth::Full, true, motion));
        let line = |y| (0..WIDTH).map(|x| buffer[(x, y)].symbol()).collect();
        (0..HEIGHT).map(line).collect()
    }

    #[test]
    fn the_logo_appears_from_random_signs() {
        assert!(LOGO.iter().all(|row| row.len() == LOGO[0].len()));
        let still = Motion::still();
        let end = drawn(still);
        assert!(
            end[3].contains("▀█████") || end[3].contains('█'),
            "{end:#?}"
        );
        assert!(end[4].contains(MOTTOS[0].get(..10).unwrap()), "{end:#?}");
        let start = drawn(Motion { time: 0, ..still });
        let signs = start.concat();
        assert!(signs.chars().any(|c| ('ｱ'..='ﾝ').contains(&c)), "{signs}");
        assert!(!end.concat().chars().any(|c| ('ｱ'..='ﾝ').contains(&c)));
    }

    #[test]
    fn a_decoded_text_keeps_its_width() {
        let text = "続き Reprendre l'été";
        for ratio in [0.0, 0.3, 0.9] {
            let shown = decode(text, ratio, 1234);
            assert_eq!(Span::raw(shown).width(), Span::raw(text).width());
        }
        assert_eq!(decode(text, 1.0, 1234), text);
        assert_ne!(decode(text, 0.0, 1234), text);
    }

    #[test]
    fn mottos_fit_under_the_logo() {
        for motto in MOTTOS {
            assert!(Span::raw(motto).width() <= 41, "{motto}");
        }
    }
}
