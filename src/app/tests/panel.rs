use super::*;
use crate::app::{Choice, Panel};

/// Open the settings on this line.
fn on(app: &mut App, choice: Choice) {
    press(app, KeyCode::Char(','));
    let index = app.options().iter().position(|o| *o == choice).unwrap();
    for _ in 0..index {
        press(app, KeyCode::Down);
    }
    assert_eq!(panel(app).selected, index);
}

fn panel(app: &App) -> &Panel {
    match &app.modal {
        Some(Modal::Settings(panel)) => panel,
        other => panic!("{other:?}"),
    }
}

fn retype(app: &mut App, text: &str) -> Effects {
    app.update(Msg::Key(KeyEvent::new(
        KeyCode::Char('u'),
        KeyModifiers::CONTROL,
    )));
    keys(app, text);
    press(app, KeyCode::Enter)
}

#[test]
fn a_change_is_applied_and_saved_at_once() {
    let mut app = app();
    on(&mut app, Choice::Language);
    assert_eq!(press(&mut app, KeyCode::Right), [Effect::SaveSettings]);
    assert_eq!(app.settings.language, "vf");
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Left);
    assert_eq!(app.settings.language, "va");
    press(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
}

#[test]
fn every_choice_comes_back_after_a_full_turn() {
    for (choice, turn) in [
        (Choice::Icons, 3),
        (Choice::Animations, 2),
        (Choice::Images, 3),
        (Choice::Mouse, 2),
        (Choice::Language, 3),
        (Choice::Country, 5),
        (Choice::Parallel, 6),
    ] {
        for key in [KeyCode::Right, KeyCode::Left] {
            let mut app = app();
            on(&mut app, choice);
            let before = app.settings.clone();
            for step in 0..turn {
                assert!(step == 0 || app.settings != before, "{choice:?}");
                let effects = press(&mut app, key);
                assert!(effects.contains(&Effect::SaveSettings), "{choice:?}");
            }
            assert_eq!(app.settings, before, "{choice:?}");
        }
    }
}

#[test]
fn the_terminal_follows_the_mouse_and_image_settings() {
    let mut app = app();
    on(&mut app, Choice::Mouse);
    assert!(press(&mut app, KeyCode::Enter).contains(&Effect::UseMouse(false)));
    press(&mut app, KeyCode::Esc);
    on(&mut app, Choice::Images);
    let effects = press(&mut app, KeyCode::Enter);
    assert!(effects.contains(&Effect::UseImages("blocs".into())));
}

#[test]
fn a_new_download_folder_keeps_the_old_videos_in_the_library() {
    let mut app = app();
    app.update(library(vec![local("Naruto", "S1", &[(1, "vostfr")])]));
    on(&mut app, Choice::Downloads);
    press(&mut app, KeyCode::Enter);
    let effects = retype(&mut app, "/ailleurs");
    let dirs: Vec<PathBuf> = vec!["/ailleurs".into(), "/videos".into()];
    assert_eq!(effects, [Effect::SaveSettings, Effect::Scan(dirs)]);
    assert_eq!(app.settings.download_dir, PathBuf::from("/ailleurs"));
    assert!(panel(&app).input.is_none());
}

#[test]
fn an_empty_old_folder_is_forgotten() {
    let mut app = app();
    on(&mut app, Choice::Downloads);
    press(&mut app, KeyCode::Enter);
    retype(&mut app, "/ailleurs");
    assert!(app.settings.library_dirs.is_empty());
}

#[test]
fn an_empty_folder_name_is_refused_and_escape_changes_nothing() {
    let mut app = app();
    on(&mut app, Choice::Downloads);
    press(&mut app, KeyCode::Enter);
    assert_eq!(retype(&mut app, "  "), []);
    assert!(panel(&app).error.is_some());
    assert!(panel(&app).input.is_some());
    press(&mut app, KeyCode::Esc);
    assert!(panel(&app).input.is_none());
    assert_eq!(app.settings.download_dir, PathBuf::from("/videos"));
}

#[test]
fn a_folder_is_added_then_removed_without_leaving_the_settings() {
    let mut app = app();
    on(&mut app, Choice::AddFolder);
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.modal, Some(Modal::AddFolder(_))));
    keys(&mut app, "/films");
    press(&mut app, KeyCode::Enter);
    app.update(Msg::FolderChecked {
        path: "/films".into(),
        exists: true,
    });
    // The new folder took the place of "ajouter".
    let selected = panel(&app).selected;
    assert_eq!(app.options()[selected], Choice::Folder(0));
    let effects = press(&mut app, KeyCode::Char('x'));
    assert_eq!(
        effects,
        [Effect::SaveSettings, Effect::Scan(vec!["/videos".into()])]
    );
    assert!(app.settings.library_dirs.is_empty());
}

#[test]
fn giving_up_the_key_returns_to_the_settings() {
    let mut app = app();
    on(&mut app, Choice::Key);
    let selected = panel(&app).selected;
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.modal, Some(Modal::Key { .. })));
    press(&mut app, KeyCode::Esc);
    assert_eq!(panel(&app).selected, selected);
    press(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
}

#[test]
fn the_first_steps_are_ticked_one_by_one() {
    let mut app = app();
    let done = |app: &App| app.quests().map(|quest| quest.2);
    assert_eq!(done(&app), [false; 4]);
    // Written by the first launch, not chosen.
    let (mut fresh, _) = App::new(Setup::default());
    press(&mut fresh, KeyCode::Char('o'));
    assert!(!done(&fresh)[3]);
    on(&mut app, Choice::Language);
    press(&mut app, KeyCode::Right);
    assert_eq!(done(&app), [false, false, false, true]);
    app.update(library(vec![local("Naruto", "S1", &[(1, "vostfr")])]));
    assert_eq!(done(&app), [false, true, false, true]);
}

#[test]
fn a_folder_is_removed_from_the_library_tab() {
    let mut app = app();
    press(&mut app, KeyCode::Char('3'));
    assert_eq!(app.tab, Tab::Library);

    // No extra folder yet: informs instead of opening an empty modal.
    assert_eq!(press(&mut app, KeyCode::Char('x')), []);
    assert!(app.modal.is_none());
    assert!(!app.journal.toasts.is_empty());

    app.settings.library_dirs = vec!["/films".into(), "/series".into()];
    press(&mut app, KeyCode::Char('x'));
    assert!(matches!(
        app.modal,
        Some(Modal::RemoveFolder { selected: 0 })
    ));

    // Escape leaves folders untouched.
    press(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    assert_eq!(app.settings.library_dirs.len(), 2);

    // Selecting the second folder and confirming removes only that one.
    press(&mut app, KeyCode::Char('x'));
    press(&mut app, KeyCode::Down);
    assert!(matches!(
        app.modal,
        Some(Modal::RemoveFolder { selected: 1 })
    ));
    let effects = press(&mut app, KeyCode::Enter);
    assert!(app.modal.is_none());
    assert_eq!(app.settings.library_dirs, [PathBuf::from("/films")]);
    assert_eq!(
        effects,
        [
            Effect::SaveSettings,
            Effect::Scan(vec!["/videos".into(), "/films".into()])
        ]
    );
}

#[test]
fn a_folder_is_removed_from_settings_with_backspace() {
    let mut app = app();
    app.settings.library_dirs = vec!["/films".into()];
    on(&mut app, Choice::Folder(0));
    let effects = press(&mut app, KeyCode::Backspace);
    assert_eq!(
        effects,
        [Effect::SaveSettings, Effect::Scan(vec!["/videos".into()])]
    );
    assert!(app.settings.library_dirs.is_empty());
}
