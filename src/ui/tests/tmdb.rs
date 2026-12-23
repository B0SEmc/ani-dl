use super::*;
use crate::app::Candidate;
use crate::matching::SourceMatch;
use crate::posters::Posters;
use crate::test_dir::TestDir;
use crate::tmdb::{Id, Kind, Sheet, Title};
use ratatui::style::Color;
use ratatui_image::picker::Picker;

fn title() -> Title {
    Title {
        id: Id {
            kind: Kind::Tv,
            id: 1,
        },
        name: "Frieren".into(),
        original_name: "葬送のフリーレン".into(),
        year: Some("2023".into()),
        overview: "Une elfe repart sur les routes.".into(),
        poster: Some("/a.png".into()),
        score: 8.84,
    }
}

fn sheet() -> Sheet {
    Sheet {
        title: title(),
        genres: vec!["Animation".into(), "Drame".into()],
        streaming: vec!["Crunchyroll".into(), "ADN".into()],
        purchase: vec!["Apple TV".into()],
        names: vec![],
    }
}

/// On the home tab, with one trend and its sheet.
fn with_trend(images: bool) -> App {
    let (mut app, _) = App::new(Setup {
        settings: Some(Settings::default()),
        tmdb: true,
        images,
        ..Setup::default()
    });
    app.update(Msg::Scanned(Library::default()));
    app.update(Msg::Trends(Ok(vec![title()])));
    app.update(Msg::Sheet {
        id: title().id,
        result: Ok(sheet()),
    });
    app
}

const SHEET: [&str; 6] = [
    "2023",
    "Animation, Drame",
    "★ 8,8",
    "Où regarder : Crunchyroll, ADN",
    "JustWatch",
    "Une elfe repart",
];

#[test]
fn the_home_tab_shows_trends_and_the_selected_sheet() {
    let shown = screen(&with_trend(false), 100, 30);
    assert_shows(&shown, &["Derniers ajouts", "Tendances", "▸ Frieren"]);
    assert_shows(&shown, &SHEET);
}

#[test]
fn a_narrow_window_keeps_the_essential_of_the_sheet() {
    let shown = screen(&with_trend(false), 60, 20);
    assert_shows(&shown, &["▸ Frieren", "★ 8,8", "2023"]);
}

#[test]
fn a_poster_is_drawn_unless_a_window_is_open() {
    let dir = TestDir::new();
    let image = image::RgbImage::from_pixel(200, 300, image::Rgb([200, 30, 40]));
    let path = dir.file("a.png");
    image.save(path).unwrap();
    let posters = Posters::new(
        "http://127.0.0.1:1",
        dir.path().into(),
        Picker::halfblocks(),
    )
    .unwrap();
    let mut app = with_trend(true);
    app.update(Msg::Poster {
        path: "/a.png".into(),
        result: Ok(posters.load("/a.png").unwrap()),
    });
    let red = |app: &App, width, height| {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| draw(frame, app, &theme(Motion::still())))
            .unwrap();
        let cells = terminal.backend().buffer().content();
        cells
            .iter()
            .filter(|c| c.bg == Color::Rgb(200, 30, 40) || c.fg == Color::Rgb(200, 30, 40))
            .count()
    };
    for (width, height) in [(80, 24), (100, 30), (200, 60)] {
        assert!(red(&app, width, height) > 100, "{width}x{height}");
        assert_shows(&screen(&app, width, height), &SHEET);
    }
    // No room.
    assert_eq!(red(&app, 80, 14), 0);
    press(&mut app, "?");
    assert_eq!(red(&app, 100, 30), 0);
}

#[test]
fn an_anime_to_buy_only_is_not_shown_as_streaming() {
    let mut app = with_trend(false);
    for (purchase, expected) in [
        (
            vec!["Apple TV".to_string()],
            "À louer ou acheter : Apple TV",
        ),
        (vec![], "Où regarder : rien de connu"),
    ] {
        let sheet = Sheet {
            streaming: vec![],
            purchase,
            ..sheet()
        };
        app.update(Msg::Sheet {
            id: title().id,
            result: Ok(sheet),
        });
        assert_shows(&screen(&app, 100, 30), &[expected]);
    }
}

#[test]
fn a_missing_key_is_only_an_invitation() {
    let mut app = app();
    assert_shows(&screen(&app, 100, 30), &["K", "TMDB", "Frieren  0/1 vus"]);
    press(&mut app, "3");
    assert_shows(
        &screen(&app, 100, 30),
        &["+ Frieren  0/1 vus", "/videos/Frieren"],
    );
}

#[test]
fn failures_are_shown_where_the_information_was_expected() {
    let mut app = with_trend(false);
    app.update(Msg::Trends(Err("Clé TMDB refusée".into())));
    assert_shows(
        &screen(&app, 100, 30),
        &["Clé TMDB refusée", "r : réessayer"],
    );
}

