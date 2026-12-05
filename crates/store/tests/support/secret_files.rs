//! 职责：为密钥集成测试生成并读取临时目录中的真实版本化 JSON 文档。
//! 边界与依赖：只用于测试播种及观察；不实现或替换 SecretStore 的读写、合并与恢复逻辑。
//! 核心不变量：测试写入也持有同一文件锁，初始秘密文件权限为 0600，其他槽位按原字节语义保留。

use std::fs::{File, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

fn lock(path: &Path) -> File {
    let mut name = path.as_os_str().to_os_string();
    name.push(".lock");
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    options.mode(0o600);
    let file = options.open(name).expect("open fixture lock");
    file.lock().expect("lock fixture document");
    file
}

pub fn write_document(path: &Path, document: &serde_json::Value) {
    let _lock = lock(path);
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path).expect("seed document");
    file.write_all(serde_json::to_string(document).unwrap().as_bytes())
        .expect("write fixture document");
    file.sync_all().expect("sync fixture document");
}

pub fn read_document(path: &Path) -> serde_json::Value {
    let _lock = lock(path);
    serde_json::from_slice(&std::fs::read(path).expect("read secret document"))
        .expect("parse secret document")
}
