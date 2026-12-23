use super::*;
use crate::matching::Choices;
use crate::posters::Posters;
use crate::test_dir::TestDir;
use crate::tmdb::Kind;

const KEY: &str = "eyJhbGciOi.secret.jeton";

fn id(id: u64) -> Id {
    Id { kind: Kind::Tv, id }
}

fn title(number: u64, name: &str) -> Title {
    Title {
        id: id(number),
        name: name.into(),
        original_name: format!("original {number}"),
        year: Some("2020".into()),
        overview: String::new(),
        poster: Some(format!("/{number}.jpg")),
        score: 8.0,
    }
}

fn sheet(number: u64, name: &str) -> Sheet {
    Sheet {
        title: title(number, name),
        genres: vec![],
        streaming: vec![],
        purchase: vec![],
        names: vec![name.into()],
    }
}

fn with_key(setup: Setup) -> App {
    let (mut app, effects) = App::new(Setup {
        settings: Some(Settings {
            download_dir: "/videos".into(),
            ..Settings::default()
        }),
        tmdb: true,
        ..setup
    });
    assert_eq!(effects[1..], [Effect::LoadTrends]);
    app.update(Msg::Scanned(Library::default()));
    app
}

fn wait(app: &mut App) -> Effects {
    (0..3).flat_map(|_| app.update(Msg::Tick)).collect()
}

/// Search with these answers from the source and from TMDB.
fn search(app: &mut App, source: &[AnimeResult], titles: &[Title]) {
    keys(app, "/x");
    let effects = press(app, KeyCode::Enter);
    let [Effect::Search { seq, .. }, Effect::SearchTitles { .. }] = effects[..] else {
        panic!("{effects:?}")
    };
    app.update(Msg::Searched {
        seq,
        site: Site::AnimeSama,
        result: Ok(source.to_vec()),
    });
    app.update(Msg::Titles {
        seq,
        result: Ok(titles.to_vec()),
    });
    press(app, KeyCode::Esc);
}

fn shown_id(app: &App) -> Option<u64> {
    match app.info() {
        Some(Info::Known { title, .. }) => Some(title.id.id),
        _ => None,
    }
}

fn pick(app: &App) -> &Pick {
    match &app.modal {
        Some(Modal::Pick(pick)) => pick,
        other => panic!("{other:?}"),
    }
}

#[test]
fn nothing_is_asked_without_a_key() {
    let mut app = app();
    app.update(library(vec![local("Naruto", "S1", &[(1, "vf")])]));
    assert_eq!(wait(&mut app), []);
    assert_eq!(app.info(), None);
    press(&mut app, KeyCode::Enter);
    assert_eq!(keys(&mut app, "m"), []);
    assert!(app.modal.is_none() && notice(&app).contains('K'));
}

#[test]
fn a_search_joins_the_source_and_tmdb() {
    let mut app = with_key(Setup::default());
    search(
        &mut app,
        &[anime("Naruto"), anime("Bleach")],
        &[title(1, "Pokémon"), title(2, "bleach")],
    );
    let lines: Vec<_> = app
        .search
        .lines
        .iter()
        .map(|l| (l.source.is_some(), l.title.as_ref().map(|t| t.id.id)))
        .collect();
    assert_eq!(lines, [(true, None), (true, Some(2)), (false, Some(1))]);
}

#[test]
fn the_selection_stays_on_the_same_anime_when_the_other_answer_arrives() {
    let mut app = with_key(Setup::default());
    keys(&mut app, "/x");
    let effects = press(&mut app, KeyCode::Enter);
    let Effect::Search { seq, .. } = effects[0] else {
        panic!()
    };
    // Still nothing: Enter cannot open an older line.
    assert_eq!(press(&mut app, KeyCode::Enter), []);
    let titles = vec![title(1, "Naruto"), title(2, "Bleach")];
    app.update(Msg::Titles {
        seq,
        result: Ok(titles),
    });
    press(&mut app, KeyCode::Down);
    let result = Ok(vec![anime("Autre"), anime("Encore"), anime("Bleach")]);
    app.update(Msg::Searched {
        seq,
        site: Site::AnimeSama,
        result,
    });
    let line = &app.search.lines[app.search.selected];
    assert_eq!(line.title.as_ref().unwrap().id, id(2));
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        [Effect::LoadSeasons(anime("Bleach"))]
    );
}