#[test]
fn each_result_tells_where_it_comes_from() {
    let mut app = with_trend(false);
    press(&mut app, "/fr\n");
    let source = |slug: &str, name: &str| AnimeResult {
        name: name.into(),
        slug: slug.into(),
    };
    app.update(Msg::Titles {
        seq: 1,
        result: Ok(vec![
            title(),
            Title {
                id: Id {
                    kind: Kind::Movie,
                    id: 2,
                },
                name: "Fruits".into(),
                ..title()
            },
        ]),
    });
    app.update(Msg::Searched {
        seq: 1,
        site: Site::AnimeSama,
        result: Ok(vec![source("a", "Frieren"), source("b", "Franxx")]),
    });
    let shown = screen(&app, 100, 30);
    let line = |name: &str| {
        let start = |l: &&str| l.contains(&format!(" {name}  "));
        shown
            .lines()
            .find(start)
            .unwrap_or_else(|| panic!("{shown}"))
    };
    assert!(line("Frieren").contains("anime-sama + TMDB"), "{shown}");
    assert!(line("Franxx").contains("anime-sama") && !line("Franxx").contains("+ TMDB"));
    assert!(line("Fruits").contains("TMDB") && !line("Fruits").contains("anime-sama"));

    press(&mut app, "\n");
    assert!(app.detail().is_some());
    assert_shows(&screen(&app, 100, 30), &SHEET);
}

#[test]
fn a_dead_site_takes_one_line_when_the_other_one_answers() {
    let mut app = app();
    press(&mut app, "/fr\n");
    let error = "accès refusé (403) :\ndétails sans fin";
    let mut answer = |site, result| {
        app.update(Msg::Searched {
            seq: 1,
            site,
            result,
        })
    };
    answer(Site::AnimeSama, Err(error.into()));
    let slug = "voiranime:f".into();
    let name = "Frieren".into();
    answer(Site::VoirAnime, Ok(vec![AnimeResult { name, slug }]));
    let shown = screen(&app, 100, 30);
    assert_shows(
        &shown,
        &["✗ anime-sama : accès refusé (403)", "Frieren  voiranime"],
    );
    assert!(!shown.contains("sans fin"), "{shown}");
}

#[test]
fn both_errors_of_a_search_are_shown_with_the_results() {
    let mut app = with_trend(false);
    press(&mut app, "/fr\n");
    app.update(Msg::Searched {
        seq: 1,
        site: Site::AnimeSama,
        result: Err("accès refusé (403)".into()),
    });
    app.update(Msg::Titles {
        seq: 1,
        result: Ok(vec![title()]),
    });
    let shown = screen(&app, 80, 24);
    assert_shows(&shown, &["accès refusé (403)", "▸ Frieren", "réessayer"]);
    press(&mut app, "\n");
    app.update(Msg::SourceFound {
        id: title().id,
        result: Err("accès refusé (403)".into()),
    });
    let shown = screen(&app, 80, 24);
    assert_shows(
        &shown,
        &["accès refusé (403)", "r : réessayer", "Où regarder"],
    );
}

#[test]
fn an_anime_missing_on_the_source_shows_its_sheet_and_what_to_do() {
    let mut app = with_trend(false);
    press(&mut app, "\n");
    assert_shows(&screen(&app, 80, 24), &["Recherche sur la source"]);
    app.update(Msg::SourceFound {
        id: title().id,
        result: Ok(SourceMatch::default()),
    });
    let shown = screen(&app, 80, 24);
    assert_shows(
        &shown,
        &["introuvable sur la source", "m : ", "Où regarder"],
    );
}

#[test]
fn the_key_is_never_displayed() {
    let mut app = app();
    press(&mut app, "Ksecretissime");
    let shown = screen(&app, 80, 24);
    assert_shows(&shown, &["themoviedb.org", "jeton", "•••", "⏎"]);
    assert!(!shown.contains("secret"), "{shown}");
}

#[test]
fn the_correction_window_lists_the_candidates() {
    let mut app = with_trend(false);
    press(&mut app, "/fr\n");
    let frieren = AnimeResult {
        name: "Frieren".into(),
        slug: "f".into(),
    };
    app.update(Msg::Searched {
        seq: 1,
        site: Site::AnimeSama,
        result: Ok(vec![frieren]),
    });
    press(&mut app, "\nm");
    let candidates = (0..30)
        .map(|n| {
            Candidate::Title(Title {
                name: format!("Titre {n}"),
                ..title()
            })
        })
        .collect();
    app.update(Msg::Picked {
        seq: 1,
        result: Ok(candidates),
    });
    let shown = screen(&app, 80, 24);
    assert_shows(&shown, &["Frieren█", "▸ Titre 0  2023", "Titre 5", "Échap"]);
    for _ in 0..30 {
        app.update(Msg::Key(KeyCode::Down.into()));
    }
    assert_shows(&screen(&app, 80, 24), &["▸ Aucune fiche"]);
    for (width, height) in [(40, 12), (41, 13), (300, 90)] {
        screen(&app, width, height);
    }
}

