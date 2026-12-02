use std::time::Duration;

use kernel::{AppError, AppResult, ErrorClass};

use crate::process::{self, ProcessError, ProcessSpec, RunLimits};

#[cfg(target_os = "macos")]
fn picker() -> ProcessSpec {
    ProcessSpec::new("/usr/bin/osascript").args([
        "-e",
        r#"try
return POSIX path of (choose folder)
on error number -128
return ""
end try"#,
    ])
}

#[cfg(windows)]
fn picker() -> ProcessSpec {
    ProcessSpec::new("powershell.exe").args([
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
    ])
}

#[cfg(not(any(target_os = "macos", windows)))]
fn picker() -> ProcessSpec {
    ProcessSpec::new("zenity").args(["--file-selection", "--directory"])
}

pub(super) async fn pick() -> AppResult<Option<String>> {
    let limits = RunLimits::new(Some(Duration::from_secs(300)));
    let output = process::output(picker(), limits)
        .await
        .map_err(|err| match err {
            ProcessError::TimedOut { .. } => AppError::coded(
                "WKS-025",
                ErrorClass::UserFixable,
                "Folder picker timed out",
            ),
            err => AppError::coded(
                "WKS-025",
                ErrorClass::UserFixable,
                format!("Cannot start native folder picker: {err}"),
            ),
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
    let limits = RunLimits::new(Some(Duration::from_secs(30)));
    let result = process::output(ProcessSpec::new(program).arg(directory), limits)
        .await
        .map_err(|err| match err {
            ProcessError::TimedOut { .. } => {
                AppError::coded("WKS-036", ErrorClass::UserFixable, "File manager timed out")
            }
            err => AppError::from(err),
        })?;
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
