//! 职责：为 Windows 凭据文件创建受保护、仅所有者可访问的 DACL。
//! 边界与依赖：仅由 secrets 调用，通过 Win32 文件句柄操作，不派生进程、不访问钥匙串。
//! 核心不变量：创建即限制权限；不跟随重解析点；拒绝硬链接；ACL 错误必须上抛。

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;
use std::ptr::null_mut;

type Handle = *mut c_void;
const DACL_INFORMATION: u32 = 4;
const PROTECTED_DACL_INFORMATION: u32 = 0x8000_0000;

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn GetSecurityDescriptorDacl(
        descriptor: *const c_void,
        present: *mut i32,
        acl: *mut *mut c_void,
        defaulted: *mut i32,
    ) -> i32;
    fn SetSecurityInfo(
        handle: Handle,
        kind: u32,
        info: u32,
        owner: *const c_void,
        group: *const c_void,
        dacl: *const c_void,
        sacl: *const c_void,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        attributes: *const SecurityAttributes,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn GetFileInformationByHandle(handle: Handle, info: *mut [u32; 13]) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}

struct Descriptor(*mut c_void);

impl Descriptor {
    fn owner_only() -> io::Result<Self> {
        // P disables inherited ACEs; OW is the Windows OWNER RIGHTS SID.
        let sddl: Vec<u16> = "D:P(A;;FA;;;OW)\0".encode_utf16().collect();
        let mut ptr = null_mut();
        // SAFETY: nul-terminated UTF-16 input and writable out pointer; LocalFree owns the result.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut ptr,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(ptr))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: pointer was allocated by the descriptor conversion API and is freed once.
        unsafe { LocalFree(self.0) };
    }
}

pub(super) fn open(path: &Path, write: bool, create: bool, exclusive: bool) -> io::Result<File> {
    let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
    if name.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NUL in secret path",
        ));
    }
    name.push(0);
    let descriptor = Descriptor::owner_only()?;
    let attributes = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        descriptor: descriptor.0,
        inherit: 0,
    };
    // GENERIC_READ | READ_CONTROL | WRITE_DAC, optionally GENERIC_WRITE.
    let access = 0x8006_0000 | if write { 0x4000_0000 } else { 0 };
    let disposition = if exclusive {
        1
    } else if create {
        4
    } else {
        3
    };
    // SAFETY: all pointers live for the call; OPEN_REPARSE_POINT prevents following the final link.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            access,
            7,
            &attributes,
            disposition,
            0x0020_0080,
            null_mut(),
        )
    };
    if handle == -1_isize as Handle {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: this is a successful, uniquely owned synchronous file handle.
    let file = unsafe { File::from_raw_handle(handle) };
    restrict(&file)?;
    Ok(file)
}

pub(super) fn restrict(file: &File) -> io::Result<()> {
    let mut info = [0_u32; 13];
    // SAFETY: BY_HANDLE_FILE_INFORMATION consists of thirteen DWORDs, with DWORD alignment.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // FileAttributes (directory/reparse point) and NumberOfLinks.
    if info[0] & (0x10 | 0x400) != 0 || info[10] != 1 {
        return Err(io::Error::other(
            "Secret file must be regular, without reparse points or hard links",
        ));
    }
    let descriptor = Descriptor::owner_only()?;
    let (mut present, mut defaulted, mut acl) = (0, 0, null_mut());
    // SAFETY: descriptor is valid and all out pointers are writable for this call.
    if unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut defaulted) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    if present == 0 || acl.is_null() {
        return Err(io::Error::other("Missing owner-only secret ACL"));
    }
    // SAFETY: valid file handle with WRITE_DAC access, SE_FILE_OBJECT, and a live ACL.
    let error = unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            1,
            DACL_INFORMATION | PROTECTED_DACL_INFORMATION,
            null_mut(),
            null_mut(),
            acl,
            null_mut(),
        )
    };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::{SecretBackendMode, SecretStore};

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn GetSecurityInfo(
            handle: Handle,
            kind: u32,
            info: u32,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut c_void,
            sacl: *mut *mut c_void,
            descriptor: *mut *mut c_void,
        ) -> u32;
        fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor: *const c_void,
            revision: u32,
            info: u32,
            text: *mut *mut u16,
            length: *mut u32,
        ) -> i32;
    }

    #[test]
    fn real_secret_file_has_protected_owner_only_acl_after_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let store =
            SecretStore::for_db_path_with_mode(&dir.path().join("app.db"), SecretBackendMode::File)
                .unwrap();
        for key in ["initial-local-value", "replacement-local-value"] {
            store.set_api_key(key).unwrap();
            assert_eq!(store.get_api_key().unwrap().as_deref(), Some(key));
            let file = File::open(store.secret_path()).unwrap();
            let mut descriptor = null_mut();
            assert_eq!(
                unsafe {
                    GetSecurityInfo(
                        file.as_raw_handle(),
                        1,
                        DACL_INFORMATION,
                        null_mut(),
                        null_mut(),
                        null_mut(),
                        null_mut(),
                        &mut descriptor,
                    )
                },
                0
            );
            let descriptor = Descriptor(descriptor);
            let mut text = null_mut();
            let mut length = 0;
            assert_ne!(
                unsafe {
                    ConvertSecurityDescriptorToStringSecurityDescriptorW(
                        descriptor.0,
                        1,
                        DACL_INFORMATION,
                        &mut text,
                        &mut length,
                    )
                },
                0
            );
            let acl = unsafe {
                String::from_utf16_lossy(std::slice::from_raw_parts(text, length as usize - 1))
            };
            unsafe { LocalFree(text.cast()) };
            assert_eq!(acl, "D:P(A;;FA;;;OW)");
        }
    }

    #[test]
    fn real_secret_file_rejects_hard_link_before_reading() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("other");
        std::fs::write(&original, "must-not-be-read").unwrap();
        let store =
            SecretStore::for_db_path_with_mode(&dir.path().join("app.db"), SecretBackendMode::File)
                .unwrap();
        std::fs::hard_link(&original, store.secret_path()).unwrap();
        assert!(store.get_api_key().is_err());
        assert_eq!(
            std::fs::read_to_string(original).unwrap(),
            "must-not-be-read"
        );
    }
}
