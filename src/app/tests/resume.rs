use super::*;
use crate::app::{Hit, HomeItem, Start};

fn position(app: &mut App, key: &EpisodeKey, position: f64) -> Effects {
    app.update(Msg::Position {
        key: key.clone(),
        position,
        duration: 1000.0,
    })
}

fn key(anime: &str, season: &str, number: u32) -> EpisodeKey {
    EpisodeKey {
        anime: anime.into(),
        season: season.into(),
        number,
    }
}

/// Titles of the "Reprendre" section.
fn resumes(app: &App) -> Vec<String> {
    let title = |item: HomeItem| match item {
        HomeItem::Resume(resume) => Some(resume.title.clone()),
        _ => None,
    };
    app.home_items().filter_map(title).collect()
}

/// Stream the first episode of "naruto" until `at`, then close the player.
fn stream(app: &mut App, at: f64) -> EpisodeKey {
    open_season(app, &["vostfr"], false);
    episodes(app);
    let effects = press(app, KeyCode::Enter);
    let [Effect::Play { key, .. }] = &effects[..] else {
        panic!("{effects:?}")
    };
    position(app, key, at);
    app.update(Msg::Played(Ok(())));
    key.clone()
}

fn episodes(app: &mut App) -> Effects {
    let episode = |number| Episode {
        number,
        label: None,
        video: video(&format!("{PLAYABLE}{number}")),
    };
    app.update(Msg::Episodes {
        slug: "naruto".into(),
        season: "saison1".into(),
        lang: "vostfr".into(),
        result: Ok(vec![episode(1), episode(2)]),
    })
}

/// Another launch, with what the first one has saved.
fn relaunch(app: &App, start: Start) -> App {
    app_with(Setup {
        progress: app.progress.clone(),
        links: app.links.clone(),
        start,
        ..Setup::default()
    })
}

fn answers(app: &mut App) -> Effects {
    app.update(Msg::Seasons {
        slug: "naruto".into(),
        result: Ok(vec![info("film", "Films"), info("saison1", "Saga 1")]),
    });
    app.update(Msg::Langs {
        slug: "naruto".into(),
        season: "saison1".into(),
        result: Ok(LangProbe {
            langs: vec!["vostfr".into()],
            unverified: false,
        }),
    });
    episodes(app)
}

#[test]
fn a_started_file_is_resumed_from_the_home_tab() {
    let mut app = app();
    app.update(library(vec![local(
        "Frieren",
        "S1",
        &[(1, "vostfr"), (2, "vostfr")],
    )]));
    assert!(resumes(&app).is_empty());
    let (one, two) = (
        key("local:frieren", "saison1", 1),
        key("local:frieren", "saison1", 2),
    );
    position(&mut app, &one, 300.0);
    std::thread::sleep(Duration::from_millis(3));
    position(&mut app, &two, 500.0);
    // The most recent first, and it is selected.
    assert_eq!(resumes(&app), ["2-vostfr", "1-vostfr"]);
    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(
        effects,
        [Effect::Play {
            media: Media::File("/videos/Frieren/S1/2-vostfr.mkv".into()),
            title: "2-vostfr".into(),
            key: two.clone(),
            start: 495.0,
        }]
    );
    // Finished: nothing left to resume.
    position(&mut app, &two, 950.0);
    assert_eq!(resumes(&app), ["1-vostfr"]);
}

#[test]
fn a_streamed_episode_is_asked_again_to_the_source() {
    let mut first = app();
    let key = stream(&mut first, 300.0);
    let mut app = relaunch(&first, Start::Home);
    assert_eq!(resumes(&app), ["Naruto S1E01"]);
    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(effects, [Effect::LoadSeasons(anime("naruto"))]);
    let effects = answers(&mut app);
    assert_eq!(
        effects,
        [Effect::Play {
            media: Media::Online(video(&format!("{PLAYABLE}1"))),
            title: "Naruto S1E01".into(),
            key,
            start: 295.0,
        }]
    );
}

