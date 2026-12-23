use super::look::{drawn, find, newcomer};
use super::*;
use crate::app::{Effect, Modal};

const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

fn about(app: &App) -> bool {
    matches!(app.modal, Some(Modal::Help { about: true, .. }))
}

#[test]
fn the_version_is_always_on_screen_and_leads_to_the_about_window() {
    for (width, height) in [(110, 32), (80, 24), (40, 12)] {
        for tab in ["1", "2", "3", "4"] {
            let mut app = newcomer();
            press(&mut app, tab);
            let (buffer, hits, _) = drawn(&app, theme(Motion::still()), width, height);
            let (x, y) = find(&buffer, VERSION);
            // Even while a search is being typed.
            app.update(Msg::Click(hits.at(x, y).unwrap()));
            assert!(about(&app), "{width}x{height}, {tab}");
            assert_eq!(app.search.input, "");
        }
    }
}

#[test]
fn the_about_window_opens_with_a_key_or_from_the_settings() {
    let mut app = newcomer();
    press(&mut app, "A");
    assert!(about(&app));
    app.update(Msg::Key(KeyCode::Esc.into()));
    assert!(app.modal.is_none());

    press(&mut app, ",");
    app.update(Msg::Key(KeyCode::End.into()));
    assert_shows(
        &screen(&app, 80, 24),
        &["▸   Version", env!("CARGO_PKG_VERSION")],
    );
    press(&mut app, "\n");
    assert!(about(&app));
    app.update(Msg::Key(KeyCode::Esc.into()));
    assert!(matches!(app.modal, Some(Modal::Settings(_))));
}

#[test]
fn the_links_of_the_about_window_open_in_the_browser() {
    let mut app = newcomer();
    press(&mut app, "A");
    let (buffer, hits, _) = drawn(&app, theme(Motion::still()), 100, 30);
    for (text, url) in [
        ("github.com", env!("CARGO_PKG_REPOSITORY")),
        ("www.themoviedb.org", "https://www.themoviedb.org"),
        ("www.justwatch.com", "https://www.justwatch.com"),
    ] {
        let (x, y) = find(&buffer, text);
        let effects = app.update(Msg::Click(hits.at(x, y).unwrap()));
        assert_eq!(effects, [Effect::Open(url.into())]);
        assert!(about(&app));
    }
    let effects = app.update(Msg::Key(KeyCode::Char('b').into()));
    let project = env!("CARGO_PKG_REPOSITORY").to_string();
    assert_eq!(effects, [Effect::Open(project)]);
}

#[test]
fn the_logo_leaves_first_and_the_rest_can_be_scrolled() {
    let mut app = newcomer();
    press(&mut app, "A");
    assert_shows(&screen(&app, 80, 24), &["▄█▀▀██", "GPL-3.0", "ani-cli"]);
    let (buffer, ..) = drawn(&app, theme(Motion::still()), 80, 24);
    let above = |text| find(&buffer, text).1;
    assert_eq!(above("Projet"), above("Des animes") + 2);
    let small = screen(&app, 40, 12);
    assert!(!small.contains("▄█▀▀██"), "{small}");
    assert_shows(&small, &[VERSION]);
    app.scroll_max = 100;
    for _ in 0..100 {
        app.update(Msg::Key(KeyCode::Down.into()));
    }
    assert_shows(&screen(&app, 40, 12), &["TMDB."]);
    for width in (1..130).step_by(9) {
        for height in 1..34 {
            screen(&app, width, height);
        }
    }
}
