use super::*;
mod panel;
mod pause;
mod picker;
mod resume;
mod tmdb;

use crate::library::LocalSeason;
use std::time::{Duration, SystemTime};

const PLAYABLE: &str = "https://video.sibnet.ru/";

fn app() -> App {
    app_with(Setup::default())
}

/// An app past its first launch, with an empty library.
fn app_with(setup: Setup) -> App {
    let settings = Settings {
        download_dir: "/videos".into(),
        ..Settings::default()
    };
    let (mut app, effects) = App::new(Setup {
        settings: Some(settings),
        ..setup
    });
    assert_eq!(effects, [Effect::Scan(vec!["/videos".into()])]);
    app.update(Msg::Scanned(Library::default()));
    app
}

fn press(app: &mut App, code: KeyCode) -> Effects {
    app.update(Msg::Key(code.into()))
}

fn keys(app: &mut App, text: &str) -> Effects {
    text.chars()
        .flat_map(|c| press(app, KeyCode::Char(c)))
        .collect()
}

fn ctrl_c(app: &mut App) -> Effects {
    app.update(Msg::Key(KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
    )))
}

fn video(url: &str) -> Video {
    Video {
        players: vec![url.into()],
        links: vec![],
        page: None,
    }
}

fn anime(slug: &str) -> AnimeResult {
    AnimeResult {
        name: slug.into(),
        slug: slug.into(),
    }
}

fn info(id: &str, label: &str) -> SeasonInfo {
    SeasonInfo {
        id: id.into(),
        label: label.into(),
        langs: vec!["vostfr".into()],
    }
}

fn local(name: &str, folder: &str, episodes: &[(u32, &str)]) -> LocalAnime {
    let episodes = episodes
        .iter()
        .map(|(number, lang)| LocalEpisode {
            number: *number,
            lang: lang.to_string(),
            path: format!("/videos/{name}/{folder}/{number}-{lang}.mkv").into(),
        })
        .collect();
    LocalAnime {
        name: name.into(),
        seasons: vec![LocalSeason {
            folder: folder.into(),
            episodes,
        }],
        added: SystemTime::UNIX_EPOCH,
    }
}

fn library(animes: Vec<LocalAnime>) -> Msg {
    Msg::Scanned(Library {
        animes,
        loose: vec![],
    })
}

/// Search "naruto" and open it.
fn open(app: &mut App) -> Effects {
    keys(app, "/naruto");
    let effects: Effects = (0..3).flat_map(|_| app.update(Msg::Tick)).collect();
    let [Effect::Search { seq, .. }] = effects[..] else {
        panic!("{effects:?}")
    };
    app.update(Msg::Searched {
        seq,
        site: Site::AnimeSama,
        result: Ok(vec![anime("naruto")]),
    });
    press(app, KeyCode::Enter)
}

/// Open "naruto" with one season, up to the answer about its languages.
fn open_season(app: &mut App, langs: &[&str], unverified: bool) -> Effects {
    open(app);
    app.update(Msg::Seasons {
        slug: "naruto".into(),
        result: Ok(vec![info("saison1", "Saga 1")]),
    });
    let langs = langs.iter().map(|l| l.to_string()).collect();
    app.update(Msg::Langs {
        slug: "naruto".into(),
        season: "saison1".into(),
        result: Ok(LangProbe { langs, unverified }),
    })
}

fn episodes(app: &mut App, lang: &str, hosts: &[(u32, &str)]) {
    let list = hosts
        .iter()
        .map(|(number, host)| Episode {
            number: *number,
            label: None,
            video: video(&format!("{host}{number}")),
        })
        .collect();
    app.update(Msg::Episodes {
        slug: "naruto".into(),
        season: "saison1".into(),
        lang: lang.into(),
        result: Ok(list),
    });
}

fn open_episodes(app: &mut App, count: u32) {
    open_season(app, &["vostfr"], false);
    let list: Vec<_> = (1..=count).map(|n| (n, PLAYABLE)).collect();
    episodes(app, "vostfr", &list);
}

fn key(number: u32) -> EpisodeKey {
    EpisodeKey {
        anime: "naruto".into(),
        season: "saison1".into(),
        number,
    }
}

fn notice(app: &App) -> &str {
    app.journal.toasts.last().map_or("", |t| &t.entry.text)
}

#[test]
fn tabs_are_reached_by_tab_and_by_number() {
    let mut app = app();
    keys(&mut app, "3");
    assert_eq!(app.tab, Tab::Library);
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Downloads);
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.tab, Tab::Home);
    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.tab, Tab::Downloads);
}

