//! 职责：集中派生所有受管子进程与交互 PTY。
//! 边界与依赖：驱动层唯一进程边界，统一维护进程组和输出上限。
//! 核心不变量：取消及资源释放时终止受管进程树。
//! The single child-process boundary of the application (INFRA-06).
//!
//! Every subprocess the drivers start — git, ssh, ego-browser, cua-driver, `pi`, the
//! terminal sandbox, native pickers — is spawned here and nowhere else (`pnpm check` rule 3).
//! Each child:
//! - runs in its own process group on Unix (`process_group(0)`) and in its own job object plus
//!   `CREATE_NEW_PROCESS_GROUP` on Windows, so termination reaches every descendant;
//! - is killed with its whole tree on timeout, on cancellation, and when its handle is dropped
//!   while it still runs (`kill_on_drop` covers the leader, the group/job covers the rest);
//! - has each captured output stream capped, with a truncation flag instead of silent loss;
//! - fails with one coded error type, [`ProcessError`] (`PRC-001`..`PRC-005`).
//!
//! A child that exits on its own is not followed by a tree kill: background work it started
//! on purpose (an OpenSSH ControlPersist master, `git gc --auto`) keeps running as before.

pub(crate) mod identity;
pub(crate) mod pty;
#[cfg(unix)]
mod pty_groups;

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::watch;

use kernel::{AppError, ErrorClass};

/// Per-stream capture cap applied when a caller does not choose its own.
pub(crate) const DEFAULT_MAX_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
/// How long output pipes may stay open after the child exited (a background grandchild can
/// hold them); what was read by then is returned.
const DRAIN_GRACE: Duration = Duration::from_millis(500);
/// Upper bound for reaping a child after its tree was killed.
const REAP_GRACE: Duration = Duration::from_secs(1);
const READ_CHUNK_BYTES: usize = 8192;

