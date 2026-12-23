//! Colors, icons, and where the drawn screen can be clicked.

use super::motion::Motion;
use crate::app::Hit;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

pub type Rgb = (u8, u8, u8);

pub const SAKURA: Rgb = (255, 92, 158);
pub const VIOLET: Rgb = (167, 139, 250);
pub const CYAN: Rgb = (61, 242, 224);
pub const ACID: Rgb = (250, 220, 90);
const MINT: Rgb = (92, 242, 155);
const CORAL: Rgb = (255, 107, 94);
const HAZE: Rgb = (132, 126, 160);
const PLUM: Rgb = (66, 36, 84);
const WHITE: Rgb = (255, 255, 255);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Depth {
    None,
    Indexed,
    Full,
}

impl Depth {
    pub fn detect(color: bool, variable: impl Fn(&str) -> Option<String>) -> Self {
        let value = |name| variable(name).unwrap_or_default().to_lowercase();
        let term = value("TERM");
        if !color || term == "dumb" {
            Self::None
        } else if ["truecolor", "24bit"].contains(&value("COLORTERM").as_str())
            || ["ghostty", "wezterm", "iterm.app", "vscode"]
                .contains(&value("TERM_PROGRAM").as_str())
            || ["kitty", "ghostty", "direct"]
                .iter()
                .any(|t| term.contains(t))
            || !value("WT_SESSION").is_empty()
        {
            Self::Full
        } else {
            Self::Indexed
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Home,
    Search,
    Library,
    Download,
    Resume,
    New,
    Fire,
    Quest,
    Folder,
    Open,
    Disk,
    Web,
    Key,
    Settings,
    Calendar,
    Tag,
}

/// Look of one frame, and the zones it makes clickable.
pub struct Theme {
    depth: Depth,
    pub icons: bool,
    pub motion: Motion,
    hits: RefCell<Vec<(Rect, Hit)>>,
    scroll_max: Cell<usize>,
    /// See `App::offsets`.
    pub offsets: Cell<[usize; 2]>,
    covered: Cell<bool>,
}

impl Theme {
    pub fn new(depth: Depth, icons: bool, motion: Motion) -> Self {
        Self {
            depth,
            icons,
            motion,
            hits: RefCell::default(),
            scroll_max: Cell::new(0),
            offsets: Cell::default(),
            covered: Cell::new(false),
        }
    }

    // ---- Clicks ----

    pub fn clickable(&self, area: Rect, hit: Hit) {
        self.hits.borrow_mut().push((area, hit));
    }

    /// A window covers the screen: what is below cannot be clicked.
    pub fn cover(&self) {
        self.hits.borrow_mut().clear();
        self.covered.set(true);
    }

    /// First line to show of a text too long for its place.
    /// First line to show in a list. It only changes when the selected line is
    /// out of sight: a second click must find the same line.
    pub fn offset(&self, selected: usize, len: usize, height: usize) -> usize {
        let mut offsets = self.offsets.get();
        let offset = &mut offsets[usize::from(self.covered.get())];
        if selected + 1 == *offset {
            *offset = selected;
        } else if selected == *offset + height {
            *offset += 1;
        } else if !(*offset..*offset + height).contains(&selected) {
            *offset = selected.saturating_sub(height / 2);
        }
        *offset = (*offset).min(len.saturating_sub(height));
        let offset = *offset;
        self.offsets.set(offsets);
        offset
    }

    pub fn scrolled(&self, wanted: usize, lines: usize, height: u16) -> u16 {
        let max = lines.saturating_sub(height.into());
        self.scroll_max.set(max);
        wanted.min(max) as u16
    }

    /// What can be clicked, and how far the text can be scrolled.
    pub fn finish(self) -> (Hits, usize) {
        (Hits(self.hits.into_inner()), self.scroll_max.get())
    }

    // ---- Colors ----

    pub fn color(&self, (r, g, b): Rgb) -> Option<Color> {
        // Nearest step of the 6×6×6 cube.
        let step = |c: u8| match c {
            0..48 => 0,
            48..115 => 1,
            _ => (c - 35) / 40,
        };
        match self.depth {
            Depth::None => None,
            Depth::Indexed => Some(Color::Indexed(16 + 36 * step(r) + 6 * step(g) + step(b))),
            Depth::Full => Some(Color::Rgb(r, g, b)),
        }
    }

    pub fn fg(&self, rgb: Rgb) -> Style {
        self.color(rgb).map_or(Style::new(), |c| Style::new().fg(c))
    }

    pub fn accent(&self) -> Style {
        self.fg(SAKURA)
    }

    pub fn second(&self) -> Style {
        self.fg(CYAN)
    }

    pub fn third(&self) -> Style {
        self.fg(VIOLET)
    }

    pub fn dim(&self) -> Style {
        self.fg(HAZE)
    }

    pub fn good(&self) -> Style {
        self.fg(MINT)
    }

    pub fn warning(&self) -> Style {
        self.fg(ACID)
    }

    pub fn error(&self) -> Style {
        self.fg(CORAL)
    }

    /// Highlight a line. Its plain and dim texts become white, the other colors
    /// are readable on this background.
    pub fn select(&self, buffer: &mut Buffer, line: Rect) {
        let bold = Style::new().add_modifier(Modifier::BOLD);
        buffer.set_style(line, bold);
        let (Some(bg), Some(white)) = (self.color(PLUM), self.color(WHITE)) else {
            return;
        };
        let dim = self.color(HAZE);
        for position in line.positions() {
            let cell = &mut buffer[position];
            cell.bg = bg;
            if cell.fg == Color::Reset || Some(cell.fg) == dim {
                cell.fg = white;
            }
        }
    }

    /// Active tab, or a key.
    pub fn badge(&self, rgb: Rgb) -> Style {
        let bold = Style::new().add_modifier(Modifier::BOLD);
        match (self.color(rgb), self.color((20, 12, 30))) {
            (Some(bg), Some(fg)) => bold.bg(bg).fg(fg),
            _ => bold.add_modifier(Modifier::REVERSED),
        }
    }

    /// Color at this place of the pink, violet, cyan loop.
    pub fn neon(&self, at: f32) -> Style {
        self.fg(neon(at))
    }

    pub fn glow(&self, at: f32, white: f32) -> Style {
        self.fg(mix(neon(at), WHITE, white))
    }

    pub fn gradient(&self, text: &str) -> Vec<Span<'static>> {
        let count = text.chars().count().max(12) as f32;
        let letters = text.chars().enumerate();
        letters
            .map(|(i, c)| {
                let style = self.neon(i as f32 / count / 2.0);
                Span::styled(c.to_string(), style.add_modifier(Modifier::BOLD))
            })
            .collect()
    }

    // ---- Icons ----

    /// With the space that follows; empty without a suitable font.
    pub fn icon(&self, icon: Icon) -> &'static str {
        if !self.icons {
            return "";
        }
        match icon {
            Icon::Home => "\u{f015} ",
            Icon::Search => "\u{f002} ",
            Icon::Library => "\u{f02d} ",
            Icon::Download => "\u{f019} ",
            Icon::Resume => "\u{f1da} ",
            Icon::New => "\u{f0e7} ",
            Icon::Fire => "\u{f06d} ",
            Icon::Quest => "\u{f091} ",
            Icon::Folder => "\u{f07b} ",
            Icon::Open => "\u{f07c} ",
            Icon::Disk => "\u{f0a0} ",
            Icon::Web => "\u{f0ac} ",
            Icon::Key => "\u{f084} ",
            Icon::Settings => "\u{f013} ",
            Icon::Calendar => "\u{f073} ",
            Icon::Tag => "\u{f02b} ",
        }
    }

