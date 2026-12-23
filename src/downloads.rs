//! Download queue and history, and the `yt-dlp` runner.

use crate::hosts::{Stream, best_stream};
use crate::process::{CancelToken, collect_lines, lines, own_group};
use crate::progress::EpisodeKey;
use crate::sources::{USER_AGENT, Video};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Status {
    Queued,
    Running,
    Done,
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transfer {
    pub received: u64,
    pub total: Option<u64>,
    /// Bytes per second.
    pub speed: Option<f64>,
    pub eta: Option<u64>,
    /// Player and quality it comes from.
    pub player: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Download {
    pub id: u64,
    /// "Naruto S1E02 VF": shown to the user, and name of the file.
    pub title: String,
    pub key: EpisodeKey,
    pub lang: String,
    #[serde(alias = "url")]
    pub video: Video,
    pub dir: PathBuf,
    pub status: Status,
    /// Interrupted by the end of the app: waits for the user's agreement.
    #[serde(default)]
    pub held: bool,
    /// Stopped by the user, until they resume it.
    #[serde(default)]
    pub paused: bool,
    /// Its program is being stopped, to go back in the queue.
    #[serde(skip)]
    stopping: bool,
    /// Player and quality of what is already on the disk.
    #[serde(default)]
    pub player: Option<String>,
    #[serde(skip)]
    pub transfer: Transfer,
    /// End of the download, in milliseconds since the Unix epoch.
    #[serde(default)]
    pub finished: Option<i64>,
    #[serde(default)]
    pub file: Option<PathBuf>,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Queue {
    pub items: Vec<Download>,
}

/// What to download; the queue fills in the rest.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub title: String,
    pub key: EpisodeKey,
    pub lang: String,
    pub video: Video,
    pub dir: PathBuf,
}

impl Queue {
    /// `false` if this episode is already waiting or running.
    pub fn add(&mut self, request: Request) -> bool {
        let same = |d: &&Download| d.key == request.key && d.lang == request.lang;
        if self.items.iter().filter(same).any(Download::is_active) {
            return false;
        }
        self.items.push(Download {
            id: self.items.iter().map(|d| d.id).max().unwrap_or(0) + 1,
            title: request.title,
            key: request.key,
            lang: request.lang,
            video: request.video,
            dir: request.dir,
            status: Status::Queued,
            held: false,
            paused: false,
            stopping: false,
            player: None,
            transfer: Transfer::default(),
            finished: None,
            file: None,
            size: None,
        });
        true
    }

    /// Mark as running the next downloads allowed by `limit`, and return them.
    pub fn start_next(&mut self, limit: usize) -> Vec<Download> {
        let free = limit.saturating_sub(self.running());
        self.items
            .iter_mut()
            .filter(|d| d.status == Status::Queued && !d.held && !d.paused)
            .take(free)
            .map(|d| {
                d.status = Status::Running;
                d.transfer = Transfer::default();
                d.clone()
            })
            .collect()
    }

    pub fn get(&self, id: u64) -> Option<&Download> {
        self.items.iter().find(|d| d.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Download> {
        self.items.iter_mut().find(|d| d.id == id)
    }

    /// Running or waiting.
    pub fn active(&self) -> usize {
        self.items.iter().filter(|d| d.is_active()).count()
    }

    pub fn running(&self) -> usize {
        self.items
            .iter()
            .filter(|d| d.status == Status::Running)
            .count()
    }

    pub fn held(&self) -> usize {
        self.items
            .iter()
            .filter(|d| d.is_active() && d.held)
            .count()
    }

    /// Running, or as soon as there is room.
    pub fn going(&self) -> usize {
        let going = |d: &&Download| d.is_active() && !d.held && !d.paused;
        self.items.iter().filter(going).count()
    }

    /// `true` if its program must be stopped.
    pub fn pause(&mut self, id: u64) -> bool {
        let Some(download) = self.get_mut(id).filter(|d| d.is_active()) else {
            return false;
        };
        download.paused = true;
        download.stopping = download.status == Status::Running;
        download.stopping
    }

    /// Let a download go on, whatever stopped it.
    pub fn resume(&mut self, id: u64) {
        if let Some(download) = self.get_mut(id) {
            download.paused = false;
            download.held = false;
        }
    }

    /// Stopped for good: a pause in progress does not matter anymore.
    pub fn abandon(&mut self, id: u64) {
        if let Some(download) = self.get_mut(id) {
            download.paused = false;
            download.stopping = false;
        }
    }

    pub fn finish(&mut self, id: u64, outcome: Outcome, now: i64) {
        let Some(download) = self.get_mut(id) else {
            return;
        };
        if std::mem::take(&mut download.stopping) && outcome == Outcome::Cancelled {
            download.status = Status::Queued;
            return;
        }
        download.finished = Some(now);
        download.held = false;
        download.paused = false;
        download.status = match outcome {
            Outcome::Done { file, size } => {
                download.file = file;
                download.size = size;
                Status::Done
            }
            Outcome::Failed(reason) => Status::Failed(reason),
            Outcome::Cancelled => Status::Cancelled,
        };
    }

    /// `false` if the same episode is already waiting or running.
    pub fn retry(&mut self, id: u64) -> bool {
        let Some(index) = self.items.iter().position(|d| d.id == id) else {
            return true;
        };
        let download = &self.items[index];
        if download.is_active() || download.status == Status::Done {
            return true;
        }
        let same = |d: &Download| d.key == download.key && d.lang == download.lang;
        if self.items.iter().any(|d| d.is_active() && same(d)) {
            return false;
        }
        let download = &mut self.items[index];
        download.status = Status::Queued;
        download.finished = None;
        true
    }

    /// Remove an ended download from the history. The video is untouched.
    pub fn remove(&mut self, id: u64) {
        self.items.retain(|d| d.id != id || d.is_active());
    }

    /// Put running downloads back in the queue, held for the next launch.
    pub fn suspend(&mut self) {
        for download in self.items.iter_mut().filter(|d| d.is_active()) {
            download.status = Status::Queued;
            download.stopping = false;
            download.held = !download.paused;
        }
    }

    pub fn release(&mut self) {
        for download in &mut self.items {
            download.held = false;
        }
    }

    /// Display order: running, waiting, paused, then the most recent history first.
    pub fn sorted(&self) -> Vec<&Download> {
        let mut list: Vec<_> = self.items.iter().collect();
        list.sort_by_key(|d| match d.status {
            _ if d.is_active() && d.paused => (2, 0),
            Status::Running => (0, 0),
            Status::Queued => (1, 0),
            _ => (3, -d.finished.unwrap_or(0)),
        });
        list
    }
}

impl Download {
    pub fn is_active(&self) -> bool {
        matches!(self.status, Status::Queued | Status::Running)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Done {
        file: Option<PathBuf>,
        size: Option<u64>,
    },
    Failed(String),
    Cancelled,
}

const PROGRESS_TAG: &str = "ANIDL ";
const FILE_TAG: &str = "ANIFILE ";

/// Find the best quality, then download it.
pub fn run(
    program: &Path,
    download: &Download,
    mut on_progress: impl FnMut(Transfer),
    cancel: &CancelToken,
) -> Outcome {
    match best_stream(program, &download.video, cancel) {
        Ok(stream) => {
            let follow = |transfer| {
                on_progress(Transfer {
                    player: Some(stream.player.clone()),
                    ..transfer
                });
            };
            fetch(program, download, &stream, follow, cancel)
        }
        Err(_) if cancel.is_cancelled() => Outcome::Cancelled,
        Err(e) => Outcome::Failed(format!("{e:#}")),
    }
}

/// Run `yt-dlp` until the end of the download.
fn fetch(
    program: &Path,
    download: &Download,
    stream: &Stream,
    mut on_progress: impl FnMut(Transfer),
    cancel: &CancelToken,
) -> Outcome {
    // `%` starts a field in yt-dlp's output template.
    let path = download.dir.join(&download.title).display().to_string();
    let output = path.replace('%', "%%") + ".%(ext)s";
    let mut command = Command::new(program);
    if let Some(referer) = &stream.referer {
        command.args(["--referer", referer]);
    }
    if !stream.page {
        command.args(["--user-agent", USER_AGENT]);
    }
    // `yt-dlp` continues what is on the disk, but it may be another video.
    if download.player.as_ref() != Some(&stream.player) {
        command.arg("--no-continue");
    }
    let child = own_group(&mut command)
        .args([
            "--newline",
            "--progress",
            "--no-playlist",
            "--progress-template",
        ])
        .arg(format!(
            "download:{PROGRESS_TAG}%(progress.downloaded_bytes)s \
             %(progress.total_bytes,progress.total_bytes_estimate)s \
             %(progress.speed)s %(progress.eta)s"
        ))
        .arg("--print")
        .arg(format!("after_move:{FILE_TAG}%(filepath)s"))
        .arg("-o")
        .arg(output)
        .arg("--")
        .arg(&stream.url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            return Outcome::Failed(format!(
                "yt-dlp ne peut pas être lancé : {e} (vérifie avec « ani-dl doctor »)"
            ));
        }
    };
    let stdout = child.stdout.take();
    let stderr = collect_lines(child.stderr.take());
    cancel.attach(child);

    let mut file = None;
    for line in stdout.into_iter().flat_map(lines) {
        if let Some(transfer) = line.strip_prefix(PROGRESS_TAG).and_then(parse_transfer) {
            on_progress(transfer);
        } else if let Some(path) = line.strip_prefix(FILE_TAG) {
            file = Some(PathBuf::from(path));
        }
    }
    let status = loop {
        match cancel.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => return Outcome::Failed(e.to_string()),
        }
    };

    if status.success() {
        let size = file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .map(|m| m.len());
        return Outcome::Done { file, size };
    }
    if cancel.is_cancelled() {
        return Outcome::Cancelled;
    }
    let lines = stderr.join().unwrap_or_default();
    let error = lines
        .iter()
        .rev()
        .find_map(|line| line.strip_prefix("ERROR: "));
    Outcome::Failed(match (error, lines.first()) {
        (Some(error), _) => error.into(),
        (None, Some(line)) => format!("yt-dlp : {line} (vérifie avec « ani-dl doctor »)"),
        (None, None) => format!("yt-dlp s'est arrêté ({status}, vérifie avec « ani-dl doctor »)"),
    })
}

/// "received total speed eta", where unknown values are `NA`.
fn parse_transfer(line: &str) -> Option<Transfer> {
    let mut values = line.split(' ').map(|value| value.parse::<f64>().ok());
    Some(Transfer {
        received: values.next()?? as u64,
        total: values.next()?.map(|v| v as u64),
        speed: values.next()?,
        eta: values.next()?.map(|v| v as u64),
        player: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(number: u32) -> Request {
        Request {
            title: format!("100% Naruto S1E{number:02}"),
            key: EpisodeKey {
                anime: "naruto".into(),
                season: "saison1".into(),
                number,
            },
            lang: "vostfr".into(),
            video: Video {
                players: vec!["https://video.sibnet.ru/x".into()],
                links: vec![],
                page: None,
            },
            dir: "/videos/100% Naruto/S1".into(),
        }
    }

    fn queue(count: u32) -> Queue {
        let mut queue = Queue::default();
        for n in 1..=count {
            assert!(queue.add(request(n)));
        }
        queue
    }

    #[test]
    fn at_most_limit_downloads_run() {
        let mut q = queue(5);
        assert_eq!(q.start_next(3).len(), 3);
        assert_eq!(q.start_next(3).len(), 0);
        let first = q.items[0].id;
        q.finish(first, Outcome::Failed("x".into()), 1);
        assert_eq!(q.start_next(3).len(), 1);
        assert_eq!((q.running(), q.active()), (3, 4));
    }

    #[test]
    fn an_episode_is_queued_once_per_language() {
        let mut q = queue(1);
        assert!(!q.add(request(1)));
        assert!(q.add(Request {
            lang: "vf".into(),
            ..request(1)
        }));
        let id = q.items[0].id;
        q.finish(id, Outcome::Cancelled, 1);
        assert!(q.add(request(1)));
    }

    #[test]
    fn interrupted_downloads_wait_for_the_user() {
        let mut q = queue(2);
        q.start_next(1);
        q.suspend();
        let mut q: Queue = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        assert_eq!(q.active(), 2);
        assert!(q.start_next(3).is_empty());
        q.release();
        assert_eq!(q.start_next(3).len(), 2);
    }

    #[test]
    fn ids_stay_unique_after_removals() {
        let mut q = queue(2);
        let (a, b) = (q.items[0].id, q.items[1].id);
        q.remove(a);
        assert_eq!(q.items.len(), 2, "an active download cannot be removed");
        q.finish(a, Outcome::Cancelled, 1);
        q.remove(a);
        q.add(request(3));
        assert_eq!(q.items.len(), 2);
        assert_ne!(q.items[1].id, b);
    }

    #[test]
    fn a_queue_saved_by_an_older_version_is_still_read() {
        let mut text = serde_json::to_value(queue(1)).unwrap();
        let item = text[0].as_object_mut().unwrap();
        item.remove("video");
        item.insert("url".into(), "https://video.sibnet.ru/x".into());
        let read: Queue = serde_json::from_value(text).unwrap();
        assert_eq!(read, queue(1));
    }

    #[test]
    fn a_failed_download_can_be_retried() {
        let mut q = queue(1);
        let id = q.start_next(1)[0].id;
        q.finish(id, Outcome::Failed("coupure".into()), 1);
        q.retry(id);
        assert_eq!(q.items[0].status, Status::Queued);
        assert_eq!(q.items[0].finished, None);
        assert_eq!(q.start_next(1).len(), 1);
    }

    #[test]
    fn running_comes_first_and_history_is_most_recent_first() {
        let mut q = queue(4);
        let ids: Vec<_> = q.items.iter().map(|d| d.id).collect();
        q.finish(ids[0], Outcome::Cancelled, 10);
        q.finish(ids[1], Outcome::Cancelled, 20);
        q.get_mut(ids[3]).unwrap().status = Status::Running;
        let order: Vec<_> = q.sorted().iter().map(|d| d.id).collect();
        assert_eq!(order, [ids[3], ids[2], ids[1], ids[0]]);
    }

    #[cfg(unix)]
    mod with_fake_ytdlp {
        use super::*;
        use crate::test_dir::TestDir;
        use std::time::{Duration, Instant};

        fn item(dir: &TestDir) -> Download {
            let mut q = Queue::default();
            q.add(Request {
                dir: dir.path().join("100% Naruto/S1"),
                ..request(1)
            });
            q.items.remove(0)
        }

        /// Already chosen: nothing to ask to a host.
        fn stream() -> Stream {
            Stream {
                url: "https://sendvid.com/x.mp4".into(),
                referer: Some("https://sendvid.com/".into()),
                height: Some(720),
                page: false,
                player: "sendvid.com 720".into(),
            }
        }

        #[test]
        fn a_player_is_chosen_before_the_download() {
            let dir = TestDir::new();
            let program = dir.script(
                "yt-dlp",
                r#"case "$*" in
*"--print height -- https://video.sibnet.ru/x") echo 720 ;;
*"-- https://video.sibnet.ru/x") printf 1 > "$(dirname "$0")/v"; echo "ANIFILE $(dirname "$0")/v" ;;
*) exit 1 ;;
esac"#,
            );
            let outcome = run(&program, &item(&dir), |_| {}, &CancelToken::default());
            assert!(
                matches!(outcome, Outcome::Done { size: Some(1), .. }),
                "{outcome:?}"
            );
        }

        #[test]
        fn progress_and_final_file_are_reported() {
            let dir = TestDir::new();
            let program = dir.script(
                "yt-dlp",
                r#"printf '%s\n' "$@" > "$(dirname "$0")/args"
echo '[info] bla'
echo 'ANIDL 512 1024 2048.5 3'
echo 'ANIDL 1024 NA NA NA'
printf 12345 > "$(dirname "$0")/out.mp4"
echo "ANIFILE $(dirname "$0")/out.mp4""#,
            );
            let mut seen = Vec::new();
            let outcome = fetch(
                &program,
                &item(&dir),
                &stream(),
                |t| seen.push(t),
                &CancelToken::default(),
            );
            assert_eq!(
                seen,
                [
                    Transfer {
                        received: 512,
                        total: Some(1024),
                        speed: Some(2048.5),
                        eta: Some(3),
                        ..Default::default()
                    },
                    Transfer {
                        received: 1024,
                        ..Default::default()
                    },
                ]
            );
            let file = dir.path().join("out.mp4");
            assert_eq!(
                outcome,
                Outcome::Done {
                    file: Some(file),
                    size: Some(5)
                }
            );

            let args = std::fs::read_to_string(dir.path().join("args")).unwrap();
            assert!(
                args.contains("/100%% Naruto/S1/100%% Naruto S1E01.%(ext)s"),
                "{args}"
            );
            assert!(args.ends_with("--\nhttps://sendvid.com/x.mp4\n"), "{args}");
            assert!(args.contains("--referer\nhttps://sendvid.com/\n"), "{args}");
        }

        /// The end of a video never follows the start of another one.
        #[test]
        fn a_download_only_continues_with_the_same_player() {
            let dir = TestDir::new();
            let program = dir.script("yt-dlp", r#"printf '%s\n' "$@" > "$(dirname "$0")/args""#);
            let mut item = item(&dir);
            for (last, restarts) in [
                (None, true),
                (Some("sendvid.com 720"), false),
                (Some("sibnet.ru 720"), true),
            ] {
                item.player = last.map(str::to_string);
                fetch(&program, &item, &stream(), |_| {}, &CancelToken::default());
                let args = std::fs::read_to_string(dir.path().join("args")).unwrap();
                assert_eq!(args.contains("--no-continue"), restarts, "{last:?}");
            }
        }

        #[test]
        fn the_reason_of_a_failure_is_kept() {
            let dir = TestDir::new();
            let program = dir.script(
                "yt-dlp",
                "echo 'WARNING: rien' >&2; echo 'ERROR: [sendvid] x: Video introuvable' >&2; echo fin >&2; exit 1",
            );
            let outcome = fetch(
                &program,
                &item(&dir),
                &stream(),
                |_| {},
                &CancelToken::default(),
            );
            assert_eq!(
                outcome,
                Outcome::Failed("[sendvid] x: Video introuvable".into())
            );
        }

        #[test]
        fn a_missing_program_points_to_doctor() {
            let dir = TestDir::new();
            let outcome = run(
                Path::new("/nulle/part"),
                &item(&dir),
                |_| {},
                &CancelToken::default(),
            );
            assert!(matches!(outcome, Outcome::Failed(m) if m.contains("ani-dl doctor")));
        }

        #[test]
        fn a_silent_failure_points_to_doctor() {
            let dir = TestDir::new();
            let program = dir.script("yt-dlp", "exit 1");
            let outcome = fetch(
                &program,
                &item(&dir),
                &stream(),
                |_| {},
                &CancelToken::default(),
            );
            assert!(matches!(outcome, Outcome::Failed(m) if m.contains("ani-dl doctor")));
        }

        #[test]
        fn cancelling_also_stops_what_the_program_started() {
            let dir = TestDir::new();
            // Not the last command: the shell starts it as a child.
            let program = dir.script("yt-dlp", "echo 'ANIDL 1 2 3 4'; sleep 6; echo fin");
            let cancel = CancelToken::default();
            let start = Instant::now();
            let outcome = fetch(
                &program,
                &item(&dir),
                &stream(),
                |_| cancel.cancel(),
                &cancel,
            );
            assert_eq!(outcome, Outcome::Cancelled);
            assert!(start.elapsed() < Duration::from_secs(3));
        }

        #[test]
        fn cancelling_stops_the_program_quickly() {
            let dir = TestDir::new();
            let program = dir.script("yt-dlp", "echo 'ANIDL 1 2 3 4'; exec sleep 30");
            let cancel = CancelToken::default();
            let start = Instant::now();
            let outcome = fetch(
                &program,
                &item(&dir),
                &stream(),
                |_| cancel.cancel(),
                &cancel,
            );
            assert_eq!(outcome, Outcome::Cancelled);
            assert!(start.elapsed() < Duration::from_secs(5));
        }
    }
}