#[test]
fn letters_are_typed_in_the_search_field() {
    let mut app = app();
    keys(&mut app, "/q1?j");
    assert_eq!((app.search.input.as_str(), app.tab), ("q1?j", Tab::Search));
    assert!(app.modal.is_none());
    press(&mut app, KeyCode::Esc);
    keys(&mut app, "3");
    assert_eq!(app.tab, Tab::Library);
}

#[test]
fn the_search_starts_300_ms_after_the_last_key() {
    let mut app = app();
    keys(&mut app, "/na");
    assert!(app.update(Msg::Tick).is_empty());
    assert!(app.update(Msg::Tick).is_empty());
    keys(&mut app, "r");
    assert!(app.update(Msg::Tick).is_empty());
    assert!(app.update(Msg::Tick).is_empty());
    assert!(matches!(&app.update(Msg::Tick)[..], [Effect::Search { query, .. }] if query == "nar"));
    assert!(app.update(Msg::Tick).is_empty());
}

#[test]
fn an_outdated_search_answer_is_ignored() {
    let mut app = app();
    keys(&mut app, "/a");
    let first = press(&mut app, KeyCode::Enter);
    keys(&mut app, "b");
    let second = press(&mut app, KeyCode::Enter);
    let ([Effect::Search { seq: old, .. }], [Effect::Search { seq: new, .. }]) =
        (&first[..], &second[..])
    else {
        panic!("{first:?} {second:?}")
    };
    app.update(Msg::Searched {
        seq: *new,
        site: Site::AnimeSama,
        result: Ok(vec![anime("ab")]),
    });
    app.update(Msg::Searched {
        seq: *old,
        site: Site::AnimeSama,
        result: Ok(vec![anime("a")]),
    });
    assert_eq!(app.search.results, [anime("ab")]);
}

#[test]
fn a_failed_search_shows_its_reason_and_can_be_retried() {
    let mut app = app();
    keys(&mut app, "/a");
    let effects = press(&mut app, KeyCode::Enter);
    let [Effect::Search { seq, .. }] = effects[..] else {
        panic!()
    };
    app.update(Msg::Searched {
        seq,
        site: Site::AnimeSama,
        result: Err("403".into()),
    });
    assert_eq!(app.search.errors, [(Site::AnimeSama, "403".into())]);
    press(&mut app, KeyCode::Esc);
    assert!(matches!(keys(&mut app, "r")[..], [Effect::Search { .. }]));
}

#[test]
fn opening_an_anime_loads_only_the_selected_season() {
    let mut app = app();
    assert_eq!(open(&mut app), [Effect::LoadSeasons(anime("naruto"))]);
    let infos = vec![info("saison1", "Saga 1"), info("film", "Films")];
    let effects = app.update(Msg::Seasons {
        slug: "naruto".into(),
        result: Ok(infos),
    });
    assert_eq!(
        effects,
        [Effect::ProbeLangs {
            anime: anime("naruto"),
            season: info("saison1", "Saga 1")
        }]
    );
    let probe = LangProbe {
        langs: vec!["vostfr".into()],
        unverified: false,
    };
    let effects = app.update(Msg::Langs {
        slug: "naruto".into(),
        season: "saison1".into(),
        result: Ok(probe),
    });
    let expected = Effect::LoadEpisodes {
        anime: anime("naruto"),
        season: "saison1".into(),
        lang: "vostfr".into(),
    };
    assert_eq!(effects, [expected]);
    assert_eq!(app.detail().unwrap().seasons[1].folder, "Films");
}

#[test]
fn answers_about_a_closed_anime_are_ignored() {
    let mut app = app();
    open(&mut app);
    press(&mut app, KeyCode::Esc);
    let effects = app.update(Msg::Seasons {
        slug: "naruto".into(),
        result: Ok(vec![info("saison1", "x")]),
    });
    assert!(effects.is_empty() && app.detail().is_none());
}

#[test]
fn reopening_an_anime_sends_no_request() {
    let mut app = app();
    open_episodes(&mut app, 2);
    press(&mut app, KeyCode::Esc);
    assert!(press(&mut app, KeyCode::Enter).is_empty());
    assert_eq!(app.rows(app.detail().unwrap()).len(), 2);
}

