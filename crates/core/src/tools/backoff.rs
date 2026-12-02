//! The one capped exponential backoff schedule (Layer 1). Callers keep their own base and cap:
//! SSH reconnect uses `1s..30s` (SSH-024), model retries add jitter and `Retry-After` on top.

use std::time::Duration;

/// `base * 2^(attempt-1)`, capped at `cap`; attempt `0` is treated as `1`.
/// With `base = 1s` and `cap = 30s`: `1s, 2s, 4s, 8s, 16s, 30s, 30s, ...`.
pub fn exponential_backoff(attempt: u32, base: Duration, cap: Duration) -> Duration {
    let factor = 1u32 << attempt.saturating_sub(1).min(10);
    base.saturating_mul(factor).min(cap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_from_the_base_and_stops_at_the_cap() {
        let base = Duration::from_millis(500);
        let cap = Duration::from_secs(3);
        let seq: Vec<u128> = (0..=6)
            .map(|n| exponential_backoff(n, base, cap).as_millis())
            .collect();
        assert_eq!(seq, vec![500, 500, 1000, 2000, 3000, 3000, 3000]);
        assert_eq!(
            exponential_backoff(u32::MAX, Duration::from_secs(1), Duration::MAX),
            Duration::from_secs(1024)
        );
    }
}