/// Receives every chunk read from `"stdout"` or `"stderr"` as it arrives (terminal streaming).
pub(crate) type ChunkSink = Arc<dyn Fn(&'static str, &[u8]) + Send + Sync>;

/// What a child process gets on stdin.
enum StdinSpec {
    Null,
    Bytes(Vec<u8>),
    Piped,
}

/// Program, arguments, environment, working directory and stdin of one child process.
/// stdout and stderr are always piped and captured (or handed to the caller via `take_*`).
pub(crate) struct ProcessSpec {
    program: OsString,
    args: Vec<OsString>,
    cwd: Option<PathBuf>,
    /// An opened directory the child starts in (see [`ProcessSpec::current_dir_handle`]).
    cwd_handle: Option<std::fs::File>,
    env_clear: bool,
    envs: Vec<(OsString, OsString)>,
    stdin: StdinSpec,
}

impl ProcessSpec {
    pub(crate) fn new(program: impl AsRef<OsStr>) -> Self {
        Self {
            program: program.as_ref().to_os_string(),
            args: Vec::new(),
            cwd: None,
            cwd_handle: None,
            env_clear: false,
            envs: Vec::new(),
            stdin: StdinSpec::Null,
        }
    }

    pub(crate) fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.args.push(arg.as_ref().to_os_string());
        self
    }

    pub(crate) fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args
            .extend(args.into_iter().map(|a| a.as_ref().to_os_string()));
        self
    }

    pub(crate) fn current_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.cwd = Some(dir.as_ref().to_path_buf());
        self
    }

    /// Starts the child inside an already opened directory, so the directory that was checked
    /// is the one the child runs in. Unix: `fchdir` to the handle, immune to the path being
    /// swapped after the check. Other platforms start the child in `fallback` and keep the
    /// handle open until the child has been spawned: a Windows directory handle opened without
    /// `FILE_SHARE_DELETE` (cap-std) stops the checked directory from being renamed or replaced
    /// before the child starts in it. Without a handle `fallback` is used everywhere.
    pub(crate) fn current_dir_handle(
        mut self,
        directory: Option<std::fs::File>,
        fallback: &Path,
    ) -> Self {
        if cfg!(not(unix)) || directory.is_none() {
            self.cwd = Some(fallback.to_path_buf());
        }
        self.cwd_handle = directory;
        self
    }

    /// Starts the child with an empty environment; only `env` entries are passed.
    pub(crate) fn env_clear(mut self) -> Self {
        self.env_clear = true;
        self
    }

    pub(crate) fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.envs
            .push((key.as_ref().to_os_string(), value.as_ref().to_os_string()));
        self
    }

    /// Writes `bytes` to the child's stdin, then closes it.
    pub(crate) fn stdin_bytes(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.stdin = StdinSpec::Bytes(bytes.into());
        self
    }

    /// Leaves stdin open for the caller ([`ManagedChild::take_stdin`]).
    pub(crate) fn stdin_piped(mut self) -> Self {
        self.stdin = StdinSpec::Piped;
        self
    }

    fn program_name(&self) -> String {
        self.program.to_string_lossy().into_owned()
    }

    /// Builds the OS command. The returned [`PreparedCommand::cwd_guard`] must outlive the
    /// spawn call.
    fn into_command(self) -> PreparedCommand {
        let mut cmd = std::process::Command::new(&self.program);
        cmd.args(&self.args);
        if self.env_clear {
            cmd.env_clear();
        }
        cmd.envs(self.envs.iter().map(|(k, v)| (k, v)));
        if let Some(dir) = &self.cwd {
            cmd.current_dir(dir);
        }
        let stdin_bytes = match self.stdin {
            StdinSpec::Null => {
                cmd.stdin(Stdio::null());
                None
            }
            StdinSpec::Bytes(bytes) => {
                cmd.stdin(Stdio::piped());
                Some(bytes)
            }
            StdinSpec::Piped => {
                cmd.stdin(Stdio::piped());
                None
            }
        };
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        let cwd_guard = {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
            if let Some(directory) = self.cwd_handle {
                // SAFETY: fchdir is async-signal-safe; the File is owned by the closure, which
                // the command keeps until it is dropped after the spawn.
                unsafe {
                    cmd.pre_exec(move || {
                        rustix::process::fchdir(&directory).map_err(std::io::Error::from)
                    });
                }
            }
            None
        };
        #[cfg(not(unix))]
        let cwd_guard = self.cwd_handle;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP);
        }
        PreparedCommand {
            command: cmd,
            stdin_bytes,
            cwd_guard,
        }
    }
}

/// An OS command ready to spawn.
struct PreparedCommand {
    command: std::process::Command,
    /// Bytes still to be written to stdin.
    stdin_bytes: Option<Vec<u8>>,
    /// The opened working directory on platforms without `fchdir`; dropped only after the
    /// spawn call returned, so the directory cannot be swapped before the child starts in it.
    cwd_guard: Option<std::fs::File>,
}

/// Timeout, cancellation, output cap and streaming for one run.
pub(crate) struct RunLimits {
    timeout: Option<Duration>,
    cancel: Option<watch::Receiver<bool>>,
    max_output_bytes: usize,
    on_chunk: Option<ChunkSink>,
}

impl RunLimits {
    /// `None` waits without a deadline.
    pub(crate) fn new(timeout: Option<Duration>) -> Self {
        Self {
            timeout,
            cancel: None,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            on_chunk: None,
        }
    }

    /// Kills the tree and fails with [`ProcessError::Cancelled`] once `cancel` turns `true`.
    pub(crate) fn cancel_on(mut self, cancel: Option<watch::Receiver<bool>>) -> Self {
        self.cancel = cancel;
        self
    }

    pub(crate) fn max_output_bytes(mut self, max: usize) -> Self {
        self.max_output_bytes = max;
        self
    }

    pub(crate) fn on_chunk(mut self, sink: Option<ChunkSink>) -> Self {
        self.on_chunk = sink;
        self
    }
}

