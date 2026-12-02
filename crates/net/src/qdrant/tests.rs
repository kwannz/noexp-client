use super::*;
use std::collections::HashMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

// Local Qdrant protocol peer: a real HTTP server on 127.0.0.1 speaking the
// Qdrant REST API. `QdrantMemoryStore` reaches it over a real socket with
// its production code unchanged (AGENTS.md protocol-peer exception).
#[derive(Default)]
struct QdrantPeerState {
    collections: HashMap<String, Vec<(String, Value)>>,
    seen_api_keys: Vec<String>,
}

async fn spawn_qdrant_peer(state: Arc<Mutex<QdrantPeerState>>) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind qdrant peer");
    let addr = listener.local_addr().expect("local addr");

    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let state = Arc::clone(&state);
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let mut content_length: usize = 0;
                let mut header_end: Option<usize> = None;

                loop {
                    let Ok(n) = sock.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let h_end = pos + 4;
                            header_end = Some(h_end);
                            let headers_str = String::from_utf8_lossy(&raw[..pos]);
                            for line in headers_str.lines() {
                                if let Some(v) = line.to_lowercase().strip_prefix("content-length:")
                                {
                                    content_length = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                    if let Some(h_end) = header_end {
                        if raw.len() >= h_end + content_length {
                            break;
                        }
                    }
                }

                let Some(h_end) = header_end else {
                    return;
                };
                let header_str = String::from_utf8_lossy(&raw[..h_end - 4]).to_string();
                let body_str = String::from_utf8_lossy(&raw[h_end..]).to_string();
                let first_line = header_str.lines().next().unwrap_or("");
                let parts: Vec<&str> = first_line.split_whitespace().collect();
                if parts.len() < 2 {
                    return;
                }
                let method = parts[0];
                let path_only = parts[1].split('?').next().unwrap_or(parts[1]);

                for line in header_str.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("api-key") {
                            state
                                .lock()
                                .unwrap()
                                .seen_api_keys
                                .push(v.trim().to_string());
                        }
                    }
                }

                let (status, resp_body) =
                    handle_qdrant_peer_request(&state, method, path_only, &body_str);
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                let _write_res = sock.write_all(response.as_bytes()).await;
            });
        }
    });

    addr
}

fn matches_filter(payload: &Value, filter: Option<&Value>) -> bool {
    let Some(must) = filter.and_then(|f| f.get("must")).and_then(Value::as_array) else {
        return true;
    };
    for cond in must {
        let key = cond.get("key").and_then(Value::as_str).unwrap_or("");
        let expected = cond.get("match").and_then(|m| m.get("value"));
        if payload.get(key) != expected {
            return false;
        }
    }
    true
}

