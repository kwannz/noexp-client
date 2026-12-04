//! 职责：标准 5 段 UTC Cron 表达式解析与 `ScheduleTrigger` 下次触发时间计算。
//! 边界与依赖：位于 `crates/core/src/orchestrate`（Layer 3），仅依赖 `chrono` 与 `kernel`。
//! 核心不变量/约束：周日等价（`0`/`7`），精确处理闰年与跨月跨年，非法表达式显式返回 `RUN-040`/`RUN-041`/`RUN-042`。

use chrono::{DateTime, Datelike, NaiveDate, Timelike, Utc};
use kernel::{AppError, AppResult, ErrorClass, ScheduleTrigger};

const MAX_SEARCH_YEARS: i32 = 8;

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

fn parse_u32(raw: &str, name: &str) -> AppResult<u32> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(cron_err(format!(
            "Invalid {name} token '{raw}' in cron expression"
        )));
    }
    raw.parse::<u32>()
        .map_err(|_| cron_err(format!("Numeric overflow in {name} token '{raw}'")))
}

fn parse_field_mask(raw: &str, min: u32, max: u32, name: &str) -> AppResult<u64> {
    if raw.is_empty() {
        return Err(cron_err(format!("Empty {name} field in cron expression")));
    }
    let mut mask: u64 = 0;
    for part in raw.split(',') {
        if part.is_empty() {
            return Err(cron_err(format!("Empty list item in {name} field '{raw}'")));
        }
        let (range_part, step) = match part.split_once('/') {
            Some((_, rhs)) if rhs.contains('/') => {
                return Err(cron_err(format!("Multiple '/' in {name} token '{part}'")))
            }
            Some((lhs, rhs)) => {
                let s = parse_u32(rhs, name)?;
                if s == 0 {
                    return Err(cron_err(format!(
                        "Step value cannot be 0 in {name} token '{part}'"
                    )));
                }
                (lhs, Some(s))
            }
            None => (part, None),
        };
        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a_s, b_s)) = range_part.split_once('-') {
            if b_s.contains('-') {
                return Err(cron_err(format!(
                    "Invalid range syntax in {name} token '{part}'"
                )));
            }
            let (a, b) = (parse_u32(a_s, name)?, parse_u32(b_s, name)?);
            if !(min..=max).contains(&a) || !(min..=max).contains(&b) {
                return Err(cron_err(format!(
                    "Value out of range ({min}..={max}) in {name} token '{part}'"
                )));
            }
            if a > b {
                return Err(cron_err(format!(
                    "Reversed range ({a} > {b}) in {name} token '{part}'"
                )));
            }
            (a, b)
        } else {
            let v = parse_u32(range_part, name)?;
            if !(min..=max).contains(&v) {
                return Err(cron_err(format!(
                    "Value {v} out of range ({min}..={max}) in {name} field"
                )));
            }
            (v, if step.is_some() { max } else { v })
        };
        let mut cur = start;
        while cur <= end {
            mask |= 1u64 << cur;
            cur = cur.saturating_add(step.unwrap_or(1));
        }
    }
    (mask != 0)
        .then_some(mask)
        .ok_or_else(|| cron_err(format!("Cron {name} field '{raw}' matched no valid values")))
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        _ => 0,
    }
}

