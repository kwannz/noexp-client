// 职责：单元测试 `GatewayDocument` 与 `SlotRecord<T>` 的分槽解析、单调代际递增、删除墓碑、未知字段保留与新旧格式合并语义。
// 边界与依赖：仅在 `#[cfg(test)]` 下作为 `secret_document` 子模块编译，纯内存 JSON 验证零 I/O。
// 核心不变量/约束：高代际严格胜出、墓碑不复活已删凭据、旧版无代际文档 `#[serde(default)]` 兼容、未知字段无损保留且 `Debug` 绝不泄漏明文密钥。

use super::*;

const OFFICIAL: &str = "https://ai.noexp.net";
const GRAY: &str = "https://pro.noexp.net";

impl GatewayDocument {
    fn is_empty(&self) -> bool {
        self.gateways.is_empty() && self.extra.is_empty()
    }
    fn key_source(&self, origin: &str) -> Option<String> {
        self.gateways.get(origin)?.key_source.clone()
    }
    fn set_api_key(&mut self, origin: &str, key: Option<&str>) {
        SlotChange::Key(key).apply(self, origin, false).unwrap();
    }
    fn clear_account(&mut self, origin: &str, clear_app_key: bool) {
        SlotChange::ClearAccount(clear_app_key)
            .apply(self, origin, false)
            .unwrap();
    }
    fn absorb_fallback(&mut self, fallback: &GatewayDocument, own: &str) {
        self.merge_slot_from(fallback, own, true).unwrap();
    }
}

#[test]
fn a_pre_slot_value_becomes_the_legacy_origins_slot_and_is_marked_for_rewrite() {
    let (doc, legacy) = GatewayDocument::parse("  sk-legacy-1111\n", OFFICIAL).expect("parse");
    assert!(legacy);
    assert_eq!(doc.api_key(OFFICIAL).as_deref(), Some("sk-legacy-1111"));
    assert_eq!(doc.api_key(GRAY), None);
    let rec = doc.slot_record(OFFICIAL).expect("legacy slot record");
    assert_eq!(rec.generation, 0);
    assert_eq!(rec.updated_at_ms, 0);
    let value: serde_json::Value = serde_json::from_str(&doc.encode()).expect("encoded JSON");
    assert_eq!(
        value,
        serde_json::json!({"v": 1, "gateways": {
            OFFICIAL: {"api_key": "sk-legacy-1111", "key_source": "manual"},
        }})
    );
}

#[test]
fn a_saved_key_is_marked_manual_with_monotonic_generation_and_clearing_leaves_a_tombstone() {
    let mut doc = GatewayDocument::empty();
    doc.set_api_key(GRAY, Some("sk-gray"));
    let first = doc.slot_record(GRAY).expect("slot record");
    assert_eq!(first.generation, 1);
    assert!(first.updated_at_ms > 0);

    let value: serde_json::Value = serde_json::from_str(&doc.encode()).expect("encoded JSON");
    assert_eq!(value["gateways"][GRAY]["api_key"], "sk-gray");
    assert_eq!(value["gateways"][GRAY]["key_source"], "manual");
    assert_eq!(value["gateways"][GRAY]["generation"], 1);
    assert!(value["gateways"][GRAY]["updated_at_ms"].as_i64().unwrap() > 0);

    doc.set_api_key(GRAY, None);
    assert_eq!(doc.api_key(GRAY), None);
    assert_eq!(doc.key_source(GRAY), None);
    let tomb = doc.slot_record(GRAY).expect("tombstone record");
    assert_eq!(tomb.value, None);
    assert_eq!(tomb.generation, 2);
    assert!(tomb.updated_at_ms > first.updated_at_ms);
    let encoded_after: serde_json::Value = serde_json::from_str(&doc.encode()).expect("JSON");
    assert!(encoded_after["gateways"][GRAY].get("api_key").is_none());
    assert!(encoded_after["gateways"][GRAY].get("key_source").is_none());
    assert_eq!(encoded_after["gateways"][GRAY]["generation"], 2);
}

#[test]
fn deleting_an_absent_slot_keeps_an_empty_document_empty() {
    let mut doc = GatewayDocument::empty();
    doc.set_api_key(GRAY, None);
    doc.clear_account(GRAY, true);
    assert!(doc.is_empty());
    assert_eq!(doc.slot_record(GRAY), None);
}

#[test]
fn debug_output_never_shows_a_key() {
    let mut doc = GatewayDocument::empty();
    doc.set_api_key(OFFICIAL, Some("sk-must-not-leak-1234"));
    let shown = format!("{doc:?}");
    assert!(!shown.contains("sk-must-not-leak"), "{shown}");
}