    /// `続き Reprendre`, or `Reprendre` alone.
    pub fn section(&self, icon: Icon, japanese: &str, name: &str) -> Vec<Span<'static>> {
        let mut spans = vec![];
        if self.icons {
            spans.push(Span::styled(self.icon(icon), self.accent()));
            spans.push(Span::styled(format!("{japanese} "), self.third()));
        }
        spans.push(Span::styled(
            name.to_string(),
            self.second().add_modifier(Modifier::BOLD),
        ));
        spans
    }
}

/// Clickable zones of the last drawn screen.
#[derive(Default)]
pub struct Hits(Vec<(Rect, Hit)>);

impl Hits {
    pub fn at(&self, x: u16, y: u16) -> Option<Hit> {
        let position = Position::new(x, y);
        let mut last_first = self.0.iter().rev();
        let (_, hit) = last_first.find(|(area, _)| area.contains(position))?;
        Some(*hit)
    }
}

fn mix(from: Rgb, to: Rgb, ratio: f32) -> Rgb {
    let ratio = ratio.clamp(0.0, 1.0);
    let part = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * ratio) as u8;
    (part(from.0, to.0), part(from.1, to.1), part(from.2, to.2))
}

/// Endless loop: 0 and 1 are the same color.
fn neon(at: f32) -> Rgb {
    let stops = [SAKURA, VIOLET, CYAN, VIOLET];
    let at = at.rem_euclid(1.0) * stops.len() as f32;
    let index = at as usize % stops.len();
    mix(stops[index], stops[(index + 1) % stops.len()], at.fract())
}

