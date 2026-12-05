//! 职责：PE10-INPUT-01 验证命令行误用在打开应用前被拒绝。
//! 边界与依赖：直接运行生产参数解析器，不创建数据库或用户目录。
//! 核心不变量：选项不能吞掉下一个开关，登录不能静默忽略运行参数。

use super::*;

#[test]
fn missing_value_names_the_option_and_expected_format() {
    for flag in [
        "--db",
        "--cwd",
        "--ssh",
        "--model",
        "--mode",
        "--device-name",
        "-p",
    ] {
        let error = Args::parse([flag, "--help"].map(str::to_owned))
            .err()
            .expect("missing option value");
        let message = error.to_string();
        assert!(message.contains(flag), "{message}");
        assert!(message.contains("Missing value"), "{message}");
        assert!(message.contains("expected"), "{message}");
        assert!(message.contains("noexp --help"), "{message}");
    }
}

#[test]
fn login_rejects_unrelated_prompt_options() {
    for (flag, value) in [
        ("--cwd", "."),
        ("--ssh", "local-test"),
        ("--model", "test-model"),
        ("--mode", "plan"),
    ] {
        let error = Args::parse(["login", flag, value].map(str::to_owned))
            .err()
            .expect("login cannot use prompt options");
        assert!(error.to_string().contains("require -p or --rpc"));
    }
}
