//! 职责：在真实五十万条目文件树上验证 Linux 沙箱扫描容量边界。
//! 边界与依赖：仅创建临时目录，调用生产扫描器；非 Linux 不声称执行 bwrap。
//! 核心不变量：上限内仍找到真实敏感文件，增加一项后必须明确拒绝继续扫描。
use drivers::pi::sandbox::{collect_protected_files_bounded, BWRAP_MAX_PROTECTED_SCAN_ENTRIES};
use std::fs;

#[test]
fn bench_100_real_500k_scan_accepts_limit_and_refuses_one_more_entry() {
    let root = tempfile::tempdir().unwrap();
    for directory in 0..500 {
        let path = root.path().join(directory.to_string());
        fs::create_dir(&path).unwrap();
        for file in 0..999 {
            fs::File::create(path.join(file.to_string())).unwrap();
        }
    }
    let secret = root.path().join("499/.noexp_secret");
    fs::rename(root.path().join("499/998"), &secret).unwrap();
    let mut protected = Vec::new();
    collect_protected_files_bounded(
        root.path(),
        true,
        &[],
        BWRAP_MAX_PROTECTED_SCAN_ENTRIES,
        &mut protected,
    )
    .expect("exactly 500000 real entries fit the production scan limit");
    assert_eq!(protected, vec![secret]);
    fs::File::create(root.path().join("one-more")).unwrap();
    let error = collect_protected_files_bounded(
        root.path(),
        true,
        &[],
        BWRAP_MAX_PROTECTED_SCAN_ENTRIES,
        &mut Vec::new(),
    )
    .expect_err("entry 500001 must fail closed");
    assert_eq!(error.code(), "PI-006");
    assert!(error
        .to_string()
        .contains("exceeded 500000 bwrap scan entries"));
}