fn handle_qdrant_peer_request(
    state: &Arc<Mutex<QdrantPeerState>>,
    method: &str,
    path: &str,
    body: &str,
) -> (&'static str, String) {
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if segs.len() < 2 || segs[0] != "collections" {
        return ("404 Not Found", r#"{"status":"error"}"#.to_string());
    }
    let col = segs[1].to_string();
    let mut st = state.lock().unwrap();

    if segs.len() == 2 {
        return match method {
            "GET" => {
                if st.collections.contains_key(&col) {
                    ("200 OK", r#"{"status":"ok","result":{}}"#.to_string())
                } else {
                    ("404 Not Found", r#"{"status":"error"}"#.to_string())
                }
            }
            "PUT" => {
                st.collections.entry(col).or_default();
                ("200 OK", r#"{"status":"ok","result":true}"#.to_string())
            }
            _ => ("405 Method Not Allowed", "{}".to_string()),
        };
    }

    let json_body: Value = serde_json::from_str(body).unwrap_or(Value::Null);

    if segs.len() == 3 && segs[2] == "points" && method == "PUT" {
        let points_store = st.collections.entry(col).or_default();
        if let Some(pts) = json_body.get("points").and_then(Value::as_array) {
            for pt in pts {
                let id = pt
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let payload = pt.get("payload").cloned().unwrap_or(Value::Null);
                points_store.retain(|(existing_id, _)| existing_id != &id);
                points_store.push((id, payload));
            }
        }
        return (
            "200 OK",
            r#"{"status":"ok","result":{"status":"completed"}}"#.to_string(),
        );
    }

    if segs.len() == 4 && segs[2] == "points" && segs[3] == "scroll" && method == "POST" {
        let Some(points_store) = st.collections.get(&col) else {
            return ("404 Not Found", "{}".to_string());
        };
        // Like Qdrant: points ordered by id, `offset` is the first id to return and
        // `next_page_offset` the id that starts the next page (null on the last page).
        let filter = json_body.get("filter");
        let limit = json_body.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
        let offset = json_body.get("offset").and_then(Value::as_str);
        let mut matching: Vec<&(String, Value)> = points_store
            .iter()
            .filter(|(id, payload)| {
                matches_filter(payload, filter) && offset.is_none_or(|o| id.as_str() >= o)
            })
            .collect();
        matching.sort_by(|a, b| a.0.cmp(&b.0));
        let next_page_offset = matching.get(limit).map(|(id, _)| id.clone());
        let result_points: Vec<Value> = matching
            .iter()
            .take(limit)
            .map(|(id, payload)| json!({ "id": id, "payload": payload }))
            .collect();
        return (
            "200 OK",
            json!({ "result": { "points": result_points, "next_page_offset": next_page_offset } })
                .to_string(),
        );
    }

    if segs.len() == 4 && segs[2] == "points" && segs[3] == "delete" && method == "POST" {
        let Some(points_store) = st.collections.get_mut(&col) else {
            return ("404 Not Found", "{}".to_string());
        };
        if let Some(ids) = json_body.get("points").and_then(Value::as_array) {
            let id_set: HashSet<String> = ids
                .iter()
                .filter_map(Value::as_str)
                .map(ToString::to_string)
                .collect();
            points_store.retain(|(id, _)| !id_set.contains(id));
        } else if let Some(filter) = json_body.get("filter") {
            points_store.retain(|(_, payload)| !matches_filter(payload, Some(filter)));
        }
        return (
            "200 OK",
            r#"{"status":"ok","result":{"status":"completed"}}"#.to_string(),
        );
    }

    ("404 Not Found", "{}".to_string())
}

#[tokio::test]
async fn qdrant_peer_end_to_end_crud_isolation_export_import_and_auto_cascade() {
    let state = Arc::new(Mutex::new(QdrantPeerState::default()));
    let addr = spawn_qdrant_peer(Arc::clone(&state)).await;

    let store =
        QdrantMemoryStore::single(format!("http://{addr}"), Some(Secret::new("qdrant-key-42")))
            .expect("create qdrant store");

    // Save to Palace A (AutoDistill + ExplicitUser) and Palace B (isolated collection)
    let auto_a = store
        .save(&MemoryEntry {
            id: "m-auto".to_string(),
            palace_id: "palace-alpha".to_string(),
            room: "notes".to_string(),
            content: "Temporary auto distill memory".to_string(),
            source: MemorySource::AutoDistill,
            conversation_id: Some("conv-99".to_string()),
            message_id: Some("msg-1".to_string()),
            created_at: "2026-12-01T00:00:00Z".to_string(),
        })
        .await
        .expect("save auto_a");

    let explicit_a = store
        .save(&MemoryEntry {
            id: "m-explicit".to_string(),
            palace_id: "palace-alpha".to_string(),
            room: "prefs".to_string(),
            content: "Always use TypeScript strict mode".to_string(),
            source: MemorySource::ExplicitUser,
            conversation_id: Some("conv-99".to_string()),
            message_id: Some("msg-2".to_string()),
            created_at: "2026-12-01T00:01:00Z".to_string(),
        })
        .await
        .expect("save explicit_a");

    store
        .save(&MemoryEntry {
            id: "m-beta".to_string(),
            palace_id: "palace-beta".to_string(),
            room: "secrets".to_string(),
            content: "Beta palace isolated note".to_string(),
            source: MemorySource::ExplicitUser,
            conversation_id: Some("conv-other".to_string()),
            message_id: None,
            created_at: "2026-12-01T00:02:00Z".to_string(),
        })
        .await
        .expect("save beta");

    // Verify api-key header was forwarded
    assert!(state
        .lock()
        .unwrap()
        .seen_api_keys
        .iter()
        .any(|k| k == "qdrant-key-42"));

    // Verify collection isolation: searching palace-alpha never returns palace-beta
    let alpha_hits = store
        .search("palace-alpha", "TypeScript", Some("prefs"), 5)
        .await
        .expect("search alpha");
    assert_eq!(alpha_hits.len(), 1);
    assert_eq!(alpha_hits[0].entry.id, explicit_a.id);

    // Cascade delete auto_distill for conv-99: removes auto_a, preserves explicit_a!
    let touched = store
        .delete_auto_for_conversation("conv-99")
        .await
        .expect("delete_auto_for_conversation");
    assert!(touched >= 1);

    let after_cascade = store
        .list("palace-alpha", None, None, 20)
        .await
        .expect("list alpha after cascade");
    assert_eq!(after_cascade.len(), 1);
    assert_eq!(after_cascade[0].id, explicit_a.id);
    assert_ne!(after_cascade[0].id, auto_a.id);

    // Export & import into palace-gamma + delete single entry
    let exported = store.export_entries("palace-alpha").await.expect("export");
    assert_eq!(exported.len(), 1);
    let imported = store
        .import_entries("palace-gamma", &exported)
        .await
        .expect("import");
    assert_eq!(imported, 1);

    assert!(store
        .delete("palace-gamma", &explicit_a.id)
        .await
        .expect("delete"));
    let gamma_after = store
        .list("palace-gamma", None, None, 10)
        .await
        .expect("list gamma");
    assert!(gamma_after.is_empty());
}

/// Seeds `total` points named `m-00000`.. into the peer's collection for `palace`, all in room
/// `notes` with content `note <n>` and one creation time. Returns the entry ids in the order
/// the peer (like Qdrant) scrolls them: by point id.
fn seed_points(state: &Mutex<QdrantPeerState>, palace: &str, total: usize) -> Vec<String> {
    let mut st = state.lock().unwrap();
    let points = st
        .collections
        .entry(qdrant_collection_name(palace).unwrap())
        .or_default();
    for n in 0..total {
        let entry_id = format!("m-{n:05}");
        points.push((
            entry_id_to_qdrant_point_id(&entry_id),
            json!({
                "entry_id": entry_id, "palace_id": palace, "room": "notes",
                "content": format!("note {n}"), "source": "explicit_user",
                "created_at": "2026-12-02T00:00:00Z",
            }),
        ));
    }
    let mut by_point_id: Vec<(String, String)> = points
        .iter()
        .map(|(id, payload)| {
            (
                id.clone(),
                payload["entry_id"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    by_point_id.sort();
    by_point_id
        .into_iter()
        .map(|(_, entry_id)| entry_id)
        .collect()
}

/// Replaces one field of a seeded point's payload.
fn set_payload(
    state: &Mutex<QdrantPeerState>,
    palace: &str,
    entry_id: &str,
    key: &str,
    value: &str,
) {
    let mut st = state.lock().unwrap();
    let points = st
        .collections
        .get_mut(&qdrant_collection_name(palace).unwrap())
        .unwrap();
    let (_, payload) = points
        .iter_mut()
        .find(|(_, payload)| payload["entry_id"] == entry_id)
        .unwrap();
    payload[key] = json!(value);
}

#[tokio::test]
async fn keyword_search_and_list_reach_entries_scrolled_after_the_first_page() {
    let state = Arc::new(Mutex::new(QdrantPeerState::default()));
    let addr = spawn_qdrant_peer(Arc::clone(&state)).await;
    let order = seed_points(&state, "palace-wide", 1_200);
    // The entry the scroll returns last: far beyond the first 500 (search) or 200 (list) points.
    let last = order.last().unwrap().clone();
    set_payload(
        &state,
        "palace-wide",
        &last,
        "content",
        "zebra crossing checklist",
    );
    set_payload(
        &state,
        "palace-wide",
        &last,
        "created_at",
        "2026-12-03T00:00:00Z",
    );
    let store = QdrantMemoryStore::single(format!("http://{addr}"), None).expect("store");

    let hits = store
        .search("palace-wide", "zebra", None, 5)
        .await
        .expect("search");
    let hit_ids: Vec<&str> = hits.iter().map(|h| h.entry.id.as_str()).collect();
    assert_eq!(
        hit_ids,
        [last.as_str()],
        "the only match is found wherever it sorts"
    );

    let newest = store
        .list("palace-wide", None, None, 3)
        .await
        .expect("list");
    assert_eq!(
        newest[0].id, last,
        "the newest entry of the whole palace leads the list"
    );

    let filtered = store
        .list("palace-wide", Some("notes"), Some("zebra"), 10)
        .await
        .expect("filtered list");
    let filtered_ids: Vec<&str> = filtered.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        filtered_ids,
        [last.as_str()],
        "the list filter looks at every entry"
    );
}

#[tokio::test]
async fn export_entries_pages_through_every_point_beyond_ten_thousand() {
    let state = Arc::new(Mutex::new(QdrantPeerState::default()));
    let addr = spawn_qdrant_peer(Arc::clone(&state)).await;
    let total = 10_001usize;
    seed_points(&state, "palace-big", total);
    let store = QdrantMemoryStore::single(format!("http://{addr}"), None).expect("store");

    let exported = store.export_entries("palace-big").await.expect("export");

    let ids: HashSet<String> = exported.iter().map(|e| e.id.clone()).collect();
    assert_eq!(exported.len(), total, "every stored entry is exported");
    assert_eq!(ids.len(), total, "no entry is exported twice across pages");
    assert!(ids.contains("m-00000") && ids.contains("m-10000"));
}
