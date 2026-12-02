//! Surgical local file patch tool (`workspace_edit_file`) (Card 3.5 / M19 / R13, Layer 1).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER = 1`): imports only `crate::guard`, sibling
//! `crate::tools::workspace_tools`, `kernel`, `serde`/`serde_json`, `uuid`, and `std`.
//!
//! Safety invariants:
//! - Enforces `evaluate_workspace_action(WriteFile)` (Plan -> `PRM-010`, path escape -> `GRD-030`,
//!   sensitive file -> `GRD-031`, Supervised -> `AskGate`, AutoEdit/Auto -> `Allow`).
//! - Unconditionally enforces `check_read_before_edit` (`GRD-040`).
//! - Rejects empty `old_string`, no-op (`old_string == new_string`), 0 matches (`WKS-020`),
//!   and ambiguous multi-match without `replace_all` (`WKS-021`).
//! - Writes through the same checked workspace file boundary as the editor.
//! - Records the edit in `RunGroundingLedger::record_edited_file`.

use std::path::PathBuf;
use std::sync::Mutex;

use crate::context::stored_output::clip_chars;
use crate::guard::workspace_files::WorkspaceTextFile;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::guard::grounding::{check_read_before_edit, RunGroundingLedger};
use crate::guard::{evaluate_workspace_action_with_grants, PermissionVerdict, WorkspaceAction};
use crate::tools::workspace_tools::{
    conversation_has_file_edit_grant, enforce_verdict, record_workspace_trace, WorkspaceToolContext,
};
use kernel::{AppError, AppResult, ErrorClass};

pub const WORKSPACE_EDIT_TOOL_NAME: &str = "workspace_edit_file";
const MAX_DIFF_PREVIEW_CHARS: usize = 3_000;
const DIFF_CONTEXT_LINES: usize = 2;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceEditArgs {
    pub path: String,
    pub old_string: String,
    pub new_string: String,
    #[serde(default)]
    pub replace_all: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceEditOutput {
    pub path: String,
    pub replacements: usize,
    pub lines_added: usize,
    pub lines_removed: usize,
    pub diff_preview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_diagnostics: Option<String>,
}

pub fn workspace_edit_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "path": {
                "type": "string",
                "description": "Relative or workspace-scoped path of an existing file (must have been read first via workspace_read_file)."
            },
            "old_string": {
                "type": "string",
                "description": "Exact existing text to replace (must be non-empty and unique unless replace_all is true)."
            },
            "new_string": {
                "type": "string",
                "description": "Replacement text (must differ from old_string)."
            },
            "replace_all": {
                "type": "boolean",
                "description": "Replace every occurrence of old_string instead of requiring a single unique match (default false)."
            }
        },
        "required": ["path", "old_string", "new_string"],
        "additionalProperties": false
    })
}

pub async fn execute_workspace_edit_file(
    ctx: &WorkspaceToolContext<'_>,
    grounding_ledger: &Mutex<RunGroundingLedger>,
    args: WorkspaceEditArgs,
) -> AppResult<WorkspaceEditOutput> {
    let trimmed = args.path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "File path cannot be empty".to_string(),
        ));
    }
    let raw = PathBuf::from(trimmed);

    // 1. Evaluate 4-tier permission matrix + sandbox/sensitive checks FIRST so Plan mode
    //    always surfaces PRM-010 and escapes/secrets always surface GRD-030/GRD-031.
    let session_prefixes = ctx.ask_gate.session_allowed_prefixes(ctx.conversation_id);
    let file_edits_granted = conversation_has_file_edit_grant(ctx);
    let verdict = evaluate_workspace_action_with_grants(
        ctx.workspace_root,
        ctx.permission_mode,
        ctx.config,
        &session_prefixes,
        file_edits_granted,
        WorkspaceAction::WriteFile { path: &raw },
    );
    if let PermissionVerdict::Deny { code, reason, .. } = &verdict {
        record_workspace_trace(
            ctx,
            "workspace_permission_denied",
            Some(code),
            reason.clone(),
        );
        return Err(AppError::coded(
            *code,
            ErrorClass::UserFixable,
            reason.clone(),
        ));
    }

    // 2. Unconditionally enforce Read-Before-Edit (GRD-040) before prompting or mutating disk.
    {
        let guard = grounding_ledger
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        check_read_before_edit(&guard, ctx.workspace_root, &raw)?;
    }

    // 3. Validate edit arguments before hitting disk.
    if args.old_string.is_empty() {
        return Err(AppError::InvalidInput(
            "old_string cannot be empty; use workspace_write_file to create a new file".to_string(),
        ));
    }
    if args.old_string == args.new_string {
        return Err(AppError::InvalidInput(
            "old_string and new_string are identical; no edit to apply".to_string(),
        ));
    }

    // 4. Read existing file and verify match uniqueness BEFORE asking in Supervised mode.
    let target = WorkspaceTextFile::for_model(ctx.workspace_root, &raw)?;
    let (original, match_count, initial_revision) =
        read_and_validate_edit_target(&target, trimmed, &args)?;

    // 5. Enforce Supervised AskGate (Allow passes immediately; Ask waits on AskGate).
    let needs_ask = matches!(verdict, PermissionVerdict::Ask { .. });
    enforce_verdict(
        ctx,
        verdict,
        format!("Edit file: {trimmed} ({match_count} occurrence(s))"),
    )
    .await?;

    // Re-read after an async Ask wait so concurrent modifications cannot be silently clobbered.
    let (latest_original, final_matches, final_revision) = if needs_ask {
        read_and_validate_edit_target(&target, trimmed, &args)?
    } else {
        (original, match_count, initial_revision)
    };

    let (updated, replacements) = if args.replace_all {
        (
            latest_original.replace(&args.old_string, &args.new_string),
            final_matches,
        )
    } else {
        (
            latest_original.replacen(&args.old_string, &args.new_string, 1),
            1usize,
        )
    };

    // 6. Atomic write: same-directory temp file + rename.
    let (lines_added, lines_removed, diff_preview) =
        build_diff_summary(trimmed, &latest_original, &updated);
    target.save(updated, Some(&final_revision))?;

    // 7. Record edited file in RunGroundingLedger.
    {
        let mut guard = grounding_ledger
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Err(err) = guard.record_edited_file(ctx.workspace_root, &raw) {
            tracing::warn!(
                code = "GRD-042",
                path = %trimmed,
                error = %err,
                "Failed to record edited file in RunGroundingLedger"
            );
        }
    }

    record_workspace_trace(
        ctx,
        WORKSPACE_EDIT_TOOL_NAME,
        None,
        format!("path={trimmed} replacements={replacements} +{lines_added} -{lines_removed}"),
    );

    Ok(WorkspaceEditOutput {
        path: trimmed.to_string(),
        replacements,
        lines_added,
        lines_removed,
        diff_preview,
        hook_diagnostics: None,
    })
}

