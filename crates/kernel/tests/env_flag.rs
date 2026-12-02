//! GOV-011: every boolean `NOEXP_*` flag goes through `kernel::env_flag`.

const FLAG: &str = "NOEXP_GOV011_PARSER_UNDER_TEST";

#[test]
fn env_flag_accepts_one_vocabulary_and_rejects_everything_else() {
    std::env::remove_var(FLAG);
    assert_eq!(kernel::env_flag(FLAG).expect("unset flag"), None);

    for (raw, expected) in [("1", true), ("true", true), ("0", false), ("false", false)] {
        std::env::set_var(FLAG, raw);
        assert_eq!(kernel::env_flag(FLAG).expect(raw), Some(expected), "{raw}");
    }

    for raw in ["yes", "on", "TRUE", " 1", "", "2"] {
        std::env::set_var(FLAG, raw);
        let err = kernel::env_flag(FLAG).expect_err(raw);
        assert_eq!(err.code(), "CFG-001", "{raw}");
        assert!(err.to_string().contains(FLAG), "{err}");
    }
    std::env::remove_var(FLAG);
}

#[test]
fn test_mode_reads_noexp_test_mode_through_the_same_parser() {
    let output = std::process::Command::new(std::env::current_exe().expect("test binary path"))
        .args(["--exact", "test_mode_child", "--nocapture"])
        .env("NOEXP_GOV011_TEST_MODE_CHILD", "1")
        .env("NOEXP_TEST_MODE", "on")
        .output()
        .expect("run child test process");
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn test_mode_child() {
    if std::env::var_os("NOEXP_GOV011_TEST_MODE_CHILD").is_none() {
        return;
    }
    let err = kernel::test_mode().expect_err("NOEXP_TEST_MODE=on is not an accepted value");
    assert_eq!(err.code(), "CFG-001");
    std::env::set_var("NOEXP_TEST_MODE", "true");
    assert!(kernel::test_mode().expect("true is accepted"));
    std::env::remove_var("NOEXP_TEST_MODE");
    assert!(!kernel::test_mode().expect("unset means off"));
}