#[test]
fn enter_streams_then_prefers_the_local_file() {
    let mut app = app();
    open_episodes(&mut app, 2);
    let effects = press(&mut app, KeyCode::Enter);
    let streamed = Effect::Play {
        media: Media::Online(video(&format!("{PLAYABLE}1"))),
        title: "Naruto S1E01".into(),
        key: key(1),
        start: 0.0,
    };
    assert_eq!(effects, [streamed]);
    assert!(
        press(&mut app, KeyCode::Enter).is_empty(),
        "one video at a time"
    );

    app.update(Msg::Position {
        key: key(1),
        position: 100.0,
        duration: 1000.0,
    });
    app.update(Msg::Played(Ok(())));
    app.update(library(vec![local("Naruto", "S1", &[(1, "vostfr")])]));
    let effects = press(&mut app, KeyCode::Enter);
    let file = Effect::Play {
        media: Media::File("/videos/Naruto/S1/1-vostfr.mkv".into()),
        title: "1-vostfr".into(),
        key: key(1),
        start: 95.0,
    };
    assert_eq!(effects, [file]);
}

#[test]
fn a_file_in_another_language_does_not_replace_the_wanted_one() {
    let mut app = app();
    app.update(library(vec![local(
        "Naruto",
        "S1",
        &[(1, "vf"), (3, "vf")],
    )]));
    open_episodes(&mut app, 2);
    let effects = press(&mut app, KeyCode::Enter);
    assert!(matches!(
        &effects[..],
        [Effect::Play {
            media: Media::Online(_),
            ..
        }]
    ));
    app.update(Msg::Played(Ok(())));
    press(&mut app, KeyCode::End);
    let effects = press(&mut app, KeyCode::Enter);
    assert!(
        matches!(&effects[..], [Effect::Play { media: Media::File(path), .. }] if path.ends_with("3-vf.mkv"))
    );
}

#[test]
fn an_unsupported_host_offers_the_browser() {
    let mut app = app();
    open_season(&mut app, &["vostfr"], false);
    episodes(&mut app, "vostfr", &[(1, "https://exemple.org/")]);
    assert!(press(&mut app, KeyCode::Enter).is_empty());
    assert!(notice(&app).contains("exemple.org"));
    assert_eq!(
        keys(&mut app, "b"),
        [Effect::Open("https://exemple.org/1".into())]
    );
    assert!(keys(&mut app, "t").is_empty());
}

#[test]
fn a_missing_language_is_offered_not_replaced() {
    let mut app = app();
    app.settings.language = "vf".into();
    assert!(open_season(&mut app, &["vostfr"], true).is_empty());
    assert_eq!(app.detail().unwrap().seasons[0].lang, None);
    let effects = keys(&mut app, "l");
    assert!(
        matches!(&effects[..], [Effect::SaveLinks, Effect::LoadEpisodes { lang, .. }] if lang == "vostfr")
    );
    assert!(keys(&mut app, "l").is_empty());
    assert!(notice(&app).contains("vérification impossible"));
}

#[test]
fn blocked_episodes_leave_local_ones_playable() {
    let mut app = app();
    app.update(library(vec![local("Naruto", "S1", &[(1, "vostfr")])]));
    open_season(&mut app, &["vostfr"], false);
    app.update(Msg::Episodes {
        slug: "naruto".into(),
        season: "saison1".into(),
        lang: "vostfr".into(),
        result: Err("accès refusé (403)".into()),
    });
    let season = &app.detail().unwrap().seasons[0];
    assert_eq!(
        season.current_episodes(),
        Some(&Load::Failed("accès refusé (403)".into()))
    );
    assert!(matches!(
        press(&mut app, KeyCode::Enter)[..],
        [Effect::Play { .. }]
    ));
    assert!(matches!(
        keys(&mut app, "r")[..],
        [Effect::ProbeLangs { .. }]
    ));
}

#[test]
fn several_episodes_can_be_downloaded() {
    let mut app = app();
    open_episodes(&mut app, 5);
    keys(&mut app, "  ");
    let effects = keys(&mut app, "t");
    let started: Vec<_> = effects
        .iter()
        .filter(|e| matches!(e, Effect::Download(_)))
        .collect();
    assert_eq!(started.len(), 2);
    let Effect::Download(first) = started[0] else {
        unreachable!()
    };
    assert_eq!(first.title, "Naruto S1E01");
    assert_eq!(first.dir, Path::new("/videos/Naruto/S1"));

    keys(&mut app, "at");
    assert_eq!((app.queue.active(), app.queue.running()), (5, 3));
    assert!(notice(&app).starts_with("3 ajouté(s)") && notice(&app).contains("2 déjà"));
}

#[test]
fn the_next_download_starts_when_one_ends() {
    let mut app = app();
    open_episodes(&mut app, 4);
    keys(&mut app, "at");
    let id = app.queue.items[0].id;
    let outcome = Outcome::Done {
        file: Some("/videos/x.mp4".into()),
        size: Some(1),
    };
    let effects = app.update(Msg::DownloadEnded { id, outcome });
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::Download(d) if d.title == "Naruto S1E04"))
    );
    assert!(effects.iter().any(|e| matches!(e, Effect::Scan(_))));
    app.update(Msg::DownloadEnded {
        id: app.queue.items[1].id,
        outcome: Outcome::Failed("404".into()),
    });
    assert_eq!(notice(&app), "Naruto S1E02 : 404");
}

