mod about;
mod look;
mod picker;
mod tmdb;
mod tree;

use super::motion::Motion;
use super::*;
use crate::app::{Msg, Setup};
use crate::downloads::{Outcome, Queue, Request, Status, Transfer};
use crate::library::{Library, LocalAnime, LocalEpisode, LocalSeason};
use crate::progress::EpisodeKey;
use crate::settings::Settings;
use crate::sources::{AnimeResult, Episode, LangProbe, SeasonInfo, Site, Video};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::KeyCode;

fn theme(motion: Motion) -> Theme {
    Theme::new(Depth::Full, false, motion)
}

fn screen(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| draw(frame, app, &theme(Motion::still())))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let line = |y| {
        (0..width)
            .map(|x| buffer[(x, y)].symbol())
            .collect::<String>()
            .trim_end()
            .to_string()
    };
    (0..height).map(line).collect::<Vec<_>>().join("\n")
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        let code = if c == '\n' {
            KeyCode::Enter
        } else {
            KeyCode::Char(c)
        };
        app.update(Msg::Key(code.into()));
    }
}

fn app() -> App {
    let mut queue = Queue::default();
    for (number, title) in [
        (1, "Frieren S1E01"),
        (2, "Frieren S1E02"),
        (3, "Fire Force S1E01"),
        (4, "Frieren S1E04"),
    ] {
        queue.add(Request {
            title: title.into(),
            key: EpisodeKey {
                anime: "x".into(),
                season: "s".into(),
                number,
            },
            lang: "vostfr".into(),
            video: Video::default(),
            dir: "/d".into(),
        });
    }
    queue.finish(
        1,
        Outcome::Done {
            file: None,
            size: Some(312_000_000),
        },
        crate::process::now(),
    );
    queue.finish(3, Outcome::Failed("vidéo introuvable".into()), 1);
    let settings = Settings {
        download_dir: "/videos".into(),
        parallel_downloads: 1,
        ..Settings::default()
    };
    let (mut app, _) = App::new(Setup {
        settings: Some(settings),
        queue,
        ..Setup::default()
    });
    press(&mut app, "o1");
    let transfer = Transfer {
        received: 62,
        total: Some(100),
        speed: Some(4_100_000.0),
        eta: Some(80),
        ..Transfer::default()
    };
    app.update(Msg::Transfer { id: 2, transfer });
    let episode = LocalEpisode {
        number: 2,
        lang: "vostfr".into(),
        path: "/videos/Frieren/S1/Frieren S1E02.mkv".into(),
    };
    let frieren = LocalAnime {
        name: "Frieren".into(),
        seasons: vec![LocalSeason {
            folder: "S1".into(),
            episodes: vec![episode],
        }],
        added: std::time::SystemTime::now(),
    };
    app.update(Msg::Scanned(Library {
        animes: vec![frieren],
        loose: vec!["/videos/vacances.mp4".into()],
    }));
    app
}

fn with_detail(result: Result<Vec<Episode>, String>) -> App {
    let mut app = app();
    press(&mut app, "/frieren\n");
    let slug = || "frieren".to_string();
    app.update(Msg::Searched {
        seq: 1,
        site: Site::AnimeSama,
        result: Ok(vec![AnimeResult {
            name: "Frieren".into(),
            slug: slug(),
        }]),
    });
    press(&mut app, "\n");
    let info = SeasonInfo {
        id: "saison1".into(),
        label: "Saison 1".into(),
        langs: vec!["vostfr".into()],
    };
    app.update(Msg::Seasons {
        slug: slug(),
        result: Ok(vec![info]),
    });
    let probe = LangProbe {
        langs: vec!["vostfr".into(), "vf".into()],
        unverified: false,
    };
    app.update(Msg::Langs {
        slug: slug(),
        season: "saison1".into(),
        result: Ok(probe),
    });
    app.update(Msg::Episodes {
        slug: slug(),
        season: "saison1".into(),
        lang: "vostfr".into(),
        result,
    });
    app
}

#[track_caller]
fn assert_shows(screen: &str, expected: &[&str]) {
    for text in expected {
        assert!(screen.contains(text), "{text:?} is missing from:\n{screen}");
    }
}

#[test]
fn every_tab_shows_its_content() {
    let mut app = app();
    assert_shows(
        &screen(&app, 100, 30),
        &[
            "Accueil",
            "Derniers ajouts",
            "Frieren  0/1 vus",
            "Téléchargements (2)",
        ],
    );
    press(&mut app, "3");
    assert_shows(
        &screen(&app, 100, 30),
        &["+ Frieren  0/1 vus", "· vacances.mp4", "/videos"],
    );
    press(&mut app, "4");
    let shown = screen(&app, 100, 30);
    assert_shows(
        &shown,
        &[
            "EN COURS",
            "62%  4,1 Mo/s  1 min 20",
            "EN ATTENTE",
            "HISTORIQUE",
            "312 Mo",
            "vidéo introuvable",
        ],
    );
    press(&mut app, "2");
    assert_shows(&screen(&app, 100, 30), &["Écris un nom"]);
}

