//! Opens a microphone's `FxProperties` key, creating it when the driver did not.
//!
//! Some basic USB microphones have no such key. Windows lets administrators
//! change values under an audio endpoint but not add keys, so a plain create is
//! refused. Setup uses the restore privilege, on this thread and for that one
//! call only, and leaves the endpoint's permissions alone.

use std::io;
use windows::{
    core::w,
    Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_SUCCESS, HANDLE},
        Security::{
            AdjustTokenPrivileges, ImpersonateSelf, LookupPrivilegeValueW, RevertToSelf,
            SecurityImpersonation, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
        },
        System::Threading::{GetCurrentThread, OpenThreadToken},
    },
};
use winreg::{
    enums::{KEY_READ, KEY_SET_VALUE, REG_OPTION_BACKUP_RESTORE},
    RegKey,
};

const NAME: &str = "FxProperties";

/// Opens `FxProperties` under `endpoint` for reading and writing values.
pub fn open_or_create(endpoint: &RegKey) -> io::Result<RegKey> {
    let open = || endpoint.open_subkey_with_flags(NAME, KEY_READ | KEY_SET_VALUE);
    match open() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            with_restore_privilege(|| {
                endpoint
                    .create_subkey_with_options_flags(
                        NAME,
                        REG_OPTION_BACKUP_RESTORE,
                        KEY_READ | KEY_SET_VALUE,
                    )
                    .map(drop)
            })?;
            // Continue with ordinary access, not the privileged handle.
            open()
        }
        result => result,
    }
}

/// Runs `action` with the restore privilege on a copy of this thread's token.
fn with_restore_privilege<T>(action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    struct Revert;
    impl Drop for Revert {
        fn drop(&mut self) {
            // Carrying on with the privilege still enabled would be unsafe.
            if unsafe { RevertToSelf() }.is_err() {
                std::process::abort();
            }
        }
    }
    unsafe { ImpersonateSelf(SecurityImpersonation) }?;
    let _revert = Revert;
    enable_restore_privilege()?;
    action()
}

fn enable_restore_privilege() -> io::Result<()> {
    let mut privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Attributes: SE_PRIVILEGE_ENABLED,
            ..Default::default()
        }],
    };
    unsafe {
        LookupPrivilegeValueW(
            None,
            w!("SeRestorePrivilege"),
            &mut privileges.Privileges[0].Luid,
        )?;
        let mut token = HANDLE::default();
        OpenThreadToken(
            GetCurrentThread(),
            TOKEN_ADJUST_PRIVILEGES,
            true,
            &mut token,
        )?;
        // This call also succeeds when the account does not hold the
        // privilege; only the last error tells.
        let adjusted = AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None);
        let assigned = GetLastError();
        let _ = CloseHandle(token);
        adjusted?;
        if assigned != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(assigned.0 as i32));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use windows::{
        core::{PCWSTR, PWSTR},
        Win32::UI::Shell::IsUserAnAdmin,
    };
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS},
        HKEY,
    };

    /// What Windows grants on an audio endpoint: administrators and users may
    /// read and set values, and nobody but the audio services may add keys.
    const LIKE_ENDPOINT: &str = "D:P(A;CI;0x2001b;;;BA)(A;CI;0x2001b;;;BU)(A;CI;0x2001b;;;WD)";
    const FULL: &str = "D:P(A;CI;KA;;;WD)";

    fn set_permissions(key: &RegKey, sddl: &str) {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl: PCWSTR,
                revision: u32,
                descriptor: *mut *mut c_void,
                size: *mut u32,
            ) -> i32;
            fn RegSetKeySecurity(key: HKEY, information: u32, descriptor: *mut c_void) -> u32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LocalFree(memory: *mut c_void) -> *mut c_void;
        }
        let mut text: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
        let text = PWSTR(text.as_mut_ptr());
        let mut descriptor = std::ptr::null_mut();
        unsafe {
            assert_ne!(
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    PCWSTR(text.0),
                    1,
                    &mut descriptor,
                    std::ptr::null_mut()
                ),
                0
            );
            let status = RegSetKeySecurity(key.raw_handle(), 4, descriptor);
            LocalFree(descriptor);
            assert_eq!(status, 0, "setting test permissions");
        }
    }

    /// Not the token's elevation flag: that is also set for a service account
    /// without administrator rights, such as the CI runner's.
    fn administrator() -> bool {
        unsafe { IsUserAnAdmin() }.as_bool()
    }

    /// A stand-in endpoint, removed again when the test ends.
    struct Endpoint {
        path: String,
        full: RegKey,
    }

    impl Endpoint {
        fn new(name: &str) -> Self {
            let path = format!(r"Software\HushTest-{}-{name}", std::process::id());
            let (full, _) = RegKey::predef(HKEY_CURRENT_USER)
                .create_subkey(&path)
                .unwrap();
            Self { path, full }
        }
        fn read_only(&self) -> RegKey {
            RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey_with_flags(&self.path, KEY_READ)
                .unwrap()
        }
    }

    impl Drop for Endpoint {
        fn drop(&mut self) {
            set_permissions(&self.full, FULL);
            // A key created during the test kept the narrow permissions.
            const WRITE_DAC: u32 = 0x4_0000;
            if let Ok(fx) = self.full.open_subkey_with_flags(NAME, WRITE_DAC) {
                set_permissions(&fx, FULL);
            }
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.path);
        }
    }

    #[test]
    fn existing_key_keeps_its_values() {
        let endpoint = Endpoint::new("existing");
        let (fx, _) = endpoint.full.create_subkey(NAME).unwrap();
        fx.set_value("other", &"effect").unwrap();
        let opened = open_or_create(&endpoint.read_only()).unwrap();
        assert_eq!(opened.get_value::<String, _>("other").unwrap(), "effect");
    }

    #[test]
    fn missing_key_is_created_despite_endpoint_permissions() {
        let endpoint = Endpoint::new("missing");
        set_permissions(&endpoint.full, LIKE_ENDPOINT);
        let key = endpoint.read_only();

        // The reason a plain create is not enough.
        let plain = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey_with_flags(
                format!(r"{}\{NAME}", endpoint.path),
                KEY_READ | KEY_SET_VALUE,
            )
            .map(drop);
        assert_eq!(
            plain.unwrap_err().kind(),
            io::ErrorKind::PermissionDenied,
            "the test permissions should refuse a plain create"
        );

        let result = open_or_create(&key);
        if !administrator() {
            assert!(result.is_err(), "created without administrator rights");
            return;
        }
        let fx = result.unwrap();
        fx.set_value("ours", &"value").unwrap();
        // The new key takes the endpoint's permissions, not wider ones.
        assert!(fx.create_subkey("child").is_err());
        assert!(key.open_subkey_with_flags(NAME, KEY_ALL_ACCESS).is_err());
        // The privilege does not outlive the call.
        assert!(key
            .create_subkey_with_flags("Another", KEY_READ | KEY_SET_VALUE)
            .is_err());
    }
}