#[test]
fn each_side_can_fail_alone() {
    let mut app = with_key(Setup::default());
    keys(&mut app, "/x");
    let effects = press(&mut app, KeyCode::Enter);
    let Effect::Search { seq, .. } = effects[0] else {
        panic!()
    };
    app.update(Msg::Searched {
        seq,
        site: Site::AnimeSama,
        result: Err("403".into()),
    });
    app.update(Msg::Titles {
        seq,
        result: Ok(vec![title(1, "Naruto")]),
    });
    assert_eq!(app.search.errors, [(Site::AnimeSama, "403".into())]);
    assert_eq!(app.search.lines.len(), 1);
    press(&mut app, KeyCode::Esc);
    let effects = keys(&mut app, "r");
    let [Effect::Search { seq, .. }, Effect::SearchTitles { .. }] = effects[..] else {
        panic!("{effects:?}")
    };
    app.update(Msg::Searched {
        seq,
        site: Site::AnimeSama,
        result: Ok(vec![anime("Naruto")]),
    });
    app.update(Msg::Titles {
        seq,
        result: Err("429".into()),
    });
    assert_eq!(
        (app.search.titles_error.as_deref(), app.search.lines.len()),
        (Some("429"), 1)
    );
}

#[test]
fn crossing_a_list_sends_no_request() {
    let mut app = with_key(Setup {
        images: true,
        ..Setup::default()
    });
    let titles: Vec<_> = (1..=9).map(|n| title(n, &format!("T{n}"))).collect();
    search(&mut app, &[], &titles);
    for _ in 0..5 {
        assert_eq!(app.update(Msg::Tick), []);
        press(&mut app, KeyCode::Down);
    }
    assert_eq!(
        wait(&mut app),
        [
            Effect::LoadSheet(id(6)),
            Effect::LoadPoster("/6.jpg".into())
        ]
    );
    assert_eq!(wait(&mut app), []);
    app.update(Msg::Sheet {
        id: id(6),
        result: Ok(sheet(6, "T6")),
    });
    press(&mut app, KeyCode::Down);
    assert_eq!(shown_id(&app), Some(7));
    press(&mut app, KeyCode::Up);
    assert_eq!(wait(&mut app), []);
    assert!(matches!(
        app.info(),
        Some(Info::Known { sheet: Some(_), .. })
    ));
}

#[test]
fn a_folder_is_identified_by_its_name() {
    let mut app = with_key(Setup::default());
    let folder = |name| local(name, "S1", &[(1, "vf")]);
    app.update(library(vec![folder("Bleach"), folder("Naruto")]));
    keys(&mut app, "3");
    let effects = wait(&mut app);
    let [Effect::Identify { key: bleach, name }] = &effects[..] else {
        panic!("{effects:?}")
    };
    assert_eq!(name, "Bleach");
    press(&mut app, KeyCode::Down);
    let effects = wait(&mut app);
    let [Effect::Identify { key: naruto, .. }] = &effects[..] else {
        panic!("{effects:?}")
    };
    app.update(Msg::Identified {
        key: bleach.clone(),
        result: Ok(Some(sheet(1, "Bleach"))),
    });
    assert_eq!(app.info(), Some(Info::Searching));
    app.update(Msg::Identified {
        key: naruto.clone(),
        result: Ok(None),
    });
    assert_eq!(app.info(), Some(Info::Unknown));
    press(&mut app, KeyCode::Up);
    assert_eq!(shown_id(&app), Some(1));
    assert_eq!(wait(&mut app), []);
}

#[test]
fn a_failed_request_is_sent_again_with_r() {
    let mut app = with_key(Setup::default());
    app.update(library(vec![local("Bleach", "S1", &[(1, "vf")])]));
    app.update(Msg::Trends(Err("réseau".into())));
    let effects = wait(&mut app);
    let [Effect::Identify { key, .. }] = &effects[..] else {
        panic!("{effects:?}")
    };
    app.update(Msg::Identified {
        key: key.clone(),
        result: Err("réseau".into()),
    });
    assert_eq!(app.info(), Some(Info::Failed("réseau")));
    assert_eq!(wait(&mut app), []);
    assert_eq!(keys(&mut app, "r"), [Effect::LoadTrends]);
    assert!(matches!(wait(&mut app)[..], [Effect::Identify { .. }]));
}

