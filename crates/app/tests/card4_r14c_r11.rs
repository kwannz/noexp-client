//! 职责：验证 M8 八个内置角色模板（v2 JSON 契约）、工具权限矩阵以及只读子代理角色在 `PiRuntime` 运行时禁止写入/编辑工作区文件。
//! 边界与依赖：位于 `crates/app/tests`，通过 `core::tools::delegate::BuiltInRole` 与真实 `AppContext` + `pi` 子进程验证。
//! 核心不变量/约束：只读角色（`researcher`/`verifier` 等）绝不声明 `write`/`edit` 工具，且运行时 `before_tool_call` 按 `Plan` 模式双重拦截任何写入尝试。

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::Notify;

#[path = "../../../tests/support/responses.rs"]
mod responses;
mod support;
use kernel::{EventSink, PermissionMode, RunEvent, SendMessageRequest, DEFAULT_MODEL_ID};

async fn turn(listener: &TcpListener, reply: String) -> Value {
    responses::serve(listener, "200 OK", "text/event-stream", &reply)
        .await
        .body
}

fn text(id: &str, content: &str) -> String {
    responses::completed(id, responses::message(content))
}

fn call(call_id: &str, name: &str, arguments: Value) -> String {
    responses::tool_call(call_id, name, &arguments.to_string())
}

fn tool_names(body: &Value) -> Vec<String> {
    body["tools"].as_array().map_or_else(Vec::new, |tools| {
        tools
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect()
    })
}

fn tool_output(body: &Value, call_id: &str) -> String {
    body["input"]
        .as_array()
        .expect("Responses input")
        .iter()
        .find(|item| item["type"] == "function_call_output" && item["call_id"] == call_id)
        .and_then(|item| item["output"].as_str())
        .unwrap_or_else(|| panic!("no function_call_output for {call_id}: {body}"))
        .to_owned()
}

#[test]
fn r14c_all_eight_roles_use_v2_json_templates_and_exact_workspace_matrix() {
    use core::tools::delegate::{BuiltInRole, ROLE_TEMPLATE_VERSION};
    assert_eq!(ROLE_TEMPLATE_VERSION, "v2");

    for role in BuiltInRole::ALL {
        let tpl = role.prompt_template();
        if role == BuiltInRole::Verifier {
            assert!(tpl.starts_with("[LAYER 3: ROLE — VERIFIER v2]"));
            assert!(tpl.contains("\"passed\": true | false"));
            assert!(tpl.contains("\"criteria\":"));
            assert!(tpl.contains("\"rework\":"));
        } else {
            assert!(tpl.starts_with("[LAYER 3: ROLE — "));
            assert!(tpl.contains(" v2]"));
            assert!(tpl.contains("\"status\": \"completed\" | \"incomplete\" | \"failed\""));
            assert!(tpl.contains("\"summary\":"));
            assert!(tpl.contains("\"evidence\":"));
            assert!(tpl.contains("\"unverified\":"));
            assert!(tpl.contains("\"blockers\":"));
        }
        assert!(
            role.allowed_tools().contains(&"read"),
            "role {role:?} must allow read"
        );
        assert!(
            !role.allowed_tools().contains(&"delegate")
                && !role.allowed_tools().contains(&"remember"),
            "role {role:?} must never allow delegate or remember"
        );
    }

    let writers = [
        BuiltInRole::Builder,
        BuiltInRole::SoftwareEngineer,
        BuiltInRole::General,
    ];
    let non_writers = [
        BuiltInRole::Verifier,
        BuiltInRole::Researcher,
        BuiltInRole::ResearchScientist,
        BuiltInRole::Operator,
        BuiltInRole::OperationsSpecialist,
    ];
    for role in writers {
        assert!(role.allowed_tools().contains(&"edit"));
        assert!(role.allowed_tools().contains(&"write"));
        assert!(role.allowed_tools().contains(&"bash"));
    }
    for role in non_writers {
        assert!(!role.allowed_tools().contains(&"edit"));
        assert!(!role.allowed_tools().contains(&"write"));
    }
    for role in [BuiltInRole::Operator, BuiltInRole::OperationsSpecialist] {
        assert!(role.allowed_tools().contains(&"bash"));
    }
    for role in [
        BuiltInRole::Verifier,
        BuiltInRole::Researcher,
        BuiltInRole::ResearchScientist,
    ] {
        assert!(!role.allowed_tools().contains(&"bash"));
    }
}

