//! What has been watched, and where to resume.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// An episode, whatever its language or file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EpisodeKey {
    pub anime: String,
    pub season: String,
    pub number: u32,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Entry {
    pub position: f64,
    pub duration: f64,
    pub seen: bool,
    /// Milliseconds since the Unix epoch.
    pub updated: i64,
    /// Name of the anime on the source, to find a streamed episode again.
    #[serde(default)]
    pub name: String,
    /// Shown when no file gives a better one.
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    New,
    Started,
    Seen,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<(EpisodeKey, Entry)>", into = "Vec<(EpisodeKey, Entry)>")]
pub struct Progress(HashMap<EpisodeKey, Entry>);

impl From<Vec<(EpisodeKey, Entry)>> for Progress {
    fn from(list: Vec<(EpisodeKey, Entry)>) -> Self {
        Self(list.into_iter().collect())
    }
}

impl From<Progress> for Vec<(EpisodeKey, Entry)> {
    fn from(progress: Progress) -> Self {
        let mut list: Vec<_> = progress.0.into_iter().collect();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list
    }
}

const SEEN_RATIO: f64 = 0.9;
const REWIND_SECONDS: f64 = 5.0;

impl Entry {
    fn finished(&self) -> bool {
        self.duration > 0.0 && self.position >= self.duration * SEEN_RATIO
    }
}

impl Progress {
    pub fn record(&mut self, key: &EpisodeKey, position: f64, duration: f64, now: i64) {
        let entry = self.0.entry(key.clone()).or_default();
        entry.position = position;
        entry.duration = duration;
        entry.updated = now;
        entry.seen |= entry.finished();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn describe(&mut self, key: &EpisodeKey, name: &str, title: &str) {
        if let Some(entry) = self.0.get_mut(key) {
            entry.name = name.into();
            entry.title = title.into();
        }
    }

    /// Episodes to finish, the most recent first.
    pub fn started(&self) -> Vec<(&EpisodeKey, &Entry)> {
        let started = |entry: &Entry| !entry.seen && entry.position > 0.0;
        let mut list: Vec<_> = self.0.iter().filter(|(_, e)| started(e)).collect();
        list.sort_by_key(|(key, entry)| (std::cmp::Reverse(entry.updated), *key));
        list
    }

    /// Watched part, from 0 to 1.
    pub fn ratio(&self, key: &EpisodeKey) -> f64 {
        match self.0.get(key) {
            Some(e) if e.duration > 0.0 => (e.position / e.duration).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }

    pub fn toggle_seen(&mut self, key: &EpisodeKey, now: i64) {
        let entry = self.0.entry(key.clone()).or_default();
        entry.seen = !entry.seen;
        entry.updated = now;
        if !entry.seen {
            entry.position = 0.0;
        }
    }

    pub fn state(&self, key: &EpisodeKey) -> State {
        match self.0.get(key) {
            Some(entry) if entry.seen => State::Seen,
            Some(entry) if entry.position > 0.0 => State::Started,
            _ => State::New,
        }
    }

    /// Where to start playing, in seconds.
    pub fn resume_at(&self, key: &EpisodeKey) -> f64 {
        match self.0.get(key) {
            Some(entry) if !entry.finished() => (entry.position - REWIND_SECONDS).max(0.0),
            _ => 0.0,
        }
    }

    /// Move the positions whose anime or season has a new identity. `true` if
    /// there were some.
    pub fn rename(&mut self, new_ids: impl Fn(&str, &str) -> Option<(String, String)>) -> bool {
        let (mut moved, mut kept) = (Vec::new(), HashMap::new());
        for (key, entry) in std::mem::take(&mut self.0) {
            match new_ids(&key.anime, &key.season) {
                Some((anime, season)) => {
                    let number = key.number;
                    let key = EpisodeKey {
                        anime,
                        season,
                        number,
                    };
                    moved.push((key, entry));
                }
                None => {
                    kept.insert(key, entry);
                }
            }
        }
        self.0 = kept;
        let changed = !moved.is_empty();
        for (key, entry) in moved {
            self.keep_latest(key, entry);
        }
        changed
    }

    /// Keep the most recent entry for each episode.
    pub fn merge(&mut self, other: Progress) {
        for (key, entry) in other.0 {
            self.keep_latest(key, entry);
        }
    }

    fn keep_latest(&mut self, key: EpisodeKey, entry: Entry) {
        match self.0.get(&key) {
            Some(mine) if mine.updated >= entry.updated => {}
            _ => {
                self.0.insert(key, entry);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(number: u32) -> EpisodeKey {
        EpisodeKey {
            anime: "naruto".into(),
            season: "saison1".into(),
            number,
        }
    }

    #[test]
    fn an_episode_is_seen_at_90_percent() {
        let mut p = Progress::default();
        assert_eq!(p.state(&key(1)), State::New);
        p.record(&key(1), 890.0, 1000.0, 1);
        assert_eq!(p.state(&key(1)), State::Started);
        p.record(&key(1), 900.0, 1000.0, 2);
        assert_eq!(p.state(&key(1)), State::Seen);
    }

    #[test]
    fn playback_resumes_five_seconds_earlier() {
        let mut p = Progress::default();
        assert_eq!(p.resume_at(&key(1)), 0.0);
        p.record(&key(1), 100.0, 1000.0, 1);
        assert_eq!(p.resume_at(&key(1)), 95.0);
        p.record(&key(1), 3.0, 1000.0, 2);
        assert_eq!(p.resume_at(&key(1)), 0.0);
        p.record(&key(1), 950.0, 1000.0, 3);
        assert_eq!(p.resume_at(&key(1)), 0.0);
    }

    #[test]
    fn rewatching_a_seen_episode_keeps_it_seen() {
        let mut p = Progress::default();
        p.record(&key(1), 950.0, 1000.0, 1);
        p.record(&key(1), 100.0, 1000.0, 2);
        assert_eq!(p.state(&key(1)), State::Seen);
        assert_eq!(p.resume_at(&key(1)), 95.0);
    }

    #[test]
    fn unknown_duration_is_never_seen() {
        let mut p = Progress::default();
        p.record(&key(1), 100.0, 0.0, 1);
        assert_eq!(p.state(&key(1)), State::Started);
    }

    #[test]
    fn seen_can_be_toggled() {
        let mut p = Progress::default();
        p.toggle_seen(&key(1), 1);
        assert_eq!(p.state(&key(1)), State::Seen);
        p.toggle_seen(&key(1), 2);
        assert_eq!(p.state(&key(1)), State::New);
    }

    #[test]
    fn rename_moves_only_the_given_season() {
        let mut p = Progress::default();
        p.record(&key(1), 100.0, 1000.0, 1);
        assert!(!p.rename(|_, season| (season == "saison2").then(|| ("x".into(), "y".into()))));
        assert_eq!(p.state(&key(1)), State::Started);
        assert!(p.rename(|_, season| (season == "saison1").then(|| ("n".into(), "s".into()))));
        assert_eq!(p.state(&key(1)), State::New);
        let moved = EpisodeKey {
            anime: "n".into(),
            season: "s".into(),
            number: 1,
        };
        assert_eq!(p.state(&moved), State::Started);
    }

    #[test]
    fn merge_keeps_the_most_recent_entry() {
        let (mut a, mut b) = (Progress::default(), Progress::default());
        a.record(&key(1), 100.0, 1000.0, 5);
        a.record(&key(2), 100.0, 1000.0, 1);
        b.record(&key(1), 200.0, 1000.0, 1);
        b.record(&key(2), 200.0, 1000.0, 5);
        b.record(&key(3), 200.0, 1000.0, 1);
        a.merge(b);
        assert_eq!(a.resume_at(&key(1)), 95.0);
        assert_eq!(a.resume_at(&key(2)), 195.0);
        assert_eq!(a.resume_at(&key(3)), 195.0);
    }

    #[test]
    fn progress_survives_json() {
        let mut p = Progress::default();
        p.record(&key(1), 100.0, 1000.0, 1);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Progress>(&json).unwrap(), p);
    }
}