#[test]
fn slots_are_independent_and_unknown_fields_survive_a_rewrite() {
    let raw = r#"{"v":1,"device_id":"d-1","gateways":{"https://ai.noexp.net":{"api_key":"sk-off","key_source":"manual","later":{"x":1}}}}"#;
    let mut doc = GatewayDocument::parse(raw, OFFICIAL).expect("parse").0;
    doc.set_api_key(GRAY, Some("sk-gray"));
    doc.set_api_key(OFFICIAL, None);
    let reread = GatewayDocument::parse(&doc.encode(), OFFICIAL)
        .expect("reparse")
        .0;
    assert_eq!(reread.api_key(OFFICIAL), None);
    assert_eq!(reread.api_key(GRAY).as_deref(), Some("sk-gray"));
    let encoded = reread.encode();
    assert!(encoded.contains(r#""later":{"x":1}"#), "{encoded}");
    assert!(encoded.contains(r#""device_id":"d-1""#), "{encoded}");
    let value: serde_json::Value = serde_json::from_str(&encoded).expect("JSON");
    assert_eq!(
        value["gateways"][OFFICIAL]["later"],
        serde_json::json!({"x": 1})
    );
    assert!(
        value["gateways"][OFFICIAL].get("key_source").is_none(),
        "key_source is cleared with the key"
    );
    assert_eq!(value["gateways"][OFFICIAL]["generation"], 1);
    assert!(!reread.is_empty());
}

#[test]
fn slot_record_serde_backward_compatibility_defaults_missing_generation_and_timestamp() {
    let legacy_json = r#"{"value":"legacy"}"#;
    let parsed: SlotRecord<String> = serde_json::from_str(legacy_json).expect("legacy slot record");
    assert_eq!(parsed.value.as_deref(), Some("legacy"));
    assert_eq!(parsed.generation, 0);
    assert_eq!(parsed.updated_at_ms, 0);

    let camel_json = r#"{"value":"camel","generation":4,"updatedAtMs":1700000000123}"#;
    let parsed_camel: SlotRecord<String> =
        serde_json::from_str(camel_json).expect("camelCase updatedAtMs");
    assert_eq!(parsed_camel.generation, 4);
    assert_eq!(parsed_camel.updated_at_ms, 1_700_000_000_123);
}

#[test]
fn a_newer_or_unreadable_document_is_refused_with_its_own_code() {
    let newer = GatewayDocument::parse(r#"{"v":2,"gateways":{}}"#, OFFICIAL)
        .err()
        .expect("newer format refused");
    assert_eq!(newer.code(), NEWER_DOCUMENT_CODE);
    for raw in [
        "{not json",
        r#"{"gateways":{}}"#,
        r#"{"v":1}"#,
        r#"{"v":1,"gateways":{"https://ai.noexp.net":"sk"}}"#,
        r#"{"v":1,"gateways":{"https://ai.noexp.net":{"api_key":5}}}"#,
        r#"{"v":1,"gateways":{"https://ai.noexp.net":{"api_key":"sk","generation":"bad"}}}"#,
        r#"{"v":1,"gateways":{"https://ai.noexp.net":{"api_key":"sk","updated_at_ms":"bad"}}}"#,
    ] {
        let err = GatewayDocument::parse(raw, OFFICIAL)
            .err()
            .unwrap_or_else(|| panic!("{raw} refused"));
        assert_eq!(err.code(), UNREADABLE_DOCUMENT_CODE, "{raw}");
    }
}

#[test]
fn absorb_fallback_merges_only_own_slot_by_monotonic_generation_and_respects_legacy_deletions() {
    // 1. Legacy v0.1.0 (generation 0) slot in keychain is cleared by a v0.1.0 empty fallback,
    // while another build's slot in fallback is ignored.
    let mut legacy_keychain = GatewayDocument::parse(
        r#"{"v":1,"gateways":{"https://ai.noexp.net":{"api_key":"sk-off-keychain"},"https://pro.noexp.net":{"api_key":"sk-gray-legacy"}}}"#,
        OFFICIAL,
    )
    .unwrap()
    .0;
    let mut legacy_fallback = GatewayDocument::empty();
    legacy_fallback.set_api_key(OFFICIAL, Some("sk-off-fallback"));
    legacy_keychain.absorb_fallback(&legacy_fallback, GRAY);
    assert_eq!(
        legacy_keychain.api_key(OFFICIAL).as_deref(),
        Some("sk-off-keychain")
    );
    assert_eq!(
        legacy_keychain.api_key(GRAY),
        None,
        "legacy gen-0 slot cleared by empty fallback"
    );

    // 2. Versioned slots: higher generation strictly wins; tombstones beat lower generations;
    // stale fallback never overwrites a higher keychain generation.
    let mut keychain = GatewayDocument::empty();
    keychain.set_api_key(GRAY, Some("sk-gray-gen1")); // gen 1
    let mut fallback_tombstone = keychain.only_slot(GRAY);
    fallback_tombstone.set_api_key(GRAY, None); // gen 2 tombstone
    keychain.absorb_fallback(&fallback_tombstone, GRAY);
    assert_eq!(keychain.api_key(GRAY), None);
    assert_eq!(keychain.slot_record(GRAY).unwrap().generation, 2);

    // Now keychain advances to gen 3 (`sk-gray-gen3`); stale `fallback_tombstone` (gen 2) cannot wipe it.
    keychain.set_api_key(GRAY, Some("sk-gray-gen3")); // gen 3
    keychain.absorb_fallback(&fallback_tombstone, GRAY);
    assert_eq!(keychain.api_key(GRAY).as_deref(), Some("sk-gray-gen3"));
    assert_eq!(keychain.slot_record(GRAY).unwrap().generation, 3);

    // Other build's slot in a fallback file is never imported.
    let mut empty = GatewayDocument::empty();
    let mut gray_fallback = GatewayDocument::empty();
    gray_fallback.set_api_key(GRAY, Some("sk-gray"));
    gray_fallback.set_api_key(OFFICIAL, Some("sk-off"));
    empty.absorb_fallback(&gray_fallback, GRAY);
    assert_eq!(empty.api_key(GRAY).as_deref(), Some("sk-gray"));
    assert_eq!(empty.api_key(OFFICIAL), None);
}

#[test]
fn only_slot_keeps_just_that_origins_slot() {
    let mut document = GatewayDocument::empty();
    document.set_api_key(OFFICIAL, Some("sk-off"));
    document.set_api_key(GRAY, Some("sk-gray"));
    let own = document.only_slot(GRAY);
    assert_eq!(own.api_key(GRAY).as_deref(), Some("sk-gray"));
    assert_eq!(own.api_key(OFFICIAL), None);
    assert!(GatewayDocument::empty().only_slot(GRAY).is_empty());
}
