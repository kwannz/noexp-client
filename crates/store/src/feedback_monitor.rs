//! 职责：管理反馈工单（`feedback_reports`）、本地监控聚合面板（`telemetry_events` + `run_trace`）与版本里程碑（`version_milestones`）持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo::SqliteRepo`、`crate::json_column::decode_or` 与 `kernel::FeedbackStatus`。
//! 核心不变量/约束：所有监控指标均实时聚合自本地真实 SQLite 运行记录与反馈，零硬编码假数据。

use chrono::{Duration, Utc};
use kernel::{AppError, AppResult, FeedbackStatus};
use rusqlite::{params, Row};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::repo::{
    decode_or, exec_bool, filter_by_tag, id_or_new, normalize_tags, now_iso, query_vec,
    require_non_empty, str_enum, ts_or_now, RowExt, SqliteRepo,
};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackReport {
    pub id: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub error_code: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub source_file: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub source_line: Option<u32>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub module_path: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub status: FeedbackStatus,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub diagnostics_json: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub remote_ticket_id: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub remote_status: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub remote_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ErrorHotspot {
    pub error_code: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub source_file: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub source_line: Option<u32>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub module_path: Option<String>,
    pub count: u32,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MetricBucket {
    pub label: String,
    pub run_count: u32,
    pub error_count: u32,
    pub total_tokens: u32,
    pub avg_duration_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MonitorDashboardSnapshot {
    pub total_runs: u32,
    pub failed_runs: u32,
    pub open_feedback: u32,
    pub total_tokens: u32,
    pub avg_run_ms: u32,
    pub hotspots: Vec<ErrorHotspot>,
    pub buckets: Vec<MetricBucket>,
    pub recent_feedback: Vec<FeedbackReport>,
    pub generated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VersionMilestone {
    pub version: String,
    pub tag: String,
    pub title: String,
    pub summary: String,
    pub released_at: String,
    #[serde(default)]
    pub changes: Vec<String>,
}

const FEEDBACK_REPO: SqliteRepo<FeedbackReport> = SqliteRepo {
    table: "feedback_reports",
    pk: "id",
    cols: "id, title, description, error_code, source_file, source_line, module_path, run_id, conversation_id, tags_json, status, platform, app_version, diagnostics_json, created_at, updated_at",
    order_by: "created_at DESC",
    label: "Feedback",
    map: map_feedback,
};

const MILESTONE_REPO: SqliteRepo<VersionMilestone> = SqliteRepo {
    table: "version_milestones",
    pk: "version",
    cols: "version, tag, title, summary, released_at, changes_json",
    order_by: "released_at DESC, version DESC",
    label: "Milestone",
    map: map_milestone,
};

str_enum!(feedback_status_str, parse_feedback_status, FeedbackStatus, default = FeedbackStatus::Open;
    FeedbackStatus::Open => "open" => FeedbackStatus::Open,
    FeedbackStatus::Triaged => "triaged" => FeedbackStatus::Triaged,
    FeedbackStatus::Resolved => "resolved" => FeedbackStatus::Resolved,
);

fn extract_remote_delivery(
    diagnostics_json: &str,
) -> (Option<String>, Option<String>, Option<String>) {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(diagnostics_json) else {
        return (None, None, None);
    };
    let Some(delivery) = val.get("remoteDelivery") else {
        return (None, None, None);
    };
    let field = |k: &str| {
        delivery
            .get(k)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    (field("ticketId"), field("status"), field("error"))
}

fn map_feedback(row: &Row<'_>) -> AppResult<FeedbackReport> {
    let diagnostics_json: String = row.col(13)?;
    let (remote_ticket_id, remote_status, remote_error) =
        extract_remote_delivery(&diagnostics_json);
    Ok(FeedbackReport {
        id: row.col(0)?,
        title: row.col(1)?,
        description: row.col(2)?,
        error_code: row.col(3)?,
        source_file: row.col(4)?,
        source_line: row.opt_u32_col(5)?,
        module_path: row.col(6)?,
        run_id: row.col(7)?,
        conversation_id: row.col(8)?,
        tags: decode_or(
            &row.col::<String>(9)?,
            "feedback_reports.tags_json",
            Vec::new,
        ),
        status: parse_feedback_status(&row.col::<String>(10)?),
        platform: row.col(11)?,
        app_version: row.col(12)?,
        diagnostics_json,
        remote_ticket_id,
        remote_status,
        remote_error,
        created_at: row.col(14)?,
        updated_at: row.col(15)?,
    })
}

fn map_milestone(row: &Row<'_>) -> AppResult<VersionMilestone> {
    Ok(VersionMilestone {
        version: row.col(0)?,
        tag: row.col(1)?,
        title: row.col(2)?,
        summary: row.col(3)?,
        released_at: row.col(4)?,
        changes: decode_or(
            &row.col::<String>(5)?,
            "version_milestones.changes_json",
            Vec::new,
        ),
    })
}

fn clamp_u32(v: i64) -> u32 {
    u32::try_from(v.max(0)).unwrap_or(0)
}

impl SqliteStore {
    pub fn save_feedback(&self, report: &FeedbackReport) -> AppResult<FeedbackReport> {
        let title = require_non_empty(&report.title, "Feedback title cannot be empty")?;
        let id = id_or_new(&report.id, "fb-");
        let now = now_iso();
        let tags_json = serde_json::to_string(&normalize_tags(&report.tags))?;
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO feedback_reports (
                    id, title, description, error_code, source_file, source_line, module_path,
                    run_id, conversation_id, tags_json, status, platform, app_version,
                    diagnostics_json, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                 ON CONFLICT(id) DO UPDATE SET
                    title = excluded.title, description = excluded.description, tags_json = excluded.tags_json,
                    status = excluded.status, diagnostics_json = excluded.diagnostics_json, updated_at = excluded.updated_at",
                params![
                    id, title, report.description, report.error_code.as_deref(), report.source_file.as_deref(),
                    report.source_line.map(i64::from), report.module_path.as_deref(), report.run_id.as_deref(),
                    report.conversation_id.as_deref(), tags_json, feedback_status_str(report.status),
                    report.platform, report.app_version, report.diagnostics_json,
                    ts_or_now(&report.created_at, &now), now,
                ],
            )
            .db()?;
            FEEDBACK_REPO.get(c, &id)
        })
    }

    pub fn list_feedback(
        &self,
        status: Option<FeedbackStatus>,
        tag: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<FeedbackReport>> {
        let cap = limit.clamp(1, 500) as i64;
        let sql = format!(
            "SELECT {} FROM feedback_reports WHERE (?1 IS NULL OR status = ?1) ORDER BY created_at DESC LIMIT ?2",
            FEEDBACK_REPO.cols
        );
        let items = self.with_read(|c| {
            query_vec(
                c,
                &sql,
                params![status.map(feedback_status_str), cap],
                map_feedback,
            )
        })?;
        Ok(filter_by_tag(items, tag, |it| &it.tags))
    }

    pub fn get_feedback(&self, feedback_id: &str) -> AppResult<FeedbackReport> {
        self.with_read(|c| FEEDBACK_REPO.get(c, feedback_id))
    }

    pub fn delete_feedback_report(&self, id: &str) -> AppResult<bool> {
        self.with_conn(|c| FEEDBACK_REPO.delete(c, id))
    }

    pub fn update_feedback_diagnostics(
        &self,
        feedback_id: &str,
        diagnostics_json: &str,
    ) -> AppResult<FeedbackReport> {
        let now = now_iso();
        self.with_conn(|c| {
            if !exec_bool(
                c,
                "UPDATE feedback_reports SET diagnostics_json = ?1, updated_at = ?2 WHERE id = ?3",
                params![diagnostics_json, now, feedback_id],
            )? {
                return Err(AppError::NotFound(format!(
                    "Feedback not found: {feedback_id}"
                )));
            }
            FEEDBACK_REPO.get(c, feedback_id)
        })
    }

    pub fn update_feedback_status(
        &self,
        feedback_id: &str,
        status: FeedbackStatus,
    ) -> AppResult<FeedbackReport> {
        self.with_conn(|c| {
            if !exec_bool(
                c,
                "UPDATE feedback_reports SET status = ?1, updated_at = ?2 WHERE id = ?3",
                params![feedback_status_str(status), now_iso(), feedback_id],
            )? {
                return Err(AppError::NotFound(format!(
                    "Feedback not found: {feedback_id}"
                )));
            }
            FEEDBACK_REPO.get(c, feedback_id)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_telemetry_metric(
        &self,
        event: &str,
        error_code: Option<&str>,
        source_file: Option<&str>,
        source_line: Option<u32>,
        module_path: Option<&str>,
        duration_ms: u32,
        tokens: u32,
    ) -> AppResult<()> {
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO telemetry_events (event, error_code, source_file, source_line, module_path, duration_ms, tokens, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![event, error_code, source_file, source_line.map(i64::from), module_path, i64::from(duration_ms), i64::from(tokens), now_iso()],
            )
            .db()
            .map(|_| ())
        })
    }

    pub fn query_monitor_dashboard(
        &self,
        window_hours: u32,
    ) -> AppResult<MonitorDashboardSnapshot> {
        let since =
            (Utc::now() - Duration::hours(i64::from(window_hours.clamp(1, 720)))).to_rfc3339();
        let (total_runs, failed_runs, open_feedback, total_tokens, avg_run_ms, hotspots, buckets) =
            self.with_read(|c| {
                let (tel_runs, tel_failed, tel_tokens, avg_ms): (i64, i64, i64, f64) = c
                    .query_row(
                        "SELECT COUNT(*), COALESCE(SUM(CASE WHEN error_code IS NOT NULL AND error_code != '' THEN 1 ELSE 0 END), 0),
                                COALESCE(SUM(tokens), 0), COALESCE(AVG(NULLIF(duration_ms, 0)), 0.0)
                         FROM telemetry_events WHERE created_at >= ?1",
                        params![since],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .db()?;
                let (trace_runs, trace_failed): (i64, i64) = c
                    .query_row(
                        "SELECT COUNT(DISTINCT run_id),
                                COUNT(DISTINCT CASE WHEN phase = 'failed' OR (error_code IS NOT NULL AND error_code != '') THEN run_id END)
                         FROM run_trace WHERE ts >= ?1 AND conversation_id != 'system'",
                        params![since],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .db()?;
                let msg_tokens: i64 = c
                    .query_row("SELECT COALESCE(SUM(token_count), 0) FROM message_nodes WHERE created_at >= ?1", params![since], |r| r.get(0))
                    .db()?;
                let open_fb: i64 = c
                    .query_row("SELECT COUNT(*) FROM feedback_reports WHERE status != 'resolved'", [], |r| r.get(0))
                    .db()?;
                let hotspots = query_vec(
                    c,
                    "SELECT error_code, source_file, source_line, module_path, COUNT(*) AS cnt, MAX(seen_at) AS last_seen
                     FROM (
                         SELECT error_code, source_file, source_line, module_path, created_at AS seen_at
                         FROM telemetry_events WHERE created_at >= ?1 AND error_code IS NOT NULL AND error_code != ''
                         UNION ALL
                         SELECT error_code, source_file, source_line, module_path, created_at AS seen_at
                         FROM feedback_reports WHERE created_at >= ?1 AND error_code IS NOT NULL AND error_code != ''
                     ) GROUP BY error_code, source_file, source_line, module_path ORDER BY cnt DESC, last_seen DESC LIMIT 20",
                    params![since],
                    |r| Ok(ErrorHotspot {
                        error_code: r.col(0)?,
                        source_file: r.col(1)?,
                        source_line: r.opt_u32_col(2)?,
                        module_path: r.col(3)?,
                        count: r.u32_col(4)?,
                        last_seen_at: r.col(5)?,
                    }),
                )?;
                let mut buckets = query_vec(
                    c,
                    "SELECT substr(created_at, 1, 13) AS bucket, COUNT(*),
                            COALESCE(SUM(CASE WHEN error_code IS NOT NULL AND error_code != '' THEN 1 ELSE 0 END), 0),
                            COALESCE(SUM(tokens), 0), COALESCE(AVG(NULLIF(duration_ms, 0)), 0.0)
                     FROM telemetry_events WHERE created_at >= ?1 GROUP BY bucket ORDER BY bucket ASC LIMIT 48",
                    params![since],
                    |r| Ok(MetricBucket {
                        label: r.col(0)?,
                        run_count: r.u32_col(1)?,
                        error_count: r.u32_col(2)?,
                        total_tokens: r.u32_col(3)?,
                        avg_duration_ms: r.col::<f64>(4)?.max(0.0).round() as u32,
                    }),
                )?;
                if buckets.is_empty() && trace_runs > 0 {
                    buckets = query_vec(
                        c,
                        "SELECT substr(ts, 1, 13) AS bucket, COUNT(DISTINCT run_id),
                                COUNT(DISTINCT CASE WHEN phase = 'failed' OR (error_code IS NOT NULL AND error_code != '') THEN run_id END)
                         FROM run_trace WHERE ts >= ?1 AND conversation_id != 'system' GROUP BY bucket ORDER BY bucket ASC LIMIT 48",
                        params![since],
                        |r| Ok(MetricBucket {
                            label: r.col(0)?,
                            run_count: r.u32_col(1)?,
                            error_count: r.u32_col(2)?,
                            total_tokens: 0,
                            avg_duration_ms: 0,
                        }),
                    )?;
                }
                let tokens = if tel_tokens > 0 { tel_tokens } else { msg_tokens };
                Ok((
                    clamp_u32(tel_runs.max(trace_runs)),
                    clamp_u32(tel_failed.max(trace_failed)),
                    clamp_u32(open_fb),
                    clamp_u32(tokens),
                    avg_ms.max(0.0).round() as u32,
                    hotspots,
                    buckets,
                ))
            })?;
        Ok(MonitorDashboardSnapshot {
            total_runs,
            failed_runs,
            open_feedback,
            total_tokens,
            avg_run_ms,
            hotspots,
            buckets,
            recent_feedback: self.list_feedback(None, None, 10)?,
            generated_at: now_iso(),
        })
    }

    pub fn list_version_milestones(&self) -> AppResult<Vec<VersionMilestone>> {
        self.with_read(|c| MILESTONE_REPO.list(c))
    }

    pub fn save_version_milestone(
        &self,
        milestone: &VersionMilestone,
    ) -> AppResult<VersionMilestone> {
        let version = require_non_empty(&milestone.version, "Milestone version cannot be empty")?;
        let changes_json = serde_json::to_string(&milestone.changes)?;
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO version_milestones (version, tag, title, summary, released_at, changes_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(version) DO UPDATE SET
                    tag = excluded.tag, title = excluded.title, summary = excluded.summary,
                    released_at = excluded.released_at, changes_json = excluded.changes_json",
                params![version, milestone.tag.trim(), milestone.title.trim(), milestone.summary, milestone.released_at, changes_json],
            )
            .db()?;
            Ok(milestone.clone())
        })
    }
}
