use super::*;
use crate::app::{Hit, HomeItem};
use crate::ui::theme::VIOLET;

pub fn drawn(app: &App, theme: Theme, width: u16, height: u16) -> (Buffer, Hits, usize) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| draw(frame, app, &theme)).unwrap();
    let (hits, scroll) = theme.finish();
    (terminal.backend().buffer().clone(), hits, scroll)
}

/// Columns, not letters: Japanese signs take two.
pub fn find(buffer: &Buffer, text: &str) -> (u16, u16) {
    let area = buffer.area;
    let starts = |x: u16, y: u16| {
        let cells = (x..area.width).map(|x| buffer[(x, y)].symbol());
        cells.collect::<String>().starts_with(text)
    };
    let places = (0..area.height).flat_map(|y| (0..area.width).map(move |x| (x, y)));
    let mut places = places.filter(|(x, y)| starts(*x, *y));
    places
        .next()
        .unwrap_or_else(|| panic!("{text:?} is missing"))
}

fn started() -> App {
    let mut app = app();
    let key = EpisodeKey {
        anime: "local:frieren".into(),
        season: "saison1".into(),
        number: 2,
    };
    app.update(Msg::Position {
        key,
        position: 725.0,
        duration: 1450.0,
    });
    app
}

#[test]
fn an_episode_to_finish_comes_first() {
    let app = started();
    assert!(matches!(app.home_items().next(), Some(HomeItem::Resume(_))));
    for (width, height) in [(100, 30), (80, 24), (40, 12)] {
        let shown = screen(&app, width, height);
        assert_shows(&shown, &["▸ Frieren S1E02", "12:05 / 24:10"]);
        if height > 12 {
            assert_shows(&shown, &["━━━━────", "Reprendre", "Frieren  0/1 vus"]);
        }
    }
}

#[test]
fn icons_are_only_used_when_they_can_be_shown() {
    let app = started();
    let private = |c: char| ('\u{e000}'..'\u{f8ff}').contains(&c);
    let shown = |icons| {
        let theme = Theme::new(Depth::Full, icons, Motion::still());
        let (buffer, ..) = drawn(&app, theme, 100, 30);
        let cells = buffer.content().iter();
        cells.map(|cell| cell.symbol()).collect::<String>()
    };
    let nerd = shown(true);
    assert!(nerd.contains(private) && nerd.contains('続'), "{nerd}");
    let simple = shown(false);
    assert!(!simple.contains(private) && !simple.contains('続'));
}

#[test]
fn without_colors_nothing_is_colored() {
    let motion = Motion {
        rain: Some(3_000),
        awake: true,
        ..Motion::still()
    };
    let (buffer, ..) = drawn(&started(), Theme::new(Depth::None, true, motion), 100, 30);
    let plain = |cell: &ratatui::buffer::Cell| {
        cell.fg == ratatui::style::Color::Reset && cell.bg == ratatui::style::Color::Reset
    };
    assert!(buffer.content().iter().all(plain));
}

#[test]
fn what_is_drawn_can_be_clicked() {
    let mut app = app();
    let (buffer, hits, _) = drawn(&app, theme(Motion::still()), 100, 30);
    let click = |hits: &Hits, buffer: &Buffer, text| {
        let (x, y) = find(buffer, text);
        hits.at(x, y)
    };
    assert_eq!(
        click(&hits, &buffer, "Bibliothèque"),
        Some(Hit::Tab(Tab::Library))
    );
    assert_eq!(click(&hits, &buffer, "Frieren  0/1"), Some(Hit::Row(0)));
    assert_eq!(click(&hits, &buffer, "Derniers ajouts"), None);
    assert_eq!(
        click(&hits, &buffer, "? aide"),
        Some(Hit::Key(KeyCode::Char('?')))
    );
    // Under a window, nothing can be clicked; its keys can.
    press(&mut app, "\nD");
    let (buffer, hits, _) = drawn(&app, theme(Motion::still()), 100, 30);
    assert_eq!(click(&hits, &buffer, "Bibliothèque"), None);
    let yes = Some(Hit::Key(KeyCode::Char('o')));
    assert_eq!(click(&hits, &buffer, "o oui"), yes);
}

