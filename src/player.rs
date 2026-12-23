//! Playing a video with `mpv`, and following the position.

use crate::hosts::Stream;
use crate::process::{CancelToken, collect_lines, own_group};
use crate::sources::USER_AGENT;
use anyhow::{Context, Result, bail};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

const POSITION_SCRIPT: &str = include_str!("position.lua");
const POLL: Duration = Duration::from_millis(250);

/// What `mpv` needs to open a video.
#[derive(Debug, Default)]
pub struct Target {
    address: String,
    options: Vec<String>,
}

impl Target {
    pub fn file(path: &Path) -> Self {
        Self {
            address: path.display().to_string(),
            options: vec![],
        }
    }

    /// `title`: shown by the window, instead of the address.
    pub fn stream(stream: &Stream, title: &str) -> Self {
        let mut options = vec![format!("--force-media-title={title}")];
        if let Some(referer) = &stream.referer {
            options.push(format!("--referrer={referer}"));
        }
        let address = match stream.page {
            true => format!("ytdl://{}", stream.url),
            false => {
                options.push(format!("--user-agent={USER_AGENT}"));
                stream.url.clone()
            }
        };
        Self { address, options }
    }
}

/// Play a video until the end. `on_position` receives the
/// position and the duration, in seconds.
pub fn play(
    program: &Path,
    target: &Target,
    start: f64,
    mut on_position: impl FnMut(f64, f64),
    cancel: &CancelToken,
) -> Result<()> {
    // Private folder: mpv runs the script we put there.
    let work = tempfile::tempdir().context("Dossier temporaire indisponible")?;
    let script = work.path().join("position.lua");
    let position_file = work.path().join("position");
    fs::write(&script, POSITION_SCRIPT).context("Dossier temporaire indisponible")?;

    let mut child = own_group(&mut Command::new(program))
        .arg(format!("--script={}", script.display()))
        .arg(format!("--start={start}"))
        .args(&target.options)
        .args([
            "--force-window=immediate",
            "--input-terminal=no",
            "--msg-level=all=error",
            "--",
        ])
        .arg(&target.address)
        .env("ANIDL_POSITION_FILE", &position_file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("mpv ne peut pas être lancé (vérifie avec « ani-dl doctor »)")?;
    let stdout = collect_lines(child.stdout.take());
    let stderr = collect_lines(child.stderr.take());
    cancel.attach(child);

    let mut last = None;
    let mut report = || {
        let position = fs::read_to_string(&position_file)
            .ok()
            .and_then(|text| parse_position(&text));
        if let Some((position, duration)) = position
            && last != Some((position, duration))
        {
            last = Some((position, duration));
            on_position(position, duration);
        }
        last.is_some()
    };
    let status = loop {
        if let Some(status) = cancel.try_wait()? {
            break status;
        }
        report();
        thread::sleep(POLL);
    };
    let started = report();
    if started || status.success() || cancel.is_cancelled() {
        return Ok(());
    }

    let mut lines = stderr.join().unwrap_or_default();
    lines.extend(stdout.join().unwrap_or_default());
    let reason = lines
        .iter()
        .find(|line| line.contains("ERROR"))
        .or(lines.first())
        .cloned()
        .unwrap_or_else(|| status.to_string());
    // Killed by the system, or not runnable (negative on Windows): the player
    // itself is broken.
    if status.code().is_none_or(|code| !(0..126).contains(&code)) {
        bail!("mpv n'a pas pu démarrer : {reason} (vérifie avec « ani-dl doctor »)");
    }
    bail!("Lecture impossible : {reason}");
}

/// A line still being written has no line break yet: ignore it.
fn parse_position(text: &str) -> Option<(f64, f64)> {
    let (position, duration) = text.strip_suffix('\n')?.split_once(' ')?;
    Some((position.parse().ok()?, duration.parse().ok()?))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    const WRITE: &str = r#"out="$ANIDL_POSITION_FILE"
printf '%s\n' "$@" > "$(dirname "$0")/args"
"#;

    #[test]
    fn the_last_position_is_reported() {
        let dir = TestDir::new();
        let program = dir.script("mpv", &format!("{WRITE}echo '61.5 1420.0' > \"$out\""));
        let mut seen = Vec::new();
        play(
            &program,
            &Target::file(Path::new("/v/a.mkv")),
            12.0,
            |p, d| seen.push((p, d)),
            &CancelToken::default(),
        )
        .unwrap();
        assert_eq!(seen, [(61.5, 1420.0)]);
        let args = std::fs::read_to_string(dir.path().join("args")).unwrap();
        assert!(args.contains("--start=12\n"), "{args}");
        assert!(args.ends_with("--\n/v/a.mkv\n"), "{args}");
    }

    #[test]
    fn a_stream_is_opened_like_its_host_wants() {
        let mut stream = Stream {
            url: "https://a/x.m3u8".into(),
            referer: Some("https://a/".into()),
            height: None,
            page: false,
            player: String::new(),
        };
        let target = Target::stream(&stream, "Naruto S1E01");
        assert_eq!(target.address, "https://a/x.m3u8");
        assert_eq!(
            target.options,
            [
                "--force-media-title=Naruto S1E01",
                "--referrer=https://a/",
                "--user-agent=ani-dl"
            ]
        );
        (stream.page, stream.referer) = (true, None);
        let target = Target::stream(&stream, "N");
        assert_eq!(target.address, "ytdl://https://a/x.m3u8");
        assert_eq!(target.options, ["--force-media-title=N"]);
    }

    #[test]
    fn a_missing_player_points_to_doctor() {
        let err = play(
            Path::new("/nulle/part"),
            &Target::default(),
            0.0,
            |_, _| {},
            &CancelToken::default(),
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("ani-dl doctor"), "{err:#}");
    }

    #[test]
    fn a_player_that_cannot_start_points_to_doctor() {
        let dir = TestDir::new();
        let program = dir.script(
            "mpv",
            "echo 'dyld: Library not loaded: x' >&2; kill -ABRT $$",
        );
        let err = play(
            &program,
            &Target::default(),
            0.0,
            |_, _| {},
            &CancelToken::default(),
        )
        .unwrap_err();
        let message = format!("{err:#}");
        assert!(
            message.contains("ani-dl doctor") && message.contains("Library not loaded"),
            "{message}"
        );
    }

    #[test]
    fn an_unreadable_video_gives_the_reason() {
        let dir = TestDir::new();
        let program = dir.script("mpv", "echo '[ytdl_hook] ERROR: introuvable'; exit 2");
        let err = play(
            &program,
            &Target::default(),
            0.0,
            |_, _| {},
            &CancelToken::default(),
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("introuvable"), "{err:#}");
    }

    #[test]
    fn quitting_after_a_position_is_not_an_error() {
        let dir = TestDir::new();
        let program = dir.script("mpv", &format!("{WRITE}echo '5 10' > \"$out\"; exit 4"));
        play(
            &program,
            &Target::default(),
            0.0,
            |_, _| {},
            &CancelToken::default(),
        )
        .unwrap();
    }
}
