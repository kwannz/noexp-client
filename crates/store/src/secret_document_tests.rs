use super::*;

const OFFICIAL: &str = "https://ai.noexp.net";
const GRAY: &str = "https://pro.noexp.net";

#[test]
fn a_pre_slot_value_becomes_the_legacy_origins_slot_and_is_marked_for_rewrite() {
    let decoded = GatewayDocument::parse("  sk-legacy-1111\n", OFFICIAL).expect("parse");
    assert!(decoded.legacy);
    assert_eq!(
        decoded.document.api_key(OFFICIAL).as_deref(),
        Some("sk-legacy-1111")
    );
    assert_eq!(decoded.document.api_key(GRAY), None);
    let value: serde_json::Value =
        serde_json::from_str(&decoded.document.encode()).expect("encoded JSON");
    assert_eq!(
        value,
        serde_json::json!({"v": 1, "gateways": {
            OFFICIAL: {"api_key": "sk-legacy-1111", "key_source": "manual"},
        }})
    );
}

#[test]
fn a_saved_key_is_marked_manual_and_clearing_it_drops_the_mark_with_it() {
    let mut doc = GatewayDocument::empty();
    doc.set_api_key(GRAY, Some("sk-gray"));
    let value: serde_json::Value = serde_json::from_str(&doc.encode()).expect("encoded JSON");
    assert_eq!(
        value["gateways"][GRAY],
        serde_json::json!({"api_key": "sk-gray", "key_source": "manual"})
    );
    doc.set_api_key(GRAY, None);
    assert!(
        doc.is_empty(),
        "no key_source left behind: {}",
        doc.encode()
    );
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
    let mut doc = GatewayDocument::parse(raw, OFFICIAL)
        .expect("parse")
        .document;
    doc.set_api_key(GRAY, Some("sk-gray"));
    doc.set_api_key(OFFICIAL, None);
    let reread = GatewayDocument::parse(&doc.encode(), OFFICIAL)
        .expect("reparse")
        .document;
    assert_eq!(reread.api_key(OFFICIAL), None);
    assert_eq!(reread.api_key(GRAY).as_deref(), Some("sk-gray"));
    let encoded = reread.encode();
    assert!(encoded.contains(r#""later":{"x":1}"#), "{encoded}");
    assert!(encoded.contains(r#""device_id":"d-1""#), "{encoded}");
    let value: serde_json::Value = serde_json::from_str(&encoded).expect("JSON");
    assert_eq!(
        value["gateways"][OFFICIAL],
        serde_json::json!({"later": {"x": 1}}),
        "key_source is cleared with the key"
    );
    assert!(!reread.is_empty());
}

#[test]
fn clearing_the_last_key_empties_the_document() {
    let mut doc = GatewayDocument::empty();
    doc.set_api_key(GRAY, Some("sk-gray"));
    assert!(!doc.is_empty());
    doc.set_api_key(GRAY, None);
    assert!(doc.is_empty());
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
    ] {
        let err = GatewayDocument::parse(raw, OFFICIAL)
            .err()
            .unwrap_or_else(|| panic!("{raw} refused"));
        assert_eq!(err.code(), UNREADABLE_DOCUMENT_CODE, "{raw}");
    }
}

#[test]
fn a_fallback_file_decides_only_its_own_slot() {
    let mut keychain = GatewayDocument::empty();
    keychain.set_api_key(OFFICIAL, Some("sk-off-keychain"));
    keychain.set_api_key(GRAY, Some("sk-gray-stale"));
    let mut fallback = GatewayDocument::empty();
    fallback.set_api_key(OFFICIAL, Some("sk-off-fallback"));
    keychain.absorb_fallback(&fallback, GRAY);
    assert_eq!(
        keychain.api_key(OFFICIAL).as_deref(),
        Some("sk-off-keychain")
    );
    assert_eq!(keychain.api_key(GRAY), None, "the fallback cleared it");

    let mut empty = GatewayDocument::empty();
    let mut gray_fallback = GatewayDocument::empty();
    gray_fallback.set_api_key(GRAY, Some("sk-gray"));
    gray_fallback.set_api_key(OFFICIAL, Some("sk-off"));
    empty.absorb_fallback(&gray_fallback, GRAY);
    assert_eq!(empty.api_key(GRAY).as_deref(), Some("sk-gray"));
    assert_eq!(
        empty.api_key(OFFICIAL),
        None,
        "another build's slot in a fallback file may be a key that build has since deleted"
    );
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
