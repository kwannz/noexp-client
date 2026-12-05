//! 职责：记录受管后台进程的内核身份，在退出清理前拒绝复用后的 PID。
//! 边界与依赖：macOS 使用 libproc 精确出生时间，Linux 使用 /proc 与 pidfd。
//! 核心不变量：只终止仍匹配已记录身份的进程；无法读取身份时失败而不猜测归属。

use std::io;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(crate) struct ProcessIdentity {
    pid: i32,
    birth: (u64, u64),
    #[cfg(target_os = "linux")]
    handle: std::os::fd::OwnedFd,
}

impl ProcessIdentity {
    pub(crate) fn capture(pid: u32) -> io::Result<Self> {
        let pid = i32::try_from(pid)
            .ok()
            .filter(|pid| *pid > 0)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Invalid owned process ID")
            })?;
        let birth = birth(pid)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        #[cfg(target_os = "linux")]
        let handle = {
            use rustix::process::{pidfd_open, Pid, PidfdFlags};
            pidfd_open(
                Pid::from_raw(pid).expect("positive process ID"),
                PidfdFlags::empty(),
            )?
        };
        let identity = Self {
            pid,
            birth,
            #[cfg(target_os = "linux")]
            handle,
        };
        if !identity.is_running()? {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        Ok(identity)
    }

    pub(crate) fn is_running(&self) -> io::Result<bool> {
        Ok(birth(self.pid)? == Some(self.birth))
    }

    pub(crate) fn terminate(&self) -> io::Result<()> {
        if !self.is_running()? {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        rustix::process::pidfd_send_signal(&self.handle, rustix::process::Signal::KILL)?;
        #[cfg(target_os = "macos")]
        {
            // SAFETY: the PID is positive and its precise libproc birth identity was checked
            // immediately above. A changed or unreadable identity never reaches this signal.
            if unsafe { libc::kill(self.pid, libc::SIGKILL) } != 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(error);
                }
            }
        }
        let deadline = Instant::now() + Duration::from_secs(1);
        while self.is_running()? {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Owned process did not exit",
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn birth(pid: i32) -> io::Result<Option<(u64, u64)>> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = i32::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).unwrap();
    // SAFETY: libproc receives the exact initialized-output buffer size; it is read only
    // after the returned byte count proves the complete structure was written.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if written == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(None);
        }
        return Err(error);
    }
    if written != size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Incomplete process identity",
        ));
    }
    // SAFETY: the complete proc_bsdinfo was written by the successful call above.
    let info = unsafe { info.assume_init() };
    if info.pbi_status == libc::SZOMB {
        return Ok(None);
    }
    Ok(Some((info.pbi_start_tvsec, info.pbi_start_tvusec)))
}

#[cfg(target_os = "linux")]
fn birth(pid: i32) -> io::Result<Option<(u64, u64)>> {
    let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let fields: Vec<_> = stat
        .rsplit_once(") ")
        .map(|(_, tail)| tail.split_whitespace().collect())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid process identity"))?;
    if fields.first() == Some(&"Z") {
        return Ok(None);
    }
    let started = fields
        .get(19)
        .and_then(|field| field.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Missing process start time"))?;
    Ok(Some((started, 0)))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn birth(_pid: i32) -> io::Result<Option<(u64, u64)>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Owned process identity is unavailable on this OS",
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::ProcessIdentity;
    use crate::process::{spawn, ProcessSpec};

    #[tokio::test]
    async fn stale_process_identity_does_not_signal_an_unrelated_live_process() {
        let mut first = spawn(ProcessSpec::new("sleep").arg("60")).unwrap();
        let identity = ProcessIdentity::capture(first.id().unwrap()).unwrap();
        first.terminate().await;
        let mut unrelated = spawn(ProcessSpec::new("sleep").arg("60")).unwrap();
        assert!(!identity.is_running().unwrap());
        identity.terminate().unwrap();
        let unrelated_alive = unrelated.try_wait().unwrap().is_none();
        unrelated.terminate().await;
        assert!(
            unrelated_alive,
            "stale ownership affected an unrelated process"
        );
    }
}
