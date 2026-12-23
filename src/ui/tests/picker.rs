use super::*;

fn opened(names: &[&str]) -> App {
    let settings = Settings {
        download_dir: "/videos".into(),
        library_dirs: vec!["/disque/films".into()],
        ..Settings::default()
    };
    let (mut app, _) = App::new(Setup {
        settings: Some(settings),
        ..Setup::default()
    });
    press(&mut app, "3a");
    app.update(Msg::FolderListed {
        path: "/disque".into(),
        result: Ok(names.iter().map(|name| name.to_string()).collect()),
    });
    app
}

#[test]
fn the_disk_is_browsed_in_a_window() {
    let mut app = opened(&[".cache", "anime", "films"]);
    let shown = screen(&app, 80, 24);
    let expected = [
        "ajouter un dossier",
        "/disque",
        "▸ ✓ choisir ce dossier",
        "← dossier parent",
        "anime/",
        "films/  dans la bibliothèque",
        "n nouveau",
        "Échap annuler",
    ];
    #[cfg(unix)]
    assert_shows(&shown, &expected);
    assert!(!shown.contains(".cache"), "{shown}");
    press(&mut app, "nEté");
    let shown = screen(&app, 80, 24);
    assert_shows(&shown, &["Nouveau dossier : Eté█", "⏎ créer"]);
    assert_shows(
        &screen(&app, 40, 12),
        &["Nouveau dossier : Eté█", "⏎ créer"],
    );
}

#[test]
fn failures_replace_nothing_else_in_the_picker() {
    let mut app = opened(&[]);
    assert_shows(&screen(&app, 80, 24), &["Aucun dossier ici"]);
    app.update(Msg::FolderListed {
        path: "/disque".into(),
        result: Err("Accès refusé par le système".into()),
    });
    let shown = screen(&app, 40, 12);
    assert_shows(&shown, &["✗ Accès refusé par le système", "dossier parent"]);
}

#[test]
fn the_picker_fits_in_every_window() {
    let names: Vec<String> = (0..60)
        .map(|i| format!("{i} {}", "très long ".repeat(9)))
        .collect();
    let mut app = opened(&names.iter().map(String::as_str).collect::<Vec<_>>());
    for _ in 0..70 {
        app.update(Msg::Key(KeyCode::Down.into()));
    }
    for (width, height) in [(1, 1), (6, 3), (20, 5), (40, 12), (80, 24), (300, 90)] {
        screen(&app, width, height);
    }
    assert_shows(&screen(&app, 40, 12), &["▸ 59 très"]);
}
