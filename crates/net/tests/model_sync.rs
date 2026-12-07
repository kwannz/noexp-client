//! SUB2API-ADAPT-SYNC-01: exercise catalog metadata over a real loopback HTTP connection.
#![cfg(feature = "test-gateway")]

#[allow(dead_code)]
mod http;

use kernel::{GlobalConfig, ModelClient, ModelSpec, ReasoningEffort};
use net::HttpModelClient;
use serde_json::{json, Value};
use tokio::net::TcpListener;

async fn discover(entries: Value) -> kernel::AppResult<Vec<ModelSpec>> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = HttpModelClient::for_loopback(listener.local_addr().unwrap()).unwrap();
    let peer = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = http::read_http_request(&mut socket).await.unwrap();
        assert_eq!(request.path, "/v1/models");
        assert_eq!(
            request.headers.get("authorization").unwrap(),
            "Bearer local-model-sync"
        );
        http::write_response(
            &mut socket,
            "200 OK",
            "application/json",
            &json!({"object": "list", "data": entries}).to_string(),
        )
        .await;
    });
    let config = GlobalConfig {
        api_key: "local-model-sync".into(),
        ..GlobalConfig::default()
    };
    let result = client.sync_gateway_models(&config).await;
    peer.await.unwrap();
    result
}

#[tokio::test]
async fn sub2api_metadata_overrides_local_family_assumptions_and_preserves_aliases() {
    let models = discover(json!([
        {"id":"gpt-6.2-sol", "display_name":"Sol live", "owned_by":"openai",
         "context_window":500000, "max_context_window":872000,
         "supported_reasoning_levels":[{"effort":"low"},{"effort":"ultra"}]},
        {"id":"team-alias", "context_window":64000,
         "supported_reasoning_levels":["medium","high","high"]},
        {"id":"gpt-image-2.6-flare", "context_window":32000}
    ]))
    .await
    .unwrap();
    assert_eq!(models.len(), 3);
    assert_eq!(
        (&*models[0].id, &*models[0].name, &*models[0].provider),
        ("gpt-6.2-sol", "Sol live", "openai")
    );
    assert_eq!(models[0].context_window, Some(500000));
    assert!(!models[0].is_estimated);
    assert_eq!(models[1].id, "team-alias");
    assert_eq!(models[1].context_window, Some(64000));
    assert_eq!(models[2].id, "gpt-image-2.6-flare");
    assert_eq!(models[2].kind, kernel::ModelKind::Image);
}

#[tokio::test]
async fn sub2api_explicit_unknown_metadata_does_not_become_a_published_number() {
    let models = discover(json!([
        {"id":"gpt-6.2-sol", "context_window":null, "supported_reasoning_levels":[]},
        {"id":"custom", "max_context_window":128000}
    ]))
    .await
    .unwrap();
    assert_eq!(models[0].context_window, None);
    assert!(models[0].is_estimated);
    assert_eq!(models[1].context_window, Some(128000));
}

#[tokio::test]
async fn sub2api_invalid_metadata_fails_instead_of_silently_using_a_local_default() {
    for metadata in [
        json!({"context_window":0}),
        json!({"context_window":-1}),
        json!({"context_window":500000,"max_context_window":32000}),
    ] {
        let mut entry = metadata;
        entry["id"] = json!("gpt-6.2-sol");
        assert!(discover(json!([entry])).await.is_err());
    }
}

#[tokio::test]
async fn sub2api_legacy_directory_remains_compatible_and_unknown_models_stay_unknown() {
    let models = discover(json!([{"id":"gpt-6.1-terra"},{"id":"custom"}]))
        .await
        .unwrap();
    assert_eq!(models[0].context_window, Some(1050000));
    assert_eq!(models[1].context_window, None);
    assert_eq!(models[1].supported_efforts, [ReasoningEffort::Default]);
    assert!(discover(json!([])).await.is_err());
}

#[tokio::test]
async fn sub2api_reasoning_metadata_preserves_supported_modes_and_excludes_unknown_workflows() {
    let models = discover(json!([
        {"id":"alias", "supported_reasoning_efforts":["low","medium","high","xhigh","max","ultra","high"], "default_reasoning_effort":"high"},
        {"id":"gpt-6.2-sol", "supported_reasoning_levels":[{"effort":"low"},{"effort":"ultra"}], "default_reasoning_level":"ultra"},
        {"id":"gpt-6.1-terra", "supported_reasoning_efforts":null, "default_reasoning_effort":null}
    ])).await.unwrap();
    assert_eq!(models[0].supported_efforts, ReasoningEffort::ALL);
    assert_eq!(
        serde_json::to_value(&models[0]).unwrap()["defaultEffort"],
        "high"
    );
    assert_eq!(
        models[1].supported_efforts,
        [ReasoningEffort::Default, ReasoningEffort::Low]
    );
    assert_eq!(
        serde_json::to_value(&models[1]).unwrap()["unsupportedEfforts"],
        json!(["ultra"])
    );
    assert_eq!(
        serde_json::to_value(&models[1]).unwrap()["defaultEffort"],
        Value::Null
    );
    assert_eq!(models[2].supported_efforts, [ReasoningEffort::Default]);
}

#[tokio::test]
async fn sub2api_inconsistent_or_malformed_reasoning_metadata_is_rejected() {
    for entry in [
        json!({"id":"alias", "supported_reasoning_efforts":["low"], "default_reasoning_effort":"high"}),
        json!({"id":"alias", "supported_reasoning_efforts":[42]}),
        json!({"id":"alias", "supported_reasoning_efforts":"high"}),
    ] {
        assert!(discover(json!([entry])).await.is_err());
    }
}

#[tokio::test]
async fn bench_100_models_keeps_image_and_filters_speech_and_embedding_families_over_http() {
    let mut entries = vec![json!({"id":"gpt-6.1-terra"})];
    for version in 0..24 {
        for id in [
            format!("gpt-image-{version}"),
            format!("tts-{version}"),
            format!("gpt-4o-mini-tts-{version}"),
            format!("text-embedding-{version}"),
        ] {
            entries.push(json!({"id":id}));
        }
        entries.push(json!({"id":format!("chat-alias-{version}")}));
    }
    entries.push(json!({"id":"gpt-4o-mini-tts"}));
    let models = discover(json!(entries)).await.unwrap();
    let mut expected = vec!["gpt-6.1-terra".to_string()];
    for version in 0..24 {
        expected.push(format!("gpt-image-{version}"));
        expected.push(format!("chat-alias-{version}"));
    }
    assert_eq!(
        models.into_iter().map(|m| m.id).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        discover(json!([
            {"id":"tts-1"}, {"id":"gpt-4o-mini-tts"}, {"id":"text-embedding-3-small"}
        ]))
        .await
        .unwrap_err()
        .code(),
        "NET-099"
    );
}
