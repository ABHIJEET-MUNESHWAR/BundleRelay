//! `bundlerelay-resilience` — fault-tolerance primitives for the relay's I/O
//! boundaries: timeouts, retry with backoff, a circuit breaker, and a
//! token-bucket rate limiter.
//!
//! Unlike a pure latency probe, a public relay must shield itself and its
//! downstream block engine from overload and cascading failure — so the full kit
//! is provided here and wired into the engine.
#![forbid(unsafe_code)]

mod breaker;
mod clock;
mod rate_limit;
mod retry;
mod timeout;

pub use breaker::{CircuitBreaker, CircuitBreakerConfig, CircuitError};
pub use clock::{Clock, ManualClock, SystemClock};
pub use rate_limit::RateLimiter;
pub use retry::{retry, retry_if, RetryPolicy};
pub use timeout::{with_timeout, TimeoutError};
