use super::*;
use crate::app::picker::{Field, Picker};

fn picker(app: &App) -> &Picker {
    match &app.modal {
        Some(Modal::AddFolder(picker)) => picker,
        other => panic!("{other:?}"),
    }
}

/// The disk answers with these folders.
fn listed(app: &mut App, dir: &str, names: &[&str]) {
    app.update(Msg::FolderListed {
        path: dir.into(),
        result: Ok(names.iter().map(|name| name.to_string()).collect()),
    });
}

/// The picker, opened in the folder around the last one that was added.
fn opened() -> App {
    let settings = Settings {
        download_dir: "/videos".into(),
        library_dirs: vec!["/disque/films".into()],
        ..Settings::default()
    };
    let (mut app, _) = App::new(Setup {
        settings: Some(settings),
        ..Setup::default()
    });
    app.update(Msg::Scanned(Library::default()));
    let effects = keys(&mut app, "3a");
    assert_eq!(effects, [Effect::ListFolder("/disque".into())]);
    assert_eq!(picker(&app).folders, Load::Loading);
    listed(&mut app, "/disque", &[".cache", "anime", "films"]);
    app
}

#[test]
fn folders_are_browsed_then_chosen() {
    let mut app = opened();
    // This folder, the one around it, then those inside.
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(effects, [Effect::ListFolder("/disque/anime".into())]);
    listed(&mut app, "/disque/anime", &[]);
    // Once inside, Enter again chooses it.
    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(effects, [Effect::CheckFolder("/disque/anime".into())]);
    let effects = app.update(Msg::FolderChecked {
        path: "/disque/anime".into(),
        exists: true,
    });
    assert!(matches!(
        effects[..],
        [Effect::SaveSettings, Effect::Scan(_)]
    ));
    assert!(app.settings.library_dirs.contains(&"/disque/anime".into()));
    assert!(app.modal.is_none());
    assert!(notice(&app).contains("/disque/anime"));
}

#[test]
fn going_up_selects_the_folder_we_came_from() {
    let mut app = opened();
    let effects = press(&mut app, KeyCode::Left);
    assert_eq!(effects, [Effect::ListFolder("/".into())]);
    listed(&mut app, "/", &["autre", "disque", "videos"]);
    // Nothing is above: the first folder is right after "this folder".
    assert_eq!(picker(&app).selected, 2);
    let effects = press(&mut app, KeyCode::Right);
    assert_eq!(effects, [Effect::ListFolder("/disque".into())]);
    listed(&mut app, "/disque", &["anime"]);
    // An old answer does not replace the current folder.
    listed(&mut app, "/", &["autre"]);
    assert_eq!(picker(&app).folders, Load::Ready(vec!["anime".into()]));
    press(&mut app, KeyCode::Left);
    listed(&mut app, "/", &[]);
    assert!(press(&mut app, KeyCode::Left).is_empty());
}

#[test]
fn hidden_folders_are_shown_on_demand() {
    let mut app = opened();
    press(&mut app, KeyCode::End);
    assert_eq!(picker(&app).selected, 3);
    keys(&mut app, ".");
    press(&mut app, KeyCode::End);
    assert_eq!(picker(&app).selected, 4);
    keys(&mut app, ".");
    assert_eq!(picker(&app).selected, 3);
}

#[test]
fn a_folder_is_created_then_opened() {
    let mut app = opened();
    keys(&mut app, "nNouveaux animes");
    let field = picker(&app).field.clone();
    assert_eq!(field, Some((Field::Name, "Nouveaux animes".into())));
    let path = PathBuf::from("/disque/Nouveaux animes");
    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(effects, [Effect::CreateFolder(path.clone())]);
    app.update(Msg::FolderCreated {
        path: path.clone(),
        result: Err("accès refusé".into()),
    });
    assert_eq!(picker(&app).error.as_deref(), Some("accès refusé"));
    assert!(picker(&app).field.is_some());
    let effects = app.update(Msg::FolderCreated {
        path: path.clone(),
        result: Ok(()),
    });
    assert_eq!(effects, [Effect::ListFolder(path.clone())]);
    listed(&mut app, "/disque/Nouveaux animes", &[]);
    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(effects, [Effect::CheckFolder(path)]);
}

#[test]
fn a_new_folder_stays_where_it_is_shown() {
    for name in ["", "  ", "..", ".", "a/b", "../x", "/etc"] {
        let mut app = opened();
        keys(&mut app, "n");
        keys(&mut app, name);
        assert!(press(&mut app, KeyCode::Enter).is_empty(), "{name:?}");
        assert!(picker(&app).error.is_some(), "{name:?}");
    }
}

#[test]
fn a_path_can_still_be_typed() {
    let mut app = opened();
    keys(&mut app, "/Volumes/Mes animes");
    let effects = press(&mut app, KeyCode::Enter);
    assert_eq!(effects, [Effect::CheckFolder("/Volumes/Mes animes".into())]);
    app.update(Msg::FolderChecked {
        path: "/Volumes/Mes animes".into(),
        exists: false,
    });
    assert!(picker(&app).error.is_some());
    // Escape leaves the field, then the window.
    press(&mut app, KeyCode::Esc);
    assert!(picker(&app).field.is_none() && picker(&app).error.is_none());
    press(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
}

#[test]
fn a_folder_that_cannot_be_read_is_not_added() {
    let mut app = opened();
    app.update(Msg::FolderListed {
        path: "/disque".into(),
        result: Err("accès refusé".into()),
    });
    assert!(press(&mut app, KeyCode::Enter).is_empty());
    let effects = press(&mut app, KeyCode::Left);
    assert_eq!(effects, [Effect::ListFolder("/".into())]);
}
