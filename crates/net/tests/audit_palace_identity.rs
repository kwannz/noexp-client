//! 职责：验证 CODE-AUDIT-01-PALACE 的 Qdrant 集合名边界。
//! 边界与依赖：直接执行生产命名函数，不替换网络客户端或远端数据。
//! 核心不变量：已接受的 ID 保持单射，标点替换与大小写折叠不能合并两个宫殿。

use net::qdrant::qdrant_collection_name;
use proptest::prelude::*;

#[test]
fn ambiguous_collection_ids_are_rejected() {
    assert!(qdrant_collection_name("palace/a").is_err());
    assert!(qdrant_collection_name("PALACE_A").is_err());
    assert_eq!(
        qdrant_collection_name("palace_a").unwrap(),
        "noexp_palace_palace_a"
    );
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn accepted_collection_ids_remain_distinct(base in "[a-z][a-z0-9_-]{0,24}") {
        prop_assert!(qdrant_collection_name(&base.to_ascii_uppercase()).is_err());
        let invalid = format!("{base}/peer");
        prop_assert!(qdrant_collection_name(&invalid).is_err());
        let peer = format!("{base}_peer");
        prop_assert_ne!(qdrant_collection_name(&base).unwrap(), qdrant_collection_name(&peer).unwrap());
    }
}