#[test]
fn downloads_are_cancelled_retried_and_removed() {
    let mut app = app();
    open_episodes(&mut app, 1);
    keys(&mut app, "t4");
    let id = app.queue.items[0].id;
    keys(&mut app, "d");
    assert_eq!(app.queue.items.len(), 1);
    assert_eq!(keys(&mut app, "x"), [Effect::CancelDownload(id)]);
    app.update(Msg::DownloadEnded {
        id,
        outcome: Outcome::Cancelled,
    });
    assert!(
        keys(&mut app, "r")
            .iter()
            .any(|e| matches!(e, Effect::Download(_)))
    );
    app.update(Msg::DownloadEnded {
        id,
        outcome: Outcome::Cancelled,
    });
    assert_eq!(keys(&mut app, "d"), [Effect::SaveDownloads]);
    assert!(app.queue.items.is_empty());
}

#[test]
fn a_second_window_does_not_download() {
    let mut app = app_with(Setup {
        downloads_locked: true,
        ..Setup::default()
    });
    open_episodes(&mut app, 1);
    assert!(keys(&mut app, "t").is_empty());
    assert!(notice(&app).contains("autre fenêtre"));
}

#[test]
fn interrupted_downloads_need_an_agreement() {
    let mut first = app();
    open_episodes(&mut first, 1);
    keys(&mut first, "t");
    let queue = first.queue.clone();

    let mut app = app_with(Setup {
        queue: queue.clone(),
        ..Setup::default()
    });
    assert_eq!(app.modal, Some(Modal::ResumeDownloads));
    assert!(keys(&mut app, "n").is_empty());
    assert_eq!(app.queue.running(), 0);

    let mut app = app_with(Setup {
        queue,
        ..Setup::default()
    });
    assert!(
        keys(&mut app, "o")
            .iter()
            .any(|e| matches!(e, Effect::Download(_)))
    );
}

#[test]
fn deleting_requires_a_confirmation() {
    let mut app = app();
    app.update(library(vec![local("Naruto", "S1", &[(1, "vostfr")])]));
    keys(&mut app, "3");
    press(&mut app, KeyCode::Enter);
    let path = PathBuf::from("/videos/Naruto/S1/1-vostfr.mkv");
    for refusal in [KeyCode::Esc, KeyCode::Char('n')] {
        assert!(keys(&mut app, "D").is_empty());
        assert_eq!(app.modal, Some(Modal::Delete(path.clone())));
        assert!(
            press(&mut app, KeyCode::Enter).is_empty(),
            "Enter is not an agreement"
        );
        assert!(app.modal.is_some());
        assert!(press(&mut app, refusal).is_empty());
        assert!(app.modal.is_none());
    }
    assert_eq!(keys(&mut app, "Do"), [Effect::Trash(path)]);
}

#[test]
fn seen_marks_follow_the_selection() {
    let mut app = app();
    open_episodes(&mut app, 3);
    assert_eq!(keys(&mut app, "v"), [Effect::SaveProgress]);
    assert_eq!(app.progress.state(&key(1)), State::Seen);
    keys(&mut app, "av");
    assert_eq!(app.progress.state(&key(1)), State::Seen);
    assert_eq!(app.progress.state(&key(3)), State::Seen);
    keys(&mut app, "av");
    assert_eq!(app.progress.state(&key(3)), State::New);
}

#[test]
fn positions_follow_a_folder_once_linked() {
    let mut app = app();
    app.update(library(vec![local("Naruto", "S1", &[(1, "vostfr")])]));
    keys(&mut app, "3");
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "v");
    assert_eq!(app.progress.state(&key(1)), State::New);
    let effects = keys(&mut app, "s");
    let [Effect::Search { seq, query }] = &effects[..] else {
        panic!("{effects:?}")
    };
    assert_eq!(query, "Naruto");
    app.update(Msg::Searched {
        seq: *seq,
        site: Site::AnimeSama,
        result: Ok(vec![anime("naruto")]),
    });
    press(&mut app, KeyCode::Enter);
    app.update(Msg::Seasons {
        slug: "naruto".into(),
        result: Ok(vec![info("saison1", "Saga 1")]),
    });
    assert_eq!(app.progress.state(&key(1)), State::Seen);
    assert_eq!(app.seen_count(&app.library.animes[0]), (1, 1));
}

