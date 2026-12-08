//! 职责：以 `proptest` 属性测试固化生图/助手附件在 `finalize_turn_projection` 与 `rebuild_conversation_projection` 往返中的零丢失不变量。
//! 边界与依赖：位于 `crates/app/src/pi/tests`，仅依赖临时目录、`SqliteStore` 与 `super::projector` 内部原语，不触碰宿主数据。
//! 核心不变量/约束：∀ 非空助手 `attachments` 与任意 caption，执行根投影提交及 JSONL 全量重建后，SQLite 中的 `attachments` 必须与原值逐字段一致。

use kernel::Attachment;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};
use store::{SecretBackendMode, SqliteStore};
use uuid::Uuid;

use super::config::PiRuntimePaths;
use super::projector::{
    finalize_turn_projection, insert_turn_placeholders, prepare_conversation_pi_session,
    rebuild_conversation_projection, TurnFinalizeInput,
};

fn arb_image_attachment() -> impl Strategy<Value = Attachment> {
    (
        prop_oneof![Just("image/png"), Just("image/jpeg"), Just("image/webp")],
        "[a-zA-Z0-9_-]{3,24}",
        "[A-Za-z0-9+/]{16,64}",
        16u64..2_000_000u64,
    )
        .prop_map(|(mime, name, b64, size)| Attachment {
            id: Uuid::new_v4().to_string(),
            kind: "image".to_string(),
            name: format!("{name}.png"),
            mime_type: mime.to_string(),
            data_url_or_path: format!("data:{mime};base64,{b64}"),
            size_bytes: size,
        })
}

#[test]
fn prop_assistant_attachments_survive_finalize_and_jsonl_rebuild() {
    let strat = (
        "[^\\r\\n]{0,120}",
        prop_oneof![
            Just("gpt-image-2".to_string()),
            Just("gpt-image-2.6-flare".to_string()),
            Just("gpt-image-2.6-sunburst".to_string()),
        ],
        prop::collection::vec(arb_image_attachment(), 1..=3),
    );
    let mut runner = TestRunner::new(Config::with_cases(32));
    runner
        .run(&strat, |(caption, model_id, atts)| {
            let tmp = tempfile::tempdir().expect("tempdir");
            let store = SqliteStore::open_with_secret_mode(
                tmp.path().join("img_proj.db"),
                SecretBackendMode::Memory,
            )
            .expect("store");
            let paths = PiRuntimePaths::from_data_dir(tmp.path());
            paths.ensure_dirs().expect("dirs");

            let conv = store
                .create_conversation(Some("img-prop".into()), None, None)
                .expect("conv");
            let prep =
                prepare_conversation_pi_session(&store, &paths, &conv.id, None).expect("prep");
            let user_id = Uuid::new_v4().to_string();
            let asst_id = Uuid::new_v4().to_string();
            let (user_node, _asst_node) = insert_turn_placeholders(
                &store,
                &conv.id,
                None,
                &user_id,
                &asst_id,
                "Generate an emblem",
                Vec::new(),
                &model_id,
                None,
            )
            .expect("placeholders");

            store
                .update_message_content_and_attachments(&asst_id, &caption, &atts)
                .expect("save attachments");

            finalize_turn_projection(TurnFinalizeInput {
                store: &store,
                paths: &paths,
                conv_id: &conv.id,
                run_id: &Uuid::new_v4().to_string(),
                session_id: &prep.session_id,
                jsonl_path: &prep.jsonl_path,
                offset_before_turn: prep.offset_before_turn,
                isolated_branch_file: prep.isolated_branch_file,
                has_confirmed_steers: false,
                sync_canonical_jsonl: true,
                user_message_id: &user_node.id,
                assistant_message_id: &asst_id,
                user_content: &user_node.content,
                user_attachments: &user_node.attachments,
                model_id: &model_id,
                bot_id: None,
                streamed_content: &caption,
                streamed_reasoning: "",
                reasoning_duration_ms: None,
                token_usage: None,
                failed_or_cancelled: false,
                is_retry_existing_user: false,
            })
            .expect("finalize");

            let after_finalize = store.get_message_node(&asst_id).expect("after finalize");
            if after_finalize.attachments != atts {
                return Err(TestCaseError::fail(format!(
                    "finalize lost attachments: got {:?}, want {:?}",
                    after_finalize.attachments, atts
                )));
            }

            rebuild_conversation_projection(&store, &paths, &conv.id).expect("rebuild");
            let after_rebuild = store.get_message_node(&asst_id).expect("after rebuild");
            if after_rebuild.attachments != atts {
                return Err(TestCaseError::fail(format!(
                    "rebuild lost attachments: got {:?}, want {:?}",
                    after_rebuild.attachments, atts
                )));
            }
            Ok(())
        })
        .expect("assistant attachment projection property must hold");
}
