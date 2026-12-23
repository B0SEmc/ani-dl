//! The event loop: draws the state, carries out the effects in the
//! background, and sends their results back as messages.

use crate::app::{App, Candidate, Effect, Media, Msg, Setup, Side, Start};
use crate::downloads::{self, Download, Outcome};
use crate::folders;
use crate::hosts;
use crate::library;
use crate::matching;
use crate::player::{self, Target};
use crate::posters::{self, Posters};
use crate::process::CancelToken;
use crate::progress::{EpisodeKey, Progress};
use crate::settings::{self, Settings};
use crate::sources::anime_sama::AnimeSama;
use crate::sources::catalog::Catalog;
use crate::sources::voir_anime::{self, VoirAnime};
use crate::sources::{Site, Source};
use crate::tmdb::{Client, Token};
use crate::ui::{self, Depth, FAST, Hits, Stage, Theme};
use crate::{config, store};
use anyhow::{Context, Result, anyhow};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableFocusChange, DisableMouseCapture, EnableFocusChange, Event, MouseButton,
    MouseEventKind,
};
use ratatui::crossterm::terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate};
use ratatui::crossterm::{execute, queue};
use ratatui_image::picker::Picker;
use std::collections::HashMap;
use std::fs::{self, File, TryLockError};
#[cfg(unix)]
use std::io::Write;
use std::io::stdout;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(100);
/// Ticks after a message. Every delay of the state is shorter: past them, the
/// app sleeps until something happens.
const SETTLE: u32 = 10;
/// How often a sleeping app checks that its window still exists.
const IDLE: Duration = Duration::from_millis(500);
/// Time left to the child processes to stop when quitting.
const SHUTDOWN: Duration = Duration::from_secs(2);

struct Paths {
    settings: PathBuf,
    progress: PathBuf,
    links: PathBuf,
    downloads: PathBuf,
    choices: PathBuf,
    /// Folder of the TMDB key.
    config: PathBuf,
}

struct Runtime {
    paths: Paths,
    sender: Sender<Msg>,
    catalog: Arc<Catalog>,
    downloads: HashMap<u64, CancelToken>,
    player: Option<CancelToken>,
    /// Held as long as this instance manages the downloads.
    lock: Option<File>,
    country: String,
    tmdb: Option<Arc<Client>>,
    posters: Option<Arc<Posters>>,
    /// Settings as last read or written.
    saved: Settings,
    /// What the terminal can show, when it was asked.
    native: Option<Picker>,
    color: bool,
    /// The system asked the app to stop.
    closing: Arc<AtomicBool>,
}