#[test]
fn continue_resumes_the_last_episode_at_startup() {
    let mut first = app();
    stream(&mut first, 300.0);
    let mut app = relaunch(&first, Start::Continue);
    assert!(app.detail().is_some());
    assert!(matches!(answers(&mut app)[..], [Effect::Play { .. }]));

    let app = app_with(Setup {
        start: Start::Continue,
        ..Setup::default()
    });
    assert!(notice(&app).contains("Rien à reprendre"));
}

#[test]
fn doing_something_else_forgets_the_episode_to_play() {
    let mut first = app();
    stream(&mut first, 300.0);
    let mut app = relaunch(&first, Start::Continue);
    press(&mut app, KeyCode::Down);
    let effects = answers(&mut app);
    assert!(!effects.iter().any(|e| matches!(e, Effect::Play { .. })));
}

#[test]
fn a_refused_list_can_be_opened_in_the_browser() {
    let mut first = app();
    stream(&mut first, 300.0);
    let mut app = relaunch(&first, Start::Continue);
    app.update(Msg::Seasons {
        slug: "naruto".into(),
        result: Err("403".into()),
    });
    assert_eq!(
        keys(&mut app, "b"),
        [Effect::OpenPage {
            anime: anime("naruto"),
            season: None,
        }]
    );
    // Trying again later must not start a video by surprise.
    keys(&mut app, "r");
    let effects = answers(&mut app);
    assert!(!effects.iter().any(|e| matches!(e, Effect::Play { .. })));

    open_season(&mut app, &["vostfr"], false);
    app.update(Msg::Episodes {
        slug: "naruto".into(),
        season: "saison1".into(),
        lang: "vostfr".into(),
        result: Err("403".into()),
    });
    let season = Some(("saison1".to_string(), "vostfr".to_string()));
    let anime = anime("naruto");
    assert_eq!(keys(&mut app, "b"), [Effect::OpenPage { anime, season }]);
}

#[test]
fn a_title_given_at_startup_is_searched_at_once() {
    let (app, effects) = App::new(Setup {
        settings: Some(Settings::default()),
        start: Start::Search("fire force".into()),
        ..Setup::default()
    });
    assert_eq!(app.tab, Tab::Search);
    assert_eq!(app.search.input, "fire force");
    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::Search { query, .. } if query == "fire force"
    )));
}

#[test]
fn a_click_selects_then_opens() {
    let mut app = app();
    let animes = ["A", "B", "C"].map(|name| local(name, "S1", &[(1, "vostfr")]));
    app.update(library(animes.into()));
    app.update(Msg::Click(Hit::Tab(Tab::Library)));
    app.update(Msg::Click(Hit::Row(2)));
    assert_eq!((app.library_selected, app.detail().is_some()), (2, false));
    app.update(Msg::Scroll { down: false });
    assert_eq!(app.library_selected, 1);
    app.update(Msg::Click(Hit::Row(1)));
    assert_eq!(app.detail().unwrap().title, "B");
    // The keys at the bottom are buttons.
    app.update(Msg::Click(Hit::Key(KeyCode::Esc)));
    assert!(app.detail().is_none());
    // A window comes first.
    keys(&mut app, "?");
    app.update(Msg::Click(Hit::Tab(Tab::Home)));
    app.update(Msg::Click(Hit::Row(0)));
    assert_eq!((app.tab, app.library_selected), (Tab::Library, 1));
}

#[test]
fn the_selection_follows_its_line_when_the_home_tab_changes() {
    let mut app = app();
    let animes = ["A", "B"].map(|name| local(name, "S1", &[(1, "vostfr")]));
    app.update(library(animes.into()));
    press(&mut app, KeyCode::Down);
    position(&mut app, &key("local:a", "saison1", 1), 300.0);
    assert_eq!(app.home_selected, 2);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.detail().unwrap().title, "B");
}

#[test]
fn the_secret_code_does_not_act_on_the_episode() {
    let mut app = app();
    open_season(&mut app, &["vostfr"], false);
    episodes(&mut app);
    use KeyCode::{Down, Left, Right, Up};
    for code in [Up, Up, Up, Down, Down, Left, Right, Left, Right] {
        press(&mut app, code);
    }
    assert_eq!(keys(&mut app, "ba"), []);
    assert_eq!(app.rains, 1);
    assert!(app.detail().unwrap().marked.is_empty());
    assert!(!keys(&mut app, "b").is_empty());
}

