//! Goal Phase 1 & 3 SQLite persistence: Skills/Tags, Feedback/Monitor Dashboard, Version Milestones.

use chrono::{Duration, Utc};
use rusqlite::{params, Row};
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{
    AppError, AppResult, Conversation, ErrorHotspot, FeedbackReport, FeedbackStatus, MetricBucket,
    MonitorDashboardSnapshot, ScenarioPreset, SkillCategory, VersionMilestone,
};

pub(crate) fn category_str(cat: SkillCategory) -> &'static str {
    match cat {
        SkillCategory::General => "general",
        SkillCategory::Research => "research",
        SkillCategory::Development => "development",
        SkillCategory::Operations => "operations",
        SkillCategory::Analysis => "analysis",
        SkillCategory::Custom => "custom",
    }
}

fn feedback_status_str(st: FeedbackStatus) -> &'static str {
    match st {
        FeedbackStatus::Open => "open",
        FeedbackStatus::Triaged => "triaged",
        FeedbackStatus::Resolved => "resolved",
    }
}

fn parse_feedback_status(raw: &str) -> FeedbackStatus {
    match raw {
        "triaged" => FeedbackStatus::Triaged,
        "resolved" => FeedbackStatus::Resolved,
        _ => FeedbackStatus::Open,
    }
}

pub(crate) fn parse_str_list(raw: &str, col: &str) -> Vec<String> {
    match serde_json::from_str::<Vec<String>>(raw) {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!(code = "STO-025", column = col, error = %err, "Failed to parse JSON string list");
            Vec::new()
        }
    }
}

pub(crate) fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in tags {
        let clean = raw.trim().to_lowercase();
        if !clean.is_empty() && !out.contains(&clean) {
            out.push(clean);
        }
    }
    out
}

impl SqliteStore {
    // --- Skills & Conversation Tags ---

