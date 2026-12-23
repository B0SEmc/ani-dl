//! Messages for the user: shown for a moment, then kept with their time.

use std::collections::VecDeque;

/// Ticks on screen.
const SHORT: u16 = 40;
const LONG: u16 = 100;
/// Messages on screen at once.
const SHOWN: usize = 3;
const KEPT: usize = 200;

/// The first line is a summary, the others are details.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub text: String,
    pub error: bool,
    /// Milliseconds since the Unix epoch.
    pub at: i64,
    /// Times in a row.
    pub count: u32,
}

#[derive(Debug, PartialEq)]
pub struct Toast {
    pub entry: Entry,
    left: u16,
}

#[derive(Debug, Default)]
pub struct Journal {
    /// The latest one first.
    pub entries: VecDeque<Entry>,
    /// The latest one last.
    pub toasts: Vec<Toast>,
    /// Errors that left the screen by themselves.
    pub missed: usize,
}

impl Journal {
    pub fn add(&mut self, text: String, error: bool, at: i64) {
        let mut entry = Entry {
            text,
            error,
            at,
            count: 1,
        };
        let again = |old: &Entry| old.text == entry.text && old.error == error;
        if self.entries.front().is_some_and(again) {
            let old = self.entries.pop_front();
            entry.count += old.map_or(0, |old| old.count);
        }
        self.toasts.retain(|toast| match toast.entry.error {
            true => toast.entry.text != entry.text,
            // Only the last information matters.
            false => error,
        });
        self.entries.push_front(entry.clone());
        self.entries.truncate(KEPT);
        let left = if error { LONG } else { SHORT };
        self.toasts.push(Toast { entry, left });
        if self.toasts.len() > SHOWN {
            let oldest = self.toasts.remove(0);
            self.missed += usize::from(oldest.entry.error);
        }
    }

    pub fn tick(&mut self) {
        let missed = &mut self.missed;
        self.toasts.retain_mut(|toast| {
            toast.left = toast.left.saturating_sub(1);
            *missed += usize::from(toast.left == 0 && toast.entry.error);
            toast.left > 0
        });
    }

    pub fn shows_error(&self) -> bool {
        self.toasts.iter().any(|toast| toast.entry.error)
    }

    pub fn remove(&mut self, index: usize) {
        if let Some(old) = self.entries.remove(index) {
            self.toasts.retain(|toast| toast.entry != old);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.read();
    }

    /// The user has seen everything.
    pub fn read(&mut self) {
        self.toasts.clear();
        self.missed = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(journal: &Journal) -> Vec<&str> {
        let toasts = journal.toasts.iter();
        toasts.map(|toast| toast.entry.text.as_str()).collect()
    }

    fn wait(journal: &mut Journal, ticks: u16) {
        (0..ticks).for_each(|_| journal.tick());
    }

    #[test]
    fn a_message_leaves_the_screen_but_not_the_journal() {
        let mut journal = Journal::default();
        journal.add("info".into(), false, 1);
        journal.add("panne".into(), true, 2);
        wait(&mut journal, SHORT);
        assert_eq!((texts(&journal), journal.missed), (vec!["panne"], 0));
        wait(&mut journal, LONG - SHORT);
        assert_eq!((texts(&journal), journal.missed), (vec![], 1));
        let kept: Vec<_> = journal.entries.iter().map(|e| (&*e.text, e.at)).collect();
        assert_eq!(kept, [("panne", 2), ("info", 1)]);
        journal.read();
        assert_eq!((journal.missed, journal.entries.len()), (0, 2));
    }

    #[test]
    fn an_information_replaces_the_previous_one_but_never_an_error() {
        let mut journal = Journal::default();
        journal.add("panne".into(), true, 1);
        journal.add("a".into(), false, 2);
        journal.add("b".into(), false, 3);
        assert_eq!(texts(&journal), ["panne", "b"]);
        journal.add("autre".into(), true, 4);
        assert_eq!(texts(&journal), ["panne", "b", "autre"]);
        journal.add("encore".into(), true, 5);
        assert_eq!(texts(&journal), ["b", "autre", "encore"]);
        assert_eq!(journal.missed, 1);
    }

    #[test]
    fn a_repeated_message_is_counted() {
        let mut journal = Journal::default();
        for at in 1..=3 {
            journal.add("panne".into(), true, at);
        }
        assert_eq!(texts(&journal), ["panne"]);
        assert_eq!(journal.entries.len(), 1);
        assert_eq!((journal.entries[0].count, journal.entries[0].at), (3, 3));
        for at in 0..500 {
            journal.add(at.to_string(), false, at);
        }
        assert_eq!(journal.entries.len(), KEPT);
    }
}
