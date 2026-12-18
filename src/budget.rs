//! Cancellation can be signalled by another thread. A budget belongs to one search.
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};
#[derive(Debug, Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug)]
pub struct Budget {
    start: Instant,
    seconds: f64,
    limit: u64,
    seed: u64,
    moves: u64,
    pub(crate) first: Option<f64>,
    pub(crate) best: Option<f64>,
    pub(crate) improvements: u64,
    cancel: Cancellation,
    construct: bool,
    fingerprint: u64,
    records: u64,
    preview: Vec<[u64; 4]>,
}
impl Budget {
    pub fn new(seconds: f64, max_moves: u64, seed: u64) -> Self {
        Self {
            start: Instant::now(),
            seconds: if seconds.is_finite() {
                seconds.max(0.)
            } else {
                0.
            },
            limit: max_moves,
            seed,
            moves: 0,
            first: None,
            best: None,
            improvements: 0,
            cancel: Cancellation::default(),
            construct: false,
            fingerprint: 0xcbf29ce484222325 ^ seed,
            records: 0,
            preview: Vec::new(),
        }
    }
    pub fn with_cancellation(mut self, cancel: Cancellation) -> Self {
        self.cancel = cancel;
        self
    }
    pub fn construction(mut self) -> Self {
        self.construct = true;
        self
    }
    pub fn construct_only(&self) -> bool {
        self.construct
    }
    pub fn moves(&self) -> u64 {
        self.moves
    }
    pub fn seed(&self) -> u64 {
        self.seed
    }
    pub fn elapsed(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }
    pub fn remaining(&self) -> f64 {
        (self.seconds - self.elapsed()).max(0.)
    }
    pub fn stopped(&self) -> bool {
        self.moves >= self.limit || self.interrupted()
    }
    pub(crate) fn interrupted(&self) -> bool {
        self.cancel.cancelled() || self.remaining() <= 0.
    }
    // Restrict amortization to bounded, cheap, non-blocking candidates. Always
    // charge work and honor cancellation. Poll on the first work item and
    // revert to full polling in the last two milliseconds.
    #[inline]
    pub(crate) fn tick_small(&mut self, remaining: &mut u8) -> bool {
        if self.moves >= self.limit || self.cancel.cancelled() {
            return false;
        }
        if *remaining == 0 {
            let seconds = self.remaining();
            if seconds <= 0.0 {
                return false;
            }
            if seconds > 0.002 {
                *remaining = 7;
            }
        } else {
            *remaining -= 1;
        }
        self.moves += 1;
        true
    }
    #[cfg(any(
        feature = "lot-sizing-search",
        feature = "quay-calls-search",
        feature = "cyclic-berth-search"
    ))]
    pub(crate) fn remaining_moves(&self) -> u64 {
        self.limit.saturating_sub(self.moves)
    }
    /// Whether optional work of `moves` fits in `1/move_share` of the remaining
    /// moves and, at the average cost per move so far, in `1/time_share` of
    /// the remaining time.
    #[cfg(any(feature = "quay-calls-search", feature = "cyclic-berth-search"))]
    pub(crate) fn share_fits(&self, moves: u64, move_share: u64, time_share: u64) -> bool {
        let seconds_per_move = self.elapsed() / self.moves.max(1) as f64;
        self.remaining_moves() / move_share.max(1) >= moves
            && self.remaining() / time_share.max(1) as f64 >= moves as f64 * seconds_per_move
    }
    /// Limit optional work to `1/share` of the remaining time and moves.
    /// Pass the result to `restore` to reinstate the caller's limits.
    #[cfg(any(
        feature = "quay-calls-search",
        feature = "cyclic-berth-search",
        feature = "lot-sizing-search"
    ))]
    pub(crate) fn narrow(&mut self, share: u64) -> (f64, u64) {
        let saved = (self.seconds, self.limit);
        let elapsed = self.elapsed();
        self.seconds = elapsed + (self.seconds - elapsed).max(0.0) / share.max(1) as f64;
        self.seconds = self.seconds.min(saved.0);
        self.limit = self.moves + self.limit.saturating_sub(self.moves) / share.max(1);
        saved
    }
    #[cfg(any(
        feature = "quay-calls-search",
        feature = "cyclic-berth-search",
        feature = "lot-sizing-search"
    ))]
    pub(crate) fn restore(&mut self, (seconds, limit): (f64, u64)) {
        self.seconds = seconds;
        self.limit = limit;
    }
    /// Run optional work with at most `1/share` of the remaining time and
    /// moves. Its moves stay charged; the caller's limits are restored.
    #[cfg(any(feature = "quay-calls-search", feature = "lot-sizing-search"))]
    pub(crate) fn within_share<T>(&mut self, share: u64, work: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.narrow(share);
        let result = work(self);
        self.restore(saved);
        result
    }
    /// Like `within_share`, but grant at least `floor` moves, never more than
    /// the caller has left. The time share is unchanged.
    #[cfg(feature = "lot-sizing-search")]
    pub(crate) fn within_share_floor<T>(
        &mut self,
        share: u64,
        floor: u64,
        work: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let saved = self.narrow(share);
        self.limit = self
            .limit
            .max(self.moves.saturating_add(floor).min(saved.1));
        let result = work(self);
        self.restore(saved);
        result
    }
    pub fn tick(&mut self) -> bool {
        if self.stopped() {
            return false;
        }
        self.moves += 1;
        true
    }
    /// Stable, bounded diagnostics. Never used to certify feasibility.
    pub fn trace_hash(&self) -> u64 {
        self.fingerprint
    }
    pub fn trace_count(&self) -> u64 {
        self.records
    }
    pub fn trace_preview(&self) -> &[[u64; 4]] {
        &self.preview
    }
    pub(crate) fn decision(&mut self, kind: u64, a: u64, b: u64) {
        let event = [self.moves, kind, a, b];
        if self.preview.len() < 32 {
            self.preview.push(event);
        }
        self.records += 1;
        for word in event {
            self.fingerprint = (self.fingerprint ^ word).wrapping_mul(0x100000001b3);
        }
    }
    pub fn record(&mut self, value: f64) {
        if !value.is_finite() {
            return;
        }
        if self.first.is_none() {
            self.first = Some(self.elapsed());
        }
        if self.best.is_some_and(|v| value < v) {
            self.improvements += 1;
        }
        if self.best.is_none_or(|v| value < v) {
            self.decision(0, value.to_bits(), self.improvements);
            self.best = Some(value);
        }
    }
    pub fn first_feasible_seconds(&self) -> Option<f64> {
        self.first
    }
    pub fn improvements(&self) -> u64 {
        self.improvements
    }
    pub fn stop_reason(&self) -> &'static str {
        if self.cancel.cancelled() {
            "cancelled"
        } else if self.remaining() <= 0. {
            "time_limit"
        } else if self.moves >= self.limit {
            "work_limit"
        } else {
            "completed"
        }
    }
}

