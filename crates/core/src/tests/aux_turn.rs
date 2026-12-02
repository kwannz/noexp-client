//! CORE-05: every auxiliary model call goes through `context::aux_turn`, so a gateway denial
//! is classified the same way for prompt enhancement, commit messages, branch names, titles and
//! the context compaction summary, and compaction still honours its caller's cancel.

use kernel::{ErrorClass, GlobalConfig, MessageRole, Store};
use net::HttpModelClient;
use tokio::net::TcpListener;

use crate::prompt::enhance_prompt_via_gateway;
use crate::prompt::text_gen::{
    generate_branch_name_via_gateway, generate_commit_message_via_gateway,
};
use crate::tests::responses;

const QUOTA_DENIAL: &str =
    r#"{"error":{"code":"insufficient_quota","message":"Insufficient quota on gateway"}}"#;

fn assert_quota_denial(caller: &str, err: &kernel::AppError) {
    assert_eq!(err.code(), "NET-032", "{caller}: {err}");
    assert_eq!(err.class(), ErrorClass::UserFixable, "{caller}: {err}");
    assert!(
        err.to_string().contains("Insufficient quota on gateway"),
        "{caller}: {err}"
    );
}

#[tokio::test]
async fn every_auxiliary_caller_reports_a_gateway_quota_denial_as_user_fixable() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let peer = tokio::spawn(async move {
        let mut instructions = Vec::new();
        for _ in 0..4 {
            let request =
                responses::serve(&listener, "200 OK", "application/json", QUOTA_DENIAL).await;
            assert_eq!(request.body["model"], kernel::DEFAULT_MODEL_ID);
            instructions.push(
                request.body["instructions"]
                    .as_str()
                    .expect("instructions")
                    .to_string(),
            );
        }
        instructions
    });

    let client = HttpModelClient::for_loopback(address).expect("client");
    let config = GlobalConfig {
        gateway_transport: kernel::GatewayTransport::Http,
        api_key: "test-only-key".into(),
        ..GlobalConfig::default()
    };
    let err = enhance_prompt_via_gateway(&client, &config, "Write a SQLite index", None, None)
        .await
        .expect_err("enhancement denied");
    assert_quota_denial("enhance", &err);
    let err = generate_commit_message_via_gateway(
        &client,
        &config,
        " src/lib.rs | 1 +",
        "+fn added() {}",
        None,
    )
    .await
    .expect_err("commit message denied");
    assert_quota_denial("commit message", &err);
    let err = generate_branch_name_via_gateway(&client, &config, "Add a SQLite index", None)
        .await
        .expect_err("branch name denied");
    assert_quota_denial("branch name", &err);

    let (_dir, store, runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let conv = store
        .create_conversation(Some("Index work".into()), None, None)
        .expect("conversation");
    let user = store
        .add_message_branch(
            &conv.id,
            None,
            MessageRole::User,
            None,
            "Add a SQLite index for lookups".into(),
            None,
            vec![],
            None,
        )
        .expect("user message");
    store
        .add_message_branch(
            &conv.id,
            Some(user.id),
            MessageRole::Assistant,
            Some(kernel::DEFAULT_MODEL_ID.into()),
            "Added the index.".into(),
            None,
            vec![],
            None,
        )
        .expect("assistant message");
    let sink: std::sync::Arc<dyn kernel::EventSink> = std::sync::Arc::new(|_| {});
    let err = runner
        .refine_conversation_title_once(&conv.id, sink.as_ref())
        .await
        .expect_err("title denied");
    assert_quota_denial("title", &err);
    assert_eq!(
        store.get_conversation(&conv.id).expect("reload").title,
        "Index work"
    );

    let instructions = peer.await.expect("four auxiliary requests");
    for (task, seen) in [
        "REWRITE THE USER'S DRAFT PROMPT",
        "GENERATE GIT COMMIT MESSAGE",
        "GENERATE GIT BRANCH NAME",
        "GENERATE CONVERSATION TITLE",
    ]
    .iter()
    .zip(&instructions)
    {
        assert!(seen.contains(task), "expected {task} in {seen}");
    }
}