pub fn run(start: Start) -> Result<()> {
    let data = settings::data_dir();
    let config = settings::config_dir();
    let paths = Paths {
        settings: config.join("config.toml"),
        progress: data.join("progress.json"),
        links: data.join("links.json"),
        downloads: data.join("downloads.json"),
        choices: data.join("tmdb.json"),
        config,
    };
    let user_settings = Settings::load(&paths.settings)?;
    let lock = lock_downloads(&data)?;

    let (progress, w1) = store::load(&paths.progress);
    let (links, w2) = store::load(&paths.links);
    let (queue, w3) = match lock {
        Some(_) => store::load(&paths.downloads),
        None => Default::default(),
    };
    let (choices, w4) = store::load(&paths.choices);
    // A bad key only means no information about the animes.
    let (token, w5) = match Token::find(&paths.config) {
        Ok(token) => (token, None),
        Err(e) => (None, Some(format!("{e:#}"))),
    };
    let saved = user_settings.clone().unwrap_or_default();
    let country = saved.country.clone();
    let tmdb = token.map(|token| Client::connect(token, &country));
    let tmdb = tmdb.transpose()?.map(Arc::new);

    let color = std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    // Before the terminal changes: it must be given back whatever happens.
    let closing = closing_signal();
    let mut terminal = ratatui::init();
    keep_terminal_on_worker_panic();
    listen_to_window(saved.mouse);
    // Asks the terminal: to be done before reading the keyboard.
    let picker = posters::picker(&saved.images, color);
    let native = picker.clone().filter(|_| saved.images == "auto");
    let posters = connect_posters(picker);

    let setup = Setup {
        settings: user_settings,
        progress,
        links,
        queue,
        downloads_locked: lock.is_none(),
        warnings: [w1, w2, w3, w4, w5].into_iter().flatten().collect(),
        current_dir: std::env::current_dir()
            .map(|d| d.display().to_string())
            .unwrap_or_default(),
        tmdb: tmdb.is_some(),
        key_in_environment: Token::in_environment(),
        images: posters.is_some(),
        choices,
        nerd_font: ui::detect_icons(variable),
        start,
    };

    let (sender, receiver) = mpsc::channel();
    let mut runtime = Runtime {
        paths,
        catalog: Arc::new(connect_catalog(sender.clone())),
        sender,
        downloads: HashMap::new(),
        player: None,
        lock,
        country,
        tmdb,
        posters,
        saved,
        native,
        color,
        closing,
    };
    let (mut app, effects) = App::new(setup);

    runtime.read_keyboard();
    let seed = std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .subsec_micros();
    let stage = Stage::new(&app, app.settings.animations, seed, Instant::now());
    let depth = Depth::detect(color, variable);
    let result = runtime.main_loop(&mut terminal, &mut app, effects, &receiver, stage, depth);
    // Fails when the window is already closed.
    let _ = execute!(stdout(), DisableMouseCapture, DisableFocusChange);
    let _ = ratatui::try_restore();
    runtime.shut_down(&mut app, &receiver);
    result
}

/// `None` if another instance already manages the downloads.
fn lock_downloads(data: &Path) -> Result<Option<File>> {
    let open = || {
        fs::create_dir_all(data)?;
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data.join("downloads.lock"))
    };
    let file = open().with_context(|| format!("Dossier {} inaccessible", data.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        // File system without locks: assume a single instance.
        Err(TryLockError::Error(_)) => Ok(Some(file)),
    }
}

/// Becomes `true` when the terminal window is closed, or the app asked to stop:
/// time to save and to stop the child processes.
fn closing_signal() -> Arc<AtomicBool> {
    #[cfg(unix)]
    use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
    let closing = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    for signal in [SIGHUP, SIGINT, SIGTERM] {
        let _ = signal_hook::flag::register(signal, closing.clone());
    }
    closing
}

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn connect_posters(picker: Option<Picker>) -> Option<Arc<Posters>> {
    let posters = Posters::connect(posters::cache_dir(), picker?).ok()?;
    Some(Arc::new(posters))
}

/// Ask for the clicks, and to know when the window is in front.
fn listen_to_window(mouse: bool) {
    if mouse {
        listen_to_mouse();
    }
    let _ = execute!(stdout(), EnableFocusChange);
}

/// Clicks and wheel only: not every move of the mouse.
fn listen_to_mouse() {
    #[cfg(unix)]
    {
        let mut out = stdout();
        let _ = out.write_all(b"\x1b[?1000h\x1b[?1006h");
        let _ = out.flush();
    }
    #[cfg(windows)]
    let _ = execute!(stdout(), event::EnableMouseCapture);
}

/// `ratatui` restores the terminal on any panic. That is right for the main
/// thread only: a worker's failure is reported inside the interface.
fn keep_terminal_on_worker_panic() {
    let restore = panic::take_hook();
    let main = thread::current().id();
    panic::set_hook(Box::new(move |info| {
        if thread::current().id() == main {
            let _ = execute!(stdout(), DisableMouseCapture, DisableFocusChange);
            restore(info);
        }
    }));
}

