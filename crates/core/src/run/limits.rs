use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::tools::backoff::exponential_backoff;

/// Centralized runtime limits for the Harness state machine (Section 6.1 / R-02 / R-06).
pub const DEFAULT_LOOP_MAX_STEPS: u32 = 8;
pub const DEFAULT_LOOP_MAX_REPEAT_SIGNATURE: usize = 2;
pub const DEFAULT_RUN_MAX_DURATION: Duration = Duration::from_secs(300);
pub const MAX_SELF_HEAL_RETRIES: u32 = 3;
pub const DEFAULT_RETRY_BASE_BACKOFF: Duration = Duration::from_millis(500);
pub const DEFAULT_RETRY_MAX_BACKOFF: Duration = Duration::from_secs(30);
pub const MAX_HONORED_RETRY_AFTER: Duration = Duration::from_secs(120);

/// Computes exponential backoff with bounded +/-20% jitter, honoring any gateway `Retry-After`
/// directive as a floor (R-06).
pub fn compute_retry_backoff(
    next_attempt: u32,
    retry_after: Option<Duration>,
    base: Duration,
    max: Duration,
    jitter_seed: u64,
) -> Duration {
    let max_ms = max.as_millis().max(1);
    let raw_ms = exponential_backoff(next_attempt, base, max).as_millis();

    // Deterministic SplitMix64 mixing so jitter is uniform and testable without extra crates.
    let mut z = jitter_seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    // Map to [-20%, +20%] -> factor in [0.80, 1.20].
    let unit = (z % 401) as i128 - 200; // -200..=200 (tenths of percent)
    let jittered_ms = ((raw_ms as i128 * (1000 + unit)) / 1000).clamp(1, max_ms as i128) as u64;
    let exp_duration = Duration::from_millis(jittered_ms);

    match retry_after {
        Some(ra) => {
            let capped_ra = ra.min(MAX_HONORED_RETRY_AFTER);
            capped_ra.max(exp_duration)
        }
        None => exp_duration,
    }
}

pub(crate) fn runtime_jitter_seed(run_id: &str, turn: u32, attempt: u32) -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut hash = 0xCBF2_9CE4_8422_2325_u64;
    for b in run_id.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
    }
    hash ^ nanos ^ (u64::from(turn) << 16) ^ u64::from(attempt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r06_exponential_backoff_grows_with_bounded_jitter_and_honors_retry_after() {
        let base = Duration::from_millis(500);
        let max = Duration::from_secs(30);

        let a1 = compute_retry_backoff(1, None, base, max, 42);
        let a2 = compute_retry_backoff(2, None, base, max, 42);
        let a3 = compute_retry_backoff(3, None, base, max, 42);

        // +/- 20% around 500ms, 1000ms, 2000ms
        assert!(a1 >= Duration::from_millis(400) && a1 <= Duration::from_millis(600));
        assert!(a2 >= Duration::from_millis(800) && a2 <= Duration::from_millis(1200));
        assert!(a3 >= Duration::from_millis(1600) && a3 <= Duration::from_millis(2400));
        assert!(a1 < a2 && a2 < a3);

        // Server Retry-After overrides shorter exponential delay.
        let honored = compute_retry_backoff(1, Some(Duration::from_secs(4)), base, max, 42);
        assert_eq!(honored, Duration::from_secs(4));
        // The server's own value is honoured only up to the run engine's ceiling.
        let capped = compute_retry_backoff(1, Some(Duration::from_secs(99_999)), base, max, 42);
        assert_eq!(capped, MAX_HONORED_RETRY_AFTER);

        // Different jitter seeds produce distinct values within bounds.
        let mut distinct = std::collections::HashSet::new();
        for seed in 0..32_u64 {
            distinct.insert(compute_retry_backoff(2, None, base, max, seed).as_millis());
        }
        assert!(distinct.len() > 5, "jitter should vary across seeds");
    }
}