#[test]
fn another_anime_with_the_same_title_gets_its_own_folder() {
    let mut app = app();
    app.links.link("Naruto", "autre", &[]);
    open_episodes(&mut app, 1);
    assert_eq!(app.detail().unwrap().folder, "Naruto (Naruto)");
}

#[test]
fn quitting_asks_only_when_something_is_running() {
    let mut idle = app();
    assert_eq!(keys(&mut idle, "q").last(), Some(&Effect::Quit));

    let mut app = app();
    open_episodes(&mut app, 1);
    keys(&mut app, "t");
    assert!(keys(&mut app, "q").is_empty());
    assert_eq!(app.modal, Some(Modal::Quit));
    keys(&mut app, "n");
    assert!(ctrl_c(&mut app).is_empty());
    assert_eq!(ctrl_c(&mut app).last(), Some(&Effect::Quit));
    assert_eq!(app.queue.held(), 1);
}

#[test]
fn ctrl_c_works_while_typing_and_in_windows() {
    let mut a = app();
    keys(&mut a, "/abc");
    assert_eq!(ctrl_c(&mut a).last(), Some(&Effect::Quit));
    let mut b = app();
    keys(&mut b, "?");
    assert_eq!(ctrl_c(&mut b).last(), Some(&Effect::Quit));
}

#[test]
fn escape_closes_the_errors_before_anything_else() {
    let mut app = app();
    app.update(library(vec![local("Naruto", "S1", &[(1, "vf")])]));
    keys(&mut app, "3");
    press(&mut app, KeyCode::Enter);
    app.update(Msg::Problem("panne".into()));
    keys(&mut app, "j");
    assert_eq!(notice(&app), "panne");
    press(&mut app, KeyCode::Esc);
    assert!(app.journal.toasts.is_empty() && app.detail().is_some());
    // It was seen.
    assert_eq!(app.journal.missed, 0);
    // An information is not in the way.
    app.update(Msg::Info("ok".into()));
    press(&mut app, KeyCode::Esc);
    assert!(app.detail().is_none());
}

#[test]
fn messages_wait_behind_a_window_and_stay_in_the_journal() {
    let mut app = app();
    keys(&mut app, "?");
    app.update(Msg::Problem("panne".into()));
    let wait = |app: &mut App| (0..200).for_each(|_| drop(app.update(Msg::Tick)));
    wait(&mut app);
    assert!(!app.shows_toasts());
    press(&mut app, KeyCode::Esc);
    assert!(app.shows_toasts());
    wait(&mut app);
    assert!(!app.shows_toasts());
    assert_eq!(app.journal.missed, 1);
    keys(&mut app, "J");
    assert_eq!((&app.modal, app.journal.missed), (&journal(0), 0));
    assert_eq!(app.journal.entries.len(), 1);
    keys(&mut app, "J");
    assert!(app.modal.is_none());
    app.update(Msg::Click(Hit::Journal));
    assert!(app.modal.is_some());
}

#[test]
fn the_first_launch_explains_the_folder_and_can_add_one() {
    let (mut app, _) = App::new(Setup {
        current_dir: "/ici".into(),
        ..Setup::default()
    });
    assert_eq!(app.modal, Some(Modal::Welcome));
    assert_eq!(
        keys(&mut app, "a"),
        [Effect::SaveSettings, Effect::ListFolder("/ici".into())]
    );
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        [Effect::CheckFolder("/ici".into())]
    );
    app.update(Msg::FolderChecked {
        path: "/ici".into(),
        exists: false,
    });
    assert!(matches!(&app.modal, Some(Modal::AddFolder(p)) if p.error.is_some()));
    let effects = app.update(Msg::FolderChecked {
        path: "/ici".into(),
        exists: true,
    });
    assert!(matches!(
        effects[..],
        [Effect::SaveSettings, Effect::Scan(_)]
    ));
    assert_eq!(app.settings.library_dirs, [PathBuf::from("/ici")]);
}

#[test]
fn the_library_shrinking_keeps_selections_valid() {
    let mut app = app();
    let animes = ["A", "B", "C"]
        .map(|n| local(n, "S1", &[(1, "vostfr")]))
        .to_vec();
    app.update(Msg::Scanned(Library {
        animes,
        loose: vec!["/videos/x.mkv".into()],
    }));
    keys(&mut app, "3");
    press(&mut app, KeyCode::End);
    assert_eq!(app.library_selected, 3);
    app.update(library(vec![local("A", "S1", &[(1, "vostfr")])]));
    assert_eq!(app.library_selected, 0);
    press(&mut app, KeyCode::Enter);
    app.update(library(vec![]));
    assert!(app.detail().is_none());
}