impl CronSchedule {
    pub fn parse(expr: &str) -> AppResult<Self> {
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            return Err(cron_err("Cron expression cannot be empty"));
        }
        let f: Vec<&str> = trimmed.split_whitespace().collect();
        if f.len() != 5 {
            return Err(cron_err(format!(
                "Cron expression must have exactly 5 fields, got {}",
                f.len()
            )));
        }
        let raw_dow = parse_field_mask(f[4], 0, 7, "day_of_week")?;
        let days_of_week = ((raw_dow & 0x7f) as u8) | u8::from((raw_dow & (1 << 7)) != 0);
        Ok(Self {
            raw: trimmed.into(),
            minutes: parse_field_mask(f[0], 0, 59, "minute")?,
            hours: parse_field_mask(f[1], 0, 23, "hour")? as u32,
            days_of_month: parse_field_mask(f[2], 1, 31, "day_of_month")? as u32,
            dom_is_wildcard: f[2] == "*",
            months: parse_field_mask(f[3], 1, 12, "month")? as u16,
            days_of_week,
            dow_is_wildcard: f[4] == "*",
        })
    }

    pub fn expression(&self) -> &str {
        &self.raw
    }

    fn matches_day(&self, year: i32, month: u32, day: u32) -> bool {
        let Some(date) = NaiveDate::from_ymd_opt(year, month, day) else {
            return false;
        };
        let dom = (self.days_of_month & (1 << day)) != 0;
        let dow = (self.days_of_week & (1 << date.weekday().num_days_from_sunday())) != 0;
        match (self.dom_is_wildcard, self.dow_is_wildcard) {
            (true, true) => true,
            (true, false) => dow,
            (false, true) => dom,
            (false, false) => dom || dow,
        }
    }

    pub fn next_after(&self, now_unix: i64) -> AppResult<Option<i64>> {
        let start_secs = now_unix
            .div_euclid(60)
            .checked_add(1)
            .and_then(|m| m.checked_mul(60))
            .ok_or_else(|| cron_err("Timestamp overflow while computing next cron trigger"))?;
        let dt = DateTime::<Utc>::from_timestamp(start_secs, 0)
            .ok_or_else(|| cron_err("Invalid base timestamp for cron calculation"))?;
        let (mut y, mut m, mut d, mut h, mut min) =
            (dt.year(), dt.month(), dt.day(), dt.hour(), dt.minute());
        let max_year = y.saturating_add(MAX_SEARCH_YEARS);

        while y <= max_year {
            if (self.months & (1 << m)) == 0 {
                if let Some(nm) = ((m + 1)..=12).find(|&x| (self.months & (1 << x)) != 0) {
                    m = nm;
                } else {
                    y += 1;
                    m = (1..=12)
                        .find(|&x| (self.months & (1 << x)) != 0)
                        .ok_or_else(|| cron_err("No valid month"))?;
                }
                (d, h, min) = (1, 0, 0);
                continue;
            }
            let max_d = days_in_month(y, m);
            if d > max_d || !self.matches_day(y, m, d) {
                if let Some(nd) = (d..=max_d).find(|&cd| self.matches_day(y, m, cd)) {
                    if nd != d {
                        (d, h, min) = (nd, 0, 0);
                    }
                } else {
                    m += 1;
                    if m > 12 {
                        (y, m) = (y + 1, 1);
                    }
                    (d, h, min) = (1, 0, 0);
                    continue;
                }
            }
            let Some(nh) = (h..=23).find(|&x| (self.hours & (1 << x)) != 0) else {
                (d, h, min) = (d + 1, 0, 0);
                continue;
            };
            if nh != h {
                (h, min) = (nh, 0);
            }
            let Some(nmin) = (min..=59).find(|&x| (self.minutes & (1 << x)) != 0) else {
                h += 1;
                if h > 23 {
                    (d, h) = (d + 1, 0);
                }
                min = 0;
                continue;
            };
            let naive = NaiveDate::from_ymd_opt(y, m, d)
                .and_then(|date| date.and_hms_opt(h, nmin, 0))
                .ok_or_else(|| cron_err("Constructed invalid calendar date during cron search"))?;
            return Ok(Some(naive.and_utc().timestamp()));
        }
        Err(cron_err(format!(
            "Cron expression '{}' does not match any valid calendar date within {MAX_SEARCH_YEARS} years",
            self.raw
        )))
    }
}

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
            now_unix
                .checked_add(i64::from(*secs))
                .map(Some)
                .ok_or_else(|| {
                    AppError::coded(
                        "RUN-041",
                        ErrorClass::UserFixable,
                        "Schedule interval timestamp overflow",
                    )
                })
        }
        ScheduleTrigger::Cron { expr } => CronSchedule::parse(expr)?.next_after(now_unix),
        ScheduleTrigger::Once { run_at } => {
            let trimmed = run_at.trim();
            let ts = DateTime::parse_from_rfc3339(trimmed)
                .map_err(|e| {
                    AppError::coded(
                        "RUN-042",
                        ErrorClass::UserFixable,
                        format!(
                            "Invalid RFC 3339 timestamp '{trimmed}' for one-shot schedule: {e}"
                        ),
                    )
                })?
                .timestamp();
            Ok((ts > now_unix).then_some(ts))
        }
    }
}

pub fn compute_next_trigger_rfc3339(
    trigger: &ScheduleTrigger,
    now_unix: i64,
) -> AppResult<Option<String>> {
    compute_next_trigger(trigger, now_unix)?
        .map(|ts| {
            DateTime::<Utc>::from_timestamp(ts, 0)
                .map(|dt| dt.to_rfc3339())
                .ok_or_else(|| cron_err(format!("Computed out-of-range Unix timestamp {ts}")))
        })
        .transpose()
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