/// Can this terminal show Nerd Font icons? It cannot be asked: rely on the
/// terminals that include them, then on the installed fonts.
pub fn detect_icons(variable: impl Fn(&str) -> Option<String>) -> bool {
    let value = |name| variable(name).unwrap_or_default().to_lowercase();
    if ["ghostty", "wezterm"].contains(&value("TERM_PROGRAM").as_str())
        || ["kitty", "ghostty"]
            .iter()
            .any(|t| value("TERM").contains(t))
    {
        return true;
    }
    let folders = [
        dirs::font_dir(),
        Some(PathBuf::from("/Library/Fonts")),
        Some(PathBuf::from("/usr/share/fonts")),
        dirs::data_local_dir().map(|dir| dir.join("Microsoft/Windows/Fonts")),
    ];
    folders
        .into_iter()
        .flatten()
        .any(|dir| holds_nerd_font(&dir, 2))
}

fn holds_nerd_font(folder: &std::path::Path, depth: u8) -> bool {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.into_iter().any(|entry| {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        name.contains("nerd")
            || depth > 0
                && entry.file_type().is_ok_and(|t| t.is_dir())
                && holds_nerd_font(&entry.path(), depth - 1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(list: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<String> + 'a {
        |name| {
            let found = list.iter().find(|(n, _)| *n == name);
            found.map(|(_, value)| value.to_string())
        }
    }

    #[test]
    fn colors_follow_what_the_terminal_can_do() {
        let depth = |list: &[(&str, &str)]| Depth::detect(true, env(list));
        assert_eq!(depth(&[("COLORTERM", "truecolor")]), Depth::Full);
        assert_eq!(depth(&[("TERM", "xterm-ghostty")]), Depth::Full);
        assert_eq!(depth(&[("TERM", "xterm-256color")]), Depth::Indexed);
        assert_eq!(depth(&[("TERM", "dumb")]), Depth::None);
        let truecolor = env(&[("COLORTERM", "truecolor")]);
        assert_eq!(Depth::detect(false, truecolor), Depth::None);

        let theme = |depth| Theme::new(depth, true, Motion::still());
        assert_eq!(
            theme(Depth::Indexed).color((255, 95, 135)),
            Some(Color::Indexed(204))
        );
        assert_eq!(
            theme(Depth::Indexed).color(WHITE),
            Some(Color::Indexed(231))
        );
        let none = theme(Depth::None);
        assert_eq!(
            (none.accent(), none.neon(0.3)),
            (Style::new(), Style::new())
        );
        // Without colors, the selection and the tabs must still be visible.
        let line = Rect::new(0, 0, 3, 1);
        let mut buffer = Buffer::empty(line);
        none.select(&mut buffer, line);
        assert!(buffer[(2, 0)].modifier.contains(Modifier::BOLD));
        assert!(none.badge(SAKURA).add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn the_topmost_zone_is_clicked() {
        let theme = Theme::new(Depth::Full, true, Motion::still());
        theme.clickable(Rect::new(0, 0, 10, 10), Hit::Row(1));
        theme.clickable(Rect::new(2, 2, 3, 1), Hit::Row(2));
        let (hits, _) = theme.finish();
        assert_eq!(hits.at(3, 2), Some(Hit::Row(2)));
        assert_eq!(hits.at(3, 3), Some(Hit::Row(1)));
        assert_eq!(hits.at(10, 3), None);
    }
}