/// One captured output stream. Bytes beyond the cap are read and counted but not kept.
#[derive(Debug, Default, Clone)]
pub(crate) struct CapturedStream {
    pub(crate) bytes: Vec<u8>,
    pub(crate) total_bytes: u64,
    pub(crate) truncated: bool,
}

impl CapturedStream {
    fn push(&mut self, chunk: &[u8], cap: usize) {
        self.total_bytes = self.total_bytes.saturating_add(chunk.len() as u64);
        let room = cap.saturating_sub(self.bytes.len());
        let take = room.min(chunk.len());
        self.bytes.extend_from_slice(&chunk[..take]);
        if take < chunk.len() {
            self.truncated = true;
        }
    }
}

#[derive(Debug)]
pub(crate) struct ProcessOutput {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: CapturedStream,
    pub(crate) stderr: CapturedStream,
    program: String,
    cap: usize,
}

impl ProcessOutput {
    /// The full output, or `PRC-005` when a stream went over the cap (callers that parse the
    /// output must never see a silently shortened copy).
    pub(crate) fn into_output(self) -> Result<std::process::Output, ProcessError> {
        if self.stdout.truncated || self.stderr.truncated {
            return Err(ProcessError::Truncated {
                program: self.program,
                limit: self.cap,
            });
        }
        Ok(std::process::Output {
            status: self.status,
            stdout: self.stdout.bytes,
            stderr: self.stderr.bytes,
        })
    }
}

/// Why a child process did not produce an output.
#[derive(Debug)]
pub(crate) enum ProcessError {
    Spawn {
        program: String,
        source: std::io::Error,
    },
    TimedOut {
        program: String,
        after: Duration,
    },
    Cancelled {
        program: String,
    },
    Io {
        program: String,
        context: &'static str,
        source: std::io::Error,
    },
    Truncated {
        program: String,
        limit: usize,
    },
}

impl ProcessError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Spawn { .. } => "PRC-001",
            Self::TimedOut { .. } => "PRC-002",
            Self::Cancelled { .. } => "PRC-003",
            Self::Io { .. } => "PRC-004",
            Self::Truncated { .. } => "PRC-005",
        }
    }
}

impl fmt::Display for ProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn { program, source } => write!(f, "cannot start '{program}': {source}"),
            Self::TimedOut { program, after } => {
                write!(f, "'{program}' timed out after {}ms", after.as_millis())
            }
            Self::Cancelled { program } => write!(f, "'{program}' was cancelled"),
            Self::Io {
                program,
                context,
                source,
            } => write!(f, "'{program}' failed while {context}: {source}"),
            Self::Truncated { program, limit } => {
                write!(f, "'{program}' wrote more than {limit} bytes of output")
            }
        }
    }
}

impl From<ProcessError> for AppError {
    fn from(err: ProcessError) -> Self {
        let class = match err {
            ProcessError::Cancelled { .. } => return AppError::Cancelled(err.to_string()),
            ProcessError::Spawn { .. } | ProcessError::Truncated { .. } => ErrorClass::UserFixable,
            ProcessError::TimedOut { .. } | ProcessError::Io { .. } => ErrorClass::Transient,
        };
        AppError::coded(err.code(), class, err.to_string())
    }
}

/// Kills every process in a child's group (Unix) or job (Windows).
struct ProcessTree {
    #[cfg(unix)]
    group: Option<rustix::process::Pid>,
    #[cfg(windows)]
    job: Option<win_job::Job>,
}

impl ProcessTree {
    #[cfg(unix)]
    fn attach(pid: Option<u32>, _program: &str) -> Self {
        let group = pid
            .and_then(|p| i32::try_from(p).ok())
            .and_then(rustix::process::Pid::from_raw);
        Self { group }
    }