impl Runtime {
    fn main_loop(
        &mut self,
        terminal: &mut DefaultTerminal,
        app: &mut App,
        effects: Vec<Effect>,
        receiver: &Receiver<Msg>,
        mut stage: Stage,
        depth: Depth,
    ) -> Result<()> {
        for effect in effects {
            self.carry_out(app, effect);
        }
        let mut hits = Hits::default();
        // The lines may have moved since they were drawn.
        let mut moved = false;
        let mut drawn = Instant::now();
        let mut next_draw = Some(drawn);
        let mut animated = true;
        let mut ticks = SETTLE;
        let mut next_tick = drawn + TICK;
        loop {
            if self.closing.load(Ordering::Relaxed) {
                for effect in app.quit() {
                    self.carry_out(app, effect);
                }
                return Ok(());
            }
            let now = Instant::now();
            if next_draw.is_some_and(|at| at <= now) {
                let theme = Theme::new(depth, app.icons(), stage.motion(now));
                // The terminal shows the whole frame at once.
                queue!(stdout(), BeginSynchronizedUpdate)?;
                terminal.draw(|frame| ui::draw(frame, app, &theme))?;
                execute!(stdout(), EndSynchronizedUpdate)?;
                app.offsets = theme.offsets.get();
                (hits, app.scroll_max) = theme.finish();
                (drawn, moved) = (now, false);
                let next = stage.next_frame(app, now);
                // The last frame of an animation shows where it ends.
                next_draw = next.or(animated.then_some(FAST)).map(|delay| now + delay);
                animated = next.is_some();
            }

            if app.shows_toasts() && ticks == 0 {
                (ticks, next_tick) = (1, Instant::now() + TICK);
            }
            let tick = (ticks > 0).then_some(next_tick);
            let wake = next_draw.into_iter().chain(tick).min();
            let wait = wake.map_or(IDLE, |at| at.saturating_duration_since(Instant::now()));
            let mut messages = vec![];
            match receiver.recv_timeout(wait.min(IDLE)) {
                Ok(message) => messages.push(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(anyhow!("Boucle interrompue")),
            }
            messages.extend(receiver.try_iter());

            let now = Instant::now();
            if !messages.is_empty() {
                if ticks == 0 {
                    next_tick = now + TICK;
                }
                ticks = SETTLE;
            }
            if ticks > 0 && next_tick <= now {
                (ticks, next_tick) = (ticks - 1, now + TICK);
                messages.push(Msg::Tick);
            }
            // An answer can wait for the next frame, a key cannot.
            let mut due = None;
            for message in messages {
                let message = match message {
                    Msg::Focus(focused) => {
                        stage.on_focus(focused, now);
                        message
                    }
                    Msg::Press { .. } if moved => continue,
                    Msg::Press { x, y } => match hits.at(x, y) {
                        Some(hit) => Msg::Click(hit),
                        None => continue,
                    },
                    message => message,
                };
                let input = message.is_input();
                if input {
                    stage.on_input(now);
                }
                let at = if input { now } else { now.max(drawn + FAST) };
                due = Some(due.map_or(at, |due: Instant| due.min(at)));
                moved |= !matches!(
                    message,
                    Msg::Tick | Msg::Transfer { .. } | Msg::Position { .. } | Msg::Focus(_)
                );
                for effect in app.update(message) {
                    if effect == Effect::Quit {
                        return Ok(());
                    }
                    self.carry_out(app, effect);
                }
            }
            if let Some(due) = due {
                stage.enabled = app.settings.animations;
                stage.observe(app, now);
                next_draw = Some(next_draw.map_or(due, |at| at.min(due)));
            }
        }
    }

    fn read_keyboard(&self) {
        let sender = self.sender.clone();
        thread::spawn(move || {
            loop {
                let message = match event::read() {
                    Ok(Event::Key(key)) => Msg::Key(key),
                    Ok(Event::Resize(..)) => Msg::Resized,
                    Ok(Event::FocusGained) => Msg::Focus(true),
                    Ok(Event::FocusLost) => Msg::Focus(false),
                    Ok(Event::Mouse(mouse)) => match mouse.kind {
                        MouseEventKind::Down(MouseButton::Left) => Msg::Press {
                            x: mouse.column,
                            y: mouse.row,
                        },
                        MouseEventKind::ScrollDown => Msg::Scroll { down: true },
                        MouseEventKind::ScrollUp => Msg::Scroll { down: false },
                        _ => continue,
                    },
                    Ok(_) => continue,
                    Err(_) => return,
                };
                if sender.send(message).is_err() {
                    return;
                }
            }
        });
    }

    /// Run a job in the background. A job that panics still answers, so the
    /// interface never waits forever.
    fn spawn(
        &self,
        failed: impl FnOnce(String) -> Msg + Send + 'static,
        job: impl FnOnce(&Sender<Msg>) -> Msg + Send + 'static,
    ) {
        let sender = self.sender.clone();
        thread::spawn(move || {
            let message = panic::catch_unwind(AssertUnwindSafe(|| job(&sender)))
                .unwrap_or_else(|_| failed("Erreur interne d'ani-dl".into()));
            let _ = sender.send(message);
        });
    }

    /// Ask the sites something, finding their address first if needed.
    fn ask<T: 'static>(
        &self,
        question: impl FnOnce(&Catalog) -> Result<T> + Send + 'static,
        answer: impl Fn(Result<T, String>) -> Msg + Clone + Send + 'static,
    ) {
        let catalog = self.catalog.clone();
        let failed = answer.clone();
        self.spawn(
            move |error| failed(Err(error)),
            move |_| answer(question(&catalog).map_err(|e| format!("{e:#}"))),
        );
    }

