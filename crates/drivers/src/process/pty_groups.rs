//! 职责：枚举同一 PTY 会话的进程组，包括交互 shell 创建的后台任务。
//! 边界与依赖：只查询本机内核进程表，不派生辅助命令。
//! 核心不变量：仅返回会话 ID 与受管终端一致的进程组，不按名称或命令猜测归属。

use rustix::process::{getpgid, getsid, Pid};
use std::collections::BTreeSet;

pub(super) fn groups(session: Pid) -> std::io::Result<Vec<Pid>> {
    let mut groups = BTreeSet::new();
    for raw in process_ids()? {
        let Some(pid) = Pid::from_raw(raw) else {
            continue;
        };
        if getsid(Some(pid)).ok() == Some(session) {
            if let Ok(group) = getpgid(Some(pid)) {
                groups.insert(group.as_raw_nonzero().get());
            }
        }
    }
    Ok(groups.into_iter().filter_map(Pid::from_raw).collect())
}

#[cfg(target_os = "macos")]
fn process_ids() -> std::io::Result<Vec<i32>> {
    // SAFETY: the first call queries capacity; the second writes only to an initialized
    // i32 buffer whose byte length is passed exactly to libproc.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if count <= 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut pids = vec![0i32; count as usize + 1024];
    let bytes =
        i32::try_from(pids.len() * std::mem::size_of::<i32>()).map_err(std::io::Error::other)?;
    let written = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if written < 0 {
        return Err(std::io::Error::last_os_error());
    }
    if written as usize >= pids.len() {
        return Err(std::io::Error::other(
            "Process table grew during terminal cleanup",
        ));
    }
    pids.truncate(written as usize);
    Ok(pids)
}

#[cfg(target_os = "linux")]
fn process_ids() -> std::io::Result<Vec<i32>> {
    let mut pids = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let entry = entry?;
        if let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
        {
            pids.push(pid);
        }
    }
    Ok(pids)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn process_ids() -> std::io::Result<Vec<i32>> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "Interactive terminal group enumeration is unavailable on this OS",
    ))
}