/// "Frieren" was started from the disk; the app is open but has read no folder.
fn before_first_scan(start: Start) -> App {
    let mut first = app();
    first.update(library(vec![local("Frieren", "S1", &[(1, "vostfr")])]));
    position(&mut first, &key("local:frieren", "saison1", 1), 300.0);
    let (app, _) = App::new(Setup {
        settings: Some(Settings::default()),
        progress: first.progress.clone(),
        start,
        ..Setup::default()
    });
    app
}

fn plays(effects: &Effects) -> bool {
    effects.iter().any(|e| matches!(e, Effect::Play { .. }))
}

#[test]
fn continue_gives_up_when_the_user_does_something_before_the_scan() {
    let scan = || library(vec![local("Frieren", "S1", &[(1, "vostfr")])]);
    let mut app = before_first_scan(Start::Continue);
    assert!(plays(&app.update(scan())));

    let mut app = before_first_scan(Start::Continue);
    open(&mut app);
    assert!(!plays(&app.update(scan())));

    let mut app = before_first_scan(Start::Continue);
    app.update(Msg::Click(Hit::Tab(Tab::Library)));
    assert!(!plays(&app.update(scan())));
}

#[test]
fn answering_about_downloads_does_not_stop_continue() {
    for answer in ["o", "n"] {
        let mut first = app();
        stream(&mut first, 300.0);
        let mut queue = Queue::default();
        queue.add(Request {
            title: "x".into(),
            key: key("x", "s", 1),
            lang: "vf".into(),
            video: video("u"),
            dir: "/d".into(),
        });
        let mut app = app_with(Setup {
            progress: first.progress.clone(),
            links: first.links.clone(),
            queue,
            start: Start::Continue,
            ..Setup::default()
        });
        assert_eq!(app.modal, Some(Modal::ResumeDownloads));
        keys(&mut app, answer);
        assert!(plays(&answers(&mut app)), "{:?}", app.journal);
    }
}

#[test]
fn another_language_on_the_disk_does_not_replace_the_streamed_one() {
    let mut app = app();
    let seasons = [("S1".into(), "saison1".into())];
    app.links.link("Naruto", "naruto", &seasons);
    stream(&mut app, 300.0);
    app.update(library(vec![local("Naruto", "S1", &[(1, "vf")])]));
    press(&mut app, KeyCode::Esc);
    app.update(Msg::Click(Hit::Tab(Tab::Home)));
    // The source has already sent its list.
    let effects = press(&mut app, KeyCode::Enter);
    let [Effect::Play { media, .. }] = &effects[..] else {
        panic!("{effects:?}")
    };
    assert!(matches!(media, Media::Online(_)), "{media:?}");
}

#[test]
fn a_file_is_played_even_when_asked_before_the_scan() {
    let mut first = app();
    let seasons = [("S1".into(), "saison1".into())];
    first.links.link("Naruto", "naruto", &seasons);
    let file = || library(vec![local("Naruto", "S1", &[(1, "vostfr")])]);
    first.update(file());
    keys(&mut first, "3");
    press(&mut first, KeyCode::Enter);
    assert!(plays(&press(&mut first, KeyCode::Enter)));
    position(&mut first, &key("naruto", "saison1", 1), 300.0);

    let (mut app, _) = App::new(Setup {
        settings: Some(Settings::default()),
        progress: first.progress.clone(),
        links: first.links.clone(),
        ..Setup::default()
    });
    assert_eq!(press(&mut app, KeyCode::Enter), []);
    assert!(app.shows_toasts());
    assert!(plays(&app.update(file())));
}

#[test]
fn a_click_on_a_tab_forgets_the_episode_to_play() {
    let mut first = app();
    stream(&mut first, 300.0);
    let mut app = relaunch(&first, Start::Home);
    press(&mut app, KeyCode::Enter);
    app.update(Msg::Click(Hit::Tab(Tab::Library)));
    app.update(Msg::Click(Hit::Tab(Tab::Home)));
    assert!(!plays(&answers(&mut app)));
}