/// Open the only trend.
fn open_trend(app: &mut App) {
    app.update(Msg::Trends(Ok(vec![title(1, "Titans")])));
    assert_eq!(
        press(app, KeyCode::Enter),
        [Effect::FindSource(title(1, "Titans"))]
    );
}

#[test]
fn a_trend_opens_the_same_anime_of_the_source() {
    let mut app = with_key(Setup::default());
    open_trend(&mut app);
    assert_eq!(shown_id(&app), Some(1));
    let found = SourceMatch {
        exact: Some(anime("Shingeki")),
        near: vec![],
    };
    let effects = app.update(Msg::SourceFound {
        id: id(1),
        result: Ok(found.clone()),
    });
    assert_eq!(effects, [Effect::LoadSeasons(anime("Shingeki"))]);
    assert_eq!(shown_id(&app), Some(1));
    press(&mut app, KeyCode::Esc);
    assert_eq!(
        app.update(Msg::SourceFound {
            id: id(1),
            result: Ok(found)
        }),
        []
    );
    assert!(app.detail().is_none());
}

#[test]
fn a_doubtful_match_is_left_to_the_user_and_remembered() {
    let mut app = with_key(Setup::default());
    open_trend(&mut app);
    let near = vec![anime("Titans A"), anime("Titans B")];
    app.update(Msg::SourceFound {
        id: id(1),
        result: Ok(SourceMatch { exact: None, near }),
    });
    press(&mut app, KeyCode::Down);
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        [Effect::SaveChoices, Effect::LoadSeasons(anime("Titans B"))]
    );
    assert_eq!(shown_id(&app), Some(1));
    press(&mut app, KeyCode::Esc);
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        [Effect::LoadSeasons(anime("Titans B"))]
    );
}

#[test]
fn an_anime_missing_on_the_source_keeps_its_sheet() {
    let mut app = with_key(Setup::default());
    open_trend(&mut app);
    app.update(Msg::SourceFound {
        id: id(1),
        result: Ok(SourceMatch::default()),
    });
    assert!(app.modal.is_none() && app.detail().unwrap().missing);
    app.update(library(vec![]));
    assert_eq!(shown_id(&app), Some(1));
    // Looking under another name.
    let effects = keys(&mut app, "m");
    let [
        Effect::PickSearch {
            side: Side::Source, ..
        },
    ] = effects[..]
    else {
        panic!("{effects:?}")
    };
}

#[test]
fn a_blocked_source_can_be_asked_again() {
    let mut app = with_key(Setup::default());
    open_trend(&mut app);
    app.update(Msg::SourceFound {
        id: id(1),
        result: Err("403".into()),
    });
    assert_eq!(app.detail().unwrap().remote, Load::Failed("403".into()));
    assert_eq!(
        keys(&mut app, "r"),
        [Effect::FindSource(title(1, "Titans"))]
    );
}

#[test]
fn a_wrong_title_is_corrected_with_m() {
    let mut app = with_key(Setup::default());
    search(&mut app, &[anime("Naruto")], &[title(1, "Naruto")]);
    press(&mut app, KeyCode::Enter);
    let effects = keys(&mut app, "m");
    let [
        Effect::PickSearch {
            seq: old,
            side: Side::Title,
            ..
        },
    ] = effects[..]
    else {
        panic!("{effects:?}")
    };
    // The query can be changed; the older answer is then ignored.
    keys(&mut app, " b");
    let effects = wait(&mut app);
    let Some(Effect::PickSearch { seq, query, .. }) = effects
        .iter()
        .find(|e| matches!(e, Effect::PickSearch { .. }))
    else {
        panic!("{effects:?}")
    };
    assert_eq!(query, "Naruto b");
    app.update(Msg::Picked {
        seq: old,
        result: Ok(vec![Candidate::Title(title(9, "Z"))]),
    });
    assert!(pick(&app).candidates.is_empty());
    let result = Ok(vec![Candidate::Title(title(2, "Boruto"))]);
    app.update(Msg::Picked { seq: *seq, result });
    assert_eq!(press(&mut app, KeyCode::Enter), [Effect::SaveChoices]);
    assert_eq!(shown_id(&app), Some(2));

    let effects = keys(&mut app, "m");
    let [Effect::PickSearch { seq, .. }] = effects[..] else {
        panic!("{effects:?}")
    };
    app.update(Msg::Picked {
        seq,
        result: Ok(vec![]),
    });
    assert_eq!(pick(&app).candidates, [Candidate::Nothing]);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.info(), Some(Info::Unknown));
    assert_eq!(app.tmdb.choices.get("Naruto").unwrap().title, None);
}