#[test]
fn recent_animes_come_first_on_the_home_tab() {
    let mut app = app();
    let mut recent = local("Zed", "S1", &[(1, "vostfr")]);
    recent.added += Duration::from_secs(10);
    app.update(library(vec![local("Abc", "S1", &[(1, "vostfr")]), recent]));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.detail().unwrap().title, "Zed");
}

#[test]
fn keys_on_empty_lists_do_nothing() {
    let mut app = app();
    for tab in ['1', '2', '3', '4'] {
        for code in "jkrxodtlbvDas ".chars().map(KeyCode::Char) {
            keys(&mut app, &tab.to_string());
            press(&mut app, code);
            press(&mut app, KeyCode::Esc);
        }
        for code in [
            KeyCode::Enter,
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::Left,
            KeyCode::Right,
        ] {
            press(&mut app, code);
        }
    }
}

fn seasons(app: &mut App, infos: Vec<SeasonInfo>) {
    app.update(Msg::Seasons {
        slug: "naruto".into(),
        result: Ok(infos),
    });
}

#[test]
fn linking_keeps_the_history_of_folders_unknown_to_the_source() {
    let mut app = app();
    let mut naruto = local("Naruto", "S1", &[(1, "vostfr")]);
    naruto
        .seasons
        .extend(local("Naruto", "S3", &[(1, "vostfr")]).seasons);
    app.update(library(vec![naruto]));
    keys(&mut app, "3");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Right);
    keys(&mut app, "v");
    press(&mut app, KeyCode::Esc);
    open(&mut app);
    seasons(
        &mut app,
        vec![info("saison1", "Saga 1"), info("film", "Films")],
    );
    assert_eq!(app.seen_count(&app.library.animes[0]), (1, 2));
}

#[test]
fn positions_saved_under_an_old_identity_are_found_again() {
    let mut progress = Progress::default();
    for season in ["saison1", "local:films"] {
        let key = EpisodeKey {
            anime: "local:naruto".into(),
            season: season.into(),
            number: 1,
        };
        progress.toggle_seen(&key, 1);
    }
    let mut links = Links::default();
    let films = [("Films".to_string(), "film".to_string())];
    links.link("Naruto", "naruto", &films);
    let film = EpisodeKey {
        season: "film".into(),
        ..key(1)
    };

    let launched = app_with(Setup {
        links,
        progress: progress.clone(),
        ..Setup::default()
    });
    assert_eq!(launched.progress.state(&key(1)), State::Seen);
    assert_eq!(launched.progress.state(&film), State::Seen);

    // Saved by another window that did not know the link yet.
    let mut app = app_with(Setup {
        links: launched.links.clone(),
        ..Setup::default()
    });
    app.merge_progress(progress);
    assert_eq!(app.progress.state(&key(1)), State::Seen);
}

#[test]
fn links_made_by_another_window_are_kept() {
    let mut first = app();
    open_episodes(&mut first, 1);
    assert!(keys(&mut first, "t").contains(&Effect::SaveLinks));
    first.links.langs.insert("bleach".into(), "vf".into());

    let mut second = app();
    second.links.link("One Piece", "one-piece", &[]);
    second.merge_links(first.links);
    assert_eq!(second.links.slug("Naruto"), Some("naruto"));
    assert_eq!(second.links.slug("One Piece"), Some("one-piece"));
    assert_eq!(second.links.langs["bleach"], "vf");
}

#[test]
fn an_episode_is_never_downloaded_twice_at_once() {
    let mut app = app();
    open_episodes(&mut app, 1);
    keys(&mut app, "t");
    app.update(Msg::DownloadEnded {
        id: 1,
        outcome: Outcome::Failed("x".into()),
    });
    press(&mut app, KeyCode::Esc);
    keys(&mut app, "t4");
    press(&mut app, KeyCode::End);
    let effects = keys(&mut app, "r");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Download(_))));
    assert_eq!(app.queue.running(), 1);
    assert!(notice(&app).contains("déjà"), "{}", notice(&app));
}

