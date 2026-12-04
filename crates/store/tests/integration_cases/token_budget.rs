//! 职责：`crates/store` 集成测试用例模块 `token_budget`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! GOV-013: `get_token_budget` through a real SQLite file, pinned to the values the store
//! produced before the counting rules moved to `kernel::text`, so the move is behaviour-neutral.
use kernel::{
    Attachment, CompactionLevel, CompactionSegment, GatewayReportedUsage, GlobalConfig,
    LastRequestCache, MessageRole, PromptCacheKey, Skill, SkillCategory,
};
use store::{SecretBackendMode, SqliteStore};

fn attachment(kind: &str, name: &str) -> Attachment {
    Attachment {
        id: format!("att-{name}"),
        kind: kind.into(),
        name: name.into(),
        mime_type: if kind == "image" {
            "image/png".into()
        } else {
            "text/plain".into()
        },
        data_url_or_path: format!("/tmp/{name}"),
        size_bytes: 2048,
    }
}

#[test]
fn token_budget_with_attachments_segments_and_reported_usage_is_stable() {
    let temp = tempfile::tempdir().expect("profile");
    let store = SqliteStore::open_with_secret_mode(
        temp.path().join("budget.sqlite3"),
        SecretBackendMode::File,
    )
    .expect("store");
    let tree = store.clone();
    store
        .save_config(&GlobalConfig {
            global_user_rules: "Prefer explicit error handling; never hide failures.".into(),
            ..GlobalConfig::default()
        })
        .expect("rules");
    // A user skill carrying the prompt of the seed skill this test used before
    // SEED-SKILLS-DEL-01, so the pinned skill and total counts below are unchanged.
    let skill = store
        .save_skill(&Skill {
            id: "architecture-notes".into(),
            title: "Architecture Notes".into(),
            subtitle: String::new(),
            icon: String::new(),
            system_prompt:
                "You are a staff systems architect. Design minimal, high-cohesion architectures. \
State explicit trade-offs, data contracts, concurrency invariants, and failure recovery paths. \
Avoid speculative over-abstraction."
                    .into(),
            enabled_tools: vec![],
            default_model: kernel::DEFAULT_MODEL_ID.into(),
            category: SkillCategory::Development,
            tags: vec![],
            version: String::new(),
            recommended_role: None,
            allowed_tools: vec![],
            checklist: vec![],
            usage_count: 0,
            updated_at: String::new(),
        })
        .expect("user skill");
    let conv = store
        .create_conversation(
            Some("Budget".into()),
            Some(kernel::DEFAULT_MODEL_ID.into()),
            Some(skill.id),
        )
        .expect("conversation");

    let m1 = tree
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Review the attached diagram and notes for the context pipeline.".into(),
            None,
            vec![
                attachment("image", "pipeline.png"),
                attachment("file", "design-notes.md"),
            ],
            None,
        )
        .expect("m1");
    let m2 = tree
        .add_message_branch(
            &conv.id,
            Some(m1.id.clone()),
            MessageRole::Assistant,
            Some(kernel::DEFAULT_MODEL_ID.into()),
            "The diagram shows three layers; the notes describe compaction boundaries.".into(),
            None,
            vec![],
            None,
        )
        .expect("m2");
    let m3 = tree
        .add_message_branch(
            &conv.id,
            Some(m2.id.clone()),
            MessageRole::User,
            None,
            "这是一段需要静音的中文补充说明。".into(),
            None,
            vec![attachment("file", "extra.txt")],
            None,
        )
        .expect("m3");
    let m4 = tree
        .add_message_branch(
            &conv.id,
            Some(m3.id.clone()),
            MessageRole::Assistant,
            Some(kernel::DEFAULT_MODEL_ID.into()),
            "Acknowledged; continuing with the remaining review items.".into(),
            None,
            vec![],
            None,
        )
        .expect("m4");
    tree.set_message_muted(&conv.id, &m3.id, true)
        .expect("mute m3");

    let segment = |level, start: &str, end: &str, original, compacted| CompactionSegment {
        id: String::new(),
        conversation_id: conv.id.clone(),
        level,
        start_message_id: start.into(),
        end_message_id: end.into(),
        message_count: 1,
        original_tokens: original,
        compacted_tokens: compacted,
        saved_tokens: 0,
        summary_text: "summary".into(),
        restored: false,
        created_at: String::new(),
    };
    store
        .save_compaction_segment(&segment(CompactionLevel::Summary, &m2.id, &m2.id, 40, 9))
        .expect("summary segment");
    let budget = tree.get_token_budget(&conv.id).expect("budget");
    let actual = serde_json::to_value(&budget).expect("json");
    // Captured from the store's own budget computation before GOV-013 (commit 98a5c30); GOV-045
    // dropped the guessed system prompt (was 64), so the system layer is 0 and the total excludes it.
    // GW-CTX: the window is NOEXP's published Terra window (was a guessed 200,000 marked estimated).
    // CTX-DEAD-01 removed the rolling summary (11 tokens) and the tool-output trim of m4 (saved 7):
    // summary 20 -> 9, history 356 -> 363, one segment saving 31. CTX-ACCT-01 removed the 1.37
    // calibration factor, so with no gateway usage the total is the plain sum 438 (was 600).
    // CTX-SUM-01 added the segments folded into a newer summary: none here.
    let expected = serde_json::json!({
        "activeCompactionsCount": 1, "compactedSavedTokens": 31,
        "contextWindow": 1050000, "globalRulesTokens": 13, "historyTokens": 363,
        "lastRequestCache": null,
        "mutedSavedTokens": 87, "ragTokens": 0, "reportedContextTokens": null,
        "skillTokens": 53, "storedOutputsCount": 0, "summaryTokens": 9,
        "supersededCompactionIds": [],
        "systemProtocolTokens": 0, "totalContextTokens": 438, "trailingEstimateTokens": 0,
        "utilizationPct": 0.04, "windowIsEstimated": false
    });
    assert_eq!(actual, expected);

    // The gateway's usage for m4's request replaces the estimate (CTX-ACCT-01).
    store
        .record_request_usage(
            &conv.id,
            "run-m4",
            &m4.id,
            store.context_epoch(&conv.id).expect("context epoch"),
            &GatewayReportedUsage {
                prompt_tokens: Some(5_000),
                completion_tokens: Some(250),
                total_tokens: Some(5_250),
                cached_tokens: Some(4_096),
                reasoning_tokens: Some(64),
            },
            PromptCacheKey::Sent,
        )
        .expect("request usage");
    let measured = tree.get_token_budget(&conv.id).expect("measured budget");
    assert_eq!(
        (
            measured.reported_context_tokens,
            measured.trailing_estimate_tokens,
            measured.total_context_tokens,
            measured.history_tokens
        ),
        (Some(5_250), 0, 5_250, 363)
    );
    // CTX-CACHE-01: the drawer shows the cache figures of that last request.
    assert_eq!(
        measured.last_request_cache,
        Some(LastRequestCache {
            input_tokens: Some(5_000),
            cached_tokens: Some(4_096),
            cache_key: PromptCacheKey::Sent,
        })
    );
}
