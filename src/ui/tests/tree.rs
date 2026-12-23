use super::look::{drawn, find};
use super::*;
use crate::app::Effect;
use std::path::PathBuf;

pub fn anime(name: &str, root: &str, seasons: &[(&str, &[u32])]) -> LocalAnime {
    let season = |(folder, numbers): &(&str, &[u32])| LocalSeason {
        folder: folder.to_string(),
        episodes: numbers
            .iter()
            .map(|number| LocalEpisode {
                number: *number,
                lang: "vostfr".into(),
                path: format!("{root}/{name}/{folder}/{name} {folder}E{number:02}.mkv").into(),
            })
            .collect(),
    };
    LocalAnime {
        name: name.into(),
        seasons: seasons.iter().map(season).collect(),
        added: std::time::SystemTime::UNIX_EPOCH,
    }
}

/// The library tab, with these folders.
fn library(dirs: &[&str], animes: Vec<LocalAnime>, loose: &[&str]) -> App {
    let mut dirs = dirs.iter().map(PathBuf::from);
    let settings = Settings {
        download_dir: dirs.next().unwrap(),
        library_dirs: dirs.collect(),
        ..Settings::default()
    };
    let (mut app, _) = App::new(Setup {
        settings: Some(settings),
        ..Setup::default()
    });
    let loose = loose.iter().map(PathBuf::from).collect();
    app.update(Msg::Scanned(Library { animes, loose }));
    press(&mut app, "3");
    app
}

fn one_folder() -> App {
    let animes = vec![
        anime("Bleach", "/videos", &[("S1", &[1])]),
        anime("Frieren", "/videos", &[("S1", &[1, 2]), ("S2", &[1])]),
    ];
    library(
        &["/videos"],
        animes,
        &["/videos/Films/Akira.mkv", "/videos/seul.mp4"],
    )
}

fn key(app: &mut App, code: KeyCode) -> Vec<Effect> {
    app.update(Msg::Key(code.into()))
}

/// Lines of the tree, without what follows two spaces.
fn tree(app: &App) -> Vec<String> {
    let (buffer, hits, _) = drawn(app, theme(Motion::still()), 70, 30);
    let rows = (0..30).filter(|y| matches!(hits.at(40, *y), Some(Hit::Row(_))));
    let row = |y: u16| (1..70).map(|x| buffer[(x, y)].symbol()).collect::<String>();
    let name = |line: String| {
        let line = line
            .strip_prefix("▸ ")
            .or(line.strip_prefix("  "))
            .unwrap()
            .to_string();
        let end = line
            .trim_start()
            .find("  ")
            .map(|end| end + line.len() - line.trim_start().len());
        line[..end.unwrap_or(line.len())].to_string()
    };
    rows.map(row).map(name).collect()
}

#[test]
fn the_library_is_a_tree_of_folders() {
    let mut app = one_folder();
    let closed = ["+ Bleach", "+ Films", "+ Frieren", "· seul.mp4"];
    assert_eq!(tree(&app), closed);
    press(&mut app, "jj");
    key(&mut app, KeyCode::Right);
    let open = [
        "+ Bleach",
        "+ Films",
        "- Frieren",
        "├ + S1",
        "└ + S2",
        "· seul.mp4",
    ];
    assert_eq!(tree(&app), open);
    // Right again goes in, and opens the season.
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Right);
    let season = [
        "- Frieren",
        "├ - S1",
        "│ ├ · Épisode 1",
        "│ └ · Épisode 2",
        "└ + S2",
        "· seul.mp4",
    ];
    assert_eq!(tree(&app)[2..], season);
    // Left goes up to the season, closes it, goes up to the anime.
    press(&mut app, "jj");
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    assert_eq!(tree(&app), open);
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    assert_eq!(tree(&app), closed);
    assert_eq!(app.library_selected, 2);
}

#[test]
fn a_folder_with_a_single_folder_opens_both() {
    let mut app = one_folder();
    key(&mut app, KeyCode::Right);
    let first = ["- Bleach", "└ - S1", "  └ · Épisode 1", "+ Films"];
    assert_eq!(tree(&app)[..4], first);
}

