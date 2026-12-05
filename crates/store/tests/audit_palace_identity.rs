//! 职责：验证 CODE-AUDIT-01-PALACE 的宫殿凭据隔离。
//! 边界与依赖：实际 PalaceSecretStore 和 SQLite，只写临时目录与测试凭据。
//! 核心不变量：有歧义的 ID 在写入前失败，不能覆盖或删除另一宫殿的密钥。

use proptest::prelude::*;
use store::PalaceSecretStore;

fn assert_alias_rejected(id: &str, alias: &str) {
    let dir = tempfile::tempdir().unwrap();
    let secrets = PalaceSecretStore::new(dir.path());
    secrets.set_api_key(id, "audit-original").unwrap();
    let set = secrets.set_api_key(alias, "audit-alias");
    assert!(set.is_err(), "ambiguous palace ID was accepted: {alias}");
    assert!(secrets.get_api_key(alias).is_err());
    assert!(secrets.delete_api_key(alias).is_err());
    assert_eq!(
        secrets.get_api_key(id).unwrap().unwrap().expose(),
        "audit-original"
    );
}

#[test]
fn palace_aliases_cannot_replace_an_existing_secret() {
    assert_alias_rejected("palace_a", "palace/a");
    assert_alias_rejected("palace_a", "PALACE_A");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn noncanonical_ids_never_alias_a_secret(base in "[a-z][a-z0-9]{0,20}", punctuation in prop::sample::select(vec!['/', '.', ' ', ':'])) {
        assert_alias_rejected(&format!("{base}_peer"), &format!("{base}{punctuation}peer"));
        assert_alias_rejected(&base, &base.to_ascii_uppercase());
    }
}
