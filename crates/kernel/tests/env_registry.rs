//! XC-10 / GOV-011: every `NOEXP_*` variable is parsed by its registry entry in `kernel::env`,
//! strictly: a value that breaks the rule is `CFG-001` naming the variable, never the default.
//! Each test uses its own variable name, so the tests can run in parallel in one process.

use kernel::env::{ChoiceVar, CountVar, FlagVar, ListVar, TextVar};

fn assert_cfg_001(err: kernel::AppError, name: &str, raw: &str) {
    assert_eq!(err.code(), "CFG-001", "{raw}: {err}");
    assert!(err.to_string().contains(name), "{err}");
}

#[test]
fn flag_accepts_one_vocabulary_and_rejects_everything_else() {
    const FLAG: FlagVar = FlagVar {
        name: "NOEXP_XC10_FLAG_UNDER_TEST",
        default: true,
        doc: "",
    };
    std::env::remove_var(FLAG.name);
    assert!(FLAG.get().expect("unset flag"), "unset means the default");

    for (raw, expected) in [("1", true), ("true", true), ("0", false), ("false", false)] {
        std::env::set_var(FLAG.name, raw);
        assert_eq!(FLAG.get().expect(raw), expected, "{raw}");
    }

    for raw in ["yes", "on", "TRUE", " 1", "", "2"] {
        std::env::set_var(FLAG.name, raw);
        assert_cfg_001(FLAG.get().expect_err(raw), FLAG.name, raw);
    }
    std::env::remove_var(FLAG.name);
}

#[test]
fn count_accepts_digits_in_range_and_rejects_everything_else() {
    const COUNT: CountVar = CountVar {
        name: "NOEXP_XC10_COUNT_UNDER_TEST",
        default: 14,
        min: 1,
        max: 100,
        doc: "",
    };
    std::env::remove_var(COUNT.name);
    assert_eq!(COUNT.get().expect("unset"), 14);

    for (raw, expected) in [("1", 1), ("100", 100), ("042", 42)] {
        std::env::set_var(COUNT.name, raw);
        assert_eq!(COUNT.get().expect(raw), expected, "{raw}");
    }

    for raw in [
        "0",
        "101",
        "-1",
        "+5",
        " 5",
        "5 ",
        "",
        "lots",
        "1e3",
        "99999999999999999999999",
    ] {
        std::env::set_var(COUNT.name, raw);
        assert_cfg_001(COUNT.get().expect_err(raw), COUNT.name, raw);
    }
    std::env::remove_var(COUNT.name);
}

#[test]
fn choice_accepts_only_its_words() {
    const CHOICE: ChoiceVar = ChoiceVar {
        name: "NOEXP_XC10_CHOICE_UNDER_TEST",
        choices: &["os", "file"],
        default: "",
        doc: "",
    };
    std::env::remove_var(CHOICE.name);
    assert_eq!(CHOICE.get().expect("unset"), None);
    std::env::set_var(CHOICE.name, "file");
    assert_eq!(CHOICE.get().expect("file"), Some("file"));
    for raw in ["File", "keychain", " os", ""] {
        std::env::set_var(CHOICE.name, raw);
        assert_cfg_001(CHOICE.get().expect_err(raw), CHOICE.name, raw);
    }
    std::env::remove_var(CHOICE.name);
}

#[test]
fn list_trims_entries_and_text_reports_through_the_same_code() {
    const LIST: ListVar = ListVar {
        name: "NOEXP_XC10_LIST_UNDER_TEST",
        doc: "",
    };
    std::env::remove_var(LIST.name);
    assert!(LIST.get().expect("unset").is_empty());
    std::env::set_var(LIST.name, " a.example , ,b.example,");
    assert_eq!(LIST.get().expect("list"), ["a.example", "b.example"]);
    std::env::remove_var(LIST.name);

    const TEXT: TextVar = TextVar {
        name: "NOEXP_XC10_TEXT_UNDER_TEST",
        default: "",
        doc: "",
    };
    std::env::set_var(TEXT.name, "x");
    assert_eq!(TEXT.get().expect("text").as_deref(), Some("x"));
    assert_cfg_001(TEXT.invalid("a socket address"), TEXT.name, "x");
    std::env::remove_var(TEXT.name);
}

#[test]
fn test_mode_reads_noexp_test_mode_through_the_registry() {
    let output = std::process::Command::new(std::env::current_exe().expect("test binary path"))
        .args(["--exact", "test_mode_child", "--nocapture"])
        .env("NOEXP_XC10_TEST_MODE_CHILD", "1")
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
    if std::env::var_os("NOEXP_XC10_TEST_MODE_CHILD").is_none() {
        return;
    }
    let test_mode = &kernel::env::TEST_MODE;
    let err = test_mode
        .get()
        .expect_err("NOEXP_TEST_MODE=on is not an accepted value");
    assert_eq!(err.code(), "CFG-001");
    std::env::set_var(test_mode.name, "true");
    assert!(test_mode.get().expect("true is accepted"));
    std::env::remove_var(test_mode.name);
    assert!(!test_mode.get().expect("unset means off"));
}
