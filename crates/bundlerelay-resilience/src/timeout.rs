//! Bound the duration of any future with [`with_timeout`].

use std::future::Future;
use std::time::Duration;

use thiserror::Error;

/// Returned when an operation does not complete within its deadline.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("operation timed out after {0:?}")]
pub struct TimeoutError(pub Duration);

/// Await `future`, failing with [`TimeoutError`] if `duration` elapses first.
///
/// # Errors
/// Returns [`TimeoutError`] when the deadline is reached before completion.
pub async fn with_timeout<F, T>(duration: Duration, future: F) -> Result<T, TimeoutError>
where
    F: Future<Output = T>,
{
    tokio::time::timeout(duration, future)
        .await
        .map_err(|_| TimeoutError(duration))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn completes_within_deadline() {
        let value = with_timeout(Duration::from_millis(50), async { 7 })
            .await
            .expect("should complete");
        assert_eq!(value, 7);
    }

    #[tokio::test]
    async fn elapses_when_too_slow() {
        let result = with_timeout(Duration::from_millis(5), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            7
        })
        .await;
        assert_eq!(result, Err(TimeoutError(Duration::from_millis(5))));
    }
}
