//! Zero-new-dependency pure-Rust 5-field Cron parser and unified `ScheduleTrigger`
//! next-run calculator (`crates/core/src/orchestrate/cron.rs`, Layer 3).
//!
//! Supports standard 5-field Vixie Cron (`minute hour day_of_month month day_of_week`):
//! - Wildcards `*`, steps `*/n`, single values `a`, ranges `a-b`, stepped ranges `a-b/n`,
//!   lists `a,b,c`, and Sunday equivalence (`0` and `7` both map to Sunday).
//! - Exact UTC calendar math via `chrono` (leap year Feb 29, cross-month, cross-year).
//! - Explicit typed `RUN-040` / `RUN-041` / `RUN-042` validation errors; never swallows errors.

use chrono::{DateTime, Datelike, NaiveDate, Timelike, Utc};
use kernel::{AppError, AppResult, ErrorClass, ScheduleTrigger};

const MAX_SEARCH_YEARS: i32 = 8;

/// Compiled 5-field UTC Cron schedule using compact bitmasks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronSchedule {
    raw: String,
    minutes: u64,
    hours: u32,
    days_of_month: u32,
    dom_is_wildcard: bool,
    months: u16,
    days_of_week: u8,
    dow_is_wildcard: bool,
}

fn cron_err(msg: impl Into<String>) -> AppError {
    AppError::coded("RUN-040", ErrorClass::UserFixable, msg)
}

fn parse_u32_strict(raw: &str, field_name: &str) -> AppResult<u32> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(cron_err(format!(
            "Invalid {field_name} token '{raw}' in cron expression"
        )));
    }
    raw.parse::<u32>()
        .map_err(|_| cron_err(format!("Numeric overflow in {field_name} token '{raw}'")))
}

/// Parses one cron field into a `u64` bitmask over `[min..=max]`.
fn parse_field_mask(raw: &str, min: u32, max: u32, field_name: &str) -> AppResult<u64> {
    if raw.is_empty() {
        return Err(cron_err(format!("Empty {field_name} field in cron expression")));
    }

    let mut mask: u64 = 0;
    for part in raw.split(',') {
        if part.is_empty() {
            return Err(cron_err(format!(
                "Empty list item in {field_name} field '{raw}'"
            )));
        }

        let (range_part, step) = match part.split_once('/') {
            Some((lhs, rhs)) => {
                if rhs.contains('/') {
                    return Err(cron_err(format!(
                        "Multiple '/' in {field_name} token '{part}'"
                    )));
                }
                let s = parse_u32_strict(rhs, field_name)?;
                if s == 0 {
                    return Err(cron_err(format!(
                        "Step value cannot be 0 in {field_name} token '{part}'"
                    )));
                }
                (lhs, Some(s))
            }
            None => (part, None),
        };

        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a_str, b_str)) = range_part.split_once('-') {
            if b_str.contains('-') {
                return Err(cron_err(format!(
                    "Invalid range syntax in {field_name} token '{part}'"
                )));
            }
            let a = parse_u32_strict(a_str, field_name)?;
            let b = parse_u32_strict(b_str, field_name)?;
            if a < min || a > max || b < min || b > max {
                return Err(cron_err(format!(
                    "Value out of range ({min}..={max}) in {field_name} token '{part}'"
                )));
            }
            if a > b {
                return Err(cron_err(format!(
                    "Reversed range ({a} > {b}) in {field_name} token '{part}'"
                )));
            }
            (a, b)
        } else {
            let v = parse_u32_strict(range_part, field_name)?;
            if v < min || v > max {
                return Err(cron_err(format!(
                    "Value {v} out of range ({min}..={max}) in {field_name} field"
                )));
            }
            // Standard Vixie cron: `v/step` means `v..=max` by `step`; bare `v` means `[v]`.
            if step.is_some() {
                (v, max)
            } else {
                (v, v)
            }
        };

        let stride = step.unwrap_or(1);
        let mut cur = start;
        while cur <= end {
            mask |= 1u64 << cur;
            cur = cur.saturating_add(stride);
        }
    }

    if mask == 0 {
        return Err(cron_err(format!(
            "Cron {field_name} field '{raw}' matched no valid values"
        )));
    }
    Ok(mask)
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