#[test]
fn a_scrolled_list_is_clicked_on_the_right_line() {
    let mut app = app();
    let anime = |n: usize| super::tree::anime(&format!("Anime {n:03}"), "/videos", &[("S1", &[1])]);
    app.update(Msg::Scanned(Library {
        animes: (0..500).map(anime).collect(),
        loose: vec![],
    }));
    press(&mut app, "3");
    app.update(Msg::Key(KeyCode::End.into()));
    let (buffer, hits, _) = drawn(&app, theme(Motion::still()), 80, 24);
    let (x, y) = find(&buffer, "Anime 490");
    assert_eq!(hits.at(x, y), Some(Hit::Row(490)));
}

#[test]
fn the_smallest_window_can_show_the_whole_help() {
    let mut app = app();
    press(&mut app, "?");
    let mut seen = String::new();
    for _ in 0..60 {
        let (_, _, scroll) = drawn(&app, theme(Motion::still()), 40, 12);
        app.scroll_max = scroll;
        seen += &screen(&app, 40, 12);
        app.update(Msg::Key(KeyCode::Down.into()));
    }
    assert_shows(
        &seen,
        &[
            "changer d'onglet",
            "corriger la fiche",
            "ani-dl doctor",
            "Icônes",
        ],
    );
    let end = screen(&app, 40, 12);
    assert_shows(&end, &["ani-dl doctor", "Échap fermer"]);
    // It does not scroll past the end: one key goes back up.
    app.update(Msg::Key(KeyCode::Up.into()));
    assert_ne!(screen(&app, 40, 12), end);
}

#[test]
fn the_neon_loop_goes_through_the_palette() {
    let theme = theme(Motion::still());
    assert_eq!(theme.neon(0.0), theme.fg(SAKURA));
    assert_eq!(theme.neon(0.25), theme.fg(VIOLET));
    assert_eq!(theme.neon(1.0), theme.neon(0.0));
}

#[test]
fn a_new_screen_appears_without_hiding_the_errors() {
    let app = with_detail(Err("accès refusé (403)".into()));
    let motion = Motion {
        scene: 0,
        ..Motion::still()
    };
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| draw(f, &app, &theme(motion))).unwrap();
    let cells = terminal.backend().buffer().content().iter();
    let shown: String = cells.map(|cell| cell.symbol()).collect();
    assert!(shown.contains("403"), "{shown}");
}

#[test]
fn the_tabs_are_complete_at_the_usual_width() {
    for icons in [true, false] {
        let theme = Theme::new(Depth::Full, icons, Motion::still());
        let (buffer, ..) = drawn(&app(), theme, 80, 24);
        let line: String = (0..80).map(|x| buffer[(x, 0)].symbol()).collect();
        assert_shows(&line, &["Bibliothèque", "Téléchargements (2)", " (ò_ó)"]);
    }
}

#[test]
fn the_position_to_resume_is_never_cut() {
    let mut app = started();
    press(&mut app, "3\n");
    for (width, height) in [(110, 30), (80, 24), (45, 24)] {
        assert_shows(&screen(&app, width, height), &["reprise à 12:00"]);
    }
}

pub fn newcomer() -> App {
    let (mut app, _) = App::new(Setup {
        settings: Some(Settings {
            download_dir: "/videos".into(),
            ..Settings::default()
        }),
        ..Setup::default()
    });
    app.update(Msg::Scanned(Library::default()));
    app
}

#[test]
fn empty_pages_tell_what_to_do() {
    let mut app = newcomer();
    for (tab, texts) in [
        ("1", ["NIV. 1  0/4", "Trouver un premier anime"]),
        ("3", ["Un fantôme garde la place", "ajouter un dossier"]),
        ("4", ["Le coffre est prêt", "chercher un anime"]),
        ("2", ["Quel anime ce soir ?", "Écris un nom"]),
    ] {
        press(&mut app, tab);
        assert_shows(&screen(&app, 100, 30), &texts);
        assert_shows(&screen(&app, 80, 24), &texts);
        // The drawing goes first, never the words.
        assert_shows(&screen(&app, 45, 16), &texts[..1]);
    }
}

