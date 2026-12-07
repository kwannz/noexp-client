//! GOV-028: the name Tauri emits (`RunEvent::event_name`) and the `event` tag the HTTP/SSE
//! shell serializes must be the same string for every variant.

use kernel::RunEvent;
use serde_json::{json, Value};

fn run_ids() -> Value {
    json!({"runId": "r1", "conversationId": "c1", "messageId": "m1"})
}

fn with(base: Value, extra: Value) -> Value {
    let mut out = base;
    for (k, v) in extra.as_object().expect("object").clone() {
        out[k] = v;
    }
    out
}

/// One wire message per `RunEvent` variant, keyed by the tag the frontend listens for.
fn wire_samples() -> Vec<(&'static str, Value)> {
    let delta = with(run_ids(), json!({"delta": "x"}));
    let budget = json!({
        "systemProtocolTokens": 0, "globalRulesTokens": 0, "skillTokens": 0, "historyTokens": 0,
        "mutedSavedTokens": 0, "summaryTokens": 0, "totalContextTokens": 0, "contextWindow": 1,
        "utilizationPct": 0.0
    });
    vec![
        (
            "run:phase",
            with(run_ids(), json!({"phase": "streaming", "detail": null})),
        ),
        ("run:reasoning", delta.clone()),
        ("run:delta", delta),
        (
            "run:attempt_reset",
            with(run_ids(), json!({"turn": 1, "attempt": 2})),
        ),
        (
            "run:done",
            with(
                run_ids(),
                json!({"usage": null, "budget": budget, "reasoningDurationMs": null}),
            ),
        ),
        (
            "run:error",
            with(
                run_ids(),
                json!({"message": "boom", "retryAttempt": null, "terminal": true}),
            ),
        ),
        (
            "ask:required",
            json!({
                "requestId": "q1", "conversationId": "c1", "spaceId": null, "category": "payment",
                "summary": "s", "targetUrl": null, "actionsPreview": [], "createdAt": "t"
            }),
        ),
        (
            "ask:resolved",
            json!({"requestId": "q1", "approved": true, "note": null}),
        ),
        (
            "browser:space_updated",
            json!({
                "spaceId": "b1", "conversationId": null, "url": "u", "title": "t", "status": "idle",
                "lastSnapshotSummary": null, "screenshotBase64": null, "updatedAt": "t"
            }),
        ),
        (
            "ssh:status_updated",
            json!({
                "id": "h1", "alias": "a", "label": "l", "readOnlyMode": true, "state": "connected",
                "lastError": null, "updatedAt": "t"
            }),
        ),
        (
            "memory:remembered",
            json!({"conversationId": "c1", "entry": {
                "id": "e1", "palaceId": "p1", "room": "r", "content": "c", "createdAt": "t"
            }}),
        ),
        (
            "background:task_updated",
            json!({
                "taskId": "t1", "kind": "terminal", "title": "t", "status": "running",
                "startedAt": "t", "updatedAt": "t"
            }),
        ),
        (
            "terminal:stream_chunk",
            json!({"execId": "x1", "stream": "stdout", "chunk": "hi"}),
        ),
        ("queue:updated", json!({"conversationId": "c1"})),
        ("run:usage", with(run_ids(), json!({"turn": 1}))),
        (
            "conversation:title_updated",
            json!({"conversationId": "c1", "title": "t", "needsRefinement": false}),
        ),
        (
            "conversation:workspace_created",
            json!({"conversationId": "c1", "workspaceRoot": "/w"}),
        ),
        (
            "computer:control",
            json!({"runId": null, "conversationId": "c1", "active": true, "action": "click", "app": "Calculator"}),
        ),
        (
            "compaction:start",
            json!({"conversationId": "c1", "runId": null, "reason": "manual", "willRetry": false}),
        ),
        (
            "compaction:end",
            json!({"conversationId": "c1", "runId": "r1", "reason": "overflow", "outcome": "compacted",
                "savedTokens": 1200, "willRetry": true, "errorCode": null, "message": null}),
        ),
        (
            "account:sign_in",
            json!({"loginId": "l1", "phase": "timed_out", "errorCode": "ACC-002"}),
        ),
        (
            "run:tool_execution",
            with(
                run_ids(),
                json!({
                    "toolCallId": "tc1",
                    "toolName": "bash",
                    "phase": "end",
                    "argumentsJson": "{\"command\":\"pwd\"}",
                    "output": "/tmp",
                    "isError": false,
                    "exitCode": 0,
                    "diff": null
                }),
            ),
        ),
    ]
}

#[test]
fn every_run_event_emits_under_its_serialized_wire_tag() {
    let samples = wire_samples();
    let mut seen = std::collections::HashSet::new();
    for (tag, payload) in samples {
        let event: RunEvent =
            serde_json::from_value(json!({"event": tag, "payload": payload.clone()}))
                .unwrap_or_else(|e| panic!("{tag}: {e}"));
        assert_eq!(
            event.event_name(),
            tag,
            "Tauri name differs from the wire tag"
        );
        let wire = serde_json::to_value(&event).expect("serialize");
        assert_eq!(wire["event"], tag, "serde tag changed for {tag}");
        assert_eq!(
            event.payload_json().expect("payload"),
            wire["payload"],
            "{tag}"
        );
        assert!(
            seen.insert(std::mem::discriminant(&event)),
            "{tag} maps to an already-covered variant"
        );
    }
}

#[test]
fn unknown_event_tags_are_rejected() {
    let err = serde_json::from_value::<RunEvent>(json!({"event": "run:delta_typo", "payload": {}}));
    assert!(err.is_err());
}
