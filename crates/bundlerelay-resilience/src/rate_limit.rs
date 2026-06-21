//! A token-bucket rate limiter, generic over its [`Clock`] for deterministic tests.

use std::time::Instant;

use parking_lot::Mutex;

use crate::clock::{Clock, SystemClock};

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    last_refill: Instant,
}

/// A token-bucket limiter: up to `capacity` tokens, refilled at `refill_per_sec`.
///
/// Each [`try_acquire`](RateLimiter::try_acquire) consumes one token; calls are
/// permitted only while tokens remain.
pub struct RateLimiter<C: Clock = SystemClock> {
    capacity: f64,
    refill_per_sec: f64,
    clock: C,
    bucket: Mutex<Bucket>,
}

impl RateLimiter<SystemClock> {
    /// Create a limiter backed by the system clock, starting full.
    #[must_use]
    pub fn new(capacity: u32, refill_per_sec: f64) -> Self {
        Self::with_clock(capacity, refill_per_sec, SystemClock)
    }
}

impl<C: Clock> RateLimiter<C> {
    /// Create a limiter with an explicit clock, starting full.
    pub fn with_clock(capacity: u32, refill_per_sec: f64, clock: C) -> Self {
        let now = clock.now();
        Self {
            capacity: f64::from(capacity),
            refill_per_sec,
            clock,
            bucket: Mutex::new(Bucket {
                tokens: f64::from(capacity),
                last_refill: now,
            }),
        }
    }

    /// Attempt to consume a token. Returns `true` if one was available.
    pub fn try_acquire(&self) -> bool {
        let now = self.clock.now();
        let mut bucket = self.bucket.lock();
        let elapsed = now
            .saturating_duration_since(bucket.last_refill)
            .as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * self.refill_per_sec).min(self.capacity);
        bucket.last_refill = now;
        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    /// The number of whole tokens currently available (after refilling).
    pub fn available(&self) -> u32 {
        let now = self.clock.now();
        let mut bucket = self.bucket.lock();
        let elapsed = now
            .saturating_duration_since(bucket.last_refill)
            .as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed * self.refill_per_sec).min(self.capacity);
        bucket.last_refill = now;
        bucket.tokens as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;
    use std::time::Duration;

    #[test]
    fn allows_up_to_capacity_then_blocks() {
        let limiter = RateLimiter::with_clock(3, 1.0, ManualClock::new());
        assert!(limiter.try_acquire());
        assert!(limiter.try_acquire());
        assert!(limiter.try_acquire());
        assert!(!limiter.try_acquire());
    }

    #[test]
    fn refills_over_time() {
        let clock = ManualClock::new();
        let limiter = RateLimiter::with_clock(2, 2.0, clock.clone());
        assert!(limiter.try_acquire());
        assert!(limiter.try_acquire());
        assert!(!limiter.try_acquire());

        // 2 tokens/sec → 0.5s yields 1 token.
        clock.advance(Duration::from_millis(500));
        assert!(limiter.try_acquire());
        assert!(!limiter.try_acquire());
    }

    #[test]
    fn caps_at_capacity() {
        let clock = ManualClock::new();
        let limiter = RateLimiter::with_clock(2, 100.0, clock.clone());
        clock.advance(Duration::from_secs(10));
        assert_eq!(limiter.available(), 2);
    }
}