    /// Ask TMDB something.
    fn consult<T: 'static>(
        &self,
        question: impl FnOnce(&Client) -> Result<T> + Send + 'static,
        answer: impl Fn(Result<T, String>) -> Msg + Clone + Send + 'static,
    ) {
        let client = self.tmdb.clone();
        let failed = answer.clone();
        self.spawn(
            move |error| failed(Err(error)),
            move |_| {
                let result = client
                    .ok_or_else(|| anyhow!("Aucune clé TMDB (K pour l'ajouter)"))
                    .and_then(|client| question(&client));
                answer(result.map_err(|e| format!("{e:#}")))
            },
        );
    }

    fn carry_out(&mut self, app: &mut App, effect: Effect) {
        match effect {
            Effect::Quit => {}
            Effect::Search { seq, query } => {
                for site in Site::ALL {
                    let query = query.clone();
                    self.ask(
                        move |c| c.site(site)?.search(&query),
                        move |result| Msg::Searched { seq, site, result },
                    );
                }
            }
            Effect::LoadSeasons(anime) => {
                let slug = anime.slug.clone();
                self.ask(
                    move |c| c.site(anime.site())?.get_seasons(&anime),
                    move |result| Msg::Seasons {
                        slug: slug.clone(),
                        result,
                    },
                );
            }
            Effect::ProbeLangs { anime, season } => {
                let (slug, id) = (anime.slug.clone(), season.id.clone());
                self.ask(
                    move |c| c.site(anime.site())?.probe_langs(&anime, &season),
                    move |result| Msg::Langs {
                        slug: slug.clone(),
                        season: id.clone(),
                        result,
                    },
                );
            }
            Effect::LoadEpisodes {
                anime,
                season,
                lang,
            } => {
                let (slug, id, language) = (anime.slug.clone(), season.clone(), lang.clone());
                self.ask(
                    move |c| {
                        let site = c.site(anime.site())?;
                        site.get_episodes(&anime, &season, &lang)
                    },
                    move |result| Msg::Episodes {
                        slug: slug.clone(),
                        season: id.clone(),
                        lang: language.clone(),
                        result,
                    },
                );
            }
            Effect::Scan(dirs) => {
                self.spawn(Msg::Problem, move |_| Msg::Scanned(library::scan(&dirs)))
            }
            Effect::Play {
                media,
                title,
                key,
                start,
            } => self.play(media, title, key, start),
            Effect::Download(download) => self.download(*download),
            Effect::CancelDownload(id) => {
                if let Some(cancel) = self.downloads.get(&id) {
                    cancel.cancel();
                }
            }
            Effect::Open(target) => self.spawn(Msg::Problem, move |_| open_target(&target)),
            Effect::OpenPage { anime, season } => self.ask(
                move |catalog| {
                    let season = season
                        .as_ref()
                        .map(|(id, lang)| (id.as_str(), lang.as_str()));
                    Ok(catalog.site(anime.site())?.page(&anime, season))
                },
                |page| match page {
                    Ok(url) => open_target(&url),
                    Err(error) => Msg::Problem(error),
                },
            ),
            Effect::Trash(path) => self.spawn(
                |error| Msg::Trashed(Err(error)),
                move |_| Msg::Trashed(move_to_trash(&path)),
            ),
            Effect::CheckFolder(path) => {
                self.spawn(Msg::Problem, move |_| Msg::FolderChecked {
                    exists: path.is_dir(),
                    path,
                });
            }
            Effect::ListFolder(path) => {
                self.spawn(Msg::Problem, move |_| Msg::FolderListed {
                    result: folders::list(&path),
                    path,
                });
            }
            Effect::CreateFolder(path) => {
                self.spawn(Msg::Problem, move |_| Msg::FolderCreated {
                    result: folders::create(&path),
                    path,
                });
            }
            Effect::SaveProgress => {
                // Another window may have saved other episodes.
                let (saved, warning) = store::load::<Progress>(&self.paths.progress);
                app.merge_progress(saved);
                self.report(warning.map_or(Ok(()), |w| Err(anyhow!(w))));
                self.report(store::save(&self.paths.progress, &app.progress));
            }
            Effect::SaveDownloads => {
                if self.lock.is_some() {
                    self.report(store::save(&self.paths.downloads, &app.queue));
                }
            }
            Effect::SaveLinks => {
                let (saved, warning) = store::load(&self.paths.links);
                app.merge_links(saved);
                self.report(warning.map_or(Ok(()), |w| Err(anyhow!(w))));
                self.report(store::save(&self.paths.links, &app.links));
            }
            Effect::SaveSettings => {
                let result = self.save_settings(app);
                self.report(result);
            }
            Effect::UseMouse(true) => listen_to_mouse(),
            Effect::UseMouse(false) => {
                let _ = execute!(stdout(), DisableMouseCapture);
            }
            Effect::UseImages(setting) => {
                // The terminal can only be asked before the keyboard is read.
                let picker = match (setting.as_str(), &self.native) {
                    ("auto", Some(native)) => Some(native.clone()),
                    ("auto", None) => {
                        let text = "Vraies images au prochain lancement, blocs en attendant";
                        let _ = self.sender.send(Msg::Info(text.into()));
                        posters::picker("blocs", self.color)
                    }
                    (setting, _) => posters::picker(setting, self.color),
                };
                self.posters = connect_posters(picker);
                app.tmdb.images = self.posters.is_some();
            }
            Effect::UseCountry(country) => {
                self.country = country;
                match Token::find(&self.paths.config) {
                    Ok(Some(token)) => match Client::connect(token, &self.country) {
                        Ok(client) => self.tmdb = Some(Arc::new(client)),
                        Err(e) => self.report(Err(e)),
                    },
                    Ok(None) => {}
                    Err(e) => self.report(Err(e)),
                }
            }
            Effect::SearchTitles { seq, query } => {
                self.consult(
                    move |tmdb| tmdb.search(&query),
                    move |result| Msg::Titles { seq, result },
                );
            }
            Effect::LoadTrends => {
                let today = chrono::Local::now().date_naive();
                self.consult(move |tmdb| tmdb.trending(today), Msg::Trends);
            }
            Effect::Identify { key, name } => {
                self.consult(
                    move |tmdb| tmdb.identify(&name),
                    move |result| Msg::Identified {
                        key: key.clone(),
                        result,
                    },
                );
            }
            Effect::LoadSheet(id) => {
                self.consult(
                    move |tmdb| tmdb.sheet(id),
                    move |result| Msg::Sheet { id, result },
                );
            }
            Effect::LoadPoster(path) => {
                let Some(posters) = self.posters.clone() else {
                    return;
                };
                let name = path.clone();
                self.spawn(
                    move |error| Msg::Poster {
                        path: name,
                        result: Err(error),
                    },
                    move |_| Msg::Poster {
                        result: posters.load(&path).map_err(|e| format!("{e:#}")),
                        path,
                    },
                );
            }
            Effect::FindSource(title) => {
                let (id, client) = (title.id, self.tmdb.clone());
                self.ask(
                    move |catalog| {
                        // Without the sheet, the main names may be enough.
                        let sheet = client.as_ref().and_then(|client| client.sheet(id).ok());
                        let names =
                            sheet.map_or(vec![title.name, title.original_name], |s| s.names);
                        let mut found = matching::find(catalog, &names)?;
                        if let Some(anime) = &found.exact {
                            let namesake = client.map(|c| c.has_namesake(&anime.name, id));
                            if !matches!(namesake, Some(Ok(false))) {
                                found.doubt();
                            }
                        }
                        Ok(found)
                    },
                    move |result| Msg::SourceFound { id, result },
                );
            }
            Effect::PickSearch {
                seq,
                side: Side::Source,
                query,
            } => self.ask(
                move |catalog| {
                    let found = catalog.search(&query)?;
                    Ok(found.into_iter().map(Candidate::Source).collect())
                },
                move |result| Msg::Picked { seq, result },
            ),
            Effect::PickSearch {
                seq,
                side: Side::Title,
                query,
            } => self.consult(
                move |tmdb| {
                    let found = tmdb.search(&query)?;
                    Ok(found.into_iter().map(Candidate::Title).collect())
                },
                move |result| Msg::Picked { seq, result },
            ),
            Effect::CheckKey(token) => {
                let (country, same) = (self.country.clone(), token.clone());
                self.spawn(
                    move |error| Msg::KeyChecked {
                        token: same,
                        result: Err(error),
                    },
                    move |_| {
                        let result = Client::connect(token.clone(), &country)
                            .and_then(|client| client.check())
                            .map_err(|e| format!("{e:#}"));
                        Msg::KeyChecked { token, result }
                    },
                );
            }
            Effect::UseKey(token) => {
                self.report(token.save(&self.paths.config));
                match Client::connect(token, &self.country) {
                    Ok(client) => self.tmdb = Some(Arc::new(client)),
                    Err(e) => self.report(Err(e)),
                }
            }
            Effect::SaveChoices => {
                let (saved, warning) = store::load(&self.paths.choices);
                app.tmdb.choices.merge(saved);
                self.report(warning.map_or(Ok(()), |w| Err(anyhow!(w))));
                self.report(store::save(&self.paths.choices, &app.tmdb.choices));
            }
        }
    }

    fn save_settings(&mut self, app: &App) -> Result<()> {
        let settings = match Settings::load(&self.paths.settings)? {
            Some(mut settings) => {
                settings.follow(&self.saved, &app.settings);
                settings
            }
            None => app.settings.clone(),
        };
        settings.save(&self.paths.settings)?;
        self.saved = app.settings.clone();
        Ok(())
    }

    fn report(&self, result: Result<()>) {
        if let Err(e) = result {
            let _ = self.sender.send(Msg::Problem(format!("{e:#}")));
        }
    }

    fn play(&mut self, media: Media, title: String, key: EpisodeKey, start: f64) {
        let cancel = CancelToken::default();
        self.player = Some(cancel.clone());
        self.spawn(
            |error| Msg::Played(Err(error)),
            move |sender| {
                let follow = |position, duration| {
                    let _ = sender.send(Msg::Position {
                        key: key.clone(),
                        position,
                        duration,
                    });
                };
                let target = match media {
                    Media::File(path) => Ok(Target::file(&path)),
                    Media::Online(video) => {
                        let inform = |text| {
                            let _ = sender.send(Msg::Info(text));
                        };
                        inform("Recherche du meilleur lecteur…".into());
                        let stream = hosts::best_stream(Path::new("yt-dlp"), &video, &cancel);
                        if let Ok(stream) = &stream {
                            let quality = stream.height.map(|height| format!(" en {height}p"));
                            inform(format!("Lecture{}", quality.unwrap_or_default()));
                        }
                        stream.map(|stream| Target::stream(&stream, &title))
                    }
                };
                let play = |target| player::play(Path::new("mpv"), &target, start, follow, &cancel);
                Msg::Played(target.and_then(play).map_err(|e| format!("{e:#}")))
            },
        );
    }

    fn download(&mut self, download: Download) {
        let id = download.id;
        let cancel = CancelToken::default();
        self.downloads.insert(id, cancel.clone());
        self.spawn(
            move |error| Msg::DownloadEnded {
                id,
                outcome: Outcome::Failed(error),
            },
            move |sender| {
                let follow = |transfer| {
                    let _ = sender.send(Msg::Transfer { id, transfer });
                };
                let outcome = downloads::run(Path::new("yt-dlp"), &download, follow, &cancel);
                Msg::DownloadEnded { id, outcome }
            },
        );
    }

    /// Stop the child processes, and save the position of the current video.
    fn shut_down(&mut self, app: &mut App, receiver: &Receiver<Msg>) {
        self.downloads.values().for_each(CancelToken::cancel);
        self.report_unsaved(app);
        let Some(player) = self.player.take().filter(|_| app.playing.is_some()) else {
            return;
        };
        player.cancel();
        let deadline = Instant::now() + SHUTDOWN;
        while let Ok(message) =
            receiver.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            match message {
                Msg::Position { .. } => {
                    app.update(message);
                }
                Msg::Played(_) => break,
                _ => {}
            }
        }
        self.report_unsaved(app);
    }

    fn report_unsaved(&self, app: &mut App) {
        let (saved, _) = store::load::<Progress>(&self.paths.progress);
        app.merge_progress(saved);
        if let Err(e) = store::save(&self.paths.progress, &app.progress) {
            eprintln!("{e:#}");
        }
    }
}

