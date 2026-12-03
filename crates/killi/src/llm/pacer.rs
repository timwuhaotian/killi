//! A start pacer shared by a Client's clones. After a rate limit, the clones' request starts
//! are spaced out instead of all firing the moment a shared cooldown passes — over the
//! provider's limit again. The spacing doubles with each rate-limit failure and shrinks by a
//! quarter after every successful reply, until it is gone.

use std::cell::Cell;
use std::time::{Duration, Instant};

use super::error::LONGEST_WAIT;

/// The spacing a rate limit starts with.
const BASE: Duration = Duration::from_secs(1);

/// The most the spacing grows to.
const MAX: Duration = Duration::from_secs(8);

/// Under this the spacing is dropped, so one rate limit doesn't tax the rest of the session.
const FLOOR: Duration = Duration::from_millis(100);

pub(crate) struct Pacer {
    /// How far apart two request starts are kept; zero until a rate limit asks for some.
    interval: Cell<Duration>,
    /// When the next request may start.
    next: Cell<Instant>,
    base: Duration,
    max: Duration,
}

impl Pacer {
    pub(crate) fn new() -> Self {
        Self::built(BASE, MAX)
    }

    /// A pacer whose spacing is small enough for a test to wait out.
    #[cfg(test)]
    pub(super) fn scaled(base: Duration, max: Duration) -> Self {
        Self::built(base, max)
    }

    fn built(base: Duration, max: Duration) -> Self {
        Self {
            interval: Cell::new(Duration::ZERO),
            next: Cell::new(Instant::now()),
            base,
            max,
        }
    }

    /// Reserves the earliest start slot and returns how long to wait for it: slots are handed
    /// out `interval` apart, and a request that arrives after its turn starts at once. With no
    /// spacing there is no wait. The wait is capped at `LONGEST_WAIT`, so a swarm's backlog
    /// can't hold a request for minutes.
    pub(crate) fn turn(&self) -> Duration {
        let interval = self.interval.get();
        if interval.is_zero() {
            return Duration::ZERO;
        }
        let now = Instant::now();
        let start = self.next.get().max(now);
        self.next.set(start + interval);
        (start - now).min(LONGEST_WAIT)
    }

    /// A rate-limit failure: the spacing starts at the base, or doubles up to the max, and
    /// the next start is held a whole spacing away from now.
    pub(crate) fn bump(&self) {
        let interval = match self.interval.get() {
            Duration::ZERO => self.base,
            interval => (interval * 2).min(self.max),
        };
        self.interval.set(interval);
        let next = Instant::now() + interval;
        self.next.set(self.next.get().max(next));
    }

    /// A successful reply: the spacing loses a quarter, and is gone under the floor — with
    /// it the queue of reserved slots, so a later rate limit starts a fresh one.
    pub(crate) fn relax(&self) {
        let interval = self.interval.get() * 3 / 4;
        if interval < FLOOR {
            self.interval.set(Duration::ZERO);
            self.next.set(Instant::now());
        } else {
            self.interval.set(interval);
        }
    }

    /// The spacing now, for a test to read.
    #[cfg(test)]
    pub(super) fn interval(&self) -> Duration {
        self.interval.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unpaced_pacer_starts_everything_at_once() {
        let pacer = Pacer::new();
        assert_eq!(pacer.turn(), Duration::ZERO);
        assert_eq!(pacer.turn(), Duration::ZERO);
        assert_eq!(pacer.interval(), Duration::ZERO);
    }

    #[test]
    fn turns_reserve_slots_one_spacing_apart() {
        let pacer = Pacer::new();
        pacer.bump();
        let first = pacer.turn();
        assert!(
            first <= BASE && !first.is_zero(),
            "the first start waits out the spacing: {first:?}"
        );
        let second = pacer.turn();
        let third = pacer.turn();
        // The waits differ from the spacing by the microseconds the calls took.
        let slack = Duration::from_millis(1);
        assert!(BASE - (second - first) < slack);
        assert!(BASE - (third - second) < slack);
    }

    #[test]
    fn bump_doubles_to_the_max_and_relax_reaches_zero() {
        let pacer = Pacer::new();
        pacer.bump();
        assert_eq!(pacer.interval(), BASE);
        for expected in [2, 4, 8, 8, 8] {
            pacer.bump();
            assert_eq!(pacer.interval(), Duration::from_secs(expected));
        }
        pacer.relax();
        assert_eq!(pacer.interval(), Duration::from_secs(6));
        pacer.relax();
        assert_eq!(pacer.interval(), Duration::from_millis(4_500));
        let mut shrinks = 2;
        while !pacer.interval().is_zero() {
            pacer.relax();
            shrinks += 1;
            assert!(shrinks < 20, "the spacing reaches zero");
        }
        // Once it is gone, the next rate limit starts over from the base.
        pacer.bump();
        assert_eq!(pacer.interval(), BASE);
        assert!(pacer.turn() <= BASE);
    }

    #[test]
    fn a_late_request_starts_at_once_and_no_wait_exceeds_the_longest() {
        let pacer = Pacer::new();
        pacer.bump();
        pacer.interval.set(Duration::from_secs(120));
        assert!(pacer.turn() <= Duration::from_secs(1));
        assert_eq!(pacer.turn(), LONGEST_WAIT);
        pacer.next.set(Instant::now() - Duration::from_secs(1));
        assert_eq!(pacer.turn(), Duration::ZERO);
    }
}
