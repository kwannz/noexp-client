use kernel::{MemoryEntry, MemorySource, MemoryStore};
use net::{qdrant_collection_name, QdrantMemoryStore, QdrantPalaceEndpoint};
use std::sync::Arc;

#[tokio::test]
#[ignore = "requires an explicitly configured temporary Qdrant container"]
async fn real_qdrant_keeps_existing_vectors_and_new_keyword_entries_have_none() {
    let address: std::net::SocketAddr = std::env::var("NOEXP_TEST_QDRANT_ADDR")
        .expect("temporary Qdrant address")
        .parse()
        .expect("socket address");
    assert!(address.ip().is_loopback());
    let origin = format!("http://{address}");
    let endpoint = origin.clone();
    let palace = uuid::Uuid::new_v4().to_string();
    let owned = palace.clone();
    let store = QdrantMemoryStore::new(
        Arc::new(move |_| {
            Ok(QdrantPalaceEndpoint {
                base_url: endpoint.clone(),
                api_key: None,
                embedding_dim: 2,
            })
        }),
        Arc::new(move || Ok(vec![owned.clone()])),
    )
    .expect("Qdrant client");
    let mut entry = MemoryEntry {
        id: uuid::Uuid::new_v4().to_string(),
        palace_id: palace.clone(),
        room: "ops".into(),
        content: "Original keyword".into(),
        source: MemorySource::ExplicitUser,
        conversation_id: None,
        message_id: None,
        created_at: String::new(),
    };
    store
        .save(&entry, Some(&[1., 0.]))
        .await
        .expect("store historical vector");
    entry.content = "Updated searchable phrase".into();
    store.save(&entry, None).await.expect("update payload");
    let collection = qdrant_collection_name(&palace).expect("collection");
    let client = reqwest::Client::new();
    let url = format!(
        "{origin}/collections/{collection}/points/{}?with_vector=true",
        entry.id
    );
    let result: serde_json::Value = client
        .get(url)
        .send()
        .await
        .expect("get")
        .json()
        .await
        .expect("response");
    assert_eq!(result["result"]["vector"], serde_json::json!([1.0, 0.0]));
    entry.id = uuid::Uuid::new_v4().to_string();
    entry.content = "Independent keyword-only entry".into();
    store
        .save(&entry, None)
        .await
        .expect("new vectorless point");
    let result: serde_json::Value = client
        .get(format!(
            "{origin}/collections/{collection}/points/{}?with_vector=true",
            entry.id
        ))
        .send()
        .await
        .expect("get")
        .json()
        .await
        .expect("point");
    assert!(
        result["result"]["vector"].is_null() || result["result"]["vector"] == serde_json::json!({})
    );
    let hits = store
        .search(&palace, "Independent", None, Some("ops"), 8)
        .await
        .expect("real keyword search");
    assert_eq!(hits[0].entry.id, entry.id);
    client
        .delete(format!("{origin}/collections/{collection}"))
        .send()
        .await
        .expect("remove temporary collection")
        .error_for_status()
        .expect("clean");
}