#[test]
fn the_folder_keeps_its_name_when_the_anime_is_reopened() {
    let mut app = app();
    keys(&mut app, "/re");
    let effects = press(&mut app, KeyCode::Enter);
    let [Effect::Search { seq, .. }] = effects[..] else {
        panic!("{effects:?}")
    };
    let result = Ok(vec![AnimeResult {
        name: "Re:Zero, Pokémon".into(),
        slug: "naruto".into(),
    }]);
    app.update(Msg::Searched {
        seq,
        site: Site::AnimeSama,
        result,
    });
    press(&mut app, KeyCode::Enter);
    seasons(&mut app, vec![info("saison1", "Saga 1")]);
    app.update(Msg::Langs {
        slug: "naruto".into(),
        season: "saison1".into(),
        result: Ok(LangProbe {
            langs: vec!["vostfr".into()],
            unverified: false,
        }),
    });
    episodes(&mut app, "vostfr", &[(1, PLAYABLE), (2, PLAYABLE)]);
    keys(&mut app, "t");
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Down);
    keys(&mut app, "t");
    let dirs: Vec<_> = app.queue.items.iter().map(|d| d.dir.clone()).collect();
    assert_eq!(dirs, [Path::new("/videos/Re-Zero, Pokémon/S1"); 2]);
}

#[test]
fn a_cancelled_interrupted_download_restarts_alone() {
    let mut first = app();
    open_episodes(&mut first, 3);
    keys(&mut first, "at");
    let mut app = app_with(Setup {
        queue: first.queue,
        ..Setup::default()
    });
    keys(&mut app, "n4x");
    app.download_selected = Some(1);
    let effects = keys(&mut app, "r");
    let started: Vec<_> = effects
        .iter()
        .filter_map(|e| match e {
            Effect::Download(download) => Some(download.id),
            _ => None,
        })
        .collect();
    assert_eq!((started, app.queue.held()), (vec![1], 2));
}

#[test]
fn local_files_in_two_languages_can_both_be_reached() {
    let files = || vec![local("Naruto", "S1", &[(1, "vf"), (1, "vostfr")])];
    let mut app = app();
    app.update(library(files()));
    keys(&mut app, "3");
    press(&mut app, KeyCode::Enter);
    keys(&mut app, "l");
    let effects = press(&mut app, KeyCode::Enter);
    assert!(
        matches!(&effects[..], [Effect::Play { media: Media::File(path), .. }] if path.ends_with("1-vf.mkv")),
        "{effects:?}"
    );

    // Same thing when the source only knows the other language.
    let mut app = self::app();
    app.update(library(files()));
    open_season(&mut app, &["vostfr"], true);
    episodes(&mut app, "vostfr", &[(1, PLAYABLE), (2, PLAYABLE)]);
    keys(&mut app, "l");
    let effects = press(&mut app, KeyCode::Enter);
    assert!(
        matches!(&effects[..], [Effect::Play { media: Media::File(path), .. }] if path.ends_with("1-vf.mkv")),
        "{effects:?}"
    );
    keys(&mut app, "l");
    assert_eq!(app.rows(app.detail().unwrap()).len(), 2);
}

#[test]
fn enter_does_not_open_the_results_of_the_previous_search() {
    let mut app = app();
    open(&mut app);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('/'));
    keys(&mut app, "x");
    for _ in 0..3 {
        app.update(Msg::Tick);
    }
    assert_eq!(app.search.waiting, Site::ALL);
    assert!(press(&mut app, KeyCode::Enter).is_empty());
    press(&mut app, KeyCode::Esc);
    assert!(press(&mut app, KeyCode::Enter).is_empty());
    assert!(app.detail().is_none());
}

fn voir_anime(path: &str, name: &str) -> AnimeResult {
    AnimeResult {
        name: name.into(),
        slug: format!("voiranime:{path}"),
    }
}

/// Start a search; the answers are then given one by one.
fn searching(app: &mut App) -> impl Fn(&mut App, Site, Result<Vec<AnimeResult>, String>) + use<> {
    keys(app, "/naruto");
    let effects = press(app, KeyCode::Enter);
    let [Effect::Search { seq, .. }] = effects[..] else {
        panic!("{effects:?}")
    };
    move |app, site, result| {
        app.update(Msg::Searched { seq, site, result });
    }
}

#[test]
fn each_site_adds_its_results_when_it_answers() {
    let mut app = app();
    let answer = searching(&mut app);
    answer(&mut app, Site::AnimeSama, Ok(vec![anime("a"), anime("b")]));
    assert_eq!(app.search.lines.len(), 2);
    assert_eq!(app.search.waiting, [Site::VoirAnime]);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Down);
    answer(&mut app, Site::VoirAnime, Ok(vec![voir_anime("c", "c")]));
    assert!(app.search.waiting.is_empty());
    let names: Vec<_> = app.search.results.iter().map(|a| &*a.name).collect();
    assert_eq!(names, ["c", "a", "b"]);
    // The selection stays on the same anime.
    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(effects, [Effect::LoadSeasons(anime("b"))]);
}