    #[cfg(windows)]
    fn attach(handle: Option<std::os::windows::io::RawHandle>, program: &str) -> Self {
        let job = handle.and_then(|h| match win_job::Job::attach(h) {
            Ok(job) => Some(job),
            Err(err) => {
                tracing::warn!(
                    module = "PRC",
                    code = "PRC-004",
                    program = %program,
                    error = %err,
                    "Could not put the child in a job object; termination reaches only the child itself"
                );
                None
            }
        });
        Self { job }
    }

    fn kill(&self, program: &str) {
        #[cfg(unix)]
        if let Some(group) = self.group {
            match rustix::process::kill_process_group(group, rustix::process::Signal::KILL) {
                Ok(()) | Err(rustix::io::Errno::SRCH) => {}
                Err(err) => tracing::warn!(
                    module = "PRC",
                    code = "PRC-004",
                    program = %program,
                    error = %err,
                    "Killing the child's process group failed"
                ),
            }
        }
        #[cfg(windows)]
        if let Some(job) = &self.job {
            if let Err(err) = job.terminate() {
                tracing::warn!(
                    module = "PRC",
                    code = "PRC-004",
                    program = %program,
                    error = %err,
                    "Terminating the child's job object failed"
                );
            }
        }
    }
}

#[cfg(windows)]
mod win_job {
    use std::os::windows::io::RawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
    };

    /// An owned job object handle (stored as an integer so the guard is `Send`).
    pub(super) struct Job(usize);

    impl Job {
        pub(super) fn attach(process: RawHandle) -> std::io::Result<Self> {
            // SAFETY: plain Win32 calls on handles owned by this function or the live child.
            let job: HANDLE = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if job.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let owned = Self(job as usize);
            if unsafe { AssignProcessToJobObject(job, process as HANDLE) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(owned)
        }

        pub(super) fn terminate(&self) -> std::io::Result<()> {
            // SAFETY: `self.0` is a job handle this guard owns.
            if unsafe { TerminateJobObject(self.0 as HANDLE, 1) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: closes the handle this guard owns exactly once.
            if unsafe { CloseHandle(self.0 as HANDLE) } == 0 {
                tracing::debug!(
                    module = "PRC",
                    code = "PRC-004",
                    error = %std::io::Error::last_os_error(),
                    "Closing a job object handle failed"
                );
            }
        }
    }
}

/// A running child that owns its process tree.
pub(crate) struct ManagedChild {
    child: Child,
    tree: ProcessTree,
    program: String,
    stdin_bytes: Option<Vec<u8>>,
    exited: bool,
}

/// Starts `spec` in its own process group / job with `kill_on_drop`.
pub(crate) fn spawn(spec: ProcessSpec) -> Result<ManagedChild, ProcessError> {
    let program = spec.program_name();
    let PreparedCommand {
        command,
        stdin_bytes,
        cwd_guard,
    } = spec.into_command();
    let mut cmd = tokio::process::Command::from(command);
    cmd.kill_on_drop(true);
    let spawned = cmd.spawn();
    drop(cwd_guard);
    let child = spawned.map_err(|source| ProcessError::Spawn {
        program: program.clone(),
        source,
    })?;
    #[cfg(windows)]
    let tree = ProcessTree::attach(child.raw_handle(), &program);
    #[cfg(not(windows))]
    let tree = ProcessTree::attach(child.id(), &program);
    Ok(ManagedChild {
        child,
        tree,
        program,
        stdin_bytes,
        exited: false,
    })
}

/// Runs `spec` to completion under `limits` and returns its captured output.
pub(crate) async fn run(
    spec: ProcessSpec,
    limits: RunLimits,
) -> Result<ProcessOutput, ProcessError> {
    spawn(spec)?.collect(limits).await
}

/// [`run`] for callers that need the complete output (`PRC-005` when a stream was capped).
pub(crate) async fn output(
    spec: ProcessSpec,
    limits: RunLimits,
) -> Result<std::process::Output, ProcessError> {
    run(spec, limits).await?.into_output()
}

impl ManagedChild {
    pub(crate) fn id(&self) -> Option<u32> {
        self.child.id()
    }

    pub(crate) fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }

    pub(crate) fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    pub(crate) fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    /// Non-blocking exit check; a reaped child is no longer tree-killed on drop.
    pub(crate) fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.exited = true;
        }
        Ok(status)
    }

    /// Kills the whole tree, then reaps the child.
    pub(crate) async fn terminate(&mut self) {
        if self.exited {
            return;
        }
        self.tree.kill(&self.program);
        if let Err(err) = self.child.start_kill() {
            tracing::debug!(
                module = "PRC",
                program = %self.program,
                error = %err,
                "Child already exited before kill"
            );
        }
        match tokio::time::timeout(REAP_GRACE, self.child.wait()).await {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => tracing::warn!(
                module = "PRC",
                code = "PRC-004",
                program = %self.program,
                error = %err,
                "Reaping a killed child failed"
            ),
            Err(_) => tracing::warn!(
                module = "PRC",
                code = "PRC-004",
                program = %self.program,
                "Killed child was not reaped within 1s"
            ),
        }
        self.exited = true;
    }

    /// Feeds stdin, captures stdout/stderr, and waits under `limits`. On timeout or
    /// cancellation the whole tree is killed before the error returns.
    pub(crate) async fn collect(
        &mut self,
        limits: RunLimits,
    ) -> Result<ProcessOutput, ProcessError> {
        let RunLimits {
            timeout,
            mut cancel,
            max_output_bytes,
            on_chunk,
        } = limits;
        let stdin_task = match (self.stdin_bytes.take(), self.child.stdin.take()) {
            (Some(bytes), Some(mut pipe)) => Some(tokio::spawn(async move {
                pipe.write_all(&bytes).await?;
                pipe.shutdown().await
            })),
            _ => None,
        };
        let stdout = Arc::new(Mutex::new(CapturedStream::default()));
        let stderr = Arc::new(Mutex::new(CapturedStream::default()));
        let mut readers = Vec::with_capacity(2);
        if let Some(pipe) = self.child.stdout.take() {
            readers.push(tokio::spawn(read_stream(
                pipe,
                "stdout",
                max_output_bytes,
                on_chunk.clone(),
                Arc::clone(&stdout),
            )));
        }
        if let Some(pipe) = self.child.stderr.take() {
            readers.push(tokio::spawn(read_stream(
                pipe,
                "stderr",
                max_output_bytes,
                on_chunk,
                Arc::clone(&stderr),
            )));
        }

        let deadline = async {
            match timeout {
                Some(after) => {
                    tokio::time::sleep(after).await;
                    after
                }
                None => std::future::pending().await,
            }
        };
        let waited = tokio::select! {
            biased;
            () = wait_for_cancel(cancel.as_mut()) => Err(ProcessError::Cancelled {
                program: self.program.clone(),
            }),
            after = deadline => Err(ProcessError::TimedOut {
                program: self.program.clone(),
                after,
            }),
            res = self.child.wait() => res.map_err(|source| ProcessError::Io {
                program: self.program.clone(),
                context: "waiting for exit",
                source,
            }),
        };
        let status = match waited {
            Ok(status) => {
                self.exited = true;
                status
            }
            Err(err) => {
                self.terminate().await;
                for reader in &readers {
                    reader.abort();
                }
                if let Some(task) = &stdin_task {
                    task.abort();
                }
                return Err(err);
            }
        };

        let drain_until = tokio::time::Instant::now() + DRAIN_GRACE;
        for mut reader in readers {
            if tokio::time::timeout_at(drain_until, &mut reader)
                .await
                .is_err()
            {
                reader.abort();
                tracing::debug!(
                    module = "PRC",
                    program = %self.program,
                    "Output pipe still held by a background process; keeping what was read"
                );
            }
        }
        if let Some(mut task) = stdin_task {
            let written = match tokio::time::timeout_at(drain_until, &mut task).await {
                Ok(Ok(res)) => res,
                Ok(Err(join)) => Err(std::io::Error::other(join.to_string())),
                Err(_) => {
                    task.abort();
                    Err(std::io::Error::other("stdin still blocked after exit"))
                }
            };
            stdin_write_outcome(&self.program, status, written)?;
        }
        Ok(ProcessOutput {
            status,
            stdout: take_captured(&stdout),
            stderr: take_captured(&stderr),
            program: self.program.clone(),
            cap: max_output_bytes,
        })
    }
}

