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
    text_index: HashMap<(String, String, String), Vec<usize>>,
    payload_indexes: HashMap<String, Vec<(String, String)>>,
    seen_api_keys: Vec<String>,
    scroll_calls: usize,
    collection_get_calls: usize,
}

fn tokenize_for_peer(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

fn rebuild_peer_text_index(st: &mut QdrantPeerState, col: &str) {
    st.text_index.retain(|(c, _, _), _| c != col);
    let Some(points) = st.collections.get(col) else {
        return;
    };
    for (idx, (_, payload)) in points.iter().enumerate() {
        for field in ["content", "room"] {
            if let Some(raw) = payload.get(field).and_then(Value::as_str) {
                for tok in tokenize_for_peer(raw) {
                    let list = st
                        .text_index
                        .entry((col.to_string(), field.to_string(), tok))
                        .or_default();
                    if list.last().copied() != Some(idx) {
                        list.push(idx);
                    }
                }
            }
        }
    }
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

fn matches_condition(payload: &Value, cond: &Value) -> bool {
    if cond.get("must").is_some() || cond.get("should").is_some() {
        return matches_filter(payload, Some(cond));
    }
    let key = cond.get("key").and_then(Value::as_str).unwrap_or("");
    let Some(m) = cond.get("match") else {
        return true;
    };
    if let Some(expected) = m.get("value") {
        return payload.get(key) == Some(expected);
    }
    if let Some(text) = m.get("text").and_then(Value::as_str) {
        let hay = payload
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let needle = text.to_lowercase();
        return hay.contains(&needle);
    }
    true
}

fn matches_filter(payload: &Value, filter: Option<&Value>) -> bool {
    let Some(f) = filter else {
        return true;
    };
    if let Some(must) = f.get("must").and_then(Value::as_array) {
        if !must.iter().all(|c| matches_condition(payload, c)) {
            return false;
        }
    } else if let Some(should) = f.get("should").and_then(Value::as_array) {
        if !should.is_empty() && !should.iter().any(|c| matches_condition(payload, c)) {
            return false;
        }
    }
    true
}

fn extract_should_text_candidates(
    st: &QdrantPeerState,
    col: &str,
    filter: Option<&Value>,
) -> Option<HashSet<usize>> {
    let f = filter?;
    let should = f.get("should").and_then(Value::as_array).or_else(|| {
        f.get("must")
            .and_then(Value::as_array)?
            .iter()
            .find_map(|c| c.get("should").and_then(Value::as_array))
    })?;
    let mut candidate_idxs = HashSet::new();
    for cond in should {
        let key = cond.get("key").and_then(Value::as_str)?;
        let term = cond
            .get("match")
            .and_then(|m| m.get("text"))
            .and_then(Value::as_str)?;
        let tokens = tokenize_for_peer(term);
        if tokens.len() != 1 {
            return None;
        }
        if let Some(idxs) =
            st.text_index
                .get(&(col.to_string(), key.to_string(), tokens[0].clone()))
        {
            candidate_idxs.extend(idxs.iter().copied());
        }
    }
    Some(candidate_idxs)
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
                st.collection_get_calls += 1;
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

    if segs.len() == 3 && segs[2] == "index" && method == "PUT" {
        if !st.collections.contains_key(&col) {
            return ("404 Not Found", "{}".to_string());
        }
        let field = json_body
            .get("field_name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let schema = json_body
            .get("field_schema")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let indexes = st.payload_indexes.entry(col.clone()).or_default();
        if !indexes.iter().any(|(f, _)| f == &field) {
            indexes.push((field, schema.clone()));
        }
        if schema == "text" {
            rebuild_peer_text_index(&mut st, &col);
        }
        return (
            "200 OK",
            r#"{"status":"ok","result":{"status":"completed"}}"#.to_string(),
        );
    }

    if segs.len() == 3 && segs[2] == "points" && method == "PUT" {
        let points_store = st.collections.entry(col.clone()).or_default();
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
        rebuild_peer_text_index(&mut st, &col);
        return (
            "200 OK",
            r#"{"status":"ok","result":{"status":"completed"}}"#.to_string(),
        );
    }

    if segs.len() == 4 && segs[2] == "points" && segs[3] == "scroll" && method == "POST" {
        st.scroll_calls += 1;
        let filter = json_body.get("filter");
        let indexed_candidates = extract_should_text_candidates(&st, &col, filter);
        let Some(points_store) = st.collections.get(&col) else {
            return ("404 Not Found", "{}".to_string());
        };
        let limit = json_body.get("limit").and_then(Value::as_u64).unwrap_or(10) as usize;
        let offset = json_body.get("offset").and_then(Value::as_str);
        let mut matching: Vec<&(String, Value)> = match indexed_candidates {
            Some(ref idxs) if st.payload_indexes.contains_key(&col) => idxs
                .iter()
                .filter_map(|&i| points_store.get(i))
                .filter(|(id, payload)| {
                    matches_filter(payload, filter) && offset.is_none_or(|o| id.as_str() >= o)
                })
                .collect(),
            _ => points_store
                .iter()
                .filter(|(id, payload)| {
                    matches_filter(payload, filter) && offset.is_none_or(|o| id.as_str() >= o)
                })
                .collect(),
        };
        if let Some(ord) = json_body.get("order_by") {
            let key = ord
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("created_at");
            let desc = ord
                .get("direction")
                .and_then(Value::as_str)
                .is_some_and(|d| d.eq_ignore_ascii_case("desc"));
            matching.sort_by(|a, b| {
                let va = a.1.get(key).and_then(Value::as_str).unwrap_or("");
                let vb = b.1.get(key).and_then(Value::as_str).unwrap_or("");
                let cmp = if desc { vb.cmp(va) } else { va.cmp(vb) };
                cmp.then_with(|| a.0.cmp(&b.0))
            });
        } else {
            matching.sort_by(|a, b| a.0.cmp(&b.0));
        }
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
        rebuild_peer_text_index(&mut st, &col);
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
    let col = qdrant_collection_name(palace).unwrap();
    let points = st.collections.entry(col.clone()).or_default();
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
    st.payload_indexes.entry(col.clone()).or_insert_with(|| {
        vec![
            ("content".to_string(), "text".to_string()),
            ("room".to_string(), "text".to_string()),
            ("created_at".to_string(), "keyword".to_string()),
        ]
    });
    rebuild_peer_text_index(&mut st, &col);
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
    let col = qdrant_collection_name(palace).unwrap();
    let points = st.collections.get_mut(&col).unwrap();
    let (_, payload) = points
        .iter_mut()
        .find(|(_, payload)| payload["entry_id"] == entry_id)
        .unwrap();
    payload[key] = json!(value);
    if matches!(key, "content" | "room") {
        rebuild_peer_text_index(&mut st, &col);
    }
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

#[tokio::test]
async fn ce12_qdrant_blocks_ssrf_targets_and_redirects_before_reaching_internal_listener() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let trap_hits = Arc::new(AtomicUsize::new(0));
    let trap_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind trap");
    let trap_addr = trap_listener.local_addr().expect("trap addr");
    let trap_hits_srv = Arc::clone(&trap_hits);
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = trap_listener.accept().await {
            trap_hits_srv.fetch_add(1, Ordering::SeqCst);
            sock.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}",
            )
            .await
            .expect("write trap response");
        }
    });

    // 1. Forbidden literal targets (IMDS, RFC1918, Teredo 2001::/32, site-local fec0::/10, zone ID, non-HTTP)
    //    must fail immediately with NET-040 / NET-041 before any socket connect.
    for blocked in [
        "http://169.254.169.254/latest/meta-data",
        "http://10.0.0.1:6333",
        "http://[2001::1]:6333",
        "http://[fec0::1]:6333",
        "http://[::127.0.0.1]:6333",
        "http://[fe80::1%25lo0]:6333",
        "ftp://example.com:6333",
    ] {
        let store = QdrantMemoryStore::single(blocked, Some(Secret::new("qdrant-secret")))
            .expect("construct store");
        let err = store
            .list("palace-ssrf", None, None, 5)
            .await
            .expect_err(blocked);
        assert!(
            matches!(err.code(), "NET-040" | "NET-041"),
            "expected NET-040/NET-041 for {blocked}, got {}: {err}",
            err.code()
        );
    }

    // 2. HTTP 302 redirect from an endpoint to an internal listener must NOT be followed.
    let redirector = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind redirector");
    let redirect_addr = redirector.local_addr().expect("redirect addr");
    tokio::spawn(async move {
        if let Ok((mut sock, _)) = redirector.accept().await {
            let mut buf = [0u8; 1024];
            sock.read(&mut buf).await.expect("read redirect request");
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://{trap_addr}/collections/noexp_palace_redir/points/scroll\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            sock.write_all(resp.as_bytes())
                .await
                .expect("write redirect");
        }
    });

    let redir_store = QdrantMemoryStore::single(
        format!("http://{redirect_addr}"),
        Some(Secret::new("qdrant-secret")),
    )
    .expect("redir store");
    assert!(redir_store.list("redir", None, None, 5).await.is_err());
    assert_eq!(
        trap_hits.load(Ordering::SeqCst),
        0,
        "outbound Qdrant connector must never follow redirects to internal trap listener"
    );

    // 3. DNS resolution returning loopback, dual-record Happy Eyeballs rebind, Teredo, site-local,
    //    or IMDS for a public hostname is rejected fail-closed with NET-041 before opening any socket.
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    let trap_port = trap_addr.port();
    let dns_vectors: Vec<Vec<IpAddr>> = vec![
        vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
        vec![
            IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)),
            IpAddr::V4(Ipv4Addr::LOCALHOST),
        ],
        vec![IpAddr::V6(Ipv6Addr::new(
            0x2001, 0, 0x4136, 0xe378, 0, 0, 0, 1,
        ))],
        vec![IpAddr::V6(Ipv6Addr::new(0xfec0, 0, 0, 0, 0, 0, 0, 1))],
        vec![IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))],
    ];
    for resolved_ips in dns_vectors {
        let store = QdrantMemoryStore::with_dns_lookup(
            format!("http://rebind.attacker.example:{trap_port}"),
            Some(Secret::new("qdrant-secret")),
            Arc::new(move |_| {
                let ips = resolved_ips.clone();
                Box::pin(async move { Ok(ips) })
            }),
            Duration::from_millis(80),
        )
        .expect("store with dns");
        let err = store
            .list("palace-dns", None, None, 5)
            .await
            .expect_err("blocked DNS record");
        assert_eq!(err.code(), "NET-041");
    }
    assert_eq!(trap_hits.load(Ordering::SeqCst), 0);

    // 4. DNS rebinding TOCTOU: lookup #1 returns a public IP while lookup #2 flips to `127.0.0.1`
    //    (pointing at `trap_listener`). Because Lookup #1's validated IP is pinned into the
    //    reqwest connector, Lookup #2 is never invoked and `trap_listener` receives zero hits.
    let rebind_lookups = Arc::new(AtomicUsize::new(0));
    let rebind_lookups_fn = Arc::clone(&rebind_lookups);
    let toctou_store = QdrantMemoryStore::with_dns_lookup(
        format!("http://rebind-toctou.example:{trap_port}"),
        Some(Secret::new("qdrant-secret")),
        Arc::new(move |_| {
            let n = rebind_lookups_fn.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if n == 0 {
                    // Unroutable TEST-NET-like public unicast port that times out in 50ms.
                    Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))])
                } else {
                    Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
                }
            })
        }),
        Duration::from_millis(50),
    )
    .expect("toctou store");
    assert!(toctou_store
        .list("palace-toctou", None, None, 5)
        .await
        .is_err());
    assert_eq!(
        rebind_lookups.load(Ordering::SeqCst),
        1,
        "connector must reuse pinned IP from Lookup #1 without a second DNS query"
    );
    assert_eq!(trap_hits.load(Ordering::SeqCst), 0);

    // 5. End-to-end positive pinning across multi-request `save()` (`GET` + `PUT` + `PUT`):
    //    Lookup #1 resolves `localhost` to `127.0.0.1` (real local Qdrant peer), while Lookup #2+
    //    flips to blocked IMDS `169.254.169.254`. The held `PinLease` completes all 3 requests
    //    against the real peer with strictly 1 DNS lookup!
    let peer_state = Arc::new(Mutex::new(QdrantPeerState::default()));
    let peer_addr = spawn_qdrant_peer(Arc::clone(&peer_state)).await;
    let peer_port = peer_addr.port();
    let pin_lookups = Arc::new(AtomicUsize::new(0));
    let pin_lookups_fn = Arc::clone(&pin_lookups);
    let pinned_store = QdrantMemoryStore::with_dns_lookup(
        format!("http://localhost:{peer_port}"),
        Some(Secret::new("pinned-key")),
        Arc::new(move |_| {
            let n = pin_lookups_fn.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move {
                if n == 0 {
                    Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST)])
                } else {
                    Ok(vec![IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))])
                }
            })
        }),
        Duration::from_secs(3),
    )
    .expect("pinned store");
    pinned_store
        .save(&MemoryEntry {
            id: "m-pinned".into(),
            palace_id: "palace-pinned".into(),
            room: "sec".into(),
            content: "Pinned across ensure_collection and upsert".into(),
            source: MemorySource::ExplicitUser,
            conversation_id: None,
            message_id: None,
            created_at: "2026-12-04T00:00:00Z".into(),
        })
        .await
        .expect("multi-step save succeeds on pinned IP");
    assert_eq!(
        pin_lookups.load(Ordering::SeqCst),
        1,
        "all HTTP requests in save() must share the single pinned DNS lookup"
    );
}