#[test]
fn a_choice_made_for_a_folder_follows_it_on_the_source() {
    let mut choices = Choices::default();
    choices.set("local:naruto", "Naruto", Some(id(5)), 1);
    let mut app = with_key(Setup {
        choices,
        ..Setup::default()
    });
    app.update(library(vec![local("Naruto", "S1", &[(1, "vf")])]));
    assert_eq!(wait(&mut app), [Effect::LoadSheet(id(5))]);
    app.update(Msg::Sheet {
        id: id(5),
        result: Ok(sheet(5, "N")),
    });
    app.links.link("Naruto", "naruto-slug", &[]);
    assert_eq!(shown_id(&app), Some(5));
}

#[test]
fn a_key_is_checked_before_being_used() {
    let mut app = app();
    keys(&mut app, "K0123456789abcdef0123456789abcdef");
    assert_eq!(press(&mut app, KeyCode::Enter), []);
    let Some(Modal::Key {
        error: Some(error), ..
    }) = &app.modal
    else {
        panic!("{:?}", app.modal)
    };
    assert!(error.contains("jeton"));
    app.update(Msg::Key(KeyEvent::new(
        KeyCode::Char('u'),
        KeyModifiers::CONTROL,
    )));
    keys(&mut app, KEY);
    let token = Token::parse(KEY).unwrap();
    let check = || Effect::CheckKey(Token::parse(KEY).unwrap());
    assert_eq!(press(&mut app, KeyCode::Enter), [check()]);
    app.update(Msg::KeyChecked {
        token: token.clone(),
        result: Err("refusée".into()),
    });
    assert!(matches!(
        &app.modal,
        Some(Modal::Key {
            error: Some(_),
            checking: false,
            ..
        })
    ));
    assert!(!app.tmdb.enabled);
    assert_eq!(press(&mut app, KeyCode::Enter), [check()]);
    let effects = app.update(Msg::KeyChecked {
        token: token.clone(),
        result: Ok(()),
    });
    assert_eq!(effects, [Effect::UseKey(token), Effect::LoadTrends]);
    assert!(app.tmdb.enabled && app.modal.is_none());
}

#[test]
fn a_key_given_up_is_not_used() {
    let mut app = app();
    keys(&mut app, &format!("K{KEY}"));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    let ok = |key: &str| Msg::KeyChecked {
        token: Token::parse(key).unwrap(),
        result: Ok(()),
    };
    assert_eq!(app.update(ok(KEY)), []);
    // The answer about the first key says nothing about the second one.
    keys(&mut app, "Kautre.cle");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.update(ok(KEY)), []);
    assert!(!app.tmdb.enabled);
}

#[test]
fn a_key_from_the_environment_is_changed_there() {
    let mut app = with_key(Setup {
        key_in_environment: true,
        ..Setup::default()
    });
    keys(&mut app, "K");
    assert!(app.modal.is_none() && notice(&app).contains("TMDB_TOKEN"));
}

#[test]
fn a_selected_trend_stays_selected_after_a_scan() {
    let mut app = with_key(Setup::default());
    app.update(Msg::Trends(Ok(vec![title(1, "A"), title(2, "B")])));
    press(&mut app, KeyCode::Down);
    app.update(library(vec![local("Naruto", "S1", &[(1, "vf")])]));
    assert_eq!((app.home_selected, shown_id(&app)), (2, Some(2)));
    app.update(library(vec![]));
    assert_eq!(shown_id(&app), Some(2));
}

