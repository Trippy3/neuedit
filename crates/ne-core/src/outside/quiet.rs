//! Waiting for writes to settle.
//!
//! A program writing a file often does it in several steps (truncate, write in
//! chunks, rename). Checking after each would read half-written files, so a file is
//! checked once no event has come for it for `settle`, or at the latest `longest`
//! after the first event, so a file written without pause is still followed.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

pub struct Quiet<K> {
    settle: Duration,
    longest: Duration,
    /// For each key waiting: when its first and its latest event came.
    pending: HashMap<K, (Instant, Instant)>,
}

impl<K: Eq + Hash + Clone> Quiet<K> {
    pub fn new(settle: Duration, longest: Duration) -> Self {
        Self {
            settle,
            longest,
            pending: HashMap::new(),
        }
    }

    /// An event came for `key` at `now`.
    pub fn note(&mut self, key: K, now: Instant) {
        self.pending
            .entry(key)
            .and_modify(|(_, latest)| *latest = now)
            .or_insert((now, now));
    }

    /// The keys due by `now`, which stop waiting.
    pub fn take_due(&mut self, now: Instant) -> Vec<K> {
        let due: Vec<K> = self
            .pending
            .iter()
            .filter(|(_, times)| self.due_at(**times) <= now)
            .map(|(key, _)| key.clone())
            .collect();
        for key in &due {
            self.pending.remove(key);
        }
        due
    }

    /// When the next key falls due, if any is waiting.
    pub fn next_due(&self) -> Option<Instant> {
        self.pending.values().map(|times| self.due_at(*times)).min()
    }

    fn due_at(&self, (first, latest): (Instant, Instant)) -> Instant {
        (latest + self.settle).min(first + self.longest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLE: Duration = Duration::from_millis(100);
    const LONGEST: Duration = Duration::from_millis(1000);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn nothing_waits_at_first() {
        let mut quiet = Quiet::<&str>::new(SETTLE, LONGEST);
        assert_eq!(quiet.next_due(), None);
        assert!(quiet.take_due(Instant::now()).is_empty());
    }

    #[test]
    fn a_key_falls_due_once_events_settle() {
        let t0 = Instant::now();
        let mut quiet = Quiet::new(SETTLE, LONGEST);
        quiet.note("a", t0);
        assert_eq!(quiet.next_due(), Some(t0 + SETTLE));
        assert!(quiet.take_due(t0 + ms(99)).is_empty());
        assert_eq!(quiet.take_due(t0 + ms(100)), vec!["a"]);
        assert_eq!(quiet.next_due(), None);
        assert!(quiet.take_due(t0 + ms(200)).is_empty());
    }

    #[test]
    fn each_event_restarts_the_wait() {
        let t0 = Instant::now();
        let mut quiet = Quiet::new(SETTLE, LONGEST);
        quiet.note("a", t0);
        quiet.note("a", t0 + ms(80));
        assert!(quiet.take_due(t0 + ms(120)).is_empty());
        assert_eq!(quiet.next_due(), Some(t0 + ms(180)));
        assert_eq!(quiet.take_due(t0 + ms(180)), vec!["a"]);
    }

    #[test]
    fn a_file_written_without_pause_is_checked_at_the_longest_wait() {
        let t0 = Instant::now();
        let mut quiet = Quiet::new(SETTLE, LONGEST);
        for step in 0..30 {
            quiet.note("a", t0 + ms(step * 50));
        }
        // The latest event came at 1450ms, but the first at 0.
        assert_eq!(quiet.next_due(), Some(t0 + LONGEST));
        assert_eq!(quiet.take_due(t0 + LONGEST), vec!["a"]);
    }

    #[test]
    fn keys_wait_on_their_own() {
        let t0 = Instant::now();
        let mut quiet = Quiet::new(SETTLE, LONGEST);
        quiet.note("a", t0);
        quiet.note("b", t0 + ms(50));
        assert_eq!(quiet.next_due(), Some(t0 + ms(100)));
        assert_eq!(quiet.take_due(t0 + ms(100)), vec!["a"]);
        assert_eq!(quiet.next_due(), Some(t0 + ms(150)));
        let mut both = {
            quiet.note("a", t0 + ms(120));
            quiet.take_due(t0 + ms(300))
        };
        both.sort();
        assert_eq!(both, vec!["a", "b"]);
    }
}
