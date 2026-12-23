//! Stopping child processes, shared by the player and the downloads.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

/// Milliseconds since the Unix epoch.
pub fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Read lines, tolerating text that is not UTF-8.
pub fn lines(reader: impl Read) -> impl Iterator<Item = String> {
    BufReader::new(reader)
        .split(b'\n')
        .map_while(Result::ok)
        .map(|line| String::from_utf8_lossy(&line).trim_end().to_string())
}

/// Read an output in the background, so the program never blocks on it, and
/// keep its first and last non-empty lines.
pub fn collect_lines(output: Option<impl Read + Send + 'static>) -> JoinHandle<Vec<String>> {
    const KEPT: usize = 100;
    thread::spawn(move || {
        let mut kept: Vec<String> = Vec::new();
        for line in output
            .into_iter()
            .flat_map(lines)
            .filter(|line| !line.is_empty())
        {
            if kept.len() == KEPT {
                kept.remove(KEPT / 2);
            }
            kept.push(line);
        }
        kept
    })
}

/// Give a program its own group, to stop it along with what it starts itself:
/// `yt-dlp` for `mpv`, `ffmpeg` for `yt-dlp`.
pub fn own_group(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    command
}

fn kill_group(child: &mut Child) {
    // The number of an ended child may already belong to another program.
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        // A program being started at this very moment escapes the first signal.
        // The child is not reaped before the end, so its number stays valid.
        for _ in 0..3 {
            let _ = kill_process_group(Pid::from_child(child), Signal::KILL);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    #[cfg(windows)]
    {
        use std::process::Stdio;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
}

/// Lets another thread stop a running child process.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<Mutex<Inner>>);

#[derive(Debug, Default)]
struct Inner {
    cancelled: bool,
    child: Option<Child>,
}

impl CancelToken {
    pub fn cancel(&self) {
        let mut inner = self.0.lock().unwrap();
        inner.cancelled = true;
        if let Some(child) = &mut inner.child {
            kill_group(child);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.lock().unwrap().cancelled
    }

    /// Take charge of a child, killed at once if already cancelled.
    pub fn attach(&self, mut child: Child) {
        let mut inner = self.0.lock().unwrap();
        if inner.cancelled {
            kill_group(&mut child);
        }
        inner.child = Some(child);
    }

    /// Exit status once the child has ended, without waiting.
    pub fn try_wait(&self) -> std::io::Result<Option<std::process::ExitStatus>> {
        let mut inner = self.0.lock().unwrap();
        match &mut inner.child {
            Some(child) => child.try_wait(),
            None => Ok(None),
        }
    }
}