/// A conversation with three turns, so manual compaction has an older slice to summarise.
fn conversation_with_history(store: &store::SqliteStore) -> String {
    let conv = store
        .create_conversation(Some("Index work".into()), None, None)
        .expect("conversation");
    let mut parent = None;
    for (role, text) in [
        (MessageRole::User, "Add a SQLite index for lookups"),
        (MessageRole::Assistant, "Added the index on users(email)."),
        (MessageRole::User, "Now add one for orders"),
    ] {
        let model = (role == MessageRole::Assistant).then(|| kernel::DEFAULT_MODEL_ID.to_string());
        let node = store
            .add_message_branch(
                &conv.id,
                parent,
                role,
                model,
                text.into(),
                None,
                vec![],
                None,
            )
            .expect("message");
        parent = Some(node.id);
    }
    conv.id
}

#[tokio::test]
async fn context_compaction_summary_reports_a_gateway_quota_denial_like_every_auxiliary_call() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let peer = tokio::spawn(async move {
        responses::serve(&listener, "200 OK", "application/json", QUOTA_DENIAL).await
    });
    let (_dir, store, _runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let conv_id = conversation_with_history(&store);
    let client = HttpModelClient::for_loopback(address).expect("client");
    let (_cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);

    let err = crate::context::compact_conversation_with_model(
        store.as_ref(),
        &client,
        &crate::tools::registry::SUMMARY_FILE_TOOLS,
        &conv_id,
        None,
        &mut cancel_rx,
    )
    .await
    .expect_err("compaction denied");
    assert_quota_denial("compaction", &err);
    let request = peer.await.expect("one compaction request");
    assert_eq!(request.body["model"], kernel::DEFAULT_MODEL_ID);
    assert!(request.body["instructions"]
        .as_str()
        .expect("instructions")
        .starts_with("You are a context summarization assistant."));
    assert!(store
        .list_compaction_segments(&conv_id)
        .expect("segments")
        .is_empty());
}

#[tokio::test]
async fn context_compaction_summary_call_stops_when_the_caller_cancels() {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("loopback gateway");
    let address = listener.local_addr().expect("gateway address");
    let (arrived_tx, arrived_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
    // The peer reads the summary request and then holds the connection without answering, so
    // only the caller's cancel can end the call.
    let peer = tokio::spawn(async move {
        let (socket, request) = responses::accept(&listener).await;
        assert!(arrived_tx.send(request).is_ok(), "report request");
        let _ = release_rx.await;
        drop(socket);
    });
    let (_dir, store, _runner) = super::setup_runner_with_gateway(address, 1, 10.0);
    let conv_id = conversation_with_history(&store);
    let client = HttpModelClient::for_loopback(address).expect("client");
    let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);

    let compaction = crate::context::compact_conversation_with_model(
        store.as_ref(),
        &client,
        &crate::tools::registry::SUMMARY_FILE_TOOLS,
        &conv_id,
        None,
        &mut cancel_rx,
    );
    let cancel = async {
        let request = arrived_rx
            .await
            .expect("summary request reached the gateway");
        assert!(request.body["instructions"]
            .as_str()
            .expect("instructions")
            .starts_with("You are a context summarization assistant."));
        cancel_tx.send(true).expect("cancel");
    };
    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(compaction, cancel)
    })
    .await
    .expect("cancel ends the compaction call without waiting for the gateway");
    let err = result.expect_err("cancelled compaction");
    assert!(matches!(err, kernel::AppError::Cancelled(_)), "{err}");
    assert!(store
        .list_compaction_segments(&conv_id)
        .expect("segments")
        .is_empty());
    let _ = release_tx.send(());
    peer.await.expect("peer");
}