#[test]
fn few_posters_are_kept_in_memory() {
    let dir = TestDir::new();
    let mut png = std::io::Cursor::new(vec![]);
    image::DynamicImage::new_rgb8(20, 30)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    std::fs::write(dir.file("a.png"), png.into_inner()).unwrap();
    let picker = ratatui_image::picker::Picker::halfblocks();
    let posters = Posters::new("http://127.0.0.1:1", dir.path().into(), picker).unwrap();

    let mut app = with_key(Setup {
        images: true,
        ..Setup::default()
    });
    app.update(Msg::Trends(Ok(vec![title(0, "A")])));
    for n in 0..100 {
        let result = Ok(posters.load("/a.png").unwrap());
        app.update(Msg::Poster {
            path: format!("/{n}.jpg"),
            result,
        });
    }
    let kept = (0..100)
        .filter(|n| matches!(app.tmdb.poster(&title(*n, "")), Some(Load::Ready(_))))
        .count();
    assert!(kept <= 41, "{kept}");
    // The one on screen is never dropped.
    assert!(matches!(
        app.tmdb.poster(&title(0, "A")),
        Some(Load::Ready(_))
    ));
}

#[test]
fn a_late_answer_never_opens_another_anime() {
    let mut app = with_key(Setup::default());
    app.update(Msg::Trends(Ok(vec![title(1, "A"), title(2, "B")])));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    let result = Ok(SourceMatch {
        exact: Some(anime("A")),
        near: vec![],
    });
    assert_eq!(app.update(Msg::SourceFound { id: id(1), result }), []);
    assert_eq!(app.detail().unwrap().title, "B");
}

fn found(near: &[&str]) -> Msg {
    let near = near.iter().map(|slug| anime(slug)).collect();
    Msg::SourceFound {
        id: id(1),
        result: Ok(SourceMatch { exact: None, near }),
    }
}

#[test]
fn an_anime_given_another_sheet_is_not_taken_without_asking() {
    for chosen in [Some(id(2)), None] {
        let mut choices = Choices::default();
        choices.set("Titans", "Titans", chosen, 1);
        let mut app = with_key(Setup {
            choices,
            ..Setup::default()
        });
        open_trend(&mut app);
        let result = Ok(SourceMatch {
            exact: Some(anime("Titans")),
            near: vec![],
        });
        assert_eq!(app.update(Msg::SourceFound { id: id(1), result }), []);
        assert_eq!(pick(&app).candidates, [Candidate::Source(anime("Titans"))]);
        assert_eq!(shown_id(&app), Some(1));
        press(&mut app, KeyCode::Enter);
        assert_eq!(shown_id(&app), Some(1));
    }
}

#[test]
fn a_folder_of_another_anime_is_not_shown_under_a_title() {
    let folder = || library(vec![local("Titans", "S1", &[(1, "vf")])]);
    let mut app = with_key(Setup::default());
    app.links.link("Titans", "titans-2019", &[]);
    app.update(folder());
    app.update(Msg::Trends(Ok(vec![title(1, "Titans")])));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    assert!(app.detail().unwrap().seasons.is_empty());
    // Nothing says that this one is different.
    let mut app = with_key(Setup::default());
    app.update(folder());
    app.update(Msg::Trends(Ok(vec![title(1, "Titans")])));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.detail().unwrap().seasons.len(), 1);
}

#[test]
fn namesakes_of_the_source_are_not_identified() {
    let mut app = with_key(Setup::default());
    let twin = |slug: &str| AnimeResult {
        name: "Fruits Basket".into(),
        slug: slug.into(),
    };
    search(
        &mut app,
        &[twin("a"), twin("b")],
        &[title(1, "Fruits Basket")],
    );
    for _ in 0..2 {
        assert_eq!(wait(&mut app), []);
        assert_eq!(app.info(), Some(Info::Unknown));
        press(&mut app, KeyCode::Down);
    }
}

#[test]
fn the_same_anime_on_two_sites_is_not_a_namesake() {
    let mut app = with_key(Setup::default());
    let copy = |slug: &str, name: &str| AnimeResult {
        name: name.into(),
        slug: slug.into(),
    };
    let copies = [
        copy("voiranime:a-vf", "Fruits Basket (VF)"),
        copy("a", "Fruits Basket (VF)"),
    ];
    search(&mut app, &copies, &[]);
    // The language is not a part of the title.
    let name = "Fruits Basket".into();
    let key = "voiranime:a-vf".into();
    assert_eq!(wait(&mut app), [Effect::Identify { key, name }]);
}