#[test]
fn videos_are_played_from_the_tree() {
    let mut app = one_folder();
    key(&mut app, KeyCode::Right);
    press(&mut app, "jj");
    let file = |effects: Vec<Effect>| match &effects[..] {
        [
            Effect::Play {
                media: crate::app::Media::File(path),
                ..
            },
        ] => path.display().to_string(),
        other => panic!("{other:?}"),
    };
    let path = file(key(&mut app, KeyCode::Enter));
    assert_eq!(path, "/videos/Bleach/S1/Bleach S1E01.mkv");
    app.update(Msg::Played(Ok(())));
    // A folder opens in place, and so does what is not an anime.
    press(&mut app, "j\nj");
    assert_eq!(tree(&app)[3..5], ["- Films", "└ · Akira.mkv"]);
    let path = file(key(&mut app, KeyCode::Enter));
    assert_eq!(path, "/videos/Films/Akira.mkv");
}

#[test]
fn an_anime_opens_its_page() {
    let mut app = one_folder();
    press(&mut app, "\n");
    assert_eq!(app.detail().unwrap().title, "Bleach");
}

#[test]
fn seen_marks_and_deletion_work_in_the_tree() {
    let mut app = one_folder();
    press(&mut app, "jj");
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Right);
    // A whole season at once.
    assert_eq!(press_one(&mut app, 'v'), [Effect::SaveProgress]);
    assert_shows(
        &screen(&app, 70, 30),
        &["Frieren  2/3 vus", "S1  2/2 vus ✓", "S2  0/1 vus"],
    );
    key(&mut app, KeyCode::Right);
    press(&mut app, "jv");
    assert_eq!(tree(&app)[4..6], ["│ ├ · Épisode 1", "│ └ ✓ Épisode 2"]);
    press(&mut app, "D");
    assert!(
        matches!(&app.modal, Some(crate::app::Modal::Delete(path)) if path.ends_with("Frieren S1E01.mkv"))
    );
    press(&mut app, "n");
    // Nothing is marked by mistake on a whole folder.
    press(&mut app, "kk");
    assert!(press_one(&mut app, 'v').is_empty());
    press(&mut app, "D");
    assert!(app.modal.is_none());
}

fn press_one(app: &mut App, c: char) -> Vec<Effect> {
    key(app, KeyCode::Char(c))
}

#[test]
fn several_library_folders_are_the_first_level() {
    let animes = vec![
        anime("Bleach", "/videos", &[("S1", &[1])]),
        anime("Akira", "/disque", &[("Film", &[1])]),
    ];
    let mut app = library(
        &["/videos", "/disque", "/vide"],
        animes,
        &["/disque/x/y/z.mkv"],
    );
    let all = [
        "- /videos",
        "└ + Bleach",
        "- /disque",
        "├ + Akira",
        "└ + x",
        "- /vide",
    ];
    assert_eq!(tree(&app), all);
    key(&mut app, KeyCode::Left);
    assert_eq!(
        tree(&app),
        ["+ /videos", "- /disque", "├ + Akira", "└ + x", "- /vide"]
    );
    assert_shows(
        &screen(&app, 70, 30),
        &["/videos  1 vidéo", "/disque  2 vidéos", "/vide  vide"],
    );
}

#[test]
fn the_tree_keeps_its_place_when_folders_are_read_again() {
    let mut app = one_folder();
    press(&mut app, "jj");
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Right);
    // Another anime appears above.
    let mut animes = app.library.animes.clone();
    animes.insert(0, anime("Akira", "/videos", &[("S1", &[1])]));
    app.update(Msg::Scanned(Library {
        animes,
        loose: vec![],
    }));
    let lines = tree(&app);
    assert_eq!(
        lines,
        ["+ Akira", "+ Bleach", "- Frieren", "├ + S1", "└ + S2"]
    );
    assert_eq!(lines[app.library_selected], "├ + S1");
}

#[test]
fn folders_open_with_the_mouse() {
    let mut app = one_folder();
    let (buffer, hits, _) = drawn(&app, theme(Motion::still()), 70, 30);
    let (x, y) = find(&buffer, "+ Frieren");
    app.update(Msg::Click(hits.at(x, y).unwrap()));
    assert_eq!(tree(&app)[2..4], ["- Frieren", "├ + S1"]);
    assert_eq!((app.library_selected, app.detail().is_some()), (2, false));
}

#[test]
fn folders_without_any_video_leave_the_first_steps() {
    let app = library(&["/videos", "/vide"], vec![], &[]);
    assert_shows(
        &screen(&app, 80, 30),
        &["Un fantôme garde la place", "/vide"],
    );
}
