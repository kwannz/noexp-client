//! The device name suggested for this computer's NOEXP key: the system host name, trimmed. It is
//! only a suggestion the user can edit; when the host name is missing, blank or not UTF-8 there is
//! no suggestion and the user types a name, never an invented one.

use std::ffi::OsString;

/// This computer's host name as a device-name suggestion, or `None` when there is none to offer.
pub fn suggested_device_name() -> Option<String> {
    device_name_from(system_host_name()?)
}

#[cfg(unix)]
fn system_host_name() -> Option<OsString> {
    use std::os::unix::ffi::OsStrExt;
    Some(std::ffi::OsStr::from_bytes(rustix::system::uname().nodename().to_bytes()).to_owned())
}

#[cfg(windows)]
fn system_host_name() -> Option<OsString> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNamePhysicalDnsHostname, GetComputerNameExW,
    };
    // DNS hostnames are at most 255 UTF-16 code units plus the terminator.
    // One call avoids the size-query/read race and uses the existing system binding.
    let mut buffer = [0u16; 256];
    let mut size = buffer.len() as u32;
    // SAFETY: the buffer contains `size` writable u16s; the API returns its initialized length.
    if unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            buffer.as_mut_ptr(),
            &mut size,
        )
    } == 0
    {
        tracing::warn!(code = "ACC-041", operation = "device_name", error = %std::io::Error::last_os_error(), "Could not read the device name; enter a device name when signing in");
        return None;
    }
    Some(OsString::from_wide(&buffer[..size as usize]))
}

fn device_name_from(host_name: OsString) -> Option<String> {
    let text = host_name.into_string().ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn suggested_device_name_matches_the_real_system() {
        let output = std::process::Command::new("uname")
            .arg("-n")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            suggested_device_name().unwrap(),
            String::from_utf8(output.stdout).unwrap().trim()
        );
    }

    #[test]
    fn a_host_name_is_suggested_trimmed_and_a_blank_one_is_no_suggestion() {
        assert_eq!(
            device_name_from(OsString::from(" leons-mbp.local\n")),
            Some("leons-mbp.local".to_string())
        );
        assert_eq!(device_name_from(OsString::from(" \n\t")), None);
        assert_eq!(device_name_from(OsString::new()), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_host_name_that_is_not_utf8_is_no_suggestion() {
        use std::os::unix::ffi::OsStringExt;
        assert_eq!(device_name_from(OsString::from_vec(vec![0x66, 0xff])), None);
    }
}
