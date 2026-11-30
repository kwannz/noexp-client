use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kernel::AppError;

/// Centralized runtime limits for the Harness state machine (Section 6.1 / R-02 / R-06).
pub const DEFAULT_LOOP_MAX_STEPS: u32 = 8;
pub const DEFAULT_LOOP_MAX_REPEAT_SIGNATURE: usize = 2;
pub const DEFAULT_RUN_MAX_DURATION: Duration = Duration::from_secs(300);
pub const MAX_SELF_HEAL_RETRIES: u32 = 3;
pub const DEFAULT_RETRY_BASE_BACKOFF: Duration = Duration::from_millis(500);
pub const DEFAULT_RETRY_MAX_BACKOFF: Duration = Duration::from_secs(30);
pub const MAX_HONORED_RETRY_AFTER: Duration = Duration::from_secs(120);
pub const SPAWN_START_DEFER_MS: u64 = 15;

/// Extracts a server-provided `Retry-After` duration encoded in a gateway error message
/// (e.g. `(retry-after: 3s)`, `(retry-after: 250ms)`, or `retry-after: 2`).
pub fn extract_retry_after_duration(err: &AppError) -> Option<Duration> {
    let text = err.to_string();
    let lower = text.to_ascii_lowercase();
    let idx = lower.find("retry-after:")?;
    let after = lower[idx + "retry-after:".len()..].trim_start();
    let token: String = after
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
        .collect();
    if token.is_empty() {
        return None;
    }
    if let Some(ms_str) = token.strip_suffix("ms") {
        let ms: u64 = ms_str.parse().ok()?;
        return Some(Duration::from_millis(ms).min(MAX_HONORED_RETRY_AFTER));
    }
    let sec_str = token.strip_suffix('s').unwrap_or(&token);
    if let Ok(secs) = sec_str.parse::<u64>() {
        return Some(Duration::from_secs(secs).min(MAX_HONORED_RETRY_AFTER));
    }
    if let Ok(secs_f) = sec_str.parse::<f64>() {
        if secs_f.is_finite() && secs_f >= 0.0 {
            let ms = (secs_f * 1000.0).round() as u64;
            return Some(Duration::from_millis(ms).min(MAX_HONORED_RETRY_AFTER));
        }
    }
    None
}

/// Computes exponential backoff with bounded +/-20% jitter, honoring any gateway `Retry-After`
/// directive as a floor (R-06).
pub fn compute_retry_backoff(
    next_attempt: u32,
    retry_after: Option<Duration>,
    base: Duration,
    max: Duration,
    jitter_seed: u64,
) -> Duration {
    let exp_shift = next_attempt.saturating_sub(1).min(10);
    let multiplier = 1_u128 << exp_shift;
    let base_ms = base.as_millis().max(1);
    let max_ms = max.as_millis().max(base_ms);
    let raw_ms = base_ms.saturating_mul(multiplier).min(max_ms);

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

        // Different jitter seeds produce distinct values within bounds.
        let mut distinct = std::collections::HashSet::new();
        for seed in 0..32_u64 {
            distinct.insert(compute_retry_backoff(2, None, base, max, seed).as_millis());
        }
        assert!(distinct.len() > 5, "jitter should vary across seeds");
    }

    #[test]
    fn r06_extract_retry_after_parses_seconds_and_ms() {
        let err_s = AppError::Gateway(
            "Gateway returned HTTP 429 (retry-after: 3s): Too many requests".to_string(),
        );
        assert_eq!(
            extract_retry_after_duration(&err_s),
            Some(Duration::from_secs(3))
        );

        let err_ms = AppError::Gateway(
            "Gateway returned HTTP 429 (retry-after: 250ms): Rate limited".to_string(),
        );
        assert_eq!(
            extract_retry_after_duration(&err_ms),
            Some(Duration::from_millis(250))
        );

        let err_none = AppError::Gateway("Gateway returned HTTP 503: unavailable".to_string());
        assert_eq!(extract_retry_after_duration(&err_none), None);
    }
}
