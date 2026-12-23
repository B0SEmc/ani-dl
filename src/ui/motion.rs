//! When to redraw, and how far the animations are.

use crate::app::App;
use std::time::{Duration, Instant};

const INTRO: Duration = Duration::from_millis(900);
const TRANSITION: Duration = Duration::from_millis(150);
const RAIN: Duration = Duration::from_secs(6);
/// Without a key for this long, nothing moves anymore.
const DOZE: Duration = Duration::from_secs(20);
/// Between two frames of a transition, then of an ambient animation.
pub const FAST: Duration = Duration::from_millis(33);
const SLOW: Duration = Duration::from_millis(100);
/// While loading in a window nobody looks at.
const HIDDEN: Duration = Duration::from_millis(500);

/// Place in time of the frame to draw.
#[derive(Debug, Clone, Copy)]
pub struct Motion {
    /// Milliseconds since the start.
    pub time: u32,
    /// Milliseconds since this screen was opened.
    pub scene: u32,
    pub awake: bool,
    /// Milliseconds since the rain started.
    pub rain: Option<u32>,
    /// Different at each launch.
    pub seed: u32,
}

impl Motion {
    /// Everything has reached its place.
    pub fn still() -> Self {
        Self {
            time: 60_000,
            scene: 60_000,
            awake: false,
            rain: None,
            seed: 0,
        }
    }

    /// How many lines of a list have appeared.
    pub fn revealed(&self, height: usize) -> usize {
        let total = TRANSITION.as_millis() as usize;
        match self.scene as usize {
            scene if scene >= total => height,
            scene => 1 + height * scene / total,
        }
    }

    /// Part of a title that is decoded, from 0 to 1.
    pub fn decoded(&self) -> f32 {
        (self.scene as f32 / TRANSITION.as_millis() as f32).min(1.0)
    }
}

/// Keeps track of what is on screen, to animate only what needs to be.
pub struct Stage {
    pub enabled: bool,
    focused: bool,
    start: Instant,
    input: Instant,
    scene: (String, Instant),
    rain: (usize, Option<Instant>),
    seed: u32,
}

impl Stage {
    pub fn new(app: &App, enabled: bool, seed: u32, now: Instant) -> Self {
        Self {
            enabled,
            focused: true,
            start: now,
            input: now,
            scene: (app.scene(), now),
            rain: (app.rains, None),
            seed,
        }
    }

    pub fn on_input(&mut self, now: Instant) {
        self.input = now;
        // Terminals that do not tell when they get the focus back.
        self.focused = true;
    }

    pub fn on_focus(&mut self, focused: bool, now: Instant) {
        self.focused = focused;
        if focused {
            self.input = now;
        }
    }

    /// To call after each change of the state.
    pub fn observe(&mut self, app: &App, now: Instant) {
        let scene = app.scene();
        if scene != self.scene.0 {
            self.scene = (scene, now);
        }
        if app.rains != self.rain.0 {
            self.rain = (app.rains, Some(now));
        }
    }

    pub fn awake(&self, now: Instant) -> bool {
        self.enabled && self.focused && now - self.input < DOZE
    }

    pub fn motion(&self, now: Instant) -> Motion {
        let ms = |since: Instant| (now - since).as_millis() as u32;
        let still = Motion::still();
        let rain = self.rain.1.filter(|since| now - *since < RAIN);
        if !self.enabled {
            return Motion {
                seed: self.seed,
                time: ms(self.start) + still.time,
                ..still
            };
        }
        Motion {
            time: ms(self.start),
            scene: ms(self.scene.1),
            awake: self.awake(now),
            rain: rain.map(ms),
            seed: self.seed,
        }
    }

    /// Time until the next frame if nothing happens; `None` when the screen is
    /// still.
    pub fn next_frame(&self, app: &App, now: Instant) -> Option<Duration> {
        let recent = |since: Instant, length| now - since < length;
        let moving = self.enabled
            && self.focused
            && (recent(self.start, INTRO)
                || recent(self.scene.1, TRANSITION)
                || self.rain.1.is_some_and(|since| recent(since, RAIN)));
        if moving {
            Some(FAST)
        } else if app.busy() {
            Some(if self.focused { SLOW } else { HIDDEN })
        } else if self.awake(now) {
            Some(SLOW)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Msg, Setup};
    use crate::library::Library;
    use crate::settings::Settings;
    use ratatui::crossterm::event::KeyCode;

    fn app() -> App {
        let (mut app, _) = App::new(Setup {
            settings: Some(Settings::default()),
            ..Setup::default()
        });
        app.update(Msg::Scanned(Library::default()));
        app
    }

    fn after(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn a_screen_nobody_touches_is_not_redrawn() {
        let (app, now) = (app(), Instant::now());
        let mut stage = Stage::new(&app, true, 0, now);
        assert_eq!(stage.next_frame(&app, now), Some(FAST));
        assert_eq!(stage.next_frame(&app, now + after(5_000)), Some(SLOW));
        assert_eq!(stage.next_frame(&app, now + after(21_000)), None);
        stage.on_input(now + after(22_000));
        assert_eq!(stage.next_frame(&app, now + after(22_100)), Some(SLOW));
        stage.on_focus(false, now + after(22_200));
        assert_eq!(stage.next_frame(&app, now + after(22_300)), None);
    }

    #[test]
    fn animations_can_be_turned_off() {
        let (mut app, now) = (app(), Instant::now());
        let stage = Stage::new(&app, false, 0, now);
        assert_eq!(stage.next_frame(&app, now), None);
        assert_eq!(stage.motion(now).revealed(9), 9);
        // A spinner is an information.
        app.update(Msg::Key(KeyCode::Char('/').into()));
        app.update(Msg::Key(KeyCode::Char('a').into()));
        app.update(Msg::Key(KeyCode::Enter.into()));
        assert_eq!(stage.next_frame(&app, now), Some(SLOW));
    }

    #[test]
    fn opening_a_screen_starts_a_short_transition() {
        let (mut app, now) = (app(), Instant::now());
        let mut stage = Stage::new(&app, true, 0, now);
        let later = now + after(5_000);
        stage.on_input(later);
        app.update(Msg::Key(KeyCode::Char('3').into()));
        stage.observe(&app, later);
        assert_eq!(stage.next_frame(&app, later), Some(FAST));
        assert_eq!(stage.motion(later).revealed(20), 1);
        let end = later + after(200);
        assert_eq!(stage.motion(end).revealed(20), 20);
        assert_eq!(stage.next_frame(&app, end), Some(SLOW));
    }
}