#[test]
fn a_dead_site_does_not_hide_the_other_one() {
    let mut app = app();
    let answer = searching(&mut app);
    answer(&mut app, Site::AnimeSama, Ok(vec![anime("a")]));
    press(&mut app, KeyCode::Esc);
    let answer = searching(&mut app);
    answer(&mut app, Site::VoirAnime, Err("403".into()));
    assert_eq!(app.search.lines.len(), 1, "the other site may still answer");
    answer(&mut app, Site::AnimeSama, Ok(vec![anime("b"), anime("c")]));
    assert_eq!(app.search.lines.len(), 2);
    assert_eq!(app.search.errors.len(), 1);
}

#[test]
fn the_same_anime_on_the_other_site_gets_a_readable_folder() {
    let mut app = app();
    app.links.link("Naruto", "naruto", &[]);
    let answer = searching(&mut app);
    let found = vec![voir_anime("anime/naruto", "Naruto")];
    answer(&mut app, Site::VoirAnime, Ok(found));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.detail().unwrap().folder, "Naruto (voiranime)");
}

#[test]
fn alt_gr_characters_can_be_typed() {
    let mut app = app();
    keys(&mut app, "/");
    let alt_gr = KeyModifiers::CONTROL | KeyModifiers::ALT;
    app.update(Msg::Key(KeyEvent::new(KeyCode::Char('\\'), alt_gr)));
    assert_eq!(app.search.input, "\\");
}

#[test]
fn a_relative_folder_is_added_with_its_full_path() {
    let mut app = app_with(Setup {
        current_dir: "/home/moi".into(),
        ..Setup::default()
    });
    app.browse("/home/moi".into());
    keys(&mut app, "/");
    press(&mut app, KeyCode::Backspace);
    keys(&mut app, "videos");
    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(effects, [Effect::CheckFolder("/home/moi/videos".into())]);
}

fn journal(selected: usize) -> Option<Modal> {
    Some(Modal::Journal {
        selected,
        scroll: 0,
    })
}

fn logged(app: &App) -> Vec<&str> {
    app.journal.entries.iter().map(|e| &*e.text).collect()
}

/// An open journal with these messages, the latest one first.
fn with_journal(messages: &[&str]) -> App {
    let mut app = app();
    for message in messages.iter().rev() {
        app.update(Msg::Problem(message.to_string()));
    }
    keys(&mut app, "J");
    app
}

#[test]
fn one_message_can_be_removed_from_the_journal() {
    let mut app = with_journal(&["a", "b", "c"]);
    press(&mut app, KeyCode::Down);
    keys(&mut app, "x");
    assert_eq!((logged(&app), &app.modal), (vec!["a", "c"], &journal(1)));
    press(&mut app, KeyCode::Delete);
    // The selection stays inside the list.
    assert_eq!((logged(&app), &app.modal), (vec!["a"], &journal(0)));
    keys(&mut app, "xx");
    assert_eq!((logged(&app), &app.modal), (vec![], &journal(0)));
}

#[test]
fn the_journal_can_be_emptied() {
    let mut app = with_journal(&["a", "b"]);
    app.update(Msg::Problem("pendant".into()));
    keys(&mut app, "X");
    assert_eq!((logged(&app), &app.modal), (vec![], &journal(0)));
    press(&mut app, KeyCode::Esc);
    // Nothing comes back on the screen.
    assert!(!app.shows_toasts() && app.journal.missed == 0);
}

#[test]
fn a_new_message_does_not_move_the_selected_one() {
    let mut app = with_journal(&["a", "b"]);
    press(&mut app, KeyCode::Down);
    app.update(Msg::Problem("nouveau".into()));
    app.update(Msg::Problem("nouveau".into()));
    keys(&mut app, "x");
    assert_eq!(logged(&app), ["nouveau", "a"]);
    // The removed message was still waiting to be shown.
    let mut app = with_journal(&["a"]);
    app.update(Msg::Problem("nouveau".into()));
    press(&mut app, KeyCode::Up);
    keys(&mut app, "x");
    press(&mut app, KeyCode::Esc);
    assert!(!app.shows_toasts());
}

#[test]
fn a_tall_message_is_read_before_going_to_the_next_one() {
    let mut app = with_journal(&["long", "b"]);
    app.scroll_max = 2;
    for _ in 0..2 {
        press(&mut app, KeyCode::Down);
    }
    let read = Some(Modal::Journal {
        selected: 0,
        scroll: 2,
    });
    assert_eq!(app.modal, read);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.modal, journal(1));
}

#[test]
fn a_click_selects_a_message() {
    let mut app = with_journal(&["a", "b", "c"]);
    for _ in 0..2 {
        app.update(Msg::Click(Hit::Row(2)));
        assert_eq!(app.modal, journal(2));
    }
}
