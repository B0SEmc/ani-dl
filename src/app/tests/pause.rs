use super::*;

/// Downloads 1 and 2 are running, 3 is waiting.
fn downloading() -> App {
    let mut app = app();
    app.settings.parallel_downloads = 2;
    open_episodes(&mut app, 3);
    keys(&mut app, "at4");
    assert_eq!((app.queue.running(), app.queue.active()), (2, 3));
    app
}

fn started(effects: &[Effect]) -> Vec<u64> {
    let id = |effect: &Effect| match effect {
        Effect::Download(download) => Some(download.id),
        _ => None,
    };
    effects.iter().filter_map(id).collect()
}

fn ended(app: &mut App, id: u64) -> Effects {
    app.update(Msg::DownloadEnded {
        id,
        outcome: Outcome::Cancelled,
    })
}

#[test]
fn a_running_download_is_paused_then_resumed() {
    let mut app = downloading();
    assert_eq!(app.download_selected, None);
    let effects = keys(&mut app, "p");
    assert_eq!(effects, [Effect::CancelDownload(1), Effect::SaveDownloads]);
    // Its place is for the next one, once it has really stopped.
    assert_eq!(started(&ended(&mut app, 1)), [3]);
    let first = app.queue.get(1).unwrap();
    assert!(first.paused && first.status == Status::Queued);
    // The selection stayed on it: the same key resumes it, when there is room.
    let effects = keys(&mut app, "p");
    assert!(!app.queue.get(1).unwrap().paused && started(&effects).is_empty());
    let done = Outcome::Done {
        file: None,
        size: None,
    };
    let effects = app.update(Msg::DownloadEnded {
        id: 2,
        outcome: done,
    });
    assert_eq!(started(&effects), [1]);
}

#[test]
fn a_waiting_download_can_be_paused_too() {
    let mut app = downloading();
    app.download_selected = Some(3);
    assert_eq!(keys(&mut app, "p"), [Effect::SaveDownloads]);
    ended(&mut app, 1);
    assert_eq!(app.queue.running(), 1);
    assert_eq!(started(&keys(&mut app, "r")), [3]);
}

#[test]
fn changing_your_mind_while_it_stops_loses_nothing() {
    let mut app = downloading();
    keys(&mut app, "p");
    // Not stopped yet.
    assert!(started(&keys(&mut app, "p")).is_empty());
    let effects = ended(&mut app, 1);
    assert_eq!(started(&effects), [1]);
    // Cancelled for good, even while it is being paused.
    keys(&mut app, "p");
    assert_eq!(keys(&mut app, "x"), [Effect::CancelDownload(1)]);
    ended(&mut app, 1);
    assert_eq!(app.queue.get(1).unwrap().status, Status::Cancelled);
}

#[test]
fn a_paused_download_can_be_cancelled_and_an_ended_one_not_paused() {
    let mut app = downloading();
    keys(&mut app, "p");
    ended(&mut app, 1);
    keys(&mut app, "x");
    let first = app.queue.get(1).unwrap();
    assert!(first.status == Status::Cancelled && !first.paused);
    assert!(keys(&mut app, "p").is_empty());
    assert_eq!(app.queue.get(1).unwrap().status, Status::Cancelled);
}

#[test]
fn what_was_paused_stays_paused_at_the_next_launch() {
    let mut first = downloading();
    keys(&mut first, "p");
    // The end of the app does not wait for it to stop.
    let mut app = app_with(Setup {
        queue: first.queue.clone(),
        ..Setup::default()
    });
    assert_eq!(app.modal, Some(Modal::ResumeDownloads));
    assert_eq!(app.queue.held(), 2);
    let effects = keys(&mut app, "o");
    assert_eq!(started(&effects), [2, 3]);
    // They are shown at once.
    assert_eq!(app.tab, Tab::Downloads);
    assert!(app.queue.get(1).unwrap().paused);

    // Nothing to ask when everything is paused, neither at the end.
    let mut queue = first.queue.clone();
    queue.items.iter_mut().for_each(|d| d.paused = true);
    let mut app = app_with(Setup {
        queue,
        ..Setup::default()
    });
    assert_eq!(app.modal, None);
    assert!(keys(&mut app, "q").contains(&Effect::Quit));
}

#[test]
fn one_interrupted_download_can_be_resumed_alone() {
    let first = downloading();
    let mut app = app_with(Setup {
        queue: first.queue.clone(),
        ..Setup::default()
    });
    keys(&mut app, "n4");
    app.download_selected = Some(2);
    assert_eq!(started(&keys(&mut app, "p")), [2]);
    assert_eq!(app.queue.held(), 2);
}
