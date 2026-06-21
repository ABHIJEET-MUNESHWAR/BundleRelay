//! A three-state circuit breaker (Closed → Open → Half-Open) guarding a flaky
//! downstream dependency (here, the block engine).

use std::future::Future;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use thiserror::Error;

use crate::clock::{Clock, SystemClock};

/// Tuning for a [`CircuitBreaker`].
#[derive(Debug, Clone, Copy)]
pub struct CircuitBreakerConfig {
    /// Consecutive failures in `Closed` that trip the breaker open.
    pub failure_threshold: u32,
    /// How long to stay `Open` before allowing a trial call.
    pub cooldown: Duration,
    /// Consecutive successes in `Half-Open` required to close again.
    pub success_threshold: u32,
}

impl Default for CircuitBreakerConfig {
    fn default() -> Self {
        Self {
            failure_threshold: 5,
            cooldown: Duration::from_secs(5),
            success_threshold: 1,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum State {
    Closed { failures: u32 },
    Open { until: Instant },
    HalfOpen { successes: u32 },
}

/// Error returned by [`CircuitBreaker::call`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CircuitError<E> {
    /// The breaker is open; the call was not attempted.
    #[error("circuit breaker is open")]
    Open,
    /// The guarded operation itself failed.
    #[error(transparent)]
    Inner(E),
}

/// A circuit breaker generic over its [`Clock`] for deterministic testing.
pub struct CircuitBreaker<C: Clock = SystemClock> {
    config: CircuitBreakerConfig,
    clock: C,
    state: Mutex<State>,
}

impl CircuitBreaker<SystemClock> {
    /// Create a breaker backed by the system clock.
    #[must_use]
    pub fn new(config: CircuitBreakerConfig) -> Self {
        Self::with_clock(config, SystemClock)
    }
}

impl<C: Clock> CircuitBreaker<C> {
    /// Create a breaker with an explicit clock.
    pub fn with_clock(config: CircuitBreakerConfig, clock: C) -> Self {
        Self {
            config,
            clock,
            state: Mutex::new(State::Closed { failures: 0 }),
        }
    }

    /// Whether a call is currently permitted. Transitions `Open → Half-Open`
    /// once the cooldown has elapsed.
    pub fn is_call_permitted(&self) -> bool {
        let mut state = self.state.lock();
        match *state {
            State::Closed { .. } | State::HalfOpen { .. } => true,
            State::Open { until } => {
                if self.clock.now() >= until {
                    *state = State::HalfOpen { successes: 0 };
                    true
                } else {
                    false
                }
            }
        }
    }

    /// Record a successful call.
    pub fn on_success(&self) {
        let mut state = self.state.lock();
        match *state {
            State::Closed { .. } => *state = State::Closed { failures: 0 },
            State::HalfOpen { successes } => {
                let successes = successes + 1;
                if successes >= self.config.success_threshold {
                    *state = State::Closed { failures: 0 };
                } else {
                    *state = State::HalfOpen { successes };
                }
            }
            State::Open { .. } => {}
        }
    }

    /// Record a failed call, possibly tripping the breaker open.
    pub fn on_failure(&self) {
        let mut state = self.state.lock();
        match *state {
            State::Closed { failures } => {
                let failures = failures + 1;
                if failures >= self.config.failure_threshold {
                    *state = State::Open {
                        until: self.clock.now() + self.config.cooldown,
                    };
                } else {
                    *state = State::Closed { failures };
                }
            }
            State::HalfOpen { .. } => {
                *state = State::Open {
                    until: self.clock.now() + self.config.cooldown,
                };
            }
            State::Open { .. } => {}
        }
    }

    /// A short label for the current state (`closed` / `open` / `half_open`).
    pub fn state_name(&self) -> &'static str {
        match *self.state.lock() {
            State::Closed { .. } => "closed",
            State::Open { .. } => "open",
            State::HalfOpen { .. } => "half_open",
        }
    }

    /// Run `op` under the breaker, short-circuiting with [`CircuitError::Open`]
    /// when the breaker is open.
    ///
    /// # Errors
    /// [`CircuitError::Open`] if not permitted, else [`CircuitError::Inner`] with
    /// the operation's error.
    pub async fn call<F, Fut, T, E>(&self, op: F) -> Result<T, CircuitError<E>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        if !self.is_call_permitted() {
            return Err(CircuitError::Open);
        }
        match op().await {
            Ok(value) => {
                self.on_success();
                Ok(value)
            }
            Err(error) => {
                self.on_failure();
                Err(CircuitError::Inner(error))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::ManualClock;

    fn config() -> CircuitBreakerConfig {
        CircuitBreakerConfig {
            failure_threshold: 3,
            cooldown: Duration::from_secs(10),
            success_threshold: 2,
        }
    }

    #[test]
    fn trips_open_after_threshold_failures() {
        let breaker = CircuitBreaker::with_clock(config(), ManualClock::new());
        assert_eq!(breaker.state_name(), "closed");
        for _ in 0..3 {
            breaker.on_failure();
        }
        assert_eq!(breaker.state_name(), "open");
        assert!(!breaker.is_call_permitted());
    }

    #[test]
    fn half_opens_after_cooldown_then_closes_on_successes() {
        let clock = ManualClock::new();
        let breaker = CircuitBreaker::with_clock(config(), clock.clone());
        for _ in 0..3 {
            breaker.on_failure();
        }
        assert!(!breaker.is_call_permitted());

        clock.advance(Duration::from_secs(11));
        assert!(breaker.is_call_permitted()); // transitions to half-open
        assert_eq!(breaker.state_name(), "half_open");

        breaker.on_success();
        breaker.on_success();
        assert_eq!(breaker.state_name(), "closed");
    }

    #[test]
    fn half_open_failure_reopens() {
        let clock = ManualClock::new();
        let breaker = CircuitBreaker::with_clock(config(), clock.clone());
        for _ in 0..3 {
            breaker.on_failure();
        }
        clock.advance(Duration::from_secs(11));
        assert!(breaker.is_call_permitted());
        breaker.on_failure();
        assert_eq!(breaker.state_name(), "open");
    }

    #[tokio::test]
    async fn call_short_circuits_when_open() {
        let breaker = CircuitBreaker::with_clock(config(), ManualClock::new());
        for _ in 0..3 {
            breaker.on_failure();
        }
        let result: Result<(), CircuitError<&str>> = breaker.call(|| async { Ok(()) }).await;
        assert_eq!(result, Err(CircuitError::Open));
    }
}