#[tokio::test]
async fn bench_p7_qdrant_10k_recall_server_text_index_vs_scroll_all_and_cursor_pagination() {
    use std::time::Instant;

    let state = Arc::new(Mutex::new(QdrantPeerState::default()));
    let addr = spawn_qdrant_peer(Arc::clone(&state)).await;
    let store = QdrantMemoryStore::single(format!("http://{addr}"), Some(Secret::new("bench-key")))
        .expect("store");

    // 1. Verify ensure_collection caching: 5 consecutive saves to the same palace issue only 1 GET /collections.
    for i in 0..5 {
        store
            .save(&MemoryEntry {
                id: format!("cache-{i}"),
                palace_id: "palace-cache".into(),
                room: "ops".into(),
                content: format!("Cached collection entry {i}"),
                source: MemorySource::ExplicitUser,
                conversation_id: None,
                message_id: None,
                created_at: format!("2026-12-04T00:00:0{i}Z"),
            })
            .await
            .expect("save cached");
    }
    assert_eq!(
        state.lock().unwrap().collection_get_calls,
        1,
        "ensure_collection must be cached per (endpoint, collection)"
    );

    // 2. Seed 10,000 points into palace-10k with bulky realistic payloads (~600 bytes each) + 3 target needles.
    {
        let mut st = state.lock().unwrap();
        let col = qdrant_collection_name("palace-10k").unwrap();
        let filler = "architecture notes for distributed storage wal checkpoint replication consensus latency metrics ".repeat(6);
        let points = st.collections.entry(col.clone()).or_default();
        for n in 0..10_000_usize {
            let entry_id = format!("mem-{n:05}");
            let content = if matches!(n, 1_337 | 5_432 | 9_876) {
                format!("needle_hyperion_vector_recall target {n} {filler}")
            } else {
                format!("background record {n} {filler}")
            };
            points.push((
                entry_id_to_qdrant_point_id(&entry_id),
                json!({
                    "entry_id": entry_id,
                    "palace_id": "palace-10k",
                    "room": "notes",
                    "content": content,
                    "source": "explicit_user",
                    "created_at": format!("2026-12-04T00:{:02}:{:02}Z", (n / 60) % 60, n % 60),
                }),
            ));
        }
        st.payload_indexes.insert(
            col.clone(),
            vec![
                ("content".into(), "text".into()),
                ("room".into(), "text".into()),
                ("created_at".into(), "keyword".into()),
            ],
        );
        rebuild_peer_text_index(&mut st, &col);
    }

    // Warmup both paths once.
    assert_eq!(
        store.export_entries("palace-10k").await.unwrap().len(),
        10_000
    );
    assert_eq!(
        store
            .search("palace-10k", "needle_hyperion_vector_recall", None, 5)
            .await
            .unwrap()
            .len(),
        3
    );

    // Baseline: legacy `scroll_all` full-collection download + client-side lexical scoring.
    state.lock().unwrap().scroll_calls = 0;
    let b_start = Instant::now();
    let all_entries = store.export_entries("palace-10k").await.unwrap();
    let baseline_hits: Vec<String> = all_entries
        .into_iter()
        .filter(|e| {
            keyword_overlap_score("needle_hyperion_vector_recall", &e.content, &e.room) > 0.0
        })
        .map(|e| e.id)
        .collect();
    let baseline_ms = b_start.elapsed().as_secs_f64() * 1000.0;
    let baseline_pages = state.lock().unwrap().scroll_calls;

    // Treatment: server-side `field_schema: "text"` + `match.text` filter (average of 10 runs).
    state.lock().unwrap().scroll_calls = 0;
    let rounds = 10_usize;
    let t_start = Instant::now();
    let mut treatment_hits = Vec::new();
    for _ in 0..rounds {
        treatment_hits = store
            .search(
                "palace-10k",
                "needle_hyperion_vector_recall",
                Some("notes"),
                5,
            )
            .await
            .unwrap();
    }
    let treatment_ms = t_start.elapsed().as_secs_f64() * 1000.0 / (rounds as f64);
    let treatment_pages_per_call = state.lock().unwrap().scroll_calls / rounds;
    let speedup = baseline_ms / treatment_ms.max(0.001);

    assert_eq!(baseline_hits.len(), 3);
    assert_eq!(treatment_hits.len(), 3);
    assert_eq!(
        treatment_pages_per_call, 1,
        "server-side text filter must use 1 request"
    );
    assert!(
        baseline_pages >= 10,
        "scroll_all over 10k entries takes >= 10 pages"
    );

    // 3. Verify cursor pagination via `list_page`.
    let (p1, c1) = store
        .list_page("palace-10k", Some("notes"), None, 25, None)
        .await
        .unwrap();
    assert_eq!(p1.len(), 25);
    assert!(c1.is_some());
    let (p2, c2) = store
        .list_page("palace-10k", Some("notes"), None, 25, c1.as_ref())
        .await
        .unwrap();
    assert_eq!(p2.len(), 25);
    assert!(c2.is_some());
    assert_ne!(p1[0].id, p2[0].id);

    assert!(
        speedup >= 20.0,
        "expected substantial speedup from server-side text index over 10k scroll_all, got {speedup:.1}x (baseline={baseline_ms:.2}ms, treatment={treatment_ms:.3}ms)"
    );
}
