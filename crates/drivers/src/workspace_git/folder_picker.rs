use std::process::Stdio;
use std::time::Duration;

use kernel::{AppError, AppResult, ErrorClass};
use tokio::process::Command;

#[cfg(target_os = "macos")]
fn picker() -> Command {
    let mut command = Command::new("/usr/bin/osascript");
    command.args([
        "-e",
        r#"try
return POSIX path of (choose folder)
on error number -128
return ""
end try"#,
    ]);
    command
}

#[cfg(windows)]
fn picker() -> Command {
    let mut command = Command::new("powershell.exe");
    command.args([
        "-NoProfile",
        "-NonInteractive",
        "-STA",
        "-Command",
        r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Windows.Forms
$dialog = New-Object System.Windows.Forms.FolderBrowserDialog
try {
    $result = $dialog.ShowDialog()
    if ($result -eq [System.Windows.Forms.DialogResult]::OK) {
        [Console]::WriteLine($dialog.SelectedPath)
    } elseif ($result -ne [System.Windows.Forms.DialogResult]::Cancel) {
        throw "Unexpected folder picker result: $result"
    }
} finally { $dialog.Dispose() }
"#,
    ]);
    command
}

#[cfg(not(any(target_os = "macos", windows)))]
fn picker() -> Command {
    let mut command = Command::new("zenity");
    command.args(["--file-selection", "--directory"]);
    command
}

pub(super) async fn pick() -> AppResult<Option<String>> {
    let mut command = picker();
    command.stdin(Stdio::null()).kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(300), command.output())
        .await
        .map_err(|_| {
            AppError::coded(
                "WKS-025",
                ErrorClass::UserFixable,
                "Folder picker timed out",
            )
        })?
        .map_err(|err| {
            AppError::coded(
                "WKS-025",
                ErrorClass::UserFixable,
                format!("Cannot start native folder picker: {err}"),
            )
        })?;
    #[cfg(not(any(target_os = "macos", windows)))]
    if output.status.code() == Some(1) && output.stderr.is_empty() && output.stdout.is_empty() {
        return Ok(None);
    }
    if !output.status.success() {
        return Err(AppError::coded(
            "WKS-025",
            ErrorClass::UserFixable,
            format!(
                "Native folder picker exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let mut path = String::from_utf8(output.stdout)
        .map_err(|err| AppError::InvalidInput(format!("Native folder path is not UTF-8: {err}")))?;
    if path.ends_with('\n') {
        path.pop();
    }
    #[cfg(windows)]
    if path.ends_with('\r') {
        path.pop();
    }
    #[cfg(any(target_os = "macos", windows))]
    if path.is_empty() {
        return Ok(None);
    }
    if path.is_empty() {
        return Err(AppError::coded(
            "WKS-025",
            ErrorClass::UserFixable,
            "Native folder picker returned an empty selection",
        ));
    }
    Ok(Some(path))
}

#[cfg(not(windows))]
pub(super) async fn reveal(directory: &str) -> AppResult<()> {
    #[cfg(target_os = "macos")]
    let program = "/usr/bin/open";
    #[cfg(not(target_os = "macos"))]
    let program = "xdg-open";
    let result = tokio::time::timeout(
        Duration::from_secs(30),
        Command::new(program)
            .arg(directory)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| AppError::coded("WKS-036", ErrorClass::UserFixable, "File manager timed out"))??;
    if result.status.success() {
        return Ok(());
    }
    Err(AppError::coded(
        "WKS-036",
        ErrorClass::UserFixable,
        format!(
            "Could not open directory: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        ),
    ))
}

#[cfg(windows)]
pub(super) async fn reveal(directory: &str) -> AppResult<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let target = std::ffi::OsStr::new(directory)
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result > 32 {
        return Ok(());
    }
    Err(AppError::coded(
        "WKS-036",
        ErrorClass::UserFixable,
        format!("Windows could not open the directory (shell error {result})"),
    ))
}