impl Drop for ManagedChild {
    fn drop(&mut self) {
        // `kill_on_drop` kills and reaps the leader; the rest of the tree goes here.
        if !self.exited {
            self.tree.kill(&self.program);
        }
    }
}

/// Synchronous [`run`] for callers without a runtime (drop guards, startup cleanup).
pub(crate) fn run_blocking(
    spec: ProcessSpec,
    timeout: Option<Duration>,
) -> Result<ProcessOutput, ProcessError> {
    let program = spec.program_name();
    let PreparedCommand {
        mut command,
        stdin_bytes,
        cwd_guard,
    } = spec.into_command();
    let spawned = command.spawn();
    drop(cwd_guard);
    let mut child = spawned.map_err(|source| ProcessError::Spawn {
        program: program.clone(),
        source,
    })?;
    #[cfg(windows)]
    let tree = {
        use std::os::windows::io::AsRawHandle;
        ProcessTree::attach(Some(child.as_raw_handle()), &program)
    };
    #[cfg(not(windows))]
    let tree = ProcessTree::attach(Some(child.id()), &program);

    let stdin_pipe = child.stdin.take();
    let stdin_thread = match (stdin_bytes, stdin_pipe) {
        (Some(bytes), Some(mut pipe)) => Some(std::thread::spawn(move || {
            use std::io::Write;
            pipe.write_all(&bytes)
        })),
        _ => None,
    };
    let stdout = Arc::new(Mutex::new(CapturedStream::default()));
    let stderr = Arc::new(Mutex::new(CapturedStream::default()));
    let mut readers = Vec::with_capacity(2);
    if let Some(pipe) = child.stdout.take() {
        readers.push(read_stream_blocking(pipe, Arc::clone(&stdout)));
    }
    if let Some(pipe) = child.stderr.take() {
        readers.push(read_stream_blocking(pipe, Arc::clone(&stderr)));
    }

    let started = Instant::now();
    let status = loop {
        let polled = child.try_wait();
        let failure = match polled {
            Ok(Some(status)) => break status,
            Ok(None) => match timeout {
                Some(after) if started.elapsed() >= after => ProcessError::TimedOut {
                    program: program.clone(),
                    after,
                },
                _ => {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
            },
            Err(source) => ProcessError::Io {
                program: program.clone(),
                context: "waiting for exit",
                source,
            },
        };
        tree.kill(&program);
        if let Err(err) = child.kill().and_then(|()| child.wait().map(drop)) {
            tracing::debug!(module = "PRC", program = %program, error = %err, "Child already exited before kill");
        }
        return Err(failure);
    };

    let drain_until = Instant::now() + DRAIN_GRACE;
    for reader in &readers {
        wait_finished(reader, drain_until);
    }
    if let Some(thread) = stdin_thread {
        wait_finished(&thread, drain_until);
        // A writer still blocked (a background process holds the read end without reading)
        // cannot be joined without hanging; it is reported like the async path, and the
        // thread ends once that process closes the pipe.
        let written = if thread.is_finished() {
            thread
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("stdin writer panicked")))
        } else {
            Err(std::io::Error::other("stdin still blocked after exit"))
        };
        stdin_write_outcome(&program, status, written)?;
    }
    Ok(ProcessOutput {
        status,
        stdout: take_captured(&stdout),
        stderr: take_captured(&stderr),
        program,
        cap: DEFAULT_MAX_OUTPUT_BYTES,
    })
}

