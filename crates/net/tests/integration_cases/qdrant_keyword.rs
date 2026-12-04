//! 职责：`crates/net` 集成测试用例模块 `qdrant_keyword`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

use kernel::{MemoryEntry, MemorySource, MemoryStore};
use net::{qdrant_collection_name, QdrantMemoryStore, QdrantPalaceEndpoint};
use std::sync::Arc;

#[tokio::test]
#[ignore = "requires an explicitly configured temporary Qdrant container"]
async fn real_qdrant_stores_vectorless_points_and_recalls_them_by_keyword() {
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
    store.save(&entry).await.expect("store first version");
    entry.content = "Updated searchable phrase".into();
    store.save(&entry).await.expect("update payload");
    let collection = qdrant_collection_name(&palace).expect("collection");
    let client = reqwest::Client::new();
    let point: serde_json::Value = client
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
    assert_eq!(
        point["result"]["payload"]["content"],
        "Updated searchable phrase"
    );
    assert!(
        point["result"]["vector"].is_null() || point["result"]["vector"] == serde_json::json!({})
    );
    let hits = store
        .search(&palace, "searchable", Some("ops"), 8)
        .await
        .expect("real keyword search");
    assert_eq!(hits[0].entry.id, entry.id);
    assert!(store
        .search(&palace, "Original", Some("ops"), 8)
        .await
        .expect("search for the replaced text")
        .is_empty());
    client
        .delete(format!("{origin}/collections/{collection}"))
        .send()
        .await
        .expect("remove temporary collection")
        .error_for_status()
        .expect("clean");
}