    pub fn save_preset(&self, preset: &ScenarioPreset) -> AppResult<ScenarioPreset> {
        let title = preset.title.trim();
        if title.is_empty() {
            return Err(AppError::InvalidInput("Skill preset title cannot be empty".to_string()));
        }
        let id = if preset.id.trim().is_empty() {
            format!("skill-{}", Uuid::new_v4().simple())
        } else {
            preset.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let tags = normalize_tags(&preset.tags);
        let version = if preset.version.trim().is_empty() {
            "1.0.0".to_string()
        } else {
            preset.version.trim().to_string()
        };
        let tools_json = serde_json::to_string(&preset.enabled_tools)?;
        let tags_json = serde_json::to_string(&tags)?;
        let allowed_json = serde_json::to_string(&preset.allowed_tools)?;
        let checklist_json = serde_json::to_string(&preset.checklist)?;

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO scenario_presets (
                id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model,
                sort_order, builtin_version, is_custom,
                category, tags_json, version, recommended_role, allowed_tools_json,
                checklist_json, usage_count, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 100, 0, 1, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                subtitle = excluded.subtitle,
                icon = excluded.icon,
                system_prompt = excluded.system_prompt,
                enabled_tools_json = excluded.enabled_tools_json,
                default_model = excluded.default_model,
                is_custom = 1,
                category = excluded.category,
                tags_json = excluded.tags_json,
                version = excluded.version,
                recommended_role = excluded.recommended_role,
                allowed_tools_json = excluded.allowed_tools_json,
                checklist_json = excluded.checklist_json,
                updated_at = excluded.updated_at",
            params![
                id,
                title,
                preset.subtitle.trim(),
                if preset.icon.trim().is_empty() { "sparkles" } else { preset.icon.trim() },
                preset.system_prompt,
                tools_json,
                preset.default_model.trim(),
                category_str(preset.category),
                tags_json,
                version,
                preset.recommended_role.as_deref(),
                allowed_json,
                checklist_json,
                i64::from(preset.usage_count),
                now,
            ],
        )
        .db()?;
        drop(conn);
        self.get_preset(&id)?
            .ok_or_else(|| AppError::Storage(format!("Saved preset disappeared: {id}")))
    }

    pub fn delete_preset(&self, preset_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM scenario_presets WHERE id = ?1", params![preset_id])
            .db()?;
        Ok(affected > 0)
    }

    pub fn increment_preset_usage(&self, preset_id: &str) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE scenario_presets SET usage_count = usage_count + 1, updated_at = ?2 WHERE id = ?1",
            params![preset_id, now],
        )
        .db()?;
        Ok(())
    }

    pub fn update_conversation_tags(
        &self,
        conversation_id: &str,
        tags: &[String],
    ) -> AppResult<Conversation> {
        let normalized = normalize_tags(tags);
        let tags_json = serde_json::to_string(&normalized)?;
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "UPDATE conversations SET tags_json = ?1, updated_at = ?2 WHERE id = ?3",
                params![tags_json, now, conversation_id],
            )
            .db()?;
        drop(conn);
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        self.get_conversation(conversation_id)
    }

    // --- Feedback & Telemetry Monitor ---

    pub fn save_feedback(&self, report: &FeedbackReport) -> AppResult<FeedbackReport> {
        let title = report.title.trim();
        if title.is_empty() {
            return Err(AppError::InvalidInput("Feedback title cannot be empty".to_string()));
        }
        let id = if report.id.trim().is_empty() {
            format!("fb-{}", Uuid::new_v4().simple())
        } else {
            report.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let created_at = if report.created_at.trim().is_empty() {
            now.clone()
        } else {
            report.created_at.clone()
        };
        let tags = normalize_tags(&report.tags);
        let tags_json = serde_json::to_string(&tags)?;
        let line_i64 = report.source_line.map(i64::from);

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO feedback_reports (
                id, title, description, error_code, source_file, source_line, module_path,
                run_id, conversation_id, tags_json, status, platform, app_version,
                diagnostics_json, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                description = excluded.description,
                tags_json = excluded.tags_json,
                status = excluded.status,
                diagnostics_json = excluded.diagnostics_json,
                updated_at = excluded.updated_at",
            params![
                id,
                title,
                report.description,
                report.error_code.as_deref(),
                report.source_file.as_deref(),
                line_i64,
                report.module_path.as_deref(),
                report.run_id.as_deref(),
                report.conversation_id.as_deref(),
                tags_json,
                feedback_status_str(report.status),
                report.platform,
                report.app_version,
                report.diagnostics_json,
                created_at,
                now,
            ],
        )
        .db()?;
        let saved = conn
            .query_row(
                "SELECT id, title, description, error_code, source_file, source_line, module_path,
                        run_id, conversation_id, tags_json, status, platform, app_version,
                        diagnostics_json, created_at, updated_at
                 FROM feedback_reports WHERE id = ?1",
                params![id],
                row_to_feedback,
            )
            .db()?;
        Ok(saved)
    }

    pub fn list_feedback(
        &self,
        status: Option<FeedbackStatus>,
        tag: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<FeedbackReport>> {
        let cap = limit.clamp(1, 500) as i64;
        let tag_filter = tag.map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, description, error_code, source_file, source_line, module_path,
                        run_id, conversation_id, tags_json, status, platform, app_version,
                        diagnostics_json, created_at, updated_at
                 FROM feedback_reports
                 WHERE (?1 IS NULL OR status = ?1)
                 ORDER BY created_at DESC
                 LIMIT ?2",
            )
            .db()?;
        let status_param = status.map(feedback_status_str);
        let rows = stmt.query_map(params![status_param, cap], row_to_feedback).db()?;
        let mut out = Vec::new();
        for row in rows {
            let item = row.db()?;
            if let Some(ref tf) = tag_filter {
                if !item.tags.iter().any(|t| t == tf) {
                    continue;
                }
            }
            out.push(item);
        }
        Ok(out)
    }

    pub fn update_feedback_status(
        &self,
        feedback_id: &str,
        status: FeedbackStatus,
    ) -> AppResult<FeedbackReport> {
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        let affected = conn
            .execute(
                "UPDATE feedback_reports SET status = ?1, updated_at = ?2 WHERE id = ?3",
                params![feedback_status_str(status), now, feedback_id],
            )
            .db()?;
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Feedback not found: {feedback_id}"
            )));
        }
        conn.query_row(
            "SELECT id, title, description, error_code, source_file, source_line, module_path,
                    run_id, conversation_id, tags_json, status, platform, app_version,
                    diagnostics_json, created_at, updated_at
             FROM feedback_reports WHERE id = ?1",
            params![feedback_id],
            row_to_feedback,
        )
        .db()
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
        let now = Utc::now().to_rfc3339();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO telemetry_events (
                event, error_code, source_file, source_line, module_path,
                duration_ms, tokens, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                event,
                error_code,
                source_file,
                source_line.map(i64::from),
                module_path,
                i64::from(duration_ms),
                i64::from(tokens),
                now,
            ],
        )
        .db()?;
        Ok(())
    }

    pub fn query_monitor_dashboard(&self, window_hours: u32) -> AppResult<MonitorDashboardSnapshot> {
        let hours = i64::from(window_hours.clamp(1, 720));
        let since = (Utc::now() - Duration::hours(hours)).to_rfc3339();
        let conn = self.lock_conn()?;

        let (tel_runs_i, tel_failed_i, tel_tokens_i, avg_ms_f): (i64, i64, i64, f64) = conn
            .query_row(
                "SELECT
                    COUNT(*),
                    COALESCE(SUM(CASE WHEN error_code IS NOT NULL AND error_code != '' THEN 1 ELSE 0 END), 0),
                    COALESCE(SUM(tokens), 0),
                    COALESCE(AVG(NULLIF(duration_ms, 0)), 0.0)
                 FROM telemetry_events
                 WHERE created_at >= ?1",
                params![since],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .db()?;

        let (trace_runs_i, trace_failed_i): (i64, i64) = conn
            .query_row(
                "SELECT
                    COUNT(DISTINCT run_id),
                    COUNT(DISTINCT CASE WHEN phase = 'failed' OR (error_code IS NOT NULL AND error_code != '') THEN run_id END)
                 FROM run_trace
                 WHERE ts >= ?1 AND conversation_id != 'system'",
                params![since],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .db()?;

        let msg_tokens_i: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(token_count), 0) FROM message_nodes WHERE created_at >= ?1",
                params![since],
                |r| r.get(0),
            )
            .db()?;

        let open_feedback_i: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM feedback_reports WHERE status != 'resolved'",
                [],
                |r| r.get(0),
            )
            .db()?;

        // Aggregate Top error hotspots across both runtime `telemetry_events` and user `feedback_reports`.
        let mut hs_stmt = conn
            .prepare(
                "SELECT error_code, source_file, source_line, module_path, COUNT(*) AS cnt, MAX(seen_at) AS last_seen
                 FROM (
                     SELECT error_code, source_file, source_line, module_path, created_at AS seen_at
                     FROM telemetry_events
                     WHERE created_at >= ?1 AND error_code IS NOT NULL AND error_code != ''
                     UNION ALL
                     SELECT error_code, source_file, source_line, module_path, created_at AS seen_at
                     FROM feedback_reports
                     WHERE created_at >= ?1 AND error_code IS NOT NULL AND error_code != ''
                 )
                 GROUP BY error_code, source_file, source_line, module_path
                 ORDER BY cnt DESC, last_seen DESC
                 LIMIT 20",
            )
            .db()?;
        let hs_rows = hs_stmt
            .query_map(params![since], |r| {
                let line_opt: Option<i64> = r.get(2)?;
                let cnt: i64 = r.get(4)?;
                Ok(ErrorHotspot {
                    error_code: r.get(0)?,
                    source_file: r.get(1)?,
                    source_line: line_opt.and_then(|v| u32::try_from(v).ok()),
                    module_path: r.get(3)?,
                    count: u32::try_from(cnt.max(0)).unwrap_or(0),
                    last_seen_at: r.get(5)?,
                })
            })
            .db()?;
        let mut hotspots = Vec::new();
        for row in hs_rows {
            hotspots.push(row.db()?);
        }

        let mut b_stmt = conn
            .prepare(
                "SELECT substr(created_at, 1, 13) AS bucket,
                        COUNT(*),
                        COALESCE(SUM(CASE WHEN error_code IS NOT NULL AND error_code != '' THEN 1 ELSE 0 END), 0),
                        COALESCE(SUM(tokens), 0),
                        COALESCE(AVG(NULLIF(duration_ms, 0)), 0.0)
                 FROM telemetry_events
                 WHERE created_at >= ?1
                 GROUP BY bucket
                 ORDER BY bucket ASC
                 LIMIT 48",
            )
            .db()?;
        let b_rows = b_stmt
            .query_map(params![since], |r| {
                let rc: i64 = r.get(1)?;
                let ec: i64 = r.get(2)?;
                let tk: i64 = r.get(3)?;
                let avg: f64 = r.get(4)?;
                Ok(MetricBucket {
                    label: r.get(0)?,
                    run_count: u32::try_from(rc.max(0)).unwrap_or(0),
                    error_count: u32::try_from(ec.max(0)).unwrap_or(0),
                    total_tokens: u32::try_from(tk.max(0)).unwrap_or(0),
                    avg_duration_ms: avg.max(0.0).round() as u32,
                })
            })
            .db()?;
        let mut buckets = Vec::new();
        for row in b_rows {
            buckets.push(row.db()?);
        }
        drop(b_stmt);

        if buckets.is_empty() && trace_runs_i > 0 {
            let mut tb_stmt = conn
                .prepare(
                    "SELECT substr(ts, 1, 13) AS bucket,
                            COUNT(DISTINCT run_id),
                            COUNT(DISTINCT CASE WHEN phase = 'failed' OR (error_code IS NOT NULL AND error_code != '') THEN run_id END)
                     FROM run_trace
                     WHERE ts >= ?1 AND conversation_id != 'system'
                     GROUP BY bucket
                     ORDER BY bucket ASC
                     LIMIT 48",
                )
                .db()?;
            let tb_rows = tb_stmt
                .query_map(params![since], |r| {
                    let rc: i64 = r.get(1)?;
                    let ec: i64 = r.get(2)?;
                    Ok(MetricBucket {
                        label: r.get(0)?,
                        run_count: u32::try_from(rc.max(0)).unwrap_or(0),
                        error_count: u32::try_from(ec.max(0)).unwrap_or(0),
                        total_tokens: 0,
                        avg_duration_ms: 0,
                    })
                })
                .db()?;
            for row in tb_rows {
                buckets.push(row.db()?);
            }
        }

        drop(hs_stmt);
        drop(conn);
        let recent_feedback = self.list_feedback(None, None, 10)?;

        let total_runs_i = tel_runs_i.max(trace_runs_i);
        let failed_runs_i = tel_failed_i.max(trace_failed_i);
        let total_tokens_i = if tel_tokens_i > 0 {
            tel_tokens_i
        } else {
            msg_tokens_i
        };

        Ok(MonitorDashboardSnapshot {
            total_runs: u32::try_from(total_runs_i.max(0)).unwrap_or(0),
            failed_runs: u32::try_from(failed_runs_i.max(0)).unwrap_or(0),
            open_feedback: u32::try_from(open_feedback_i.max(0)).unwrap_or(0),
            total_tokens: u32::try_from(total_tokens_i.max(0)).unwrap_or(0),
            avg_run_ms: avg_ms_f.max(0.0).round() as u32,
            hotspots,
            buckets,
            recent_feedback,
            generated_at: Utc::now().to_rfc3339(),
        })
    }

    // --- Version Milestones ---

    pub fn list_version_milestones(&self) -> AppResult<Vec<VersionMilestone>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT version, tag, title, summary, released_at, changes_json
                 FROM version_milestones
                 ORDER BY released_at DESC, version DESC",
            )
            .db()?;
        let rows = stmt
            .query_map([], |r| {
                let changes_raw: String = r.get(5)?;
                Ok(VersionMilestone {
                    version: r.get(0)?,
                    tag: r.get(1)?,
                    title: r.get(2)?,
                    summary: r.get(3)?,
                    released_at: r.get(4)?,
                    changes: parse_str_list(&changes_raw, "changes_json"),
                })
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    pub fn save_version_milestone(&self, milestone: &VersionMilestone) -> AppResult<VersionMilestone> {
        if milestone.version.trim().is_empty() {
            return Err(AppError::InvalidInput("Milestone version cannot be empty".to_string()));
        }
        let changes_json = serde_json::to_string(&milestone.changes)?;
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO version_milestones (version, tag, title, summary, released_at, changes_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(version) DO UPDATE SET
                tag = excluded.tag,
                title = excluded.title,
                summary = excluded.summary,
                released_at = excluded.released_at,
                changes_json = excluded.changes_json",
            params![
                milestone.version.trim(),
                milestone.tag.trim(),
                milestone.title.trim(),
                milestone.summary,
                milestone.released_at,
                changes_json,
            ],
        )
        .db()?;
        Ok(milestone.clone())
    }
}

fn row_to_feedback(row: &Row<'_>) -> rusqlite::Result<FeedbackReport> {
    let line_opt: Option<i64> = row.get(5)?;
    let tags_raw: String = row.get(9)?;
    let status_raw: String = row.get(10)?;
    Ok(FeedbackReport {
        id: row.get(0)?,
        title: row.get(1)?,
        description: row.get(2)?,
        error_code: row.get(3)?,
        source_file: row.get(4)?,
        source_line: line_opt.and_then(|v| u32::try_from(v).ok()),
        module_path: row.get(6)?,
        run_id: row.get(7)?,
        conversation_id: row.get(8)?,
        tags: parse_str_list(&tags_raw, "feedback_reports.tags_json"),
        status: parse_feedback_status(&status_raw),
        platform: row.get(11)?,
        app_version: row.get(12)?,
        diagnostics_json: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
    })
}