#[test]
fn the_detail_shows_seasons_languages_and_episodes() {
    let video = |host: &str| Video {
        players: vec![format!("https://{host}/1")],
        links: vec![],
        page: None,
    };
    let list = vec![
        Episode {
            number: 1,
            label: None,
            video: video("sendvid.com"),
        },
        Episode {
            number: 3,
            label: None,
            video: video("exemple.org"),
        },
        Episode {
            number: 9001,
            label: Some("OAV".into()),
            video: video("sendvid.com"),
        },
        Episode {
            number: 9002,
            label: Some("12.5".into()),
            video: video("sendvid.com"),
        },
    ];
    let shown = screen(&with_detail(Ok(list)), 100, 30);
    assert_shows(
        &shown,
        &[
            "Saison 1",
            "VOSTFR (l : VF)",
            "Épisode 1",
            "Épisode 2",
            "sur le disque (VOSTFR)",
            "Épisode 3",
            "navigateur seulement",
            "· OAV ",
            "Épisode 12.5",
        ],
    );
}

#[test]
fn a_blocked_source_is_explained_next_to_local_episodes() {
    let error =
        "Impossible de charger les épisodes: accès refusé par le site (403, protection Cloudflare)";
    for width in [100, 80, 45] {
        let shown = screen(&with_detail(Err(error.into())), width, 24);
        assert_shows(&shown, &["403", "r : réessayer", "Épisode 2"]);
    }
}

#[test]
fn a_message_is_framed_in_a_corner() {
    let mut app = app();
    app.update(Msg::Problem("mpv n'a pas pu démarrer".into()));
    let shown = screen(&app, 80, 24);
    assert_shows(
        &shown,
        &[
            "╭ ✗ erreur ─",
            "│ mpv n'a pas pu démarrer",
            "Échap fermer ╯",
        ],
    );
    // The keys of the screen are still there.
    assert!(shown.lines().last().unwrap().contains("? aide"), "{shown}");
    app.update(Msg::Info("Vidéo mise à la corbeille".into()));
    let shown = screen(&app, 80, 24);
    assert_shows(
        &shown,
        &["✗ erreur", "╭ • info ─", "│ Vidéo mise à la corbeille"],
    );
}

#[test]
fn a_long_error_is_cut_on_screen_and_complete_in_the_journal() {
    let mut app = app();
    let path = format!("/{}", "tres-long-dossier/".repeat(12));
    app.update(Msg::Problem(format!(
        "a.json est illisible : {path}\nCause : FIN"
    )));
    for width in [45, 80, 120] {
        let shown = screen(&app, width, 24);
        assert_shows(
            &shown,
            &["✗ erreur", "a.json est illisible", "…", "J tout lire"],
        );
        assert!(!shown.contains("FIN"), "{shown}");
    }
    press(&mut app, "J");
    for width in [45, 80, 120] {
        assert_shows(
            &screen(&app, width, 24),
            &["journal", "a.json", "Cause : FIN"],
        );
    }
}

#[test]
fn the_journal_can_be_scrolled_and_missed_errors_are_announced() {
    let (mut journal, _) = App::new(Setup {
        settings: Some(Settings::default()),
        ..Setup::default()
    });
    press(&mut journal, "J");
    assert_shows(&screen(&journal, 80, 24), &["Rien à signaler"]);
    press(&mut journal, "J");
    for i in 0..40 {
        journal.update(Msg::Problem(format!("panne {i}")));
    }
    assert_shows(&screen(&journal, 80, 24), &["✗ 37 erreurs · J journal"]);
    press(&mut journal, "J");
    let shown = screen(&journal, 80, 24);
    assert!(
        shown.contains("panne 39") && !shown.contains("panne 0"),
        "{shown}"
    );
    journal.update(Msg::Key(KeyCode::End.into()));
    assert_shows(&screen(&journal, 80, 24), &["panne 0"]);
}

#[test]
fn the_help_is_readable() {
    let mut app = app();
    press(&mut app, "?");
    assert_shows(
        &screen(&app, 80, 24),
        &["Fiche d'un anime", "journal des messages", "ani-dl doctor"],
    );
}

#[test]
fn the_deletion_window_names_the_file() {
    let mut app = app();
    press(&mut app, "\nD");
    let shown = screen(&app, 80, 24);
    assert_shows(&shown, &["Frieren S1E02.mkv", "corbeille", "o oui"]);
    assert!(!shown.contains("télécharger"), "useless keys in:\n{shown}");
}