/// Judges a stdin write once the child has exited. A child that exits successfully may stop
/// reading stdin early (it needed only part of it): the broken pipe that leaves is logged, not
/// an error. Any other write failure of a successful child is `PRC-004`; a failed child keeps
/// its own exit status and output, and the write failure is logged.
fn stdin_write_outcome(
    program: &str,
    status: ExitStatus,
    written: std::io::Result<()>,
) -> Result<(), ProcessError> {
    let Err(source) = written else {
        return Ok(());
    };
    if !status.success() {
        tracing::warn!(
            module = "PRC",
            code = "PRC-004",
            program = %program,
            error = %source,
            "Child exited unsuccessfully before reading all of its stdin"
        );
        return Ok(());
    }
    if source.kind() == std::io::ErrorKind::BrokenPipe {
        tracing::warn!(
            module = "PRC",
            code = "PRC-004",
            program = %program,
            error = %source,
            "Child exited successfully without reading all of its stdin"
        );
        return Ok(());
    }
    Err(ProcessError::Io {
        program: program.to_owned(),
        context: "writing stdin",
        source,
    })
}

/// Waits (bounded) for a pipe thread; one still blocked on a pipe held open by a background
/// process is left detached and what it read so far is used.
fn wait_finished<T>(thread: &std::thread::JoinHandle<T>, until: Instant) {
    while !thread.is_finished() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn read_stream_blocking<R: Read + Send + 'static>(
    mut pipe: R,
    sink: Arc<Mutex<CapturedStream>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; READ_CHUNK_BYTES];
        loop {
            match pipe.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => lock(&sink).push(&buf[..n], DEFAULT_MAX_OUTPUT_BYTES),
            }
        }
    })
}

