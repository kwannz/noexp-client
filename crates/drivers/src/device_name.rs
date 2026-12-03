//! The device name suggested for this computer's NOEXP key: the system host name, trimmed. It is
//! only a suggestion the user can edit; when the host name is missing, blank or not UTF-8 there is
//! no suggestion and the user types a name, never an invented one.

use std::ffi::OsString;

/// This computer's host name as a device-name suggestion, or `None` when there is none to offer.
pub fn suggested_device_name() -> Option<String> {
    device_name_from(gethostname::gethostname())
}

fn device_name_from(host_name: OsString) -> Option<String> {
    let text = host_name.into_string().ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
