//! 职责：解析 noexp 命令行参数并提供按命令分层的帮助。
//! 边界与依赖：仅处理入口输入，运行能力交给会话和 AppContext。
//! 核心不变量：缺失值和互斥参数立即失败；帮助命令不打开数据库。

use std::path::PathBuf;

use kernel::{AppError, AppResult, PermissionMode};

use super::protocol::PromptOptions;

pub(super) enum Action {
    Help(String),
    Status,
    Diagnose,
    Login { device_name: String, open: bool },
    Prompt(String),
    Rpc,
}

pub(super) struct Args {
    pub db: PathBuf,
    pub options: PromptOptions,
    pub action: Action,
}

impl Args {
    pub fn parse(args: impl IntoIterator<Item = String>) -> AppResult<Self> {
        let mut args = args.into_iter();
        let mut db = app::InstanceLock::default_db_path();
        let mut options = PromptOptions::default();
        let mut action = None;
        let mut help = false;
        let mut device_name = None;
        let mut open = true;
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .filter(|v: &String| !v.is_empty() && !v.starts_with("--") && !matches!(v.as_str(), "-h" | "-p"))
                    .ok_or_else(|| {
                        let expected = match arg.as_str() {
                            "--db" | "--cwd" => "a filesystem path",
                            "--ssh" => "an SSH host alias",
                            "--model" => "a model ID from the synchronized directory",
                            "--mode" => "plan, collaborate or yolo",
                            "--device-name" => "a device name",
                            _ => "non-empty prompt text",
                        };
                        AppError::InvalidInput(format!(
                            "Missing value for {arg}; expected {expected} before another option. Run noexp --help."
                        ))
                    })
            };
            match arg.as_str() {
                "--help" | "-h" => help = true,
                "--db" => db = PathBuf::from(value()?),
                "--cwd" => options.cwd = Some(value()?),
                "--ssh" => options.ssh = Some(value()?),
                "--model" => options.model = Some(value()?),
                "--mode" => {
                    options.mode = Some(PermissionMode::parse(&value()?).ok_or_else(|| {
                        AppError::InvalidInput("--mode must be plan, collaborate or yolo".into())
                    })?);
                }
                "--device-name" => device_name = Some(value()?),
                "--no-open" => open = false,
                "status" | "diagnose" | "login" | "--rpc" | "-p" | "--prompt" => {
                    if action.is_some() {
                        return Err(AppError::InvalidInput(
                            "Choose one command. Run noexp --help.".into(),
                        ));
                    }
                    action = Some(match arg.as_str() {
                        "status" => Action::Status,
                        "diagnose" => Action::Diagnose,
                        "login" => Action::Login {
                            device_name: String::new(),
                            open,
                        },
                        "--rpc" => Action::Rpc,
                        _ => Action::Prompt(value()?),
                    });
                }
                _ => {
                    return Err(AppError::InvalidInput(format!(
                        "Unknown argument {arg}. Run noexp --help."
                    )))
                }
            }
        }
        let action = action.unwrap_or_else(|| Action::Help(help_text(None)));
        if !help
            && !matches!(action, Action::Prompt(_) | Action::Rpc)
            && (options.cwd.is_some()
                || options.ssh.is_some()
                || options.model.is_some()
                || options.mode.is_some())
        {
            return Err(AppError::InvalidInput(
                "--cwd, --ssh, --model and --mode require -p or --rpc".into(),
            ));
        }
        let action = if help {
            Action::Help(help_text(Some(&action)))
        } else if matches!(action, Action::Login { .. }) {
            Action::Login {
                device_name: device_name.unwrap_or_else(|| "noexp CLI".into()),
                open,
            }
        } else {
            if matches!(&action, Action::Prompt(prompt) if prompt.trim().is_empty()) {
                return Err(AppError::InvalidInput("Prompt cannot be empty".into()));
            }
            if device_name.is_some() || !open {
                return Err(AppError::InvalidInput(
                    "--device-name and --no-open require noexp login".into(),
                ));
            }
            action
        };
        Ok(Self {
            db,
            options,
            action,
        })
    }
}

fn help_text(action: Option<&Action>) -> String {
    let detail = match action {
        Some(Action::Login { .. }) => "login [--device-name NAME] [--no-open]\nSign in through the browser and save the existing shared App Key.\n--no-open prints the authorization URL without launching a browser.\nExamples:\n  noexp login --device-name 'Work laptop'\n  noexp login --no-open",
        Some(Action::Status) => "status\nPrint saved account status as JSON without contacting the gateway.\nExamples:\n  noexp status\n  noexp --db /tmp/noexp/app.db status",
        Some(Action::Diagnose) => "diagnose\nRun real storage, credential, gateway, browser, SSH, pi and computer probes.\nExamples:\n  noexp diagnose",
        Some(Action::Rpc) => "--rpc [--cwd PATH] [--ssh ALIAS] [--model ID] [--mode MODE]\nRead JSONL frames from stdin; write only JSONL frames to stdout.\nInput types: prompt, steer, follow_up, resolve_ask, cancel.\nPrompt: {\"type\":\"prompt\",\"prompt\":\"Review this project\",\"options\":{\"cwd\":\".\",\"mode\":\"plan\"}}\nResolve: {\"type\":\"resolve_ask\",\"requestId\":\"ID\",\"decision\":{\"decision\":\"approve_once\"}}\nOutput types: event, done, error. EOF waits for accepted work; unresolved asks are denied.\nExamples:\n  printf '%s\\n' '{\"type\":\"prompt\",\"prompt\":\"Hello\"}' | noexp --rpc",
        Some(Action::Prompt(_)) => "-p PROMPT [--cwd PATH] [--ssh ALIAS] [--model ID] [--mode MODE]\nRun one prompt using the same application runtime. Modes: plan, collaborate, yolo.\nThe default local folder is the current directory. With --ssh, --cwd is remote.\nInteractive asks require a terminal; automation can answer through --rpc.\nExamples:\n  noexp -p 'Explain this repository' --cwd . --mode plan\n  noexp -p 'Inspect disk space' --ssh production --mode plan",
        _ => "[--db PATH] login | status | diagnose | -p PROMPT | --rpc\nSame application, credentials and tools as the desktop shell.\nUse COMMAND --help for command details. --db selects an isolated application database.\nExit codes: 0 completed, 1 runtime failure, 2 invalid arguments, 130 cancelled.\nExamples:\n  noexp login\n  noexp status\n  noexp -p 'Explain this project' --cwd . --mode plan\n  noexp --rpc",
    };
    format!("noexp {detail}\n")
}

#[cfg(test)]
#[path = "args_tests.rs"]
mod tests;