async fn read_stream<R: AsyncRead + Unpin>(
    mut pipe: R,
    name: &'static str,
    cap: usize,
    on_chunk: Option<ChunkSink>,
    sink: Arc<Mutex<CapturedStream>>,
) {
    let mut buf = [0u8; READ_CHUNK_BYTES];
    loop {
        match pipe.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if let Some(cb) = &on_chunk {
                    cb(name, &buf[..n]);
                }
                lock(&sink).push(&buf[..n], cap);
            }
        }
    }
}

fn lock(sink: &Mutex<CapturedStream>) -> std::sync::MutexGuard<'_, CapturedStream> {
    sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn take_captured(sink: &Mutex<CapturedStream>) -> CapturedStream {
    std::mem::take(&mut *lock(sink))
}

async fn wait_for_cancel(rx: Option<&mut watch::Receiver<bool>>) {
    let Some(rx) = rx else {
        return std::future::pending().await;
    };
    while !*rx.borrow() {
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_cwd;

/// Allocates and starts an interactive child at the same process boundary as pipe children.
pub(crate) fn spawn_pty(
    command: portable_pty::CommandBuilder,
    dimensions: kernel::TerminalSize,
) -> kernel::AppResult<pty::SpawnedPty> {
    let pair = portable_pty::native_pty_system()
        .openpty(pty::size(dimensions.validate()?))
        .map_err(pty::io_error)?;
    let reader = pair.master.try_clone_reader().map_err(pty::io_error)?;
    let writer = pair.master.take_writer().map_err(pty::io_error)?;
    let child = pair.slave.spawn_command(command).map_err(pty::io_error)?;
    #[cfg(unix)]
    let tree = ProcessTree::attach(child.process_id(), "interactive terminal");
    #[cfg(windows)]
    let tree = ProcessTree::attach(child.as_raw_handle(), "interactive terminal");
    #[cfg(windows)]
    if tree.job.is_none() {
        let mut child = child;
        child.kill().map_err(pty::io_error)?;
        child.wait().map_err(pty::io_error)?;
        return Err(pty::io_error(
            "Could not attach interactive terminal to a process job",
        ));
    }
    let control = pty::PtyControl {
        master: pair.master,
        killer: child.clone_killer(),
        tree,
    };
    drop(pair.slave);
    Ok(pty::SpawnedPty {
        control,
        reader,
        writer,
        child,
    })
}