#[test]
fn the_first_steps_show_their_keys_next_to_a_sheet() {
    let (mut app, _) = App::new(Setup {
        settings: Some(Settings::default()),
        tmdb: true,
        ..Setup::default()
    });
    app.update(Msg::Scanned(Library::default()));
    let theme = Theme::new(Depth::Full, true, Motion::still());
    let (buffer, ..) = drawn(&app, theme, 80, 24);
    find(&buffer, "NIV. 2  1/4");
    for key in ["· /", "· a", "· K", "· ,"] {
        find(&buffer, key);
    }
}

#[test]
fn the_first_steps_can_be_clicked() {
    let app = newcomer();
    let (buffer, hits, _) = drawn(&app, theme(Motion::still()), 100, 30);
    let (x, y) = find(&buffer, "Ajouter un dossier");
    assert_eq!(hits.at(x, y), Some(Hit::Key(KeyCode::Char('a'))));
}

#[test]
fn settings_are_readable_and_clickable_in_every_window() {
    let mut app = newcomer();
    press(&mut app, ",");
    for (width, height) in [(110, 32), (80, 24), (40, 12)] {
        assert_shows(&screen(&app, width, height), &["Icônes", "auto"]);
    }
    let (buffer, hits, _) = drawn(&app, theme(Motion::still()), 110, 32);
    let (x, y) = find(&buffer, "Langue préférée");
    let Some(Hit::Row(row)) = hits.at(x, y) else {
        panic!("{:?}", hits.at(x, y))
    };
    app.update(Msg::Click(Hit::Row(row)));
    press(&mut app, " ");
    assert_eq!(app.settings.language, "vf");
}

#[test]
fn nothing_breaks_in_any_window_size() {
    let mut app = newcomer();
    for keys in ["1", "2", "\n3", "4", ","] {
        press(&mut app, keys);
        for width in [1, 7, 20, 39, 41, 64, 79, 81, 129] {
            for height in (1..24).chain([30, 39]) {
                screen(&app, width, height);
            }
        }
    }
}

#[test]
fn a_long_streamed_title_keeps_its_episode_and_time() {
    let name = "L'Attaque des Titans";
    let folder = crate::naming::anime_folder(name);
    for (season, end) in [("S1", "S1E07 VF"), ("Films", "Films E07 VF")] {
        let mut progress = crate::progress::Progress::default();
        let key = EpisodeKey {
            anime: "x-y".into(),
            season: "saison1".into(),
            number: 7,
        };
        progress.record(&key, 725.0, 1450.0, 1);
        let title = crate::naming::file_stem(&folder, season, 7, "vf");
        progress.describe(&key, name, &title);
        let (app, _) = App::new(Setup {
            settings: Some(Settings::default()),
            progress,
            tmdb: true,
            ..Setup::default()
        });
        for (width, height) in [(40, 12), (45, 24), (80, 24), (100, 30)] {
            assert_shows(&screen(&app, width, height), &[end, "12:05 / 24:10"]);
        }
    }
}

#[test]
fn a_refused_source_leaves_room_for_the_episodes() {
    let error =
        "Impossible de charger les épisodes: accès refusé par le site (403, protection Cloudflare)";
    let app = with_detail(Err(error.into()));
    let shown = screen(&app, 40, 12);
    assert_shows(
        &shown,
        &["✗ Impossible", "Épisode 2", "r : réessayer", "b :"],
    );
}

#[test]
fn the_first_window_shows_its_keys_when_small() {
    let (app, _) = App::new(Setup::default());
    let shown = screen(&app, 40, 12);
    assert_shows(&shown, &["a ajouter un dossier", "⏎", "bibliothèque."]);
    let mut app = newcomer();
    press(&mut app, "K");
    assert_shows(&screen(&app, 40, 12), &["Elle ajoute"]);
}