fn connect_catalog(sender: Sender<Msg>) -> Catalog {
    let voir_anime = || {
        let site = VoirAnime::new(voir_anime::find_domain()?)?;
        Ok(Arc::new(site) as Arc<dyn Source>)
    };
    let anime_sama = move || {
        let mirror = config::resolve_base_url()?;
        if mirror.skipped > 0 {
            let text = format!(
                "anime-sama : {} ({} miroir(s) ignoré(s), détails avec « ani-dl doctor »)",
                mirror.url, mirror.skipped
            );
            let _ = sender.send(Msg::Info(text));
        }
        Ok(Arc::new(AnimeSama::new(mirror.url)) as Arc<dyn Source>)
    };
    Catalog::new(voir_anime, anime_sama)
}

fn open_target(target: &str) -> Msg {
    if !target.starts_with("http") && !Path::new(target).exists() {
        return Msg::Problem(format!("{target} n'existe pas encore"));
    }
    match open::that_detached(target) {
        Ok(()) => Msg::Info(format!("Ouverture de {target}")),
        Err(e) => Msg::Problem(format!("Ouverture de {target} impossible : {e}")),
    }
}

fn move_to_trash(path: &Path) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut trash = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        // The default method drives the Finder, which asks for permission.
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        trash.set_delete_method(DeleteMethod::NsFileManager);
    }
    trash.delete(path).map_err(|e| e.to_string())
}