fn read_and_validate_edit_target(
    target: &WorkspaceTextFile,
    display_path: &str,
    args: &WorkspaceEditArgs,
) -> AppResult<(String, usize, String)> {
    let (original, revision) = target.read_editable()?;
    let match_count = original.matches(&args.old_string).count();
    if match_count == 0 {
        return Err(AppError::coded(
            "WKS-020",
            ErrorClass::UserFixable,
            format!(
                "old_string was not found in '{display_path}'. Re-read the file and provide exact matching text."
            ),
        ));
    }
    if !args.replace_all && match_count > 1 {
        return Err(AppError::coded(
            "WKS-021",
            ErrorClass::UserFixable,
            format!(
                "old_string matched {match_count} locations in '{display_path}'. Provide more surrounding context to uniquely identify the edit target or set replace_all=true."
            ),
        ));
    }
    Ok((original, match_count, revision))
}

fn build_diff_summary(path: &str, original: &str, updated: &str) -> (usize, usize, String) {
    let old_lines: Vec<&str> = original.lines().collect();
    let new_lines: Vec<&str> = updated.lines().collect();

    let mut prefix = 0usize;
    let min_len = old_lines.len().min(new_lines.len());
    while prefix < min_len && old_lines[prefix] == new_lines[prefix] {
        prefix += 1;
    }

    let mut old_end = old_lines.len();
    let mut new_end = new_lines.len();
    while old_end > prefix && new_end > prefix && old_lines[old_end - 1] == new_lines[new_end - 1] {
        old_end -= 1;
        new_end -= 1;
    }

    let removed_slice = &old_lines[prefix..old_end];
    let added_slice = &new_lines[prefix..new_end];
    let lines_removed = removed_slice.len();
    let lines_added = added_slice.len();

    let ctx_before_start = prefix.saturating_sub(DIFF_CONTEXT_LINES);
    let ctx_after_end = old_end
        .saturating_add(DIFF_CONTEXT_LINES)
        .min(old_lines.len());
    let hunk_old_start = ctx_before_start + 1;
    let hunk_old_count = ctx_after_end - ctx_before_start;
    let hunk_new_start = ctx_before_start + 1;
    let hunk_new_count = (prefix - ctx_before_start) + lines_added + (ctx_after_end - old_end);

    let mut preview = format!(
        "--- a/{path}\n+++ b/{path}\n@@ -{hunk_old_start},{hunk_old_count} +{hunk_new_start},{hunk_new_count} @@\n"
    );
    for line in &old_lines[ctx_before_start..prefix] {
        preview.push(' ');
        preview.push_str(line);
        preview.push('\n');
    }
    for line in removed_slice {
        preview.push('-');
        preview.push_str(line);
        preview.push('\n');
    }
    for line in added_slice {
        preview.push('+');
        preview.push_str(line);
        preview.push('\n');
    }
    for line in &old_lines[old_end..ctx_after_end] {
        preview.push(' ');
        preview.push_str(line);
        preview.push('\n');
    }

    let preview = clip_chars(
        &preview,
        MAX_DIFF_PREVIEW_CHARS,
        "\n...[diff preview truncated]",
    );
    (lines_added, lines_removed, preview)
}