impl CronSchedule {
    /// Parses a standard 5-field cron expression: `minute hour day_of_month month day_of_week`.
    pub fn parse(expr: &str) -> AppResult<Self> {
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            return Err(cron_err("Cron expression cannot be empty"));
        }
        let fields: Vec<&str> = trimmed.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(cron_err(format!(
                "Cron expression must have exactly 5 fields (minute hour day_of_month month day_of_week), got {}",
                fields.len()
            )));
        }

        let minutes = parse_field_mask(fields[0], 0, 59, "minute")?;
        let hours = parse_field_mask(fields[1], 0, 23, "hour")? as u32;
        let days_of_month = parse_field_mask(fields[2], 1, 31, "day_of_month")? as u32;
        let months = parse_field_mask(fields[3], 1, 12, "month")? as u16;
        let raw_dow = parse_field_mask(fields[4], 0, 7, "day_of_week")?;

        // Normalize Sunday: bit 7 -> bit 0 (`0` and `7` are equivalent).
        let mut days_of_week = (raw_dow & 0x7f) as u8;
        if (raw_dow & (1u64 << 7)) != 0 {
            days_of_week |= 1u8 << 0;
        }

        Ok(Self {
            raw: trimmed.to_string(),
            minutes,
            hours,
            days_of_month,
            dom_is_wildcard: fields[2] == "*",
            months,
            days_of_week,
            dow_is_wildcard: fields[4] == "*",
        })
    }

    pub fn expression(&self) -> &str {
        &self.raw
    }

    fn matches_month(&self, month: u32) -> bool {
        (self.months & (1u16 << month)) != 0
    }

    fn matches_day(&self, year: i32, month: u32, day: u32) -> bool {
        let Some(date) = NaiveDate::from_ymd_opt(year, month, day) else {
            return false;
        };
        let dom_match = (self.days_of_month & (1u32 << day)) != 0;
        let dow_num = date.weekday().num_days_from_sunday(); // Sun=0 .. Sat=6
        let dow_match = (self.days_of_week & (1u8 << dow_num)) != 0;

        match (self.dom_is_wildcard, self.dow_is_wildcard) {
            (true, true) => true,
            (true, false) => dow_match,
            (false, true) => dom_match,
            // Standard Vixie cron: when both dom and dow are restricted, either match triggers.
            (false, false) => dom_match || dow_match,
        }
    }

    fn next_matching_minute(&self, from: u32) -> Option<u32> {
        (from..=59).find(|&m| (self.minutes & (1u64 << m)) != 0)
    }

    fn next_matching_hour(&self, from: u32) -> Option<u32> {
        (from..=23).find(|&h| (self.hours & (1u32 << h)) != 0)
    }

    fn next_matching_month(&self, from: u32) -> Option<u32> {
        (from..=12).find(|&m| self.matches_month(m))
    }

    /// Computes the next UTC Unix timestamp (in seconds) strictly after `now_unix`.
    pub fn next_after(&self, now_unix: i64) -> AppResult<Option<i64>> {
        let start_secs = now_unix
            .div_euclid(60)
            .checked_add(1)
            .and_then(|mins| mins.checked_mul(60))
            .ok_or_else(|| cron_err("Timestamp overflow while computing next cron trigger"))?;

        let start_dt = DateTime::<Utc>::from_timestamp(start_secs, 0)
            .ok_or_else(|| cron_err("Invalid base timestamp for cron calculation"))?;

        let start_year = start_dt.year();
        let max_year = start_year.saturating_add(MAX_SEARCH_YEARS);

        let mut year = start_year;
        let mut month = start_dt.month();
        let mut day = start_dt.day();
        let mut hour = start_dt.hour();
        let mut minute = start_dt.minute();

        while year <= max_year {
            // 1. Align month
            if !self.matches_month(month) {
                if let Some(next_m) = self.next_matching_month(month + 1) {
                    month = next_m;
                } else {
                    year += 1;
                    month = self.next_matching_month(1).ok_or_else(|| {
                        cron_err(format!("Cron '{}' has no valid month", self.raw))
                    })?;
                }
                day = 1;
                hour = 0;
                minute = 0;
                continue;
            }

            // 2. Align day within current month
            let max_day = days_in_month(year, month);
            if day > max_day || !self.matches_day(year, month, day) {
                let mut found_day = None;
                for candidate_day in day..=max_day {
                    if self.matches_day(year, month, candidate_day) {
                        found_day = Some(candidate_day);
                        break;
                    }
                }
                if let Some(d) = found_day {
                    if d != day {
                        day = d;
                        hour = 0;
                        minute = 0;
                    }
                } else {
                    month += 1;
                    if month > 12 {
                        year += 1;
                        month = 1;
                    }
                    day = 1;
                    hour = 0;
                    minute = 0;
                    continue;
                }
            }

            // 3. Align hour
            let Some(matched_hour) = self.next_matching_hour(hour) else {
                day += 1;
                hour = 0;
                minute = 0;
                continue;
            };
            if matched_hour != hour {
                hour = matched_hour;
                minute = 0;
            }

            // 4. Align minute
            let Some(matched_minute) = self.next_matching_minute(minute) else {
                hour += 1;
                if hour > 23 {
                    day += 1;
                    hour = 0;
                }
                minute = 0;
                continue;
            };
            minute = matched_minute;

            let naive = NaiveDate::from_ymd_opt(year, month, day)
                .and_then(|d| d.and_hms_opt(hour, minute, 0))
                .ok_or_else(|| cron_err("Constructed invalid calendar date during cron search"))?;
            return Ok(Some(naive.and_utc().timestamp()));
        }

        Err(cron_err(format!(
            "Cron expression '{}' does not match any valid calendar date within {MAX_SEARCH_YEARS} years",
            self.raw
        )))
    }
}

