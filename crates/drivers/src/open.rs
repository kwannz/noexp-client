//! The one system launcher (EXT-OPEN-01): hands a directory or a gateway page to the operating
//! system's default handler (`open` on macOS, `xdg-open` elsewhere on Unix, `ShellExecuteW` on
//! Windows). Directories come from the workspace host; URLs are accepted only when they are https
//! pages on this build's gateway host, and never in test mode, so nothing else can be launched.

use kernel::{AppError, AppResult, ErrorClass, GATEWAY_ORIGIN};
use url::Url;

/// What the launcher opens. The URL variant is only built by `open_https_url` after its checks.
enum Target<'a> {
    Directory(&'a str),
    HttpsUrl(Url),
}

impl Target<'_> {
    fn as_os_arg(&self) -> &str {
        match self {
            Target::Directory(directory) => directory,
            Target::HttpsUrl(url) => url.as_str(),
        }
    }
}

/// Opens `directory` in the system file manager. Failures are `WKS-036`.
pub(crate) async fn open_directory(directory: &str) -> AppResult<()> {
    open_target(Target::Directory(directory))
        .await
        .map_err(|detail| {
            AppError::coded(
                "WKS-036",
                ErrorClass::UserFixable,
                format!("Could not open directory: {detail}"),
            )
        })
}

/// Opens a page of this build's gateway in the default browser. A URL that is not https, names
/// another host or port, or carries user information is refused with `ACC-117`, and so is every
/// URL in test mode; all of these are decided before anything is launched. A launcher that cannot
/// start or reports failure is `ACC-116`.
pub async fn open_https_url(url: &str) -> AppResult<()> {
    let checked = gateway_page_url(url)?;
    if kernel::test_mode()? {
        return Err(refused("the launcher does not open pages in test mode"));
    }
    open_target(Target::HttpsUrl(checked))
        .await
        .map_err(|detail| {
            AppError::coded(
                "ACC-116",
                ErrorClass::Transient,
                format!("Could not open the browser: {detail}"),
            )
        })
}

fn refused(reason: &str) -> AppError {
    AppError::bug(
        "ACC-117",
        format!("Refused to open a URL: {reason}"),
        file!(),
        line!(),
    )
}

fn gateway_page_url(raw: &str) -> AppResult<Url> {
    let gateway = Url::parse(GATEWAY_ORIGIN)
        .map_err(|err| refused(&format!("the build's gateway origin is not a URL: {err}")))?;
    let url = Url::parse(raw).map_err(|_| refused("it is not a valid URL"))?;
    if url.scheme() != "https" {
        return Err(refused("it is not https"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(refused("it carries user information"));
    }
    if url.host_str() != gateway.host_str() {
        return Err(refused("it is not the gateway host"));
    }
    if url.port_or_known_default() != gateway.port_or_known_default() {
        return Err(refused("it is not the gateway port"));
    }
    Ok(url)
}

#[cfg(not(windows))]
async fn open_target(target: Target<'_>) -> Result<(), String> {
    use std::process::Stdio;
    use std::time::Duration;
    use tokio::process::Command;

    #[cfg(target_os = "macos")]
    let program = "/usr/bin/open";
    #[cfg(not(target_os = "macos"))]
    let program = "xdg-open";
    let result = tokio::time::timeout(
        Duration::from_secs(30),
        Command::new(program)
            .arg(target.as_os_arg())
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| format!("{program} timed out"))?
    .map_err(|err| format!("cannot start {program}: {err}"))?;
    if result.status.success() {
        return Ok(());
    }
    Err(format!(
        "{program} exited with {}: {}",
        result.status,
        String::from_utf8_lossy(&result.stderr).trim()
    ))
}

#[cfg(windows)]
async fn open_target(target: Target<'_>) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide = std::ffi::OsStr::new(target.as_os_arg())
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            wide.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result > 32 {
        return Ok(());
    }
    Err(format!("Windows shell error {result}"))
}
