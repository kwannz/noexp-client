//! INFRA-06: a child started with an opened directory handle runs in the directory that was
//! checked, on every platform (`current_dir_handle`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::*;

/// Opens a directory the way the app does: on Windows without `FILE_SHARE_DELETE` (as cap-std
/// does), so the directory cannot be renamed while the handle is open.
fn open_dir(path: &Path) -> std::fs::File {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x1;
        const FILE_SHARE_WRITE: u32 = 0x2;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .expect("open directory")
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open(path).expect("open directory")
    }
}

/// A real child that prints its working directory.
fn print_cwd() -> ProcessSpec {
    if cfg!(windows) {
        ProcessSpec::new("cmd").args(["/C", "cd"])
    } else {
        ProcessSpec::new("/bin/sh").args(["-c", "pwd -P"])
    }
}

fn printed_dir(stdout: &[u8]) -> PathBuf {
    let printed = String::from_utf8_lossy(stdout).trim().to_owned();
    std::fs::canonicalize(&printed).expect("the printed directory exists")
}

#[tokio::test]
async fn the_child_starts_in_the_checked_directory_even_if_its_path_is_swapped_before_spawn() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let checked = tmp.path().join("checked");
    let moved = tmp.path().join("moved");
    std::fs::create_dir(&checked).expect("mkdir");
    let spec = print_cwd().current_dir_handle(Some(open_dir(&checked)), &checked);

    // Between the check and the spawn, an attacker moves the checked directory away and puts
    // a decoy at its path.
    let swapped = std::fs::rename(&checked, &moved).is_ok();
    if swapped {
        std::fs::create_dir(&checked).expect("decoy");
    }
    #[cfg(windows)]
    assert!(
        !swapped,
        "the open handle must keep the checked directory in place until the spawn"
    );

    let out = output(spec, RunLimits::new(Some(Duration::from_secs(10))))
        .await
        .expect("run");
    assert!(out.status.success(), "{out:?}");
    let expected = if swapped { &moved } else { &checked };
    assert_eq!(
        printed_dir(&out.stdout),
        std::fs::canonicalize(expected).expect("canonical"),
        "the child must run in the directory that was opened, never in the decoy"
    );
}

/// Windows only: the handle blocks a rename until the child has been spawned, and is released
/// afterwards (it is not leaked for the life of the process).
#[cfg(windows)]
#[test]
fn windows_keeps_the_directory_handle_until_spawn_returns_then_releases_it() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let checked = tmp.path().join("checked");
    let moved = tmp.path().join("moved");
    std::fs::create_dir(&checked).expect("mkdir");
    let spec = print_cwd().current_dir_handle(Some(open_dir(&checked)), &checked);
    assert!(
        std::fs::rename(&checked, &moved).is_err(),
        "the spec holds the handle (no FILE_SHARE_DELETE) before the spawn"
    );
    let out = run_blocking(spec, Some(Duration::from_secs(10)))
        .expect("run")
        .into_output()
        .expect("complete");
    assert_eq!(
        printed_dir(&out.stdout),
        std::fs::canonicalize(&checked).expect("canonical")
    );
    std::fs::rename(&checked, &moved).expect("the handle is released once the child exited");
}