/// Computes the next UTC Unix timestamp (in seconds) strictly after `now_unix` for any
/// `ScheduleTrigger` (`Interval`, `Cron`, or `Once`).
/// Returns `Ok(None)` only for a valid `Once` trigger whose scheduled time has already passed.
pub fn compute_next_trigger(trigger: &ScheduleTrigger, now_unix: i64) -> AppResult<Option<i64>> {
    match trigger {
        ScheduleTrigger::Interval { secs } => {
            if *secs == 0 {
                return Err(AppError::coded(
                    "RUN-041",
                    ErrorClass::UserFixable,
                    "Schedule interval must be at least 1 second",
                ));
            }
            let next = now_unix.checked_add(i64::from(*secs)).ok_or_else(|| {
                AppError::coded(
                    "RUN-041",
                    ErrorClass::UserFixable,
                    "Schedule interval timestamp overflow",
                )
            })?;
            Ok(Some(next))
        }
        ScheduleTrigger::Cron { expr } => {
            let parsed = CronSchedule::parse(expr)?;
            parsed.next_after(now_unix)
        }
        ScheduleTrigger::Once { run_at } => {
            let trimmed = run_at.trim();
            let parsed = DateTime::parse_from_rfc3339(trimmed).map_err(|err| {
                AppError::coded(
                    "RUN-042",
                    ErrorClass::UserFixable,
                    format!("Invalid RFC 3339 timestamp '{trimmed}' for one-shot schedule: {err}"),
                )
            })?;
            let ts = parsed.timestamp();
            if ts > now_unix {
                Ok(Some(ts))
            } else {
                Ok(None)
            }
        }
    }
}