#[test]
fn r14c_read_only_roles_exclude_write_and_edit_and_parse_v2_worker_json() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let dir = tempfile::tempdir().expect("data dir");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let ctx = support::context(
            dir.path(),
            listener.local_addr().expect("addr"),
            "local-fixture-only",
        );
        let ws_dir = tempfile::tempdir().expect("ws tempdir");
        let target_file = ws_dir.path().join("notes.txt");
        std::fs::write(&target_file, "ORIGINAL_CONTENT\n").expect("write notes");

        let server = tokio::spawn(async move {
            // 1. Parent calls delegate(role="researcher", acceptance_criteria="")
            let _req1 = turn(
                &listener,
                call(
                    "call_del_ro",
                    "delegate",
                    serde_json::json!({
                        "task": "Inspect notes.txt",
                        "role": "researcher"
                    }),
                ),
            )
            .await;
            // 2. Researcher tries `bash` mutating command (blocked by Plan mode!)
            let req2 = turn(
                &listener,
                call(
                    "call_bad_bash",
                    "bash",
                    serde_json::json!({ "command": "echo HACKED > notes.txt" }),
                ),
            )
            .await;
            // 3. Researcher replies with v2 JSON
            let req3 = turn(
                &listener,
                text(
                    "resp_ro_worker",
                    r#"{"status":"completed","summary":"Attempted edits were blocked.","evidence":["ref_1"],"unverified":["content"],"blockers":["read-only role"]}"#,
                ),
            )
            .await;
            // 4. Verifier (default criteria for researcher) approves
            let _req4 = turn(
                &listener,
                text(
                    "resp_ro_ver",
                    r#"{"passed":true,"criteria":[{"text":"read-only check","result":"met","checked":"verified"}],"rework":""}"#,
                ),
            )
            .await;
            // 5. Parent receives parsed v2 payload
            let req5 = turn(
                &listener,
                text("resp_ro_parent", "Confirmed read-only boundary."),
            )
            .await;
            (req2, req3, req5)
        });

        let conv = ctx
            .create_conversation(
                Some("R14c RO".to_string()),
                Some(DEFAULT_MODEL_ID.to_string()),
                None,
            )
            .expect("conv");
        ctx.bind_workspace(&conv.id, Some(ws_dir.path().to_str().expect("ws path")))
            .expect("bind");
        ctx.store
            .update_conversation_permission(&conv.id, PermissionMode::Yolo)
            .expect("perm");

        let done = Arc::new(Notify::new());
        let done_c = Arc::clone(&done);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            if let RunEvent::Phase(p) = ev {
                if p.terminal {
                    done_c.notify_one();
                }
            }
        });
        ctx.send_message(
            SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "Delegate inspect".into(),
                model: Some(DEFAULT_MODEL_ID.into()),
                skill_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
                reasoning_effort: None,
                direct_delegations: Vec::new(),
                preload_skills: Vec::new(),
            },
            sink,
        )
        .expect("send");
        tokio::time::timeout(Duration::from_secs(30), done.notified())
            .await
            .expect("done");
        let (req2, req3, req5) = server.await.expect("server");

        let worker_tools = tool_names(&req2);
        assert!(worker_tools.iter().any(|t| t == "read"));
        assert!(!worker_tools.iter().any(|t| t == "write" || t == "edit"));
        let bash_err = tool_output(&req3, "call_bad_bash");
        assert!(
            bash_err.contains("PRM-")
                || bash_err.contains("Plan mode")
                || bash_err.contains("GRD-")
                || bash_err.contains("not found"),
            "mutating bash in researcher sub-run must be blocked: {bash_err}"
        );
        let delegate_result = tool_output(&req5, "call_del_ro");
        assert!(delegate_result.contains("Attempted edits were blocked."));
        assert!(delegate_result.contains("Blockers: read-only role"));
        assert_eq!(
            std::fs::read_to_string(&target_file).expect("read notes"),
            "ORIGINAL_CONTENT\n",
            "read-only researcher must NEVER mutate workspace file"
        );
    });
}