#[test]
fn a_second_click_opens_the_line_in_a_long_list() {
    for y in [4, 10, 20] {
        let mut app = newcomer();
        let anime =
            |n: usize| super::tree::anime(&format!("Anime {n:03}"), "/videos", &[("S1", &[1])]);
        app.update(Msg::Scanned(Library {
            animes: (0..500).map(anime).collect(),
            loose: vec![],
        }));
        press(&mut app, "3");
        for _ in 0..40 {
            app.update(Msg::Key(KeyCode::Down.into()));
            show(&mut app);
        }
        let first = show(&mut app).at(10, y).unwrap();
        app.update(Msg::Click(first));
        let second = show(&mut app).at(10, y).unwrap();
        assert_eq!(first, second);
        app.update(Msg::Click(second));
        assert!(app.detail().is_some());
    }
}

/// Draw, and remember what the event loop remembers.
fn show(app: &mut App) -> Hits {
    let theme = theme(Motion::still());
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| draw(frame, app, &theme)).unwrap();
    app.offsets = theme.offsets.get();
    theme.finish().0
}

#[test]
fn a_list_scrolls_line_by_line_and_keeps_its_place_behind_a_window() {
    let theme = theme(Motion::still());
    assert_eq!(theme.offset(9, 100, 10), 0);
    assert_eq!(theme.offset(10, 100, 10), 1);
    assert_eq!(theme.offset(5, 100, 10), 1);
    assert_eq!(theme.offset(0, 100, 10), 0);
    assert_eq!(theme.offset(50, 100, 10), 45);
    assert_eq!(theme.offset(99, 100, 10), 90);
    theme.cover();
    assert_eq!(theme.offset(0, 100, 10), 0);
    assert_eq!(theme.offsets.get(), [90, 0]);
}

#[test]
fn removing_a_folder_from_the_library_is_readable() {
    let (mut app, _) = App::new(Setup {
        settings: Some(Settings {
            library_dirs: vec!["/films".into(), "/series".into()],
            ..Default::default()
        }),
        ..Default::default()
    });
    app.update(Msg::Key(KeyCode::Char('3').into()));
    let library_screen = screen(&app, 80, 24);
    assert_shows(&library_screen, &["x retirer un dossier"]);

    app.update(Msg::Key(KeyCode::Char('x').into()));
    let narrow = screen(&app, 45, 16);
    assert_shows(
        &narrow,
        &[
            "retirer un dossier",
            "/films",
            "/series",
            "aucune",
            "vidéo.",
        ],
    );
    let wide = screen(&app, 80, 24);
    assert_shows(
        &wide,
        &[
            "retirer un dossier",
            "/films",
            "/series",
            "ne supprime aucune vidéo",
        ],
    );
}

/// Line of the download being prepared, at this moment.
fn preparing(width: u16, time: u32, awake: bool) -> String {
    let mut app = started();
    press(&mut app, "4");
    app.update(Msg::Transfer {
        id: 2,
        transfer: Transfer::default(),
    });
    let motion = Motion {
        time,
        awake,
        ..Motion::still()
    };
    let (buffer, ..) = drawn(&app, theme(motion), width, 24);
    let row = |y| {
        (0..width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
    };
    let lines: Vec<String> = (0..24).map(row).collect();
    let title = lines.iter().position(|line| line.contains("EN COURS"));
    lines[title.expect("a running download") + 1].clone()
}

#[test]
fn a_light_slides_along_the_bar_of_a_download_being_prepared() {
    let all: Vec<_> = (0..40).map(|i| preparing(100, i * 100, true)).collect();
    for line in &all {
        // Only the light moves: a thin bar, and the same words.
        assert!(line.contains("─ préparation…") || line.contains("━ préparation…"));
        assert!(line.contains('━') && line.contains('─'), "{line}");
        let bar = line.chars().filter(|c| "━─".contains(*c)).count();
        assert_eq!(bar, 16, "{line}");
    }
    let lights: std::collections::BTreeSet<_> = all.iter().map(|line| line.find('━')).collect();
    assert!(lights.len() >= 10, "{lights:?}");
}

#[test]
fn a_preparation_is_plain_without_animations_or_room() {
    for time in [1_000, 2_000, 9_000] {
        assert!(preparing(100, time, false).contains("préparation…"));
        assert!(!preparing(100, time, false).contains('━'));
        assert!(preparing(45, time, true).contains("préparation"));
    }
}