/// Validates a `ScheduleTrigger` eagerly (used on job save so invalid Cron/Interval/Once fails fast).
pub fn validate_schedule_trigger(trigger: &ScheduleTrigger) -> AppResult<()> {
    let now_unix = Utc::now().timestamp();
    compute_next_trigger(trigger, now_unix).map(|_| ())
}

/// Convenience helper returning the next trigger formatted as an RFC 3339 UTC timestamp string.
pub fn compute_next_trigger_rfc3339(
    trigger: &ScheduleTrigger,
    now_unix: i64,
) -> AppResult<Option<String>> {
    match compute_next_trigger(trigger, now_unix)? {
        Some(ts) => {
            let dt = DateTime::<Utc>::from_timestamp(ts, 0).ok_or_else(|| {
                cron_err(format!("Computed out-of-range Unix timestamp {ts}"))
            })?;
            Ok(Some(dt.to_rfc3339()))
        }
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc_ts(rfc3339: &str) -> i64 {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("valid test timestamp")
            .timestamp()
    }

    fn fmt_utc(ts: i64) -> String {
        DateTime::<Utc>::from_timestamp(ts, 0)
            .expect("valid ts")
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
    }

    #[test]
    fn cron_step_weekdays_and_sunday_0_7_equivalence() {
        // Every 5 minutes: rounds strictly to next multiple of 5 min
        let every5 = ScheduleTrigger::Cron {
            expr: "*/5 * * * *".to_string(),
        };
        let next = compute_next_trigger(&every5, utc_ts("2026-03-10T10:02:30Z"))
            .expect("every5")
            .expect("some");
        assert_eq!(fmt_utc(next), "2026-03-10T10:05:00Z");

        // Exact boundary 10:05:00 must advance to 10:10:00 (strictly after now)
        let next_boundary = compute_next_trigger(&every5, utc_ts("2026-03-10T10:05:00Z"))
            .expect("boundary")
            .expect("some");
        assert_eq!(fmt_utc(next_boundary), "2026-03-10T10:10:00Z");

        // `0 9 * * 1-5`: Friday 2026-03-13 09:00:00 -> Monday 2026-03-16 09:00:00
        let weekdays = ScheduleTrigger::Cron {
            expr: "0 9 * * 1-5".to_string(),
        };
        let next_wd = compute_next_trigger(&weekdays, utc_ts("2026-03-13T09:00:00Z"))
            .expect("weekdays")
            .expect("some");
        assert_eq!(fmt_utc(next_wd), "2026-03-16T09:00:00Z");

        // Sunday `0` and `7` equivalence: Saturday 2026-03-14 -> Sunday 2026-03-15 08:00:00
        let sun0 = compute_next_trigger(
            &ScheduleTrigger::Cron {
                expr: "0 8 * * 0".to_string(),
            },
            utc_ts("2026-03-14T12:00:00Z"),
        )
        .expect("sun0")
        .expect("some");
        let sun7 = compute_next_trigger(
            &ScheduleTrigger::Cron {
                expr: "0 8 * * 7".to_string(),
            },
            utc_ts("2026-03-14T12:00:00Z"),
        )
        .expect("sun7")
        .expect("some");
        assert_eq!(fmt_utc(sun0), "2026-03-15T08:00:00Z");
        assert_eq!(sun0, sun7);

        // Stepped range + comma list: `10-30/10 6,18 * * *`
        let stepped = ScheduleTrigger::Cron {
            expr: "10-30/10 6,18 * * *".to_string(),
        };
        assert_eq!(
            fmt_utc(
                compute_next_trigger(&stepped, utc_ts("2026-03-10T06:10:00Z"))
                    .expect("stepped")
                    .expect("some")
            ),
            "2026-03-10T06:20:00Z"
        );
        assert_eq!(
            fmt_utc(
                compute_next_trigger(&stepped, utc_ts("2026-03-10T06:30:00Z"))
                    .expect("stepped2")
                    .expect("some")
            ),
            "2026-03-10T18:10:00Z"
        );
    }

    #[test]
    fn cron_handles_cross_month_leap_year_feb_29_and_cross_year() {
        // Cross-month: Jan 31 23:30 -> Feb 1 00:00
        let monthly = ScheduleTrigger::Cron {
            expr: "0 0 1 * *".to_string(),
        };
        assert_eq!(
            fmt_utc(
                compute_next_trigger(&monthly, utc_ts("2026-01-31T23:30:00Z"))
                    .expect("cross-month")
                    .expect("some")
            ),
            "2026-02-01T00:00:00Z"
        );

        // Leap year Feb 29: `0 12 29 2 *`
        let leap = ScheduleTrigger::Cron {
            expr: "0 12 29 2 *".to_string(),
        };
        assert_eq!(
            fmt_utc(
                compute_next_trigger(&leap, utc_ts("2024-02-28T12:00:00Z"))
                    .expect("leap 2024")
                    .expect("some")
            ),
            "2024-02-29T12:00:00Z"
        );
        assert_eq!(
            fmt_utc(
                compute_next_trigger(&leap, utc_ts("2024-03-01T00:00:00Z"))
                    .expect("next leap 2028")
                    .expect("some")
            ),
            "2028-02-29T12:00:00Z"
        );

        // Cross-year: Dec 31 23:59:00 -> Jan 1 00:00:00 next year
        let new_year = ScheduleTrigger::Cron {
            expr: "0 0 1 1 *".to_string(),
        };
        assert_eq!(
            fmt_utc(
                compute_next_trigger(&new_year, utc_ts("2026-12-31T23:59:00Z"))
                    .expect("cross-year")
                    .expect("some")
            ),
            "2027-01-01T00:00:00Z"
        );
    }

    #[test]
    fn trigger_interval_once_and_invalid_cron_errors() {
        let now = utc_ts("2026-06-01T12:00:00Z");

        // Interval valid & zero rejected
        let iv = compute_next_trigger(&ScheduleTrigger::Interval { secs: 90 }, now)
            .expect("interval")
            .expect("some");
        assert_eq!(iv, now + 90);
        let zero_err = compute_next_trigger(&ScheduleTrigger::Interval { secs: 0 }, now)
            .expect_err("zero interval must fail");
        assert_eq!(zero_err.code(), "RUN-041");

        // Once future -> Some, past -> None, malformed -> RUN-042
        let once_future = compute_next_trigger(
            &ScheduleTrigger::Once {
                run_at: "2026-06-01T13:00:00Z".to_string(),
            },
            now,
        )
        .expect("once future");
        assert_eq!(once_future, Some(utc_ts("2026-06-01T13:00:00Z")));

        let once_past = compute_next_trigger(
            &ScheduleTrigger::Once {
                run_at: "2026-06-01T11:59:59Z".to_string(),
            },
            now,
        )
        .expect("once past");
        assert_eq!(once_past, None);

        let once_bad = compute_next_trigger(
            &ScheduleTrigger::Once {
                run_at: "not-a-timestamp".to_string(),
            },
            now,
        )
        .expect_err("malformed RFC3339 must fail");
        assert_eq!(once_bad.code(), "RUN-042");

        // Invalid cron expressions return explicit RUN-040 errors
        for bad_expr in [
            "",
            "* * * *",
            "* * * * * *",
            "*/0 * * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * 32 * *",
            "* * * 13 *",
            "* * * * 8",
            "5-2 * * * *",
            "1, * * * *",
            "abc * * * *",
            "0 0 31 2 *", // Feb 31 never exists
        ] {
            let err = compute_next_trigger(
                &ScheduleTrigger::Cron {
                    expr: bad_expr.to_string(),
                },
                now,
            )
            .expect_err(&format!("invalid cron '{bad_expr}' must return RUN-040"));
            assert_eq!(err.code(), "RUN-040", "unexpected code for '{bad_expr}'");
        }
    }
}