#[test]
fn no_size_breaks_the_drawing() {
    let mut app = with_detail(Ok(vec![]));
    app.update(Msg::Problem("a ".repeat(200)));
    for keys in ["", "1", "3", "4", "2", "?", "?J"] {
        press(&mut app, keys);
        for (width, height) in [
            (1, 1),
            (20, 5),
            (40, 12),
            (41, 13),
            (79, 24),
            (80, 24),
            (300, 90),
        ] {
            screen(&app, width, height);
        }
    }
    let (welcome, _) = App::new(Setup::default());
    screen(&welcome, 40, 12);
    assert_shows(
        &screen(&welcome, 80, 24),
        &["bienvenue", "Rien n'a été déplacé"],
    );
}

#[test]
fn a_long_title_keeps_its_episode_and_the_cause_is_readable() {
    let mut app = app();
    let cause = "[sibnet] 123456: Unable to download webpage: HTTP Error 403: Forbidden (caused by HTTPError)";
    for (id, episode) in [(1, "S1E03 VF"), (2, "S1E04 VF")] {
        let download = app.queue.get_mut(id).unwrap();
        download.dir = "/d/Sousou No Frieren Et Les Autres/S1".into();
        download.title = format!("Sousou No Frieren Et Les Autres {episode}");
    }
    let failed = app.queue.get_mut(1).unwrap();
    failed.status = Status::Failed(cause.into());
    press(&mut app, "4");
    app.update(Msg::Key(KeyCode::Down.into()));
    app.update(Msg::Key(KeyCode::Down.into()));
    let shown = screen(&app, 80, 24);
    assert_shows(
        &shown,
        &["S1E03 VF", "S1E04 VF", "Sousou", "HTTPError", "1 min 20"],
    );
}

#[test]
fn a_long_error_stays_complete_next_to_local_episodes() {
    let (mut app, _) = App::new(Setup {
        settings: Some(Settings {
            download_dir: "/videos".into(),
            ..Settings::default()
        }),
        ..Setup::default()
    });
    app.links.link("Frieren", "frieren", &[]);
    let episode = LocalEpisode {
        number: 1,
        lang: "vostfr".into(),
        path: "/videos/Frieren/S1/Frieren S1E01.mkv".into(),
    };
    app.update(Msg::Scanned(Library {
        animes: vec![LocalAnime {
            name: "Frieren".into(),
            seasons: vec![LocalSeason {
                folder: "S1".into(),
                episodes: vec![episode],
            }],
            added: std::time::SystemTime::UNIX_EPOCH,
        }],
        loose: vec![],
    }));
    press(&mut app, "3\ns");
    let error = "Aucun miroir utilisable :\n  - a.tv : non\n  - b.xyz : non\n  - c.org : non\n  - d.fr : non\n→ Édite mirrors.txt\n→ ou force-le";
    app.update(Msg::Seasons {
        slug: "frieren".into(),
        result: Err(error.into()),
    });
    let shown = screen(&app, 80, 24);
    assert_shows(
        &shown,
        &[
            "- a.tv : non",
            "→ ou force-le",
            "r : réessayer",
            "Épisode 1",
        ],
    );
    let line = shown.lines().find(|l| l.contains("a.tv")).unwrap();
    assert!(!line.contains("b.xyz"), "line breaks are lost:\n{shown}");
}

#[test]
fn the_way_to_the_journal_is_always_on_screen() {
    let mut app = app();
    for width in [40, 80, 120] {
        for keys in ["1", "2", "3", "4"] {
            press(&mut app, keys);
            app.update(Msg::Key(KeyCode::Esc.into()));
            assert_shows(&screen(&app, width, 24), &["╰─ J journal ─"]);
        }
    }
    // A letter would be typed in the field.
    press(&mut app, "/");
    assert_shows(&screen(&app, 80, 24), &["╰─ journal : Échap puis J ─"]);
}

#[test]
fn the_journal_shows_the_selected_message_and_its_keys() {
    let mut app = app();
    for i in 0..30 {
        app.update(Msg::Problem(format!("panne {i}\nCause {i}")));
    }
    press(&mut app, "J");
    for width in [45, 80] {
        let shown = screen(&app, width, 24);
        assert_shows(&shown, &["✗ panne 29", "x supprimer", "X vider", "fermer"]);
    }
    for _ in 0..15 {
        app.update(Msg::Key(KeyCode::Down.into()));
    }
    assert_shows(&screen(&app, 80, 24), &["✗ panne 14", "Cause 14"]);
}

#[test]
fn a_paused_download_keeps_its_progress_on_screen() {
    let mut app = app();
    press(&mut app, "4");
    assert_shows(&screen(&app, 100, 30), &["p pause"]);
    press(&mut app, "p");
    let shown = screen(&app, 100, 30);
    assert_shows(&shown, &["EN PAUSE", "62%  en pause", "p reprendre"]);
    assert!(!shown.contains("4,1 Mo/s"), "{shown}");
    app.update(Msg::DownloadEnded {
        id: 2,
        outcome: Outcome::Cancelled,
    });
    assert_shows(&screen(&app, 80, 24), &["EN PAUSE", "62%  en pause"]);
}