#[cfg(test)]
mod small_ticks {
    use super::*;

    #[test]
    fn polls_never_skip_work_limits_or_cancellation() {
        let mut remaining = 0;
        let mut budget = Budget::new(5.0, 3, 41);
        assert!(budget.tick_small(&mut remaining));
        assert!(budget.tick_small(&mut remaining));
        assert!(budget.tick_small(&mut remaining));
        assert!(!budget.tick_small(&mut remaining));
        assert_eq!(budget.moves(), 3);
        let cancellation = Cancellation::default();
        let mut live = Budget::new(5.0, 100, 41).with_cancellation(cancellation.clone());
        let mut remaining = 0;
        assert!(live.tick_small(&mut remaining));
        cancellation.cancel();
        assert!(!live.tick_small(&mut remaining));
        assert_eq!(live.moves(), 1);
        assert!(!Budget::new(0.0, 100, 41).tick_small(&mut 0));
    }

    #[cfg(feature = "quay-calls-search")]
    #[test]
    fn shares_cap_optional_work_and_restore_limits() {
        let mut budget = Budget::new(5.0, 100, 41);
        assert!(budget.tick());
        let spent = budget.within_share(8, |inner| {
            assert!(inner.remaining() <= 5.0 / 8.0);
            let mut spent = 0;
            while inner.tick() {
                spent += 1;
            }
            spent
        });
        assert_eq!(spent, 99 / 8);
        assert_eq!(budget.moves(), 1 + 99 / 8);
        assert!(budget.remaining() > 4.0);
        assert!(budget.tick());
        assert_eq!(budget.stop_reason(), "completed");
        assert!(Budget::new(5.0, 100_000, 41).share_fits(4096, 8, 8));
        assert!(!Budget::new(5.0, 20_000, 41).share_fits(4096, 8, 8));
        assert!(!Budget::new(0.0, 100_000, 41).share_fits(4096, 8, 8));
    }
}