#[test]
fn close_results_wait_for_the_user_to_come_back() {
    let mut app = with_key(Setup::default());
    open_trend(&mut app);
    keys(&mut app, "3");
    app.update(found(&["Titans A"]));
    app.update(Msg::Tick);
    assert!(app.modal.is_none());
    keys(&mut app, "1?");
    app.update(Msg::Tick);
    assert!(matches!(app.modal, Some(Modal::Help { .. })));
    press(&mut app, KeyCode::Esc);
    app.update(Msg::Tick);
    let near = [Candidate::Source(anime("Titans A"))];
    assert_eq!(pick(&app).candidates, near);
    // Closed: it only comes back when asked for.
    press(&mut app, KeyCode::Esc);
    app.update(Msg::Tick);
    assert!(app.modal.is_none());
    assert_eq!(keys(&mut app, "m"), []);
    assert_eq!(pick(&app).candidates, near);
}

/// Search on voiranime, which uses the Japanese names, then on TMDB.
fn search_seasons(app: &mut App) -> (Vec<AnimeResult>, Effects) {
    let copy = |slug: &str, name: &str| AnimeResult {
        name: name.into(),
        slug: slug.into(),
    };
    let results = vec![
        copy("voiranime:s2", "Sousou no Frieren 2"),
        copy("voiranime:s1", "Sousou no Frieren"),
    ];
    keys(app, "/x");
    let Effect::Search { seq, .. } = press(app, KeyCode::Enter)[0] else {
        panic!()
    };
    let titles = (1..=5).map(|n| title(n, &format!("T{n}"))).collect();
    let nothing = app.update(Msg::Titles {
        seq,
        result: Ok(titles),
    });
    assert_eq!(nothing, []);
    let effects = app.update(Msg::Searched {
        seq,
        site: Site::VoirAnime,
        result: Ok(results.clone()),
    });
    press(app, KeyCode::Esc);
    (results, effects)
}

fn frieren() -> Sheet {
    let mut sheet = sheet(2, "T2");
    sheet.names.push("Sousou no Frieren".into());
    sheet
}

#[test]
fn results_are_joined_to_a_title_by_its_other_names() {
    let mut app = with_key(Setup::default());
    let (results, effects) = search_seasons(&mut app);
    // The first titles only: no more requests than needed.
    assert_eq!(effects, [1, 2, 3].map(|n| Effect::LoadSheet(id(n))));
    press(&mut app, KeyCode::Down);
    let joined = |app: &App| -> Vec<Option<u64>> {
        let lines = app.search.lines.iter().filter(|l| l.source.is_some());
        lines.map(|l| l.title.as_ref().map(|t| t.id.id)).collect()
    };
    app.update(Msg::Sheet {
        id: id(2),
        result: Ok(frieren()),
    });
    // Another title may still have the same name.
    assert_eq!(joined(&app), [None, None]);
    app.update(Msg::Sheet {
        id: id(1),
        result: Ok(sheet(1, "T1")),
    });
    app.update(Msg::Sheet {
        id: id(3),
        result: Err("réseau".into()),
    });
    assert_eq!(joined(&app), [Some(2), Some(2)]);
    let selected = &app.search.lines[app.search.selected];
    assert_eq!(selected.source.as_ref(), Some(&results[1]));
    assert_eq!(app.search.lines.len(), 6);
    assert_eq!(shown_id(&app), Some(2));
}

#[test]
fn nothing_more_is_asked_when_every_result_has_its_title() {
    let mut app = with_key(Setup::default());
    keys(&mut app, "/x");
    let Effect::Search { seq, .. } = press(&mut app, KeyCode::Enter)[0] else {
        panic!()
    };
    app.update(Msg::Searched {
        seq,
        site: Site::AnimeSama,
        result: Ok(vec![anime("Naruto")]),
    });
    let result = Ok(vec![title(1, "Naruto"), title(2, "Bleach")]);
    assert_eq!(app.update(Msg::Titles { seq, result }), []);
}
