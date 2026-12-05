//! 职责：通过真实子进程执行 SecretStore 操作，供重启与跨进程文件锁回归复用。
//! 边界与依赖：只派生当前测试二进制；命令和观察经 stdin/stdout 传递，数据均为临时目录测试凭据。
//! 核心不变量：子进程调用产品 SecretStore，崩溃用真实进程终止实现，所有子进程在作用域结束前回收。

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};

use kernel::{Secret, GATEWAY_ORIGIN};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use store::{GatewaySignIn, SecretBackendMode, SecretStore};

#[derive(Serialize, Deserialize)]
pub enum Operation {
    Read,
    SetKey(String),
    SetSignIn(String),
    Clear(bool),
    EnsureDevice,
    RewriteKeys([String; 2]),
}

pub struct ChildStore {
    child: Child,
    reader: BufReader<ChildStdout>,
}

impl ChildStore {
    pub fn start(db_path: &Path) -> Self {
        let mut child = Command::new(std::env::current_exe().expect("test executable"))
            .args(["--exact", "secret_child::secret_store_child", "--nocapture"])
            .env("NOEXP_SECRET_FILE_CHILD", db_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn real store process");
        let reader = BufReader::new(child.stdout.take().unwrap());
        let mut store = Self { child, reader };
        assert_eq!(store.receive(), json!({"ready": true}));
        store
    }

    pub fn begin_rewrites(&mut self, keys: [String; 2]) {
        assert_eq!(
            self.call(Operation::RewriteKeys(keys)),
            json!({"writing": true})
        );
    }

    pub fn call(&mut self, operation: Operation) -> Value {
        let input = self.child.stdin.as_mut().unwrap();
        writeln!(input, "{}", serde_json::to_string(&operation).unwrap()).unwrap();
        input.flush().unwrap();
        self.receive()
    }

    fn receive(&mut self) -> Value {
        loop {
            let mut line = String::new();
            assert!(
                self.reader
                    .read_line(&mut line)
                    .expect("read child response")
                    > 0
            );
            if let Some(json) = line.strip_prefix("SECRET_REPLY ") {
                return serde_json::from_str(json).expect("parse real store response");
            }
        }
    }

    pub fn crash(&mut self) {
        self.child.kill().expect("terminate real store process");
        let status = self.child.wait().expect("reap terminated store process");
        assert!(!status.success());
    }
}

impl Drop for ChildStore {
    fn drop(&mut self) {
        if self
            .child
            .try_wait()
            .expect("inspect store process")
            .is_none()
        {
            self.child.kill().expect("stop store process");
            self.child.wait().expect("reap store process");
        }
    }
}

fn reply(value: Value) {
    println!("SECRET_REPLY {value}");
    std::io::stdout().flush().expect("flush child response");
}

#[test]
fn secret_store_child() {
    let Some(db_path) = std::env::var_os("NOEXP_SECRET_FILE_CHILD") else {
        return;
    };
    let store = SecretStore::for_db_path_with_mode(Path::new(&db_path), SecretBackendMode::File)
        .expect("create real file store");
    reply(json!({"ready": true}));
    for line in std::io::stdin().lock().lines() {
        let operation: Operation = serde_json::from_str(&line.expect("read operation")).unwrap();
        match operation {
            Operation::Read => {}
            Operation::RewriteKeys(keys) => {
                reply(json!({"writing": true}));
                loop {
                    for key in &keys {
                        store
                            .set_api_key(key)
                            .expect("replace complete key document");
                    }
                }
            }
            Operation::SetKey(key) => store.set_api_key(&key).expect("set key"),
            Operation::SetSignIn(token) => store
                .set_sign_in(&GatewaySignIn {
                    client_id: "noexp-file-test".into(),
                    refresh_token: Secret::new(token),
                })
                .expect("save sign-in"),
            Operation::Clear(app_key) => store.clear_account(app_key).expect("clear account"),
            Operation::EnsureDevice => {
                store.ensure_device_id().expect("ensure device");
            }
        }
        let record = store.slot_record(GATEWAY_ORIGIN).expect("read actual slot");
        let slot = record.as_ref().and_then(|record| record.value.as_ref());
        reply(json!({
            "generation": record.as_ref().map(|record| record.generation).unwrap_or(0),
            "updatedAt": record.as_ref().map(|record| record.updated_at_ms).unwrap_or(0),
            "apiKey": slot.and_then(|slot| slot.api_key.as_deref()),
            "refreshToken": slot.and_then(|slot| slot.oauth.as_ref()).map(|oauth| oauth.refresh_token.expose()),
            "deviceId": slot.and_then(|slot| slot.device_id.as_deref()),
        }));
    }
}
