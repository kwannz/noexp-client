//! 职责：验证 CODE-AUDIT-01-SHA 的派生前文件完整性边界。
//! 边界与依赖：仅向临时文件写入测试字节，调用真实解析和 SHA-256 校验，不启动替代侧车。
//! 核心不变量：即使文件长度、路径和修改时间不变，任何单字节变化都必须被拒绝。

use drivers::pi::{resolve_and_verify_pi_binary, PiBinaryVerification};
use kernel::pi::sha256_file;
use proptest::prelude::*;
use std::fs::{self, FileTimes, OpenOptions};
use std::io::{Seek, SeekFrom, Write};

fn rejects_preserved_metadata_tampering(bytes: &[u8], offset: usize, mask: u8) {
    let dir = tempfile::tempdir().unwrap();
    let binary = dir.path().join("pi-integrity-input");
    fs::write(&binary, bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let metadata = fs::metadata(&binary).unwrap();
    let original_modified = metadata.modified().unwrap();
    let expected = sha256_file(&binary).unwrap();
    let pin = PiBinaryVerification::PinnedSha256(expected.clone());
    for _ in 0..2 {
        assert_eq!(
            resolve_and_verify_pi_binary(Some(&binary), &[], &pin)
                .unwrap()
                .sha256,
            expected
        );
    }

    let mut file = OpenOptions::new().write(true).open(&binary).unwrap();
    file.seek(SeekFrom::Start(offset as u64)).unwrap();
    file.write_all(&[bytes[offset] ^ mask]).unwrap();
    file.sync_all().unwrap();
    file.set_times(FileTimes::new().set_modified(original_modified))
        .unwrap();
    drop(file);
    let changed = fs::metadata(&binary).unwrap();
    assert_eq!(changed.len(), metadata.len());
    assert_eq!(changed.modified().unwrap(), original_modified);
    assert_ne!(sha256_file(&binary).unwrap(), expected);
    let error = resolve_and_verify_pi_binary(Some(&binary), &[], &pin)
        .expect_err("changed bytes must never reuse an earlier verification");
    assert_eq!(error.code(), "PI-002");
}

#[test]
fn changed_binary_with_restored_mtime_is_rejected() {
    rejects_preserved_metadata_tampering(b"pi-integrity-regression", 4, 1);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn any_changed_byte_invalidates_verification(
        bytes in prop::collection::vec(any::<u8>(), 1..4096),
        position in any::<usize>(),
        mask in 1u8..=255,
    ) {
        rejects_preserved_metadata_tampering(&bytes, position % bytes.len(), mask);
    }
}