#[test]
fn tmdb_is_credited() {
    let mut app = app();
    press(&mut app, "?");
    assert_shows(&screen(&app, 80, 24), &["m  ", "K  ", "ani-dl doctor"]);
    app.update(Msg::Key(KeyCode::Right.into()));
    let shown = screen(&app, 80, 24).replace(['│', '\n'], " ");
    let shown = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    assert_shows(
        &shown,
        &[
            "This product uses the TMDB API but is not endorsed or certified by TMDB.",
            "https://www.themoviedb.org",
            "JustWatch",
            env!("CARGO_PKG_VERSION"),
        ],
    );
}

#[test]
fn no_size_breaks_the_sheet() {
    let mut app = with_trend(true);
    for keys in ["", "\n"] {
        press(&mut app, keys);
        for width in [40, 41, 60, 79, 80, 81, 100, 300] {
            for height in [12, 13, 17, 24, 90] {
                screen(&app, width, height);
            }
        }
    }
}

#[test]
fn the_list_does_not_touch_the_sheet() {
    let mut app = with_trend(false);
    let long = Title {
        name: "x".repeat(200),
        ..title()
    };
    app.update(Msg::Trends(Ok(vec![long; 12])));
    let shown = screen(&app, 80, 24);
    // Two columns stay empty between the longest line and the sheet.
    let row = |l: &&str| l.contains("xxxx");
    let (width, side) = (41, 43);
    for line in shown.lines().filter(row) {
        let between: String = line.chars().skip(width + 1).take(side - width).collect();
        assert_eq!(between, "  ", "{shown}");
    }
}

#[test]
fn the_paragraphs_of_a_synopsis_stay_apart() {
    let mut app = with_trend(false);
    let mut sheet = sheet();
    sheet.title.overview = "Fin du premier.\r\n\r\nDébut du second.".into();
    app.update(Msg::Sheet {
        id: title().id,
        result: Ok(sheet),
    });
    let shown = screen(&app, 100, 30);
    assert_shows(&shown, &["Fin du premier.", "Début du second."]);
    assert!(!shown.contains("premier.Début"), "{shown}");
}

#[test]
fn a_long_query_shows_what_is_being_typed() {
    let mut app = with_trend(false);
    let long = Title {
        name: "Moi, quand je me réincarne ".repeat(5),
        ..title()
    };
    app.update(Msg::Trends(Ok(vec![long])));
    press(&mut app, "\nm");
    press(&mut app, "zzz");
    assert_shows(&screen(&app, 80, 24), &["zzz█"]);
}

#[test]
fn the_smallest_window_can_show_a_whole_synopsis() {
    let mut app = with_trend(false);
    let words: Vec<_> = (0..120).map(|n| format!("mot{n}")).collect();
    let mut sheet = sheet();
    sheet.title.overview = words.join(" ");
    app.update(Msg::Sheet {
        id: title().id,
        result: Ok(sheet),
    });
    press(&mut app, "i");
    let mut seen = String::new();
    for _ in 0..60 {
        let look = theme(Motion::still());
        let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
        terminal.draw(|frame| draw(frame, &app, &look)).unwrap();
        (_, app.scroll_max) = look.finish();
        seen += &screen(&app, 40, 12);
        app.update(Msg::Key(KeyCode::Down.into()));
    }
    assert!(
        words.iter().all(|word| seen.contains(word.as_str())),
        "{seen}"
    );
    press(&mut app, "i");
    assert_shows(&screen(&app, 40, 12), &["▸ Frieren"]);
}

#[test]
fn a_long_header_does_not_hide_the_synopsis() {
    let mut app = with_trend(false);
    let long = Title {
        id: Id {
            kind: Kind::Tv,
            id: 9,
        },
        name: "DanMachi : La Légende des Familias, Familia Myth".into(),
        original_name: "ダンジョンに出会いを求めるのは間違っているだろうか".into(),
        overview: "SYNOPSIS ".repeat(40),
        ..title()
    };
    let genres = [
        "Animation",
        "Action & Adventure",
        "Science-Fiction",
        "Comédie",
    ];
    let sheet = Sheet {
        title: long.clone(),
        genres: genres.map(String::from).to_vec(),
        ..sheet()
    };
    app.update(Msg::Trends(Ok(vec![long.clone()])));
    app.update(Msg::Sheet {
        id: long.id,
        result: Ok(sheet),
    });
    press(&mut app, "i");
    app.scroll_max = 1000;
    for _ in 0..30 {
        app.update(Msg::Key(KeyCode::Down.into()));
    }
    assert_shows(&screen(&app, 40, 12), &["SYNOPSIS"]);
}
