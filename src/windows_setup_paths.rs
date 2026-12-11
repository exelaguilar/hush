//! Resolve privileged setup paths independently of the working directory
//! and environment inherited from the caller.

use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io,
    os::windows::{ffi::OsStringExt, fs::MetadataExt},
    path::{Path, PathBuf},
    process::Command,
};
use winreg::{
    enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY},
    RegKey,
};

pub fn program_files() -> io::Result<PathBuf> {
    let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion",
        KEY_READ | KEY_WOW64_64KEY,
    )?;
    let path = PathBuf::from(key.get_value::<OsString, _>("ProgramFilesDir")?);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(io::Error::other("Program Files path is not absolute"))
    }
}

pub fn program_data() -> io::Result<PathBuf> {
    // The shell's machine-wide path avoids trusting the elevated caller's environment.
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetFolderPathW(
            hwnd: isize,
            folder: i32,
            token: isize,
            flags: u32,
            out: *mut u16,
        ) -> i32;
    }
    let mut buffer = [0_u16; 260];
    let result = unsafe { SHGetFolderPathW(0, 0x23, 0, 0, buffer.as_mut_ptr()) };
    if result < 0 {
        return Err(io::Error::other(format!(
            "resolving ProgramData failed ({result:#x})"
        )));
    }
    let len =
        OsString::from_wide(&buffer[..buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len())]);
    let result = PathBuf::from(len);
    if !result.is_absolute() || result.as_os_str().encode_wide().count() == 0 {
        return Err(io::Error::other("ProgramData path is not absolute"));
    }
    Ok(result)
}

pub fn ensure_plain_dir(path: &Path) -> io::Result<()> {
    const REPARSE_POINT: u32 = 0x400;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err(io::Error::other(format!(
            "{} is not a plain directory",
            path.display()
        )));
    }
    Ok(())
}

/// How long Setup, the installer and the SYSTEM repair tasks wait for another
/// privileged run to finish.
pub const SETUP_LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(45);

const AUDIO_SERVICE_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Leave time for setup's lock wait, one audio stop and one audio start
/// (each at most `2 * AUDIO_SERVICE_WAIT`), plus 55 seconds for endpoint work
/// and startup overhead.
#[allow(dead_code)] // The installer shares this module without scheduling repairs.
pub const SCHEDULED_REPAIR_LIMIT_SECS: u64 =
    SETUP_LOCK_WAIT.as_secs() + 4 * AUDIO_SERVICE_WAIT.as_secs() + 55;

pub fn setup_lock_path() -> io::Result<PathBuf> {
    Ok(program_files()?.join(".hush-setup.lock"))
}

pub fn setup_lock() -> io::Result<File> {
    lock_file(&setup_lock_path()?, SETUP_LOCK_WAIT)
}

/// Opens `path` and takes its exclusive lock, waiting up to `wait` for the
/// current holder instead of failing at once.
fn lock_file(path: &Path, wait: std::time::Duration) -> io::Result<File> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    let deadline = std::time::Instant::now() + wait;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

pub fn pin_directory(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    let handle = OpenOptions::new()
        .read(true)
        .share_mode(3)
        .custom_flags(0x0220_0000)
        .open(path)?;
    ensure_plain_dir(path)?;
    Ok(handle)
}

/// Reject locations whose owner or writable ACL entries permit an untrusted user
/// to replace executable code used by Setup or the SYSTEM tasks.
pub fn ensure_protected(path: &Path, check_writers: bool) -> io::Result<()> {
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr};
    type Raw = *mut c_void;
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn GetNamedSecurityInfoW(
            name: *const u16,
            kind: u32,
            parts: u32,
            owner: *mut Raw,
            group: *mut Raw,
            dacl: *mut Raw,
            sacl: *mut Raw,
            descriptor: *mut Raw,
        ) -> u32;
        fn ConvertStringSidToSidW(text: *const u16, sid: *mut Raw) -> i32;
        fn IsWellKnownSid(sid: Raw, kind: u32) -> i32;
        fn EqualSid(left: Raw, right: Raw) -> i32;
        fn GetAce(acl: Raw, index: u32, ace: *mut Raw) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(memory: Raw) -> Raw;
    }
    struct Allocated(Raw);
    impl Drop for Allocated {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { LocalFree(self.0) };
            }
        }
    }
    if fs::symlink_metadata(path)?.file_attributes() & 0x400 != 0 {
        return Err(io::Error::other("elevated setup path is a reparse point"));
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut owner, mut dacl, mut descriptor) = (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    let status = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            1,
            5,
            &mut owner,
            ptr::null_mut(),
            &mut dacl,
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    let _descriptor = Allocated(descriptor);
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let sid: Vec<u16> = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut trusted_installer = Allocated(ptr::null_mut());
    if unsafe { ConvertStringSidToSidW(sid.as_ptr(), &mut trusted_installer.0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let trusted = |sid: Raw| {
        !sid.is_null()
            && unsafe {
                IsWellKnownSid(sid, 22) != 0
                    || IsWellKnownSid(sid, 26) != 0
                    || EqualSid(sid, trusted_installer.0) != 0
            }
    };
    let unprotected = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "{} is not protected from unprivileged writes",
                path.display()
            ),
        )
    };
    if !trusted(owner) || dacl.is_null() {
        return Err(unprotected());
    }
    if check_writers {
        let count = unsafe { dacl.cast::<u16>().add(2).read_unaligned() };
        for index in 0..u32::from(count) {
            let mut ace: Raw = ptr::null_mut();
            if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let ace = ace.cast::<u8>();
            let (kind, flags) = unsafe { (*ace, *ace.add(1)) };
            if flags & 0x08 != 0 || !matches!(kind, 0 | 5 | 9 | 11) {
                continue;
            }
            let mask = unsafe { ace.add(4).cast::<u32>().read_unaligned() };
            const WRITE: u32 = 0x500d_0156;
            if mask & WRITE != 0 && (kind != 0 || !trusted(unsafe { ace.add(8).cast() })) {
                return Err(unprotected());
            }
        }
    }
    Ok(())
}

pub fn system_tool(executable: &str) -> io::Result<Command> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, length: u32) -> u32;
    }
    let mut path = vec![0_u16; 32_768];
    let length = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    if length == 0 {
        return Err(io::Error::last_os_error());
    }
    if length >= path.len() {
        return Err(io::Error::other(
            "Windows system directory path is too long",
        ));
    }
    let path = PathBuf::from(OsString::from_wide(&path[..length]));
    let mut command = Command::new(path.join(executable));
    command.current_dir(&path).env("PATH", &path);
    Ok(command)
}

/// Closes every process running `executable` (matched by full path) and
/// waits until they have exited, so their files can be replaced or deleted.
///
/// Hush runs as a tray process plus a window process that exits on its own
/// when the tray process goes away. A process that is already gone, or exits
/// while it is being closed, is not an error: only one that is still running
/// after every attempt is.
pub fn stop_installed_app(executable: &Path) -> io::Result<()> {
    use std::{
        ffi::c_void,
        os::windows::ffi::OsStrExt,
        time::{Duration, Instant},
    };
    #[repr(C)]
    struct ProcessEntry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        exe: [u16; 260],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snapshot: isize, entry: *mut ProcessEntry) -> i32;
        fn Process32NextW(snapshot: isize, entry: *mut ProcessEntry) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            process: *mut c_void,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
        fn WaitForSingleObject(handle: *mut c_void, millis: u32) -> u32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const SNAPPROCESS: u32 = 0x2;
    const TERMINATE: u32 = 0x1;
    const QUERY_LIMITED: u32 = 0x1000;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_TIMEOUT: u32 = 0x102;

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    fn lower(text: &[u16]) -> String {
        String::from_utf16_lossy(text).to_lowercase()
    }
    let wanted_path = lower(&executable.as_os_str().encode_wide().collect::<Vec<_>>());
    let wanted_name = executable
        .file_name()
        .ok_or_else(|| io::Error::other("invalid app path"))?
        .to_string_lossy()
        .to_lowercase();
    let me = std::process::id();

    // PIDs of processes whose executable name matches.
    let candidates = || -> io::Result<Vec<u32>> {
        let snapshot = unsafe { CreateToolhelp32Snapshot(SNAPPROCESS, 0) };
        if snapshot == -1 {
            return Err(io::Error::last_os_error());
        }
        let snapshot = Handle(snapshot as *mut c_void);
        let mut entry: ProcessEntry = unsafe { std::mem::zeroed() };
        entry.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut pids = Vec::new();
        let mut more = unsafe { Process32FirstW(snapshot.0 as isize, &mut entry) } != 0;
        while more {
            let len = entry
                .exe
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.exe.len());
            if entry.pid != me && lower(&entry.exe[..len]) == wanted_name {
                pids.push(entry.pid);
            }
            more = unsafe { Process32NextW(snapshot.0 as isize, &mut entry) } != 0;
        }
        Ok(pids)
    };
    // Opens `pid` if it is still running `executable`.
    let open = |pid: u32| -> io::Result<Option<Handle>> {
        let raw = unsafe { OpenProcess(TERMINATE | QUERY_LIMITED | SYNCHRONIZE, 0, pid) };
        if raw.is_null() {
            let error = io::Error::last_os_error();
            // ERROR_INVALID_PARAMETER: the process has already exited.
            return if error.raw_os_error() == Some(87) {
                Ok(None)
            } else {
                Err(error)
            };
        }
        let process = Handle(raw);
        let mut buffer = [0_u16; 1024];
        let mut size = buffer.len() as u32;
        if unsafe { QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &mut size) } == 0
        {
            // A process that is exiting may no longer report its image.
            return if unsafe { WaitForSingleObject(process.0, 0) } == WAIT_TIMEOUT {
                Err(io::Error::last_os_error())
            } else {
                Ok(None)
            };
        }
        Ok((lower(&buffer[..size as usize]) == wanted_path).then_some(process))
    };

    let mut last_error = None;
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
        let mut error = None;
        let mut running = Vec::new();
        for pid in candidates()? {
            match open(pid) {
                Ok(Some(process)) => running.push((pid, process)),
                Ok(None) => {}
                Err(e) => error = Some(format!("process {pid}: {e}")),
            }
        }
        if running.is_empty() && error.is_none() {
            return Ok(());
        }
        for (_, process) in &running {
            // Fails harmlessly when the process is already exiting.
            unsafe { TerminateProcess(process.0, 1) };
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        for (pid, process) in &running {
            let wait = deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as u32;
            if unsafe { WaitForSingleObject(process.0, wait) } == WAIT_TIMEOUT {
                error = Some(format!("process {pid} did not exit"));
            }
        }
        last_error = error;
    }
    Err(io::Error::other(format!(
        "Could not stop the installed Hush process ({})",
        last_error.unwrap_or_else(|| "it kept starting again".into())
    )))
}

/// The service every Windows audio service depends on.
const ENDPOINT_BUILDER: &str = "AudioEndpointBuilder";
const WINDOWS_AUDIO: &str = "Audiosrv";

/// Services that `audio_services(false)` stopped in this process, in stop
/// order. Kept even when a later stop fails, so the restart that follows
/// brings back everything that was stopped.
static STOPPED_SERVICES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Stop order: every running dependent of AudioEndpointBuilder as Windows
/// reports them (dependents of dependents first), then the endpoint builder.
fn stop_order(running_dependents: Vec<String>) -> Vec<String> {
    let mut order: Vec<String> = running_dependents
        .into_iter()
        .filter(|name| !name.eq_ignore_ascii_case(ENDPOINT_BUILDER))
        .collect();
    order.push(ENDPOINT_BUILDER.into());
    order
}

/// Start order: the endpoint builder and Windows Audio first (always), then
/// the other services that were stopped, in reverse stop order.
fn start_order(stopped: &[String]) -> Vec<String> {
    let mut order = vec![ENDPOINT_BUILDER.to_string(), WINDOWS_AUDIO.to_string()];
    for name in stopped.iter().rev() {
        if !order.iter().any(|known| known.eq_ignore_ascii_case(name)) {
            order.push(name.clone());
        }
    }
    order
}

/// Stops (`false`) or starts (`true`) Windows Audio and AudioEndpointBuilder.
/// Stopping first stops every running service that depends on the endpoint
/// builder (Windows refuses otherwise, error 1051), like `net stop /y`.
/// Starting brings those services back. Each call waits at most twice
/// `AUDIO_SERVICE_WAIT` in total.
pub fn audio_services(start: bool) -> io::Result<()> {
    use std::{
        os::windows::ffi::OsStrExt,
        thread,
        time::{Duration, Instant},
    };
    #[repr(C)]
    #[derive(Default)]
    struct Status {
        kind: u32,
        state: u32,
        controls: u32,
        exit: u32,
        service_exit: u32,
        checkpoint: u32,
        wait_hint: u32,
    }
    #[repr(C)]
    struct EnumStatus {
        name: *const u16,
        display_name: *const u16,
        status: Status,
    }
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenSCManagerW(machine: *const u16, database: *const u16, rights: u32) -> isize;
        fn OpenServiceW(manager: isize, name: *const u16, rights: u32) -> isize;
        fn QueryServiceStatus(service: isize, status: *mut Status) -> i32;
        fn ControlService(service: isize, command: u32, status: *mut Status) -> i32;
        fn StartServiceW(service: isize, argc: u32, argv: *const *const u16) -> i32;
        fn EnumDependentServicesW(
            service: isize,
            state: u32,
            services: *mut EnumStatus,
            size: u32,
            needed: *mut u32,
            returned: *mut u32,
        ) -> i32;
        fn CloseServiceHandle(handle: isize) -> i32;
    }
    struct Service(isize);
    impl Drop for Service {
        fn drop(&mut self) {
            unsafe { CloseServiceHandle(self.0) };
        }
    }
    fn handle(raw: isize) -> io::Result<Service> {
        if raw == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Service(raw))
        }
    }
    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(Some(0))
            .collect()
    }
    fn from_wide(text: *const u16) -> String {
        let mut len = 0;
        // SAFETY: the SCM returns NUL-terminated names inside the buffer.
        while unsafe { *text.add(len) } != 0 {
            len += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) })
    }
    const QUERY_STATUS: u32 = 0x0004;
    const ENUMERATE_DEPENDENTS: u32 = 0x0008;
    const SERVICE_START: u32 = 0x0010;
    const SERVICE_STOP: u32 = 0x0020;
    const ACTIVE: u32 = 0x0001;
    const STOPPED: u32 = 1;
    const START_PENDING: u32 = 2;
    const STOP_PENDING: u32 = 3;
    const RUNNING: u32 = 4;
    const MORE_DATA: i32 = 234;
    const ALREADY_RUNNING: i32 = 1056;
    const NOT_ACTIVE: i32 = 1062;

    let manager = handle(unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), 1) })?;
    let open = |name: &str, rights: u32| {
        let name = wide(name);
        handle(unsafe { OpenServiceW(manager.0, name.as_ptr(), rights) })
    };
    // Sends the start or stop request and waits for the final state.
    let change = |name: &str, service: &Service, deadline: Instant| -> io::Result<()> {
        let wanted = if start { RUNNING } else { STOPPED };
        let mut status = Status::default();
        let mut requested = false;
        loop {
            if unsafe { QueryServiceStatus(service.0, &mut status) } == 0 {
                return Err(io::Error::last_os_error());
            }
            if status.state == wanted {
                return Ok(());
            }
            if !requested && !matches!(status.state, START_PENDING | STOP_PENDING) {
                let ok = if start {
                    unsafe { StartServiceW(service.0, 0, std::ptr::null()) }
                } else {
                    unsafe { ControlService(service.0, 1, &mut status) }
                };
                if ok == 0 {
                    let error = io::Error::last_os_error();
                    if !matches!(
                        (start, error.raw_os_error()),
                        (true, Some(ALREADY_RUNNING)) | (false, Some(NOT_ACTIVE))
                    ) {
                        return Err(io::Error::other(format!("{name}: {error}")));
                    }
                }
                requested = true;
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("{name} did not reach the requested state"),
                ));
            }
            thread::sleep(Duration::from_millis(100));
        }
    };
    let deadline = Instant::now() + 2 * AUDIO_SERVICE_WAIT;
    let mut stopped = STOPPED_SERVICES.lock().unwrap_or_else(|e| e.into_inner());

    if !start {
        let builder = open(ENDPOINT_BUILDER, QUERY_STATUS | ENUMERATE_DEPENDENTS)?;
        let mut needed = 0u32;
        let mut count = 0u32;
        let mut buffer: Vec<u64> = Vec::new();
        loop {
            let size = (buffer.len() * 8) as u32;
            let ok = unsafe {
                EnumDependentServicesW(
                    builder.0,
                    ACTIVE,
                    buffer.as_mut_ptr().cast(),
                    size,
                    &mut needed,
                    &mut count,
                )
            };
            if ok != 0 {
                break;
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(MORE_DATA) || needed as usize <= buffer.len() * 8 {
                return Err(io::Error::other(format!(
                    "listing services that use {ENDPOINT_BUILDER}: {error}"
                )));
            }
            buffer = vec![0; (needed as usize).div_ceil(8)];
        }
        let entries: &[EnumStatus] = if count == 0 {
            &[]
        } else {
            // SAFETY: the SCM wrote `count` entries at the start of `buffer`.
            unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast(), count as usize) }
        };
        let dependents = entries.iter().map(|e| from_wide(e.name)).collect();
        drop(builder);
        for name in stop_order(dependents) {
            let service = open(&name, QUERY_STATUS | SERVICE_STOP)
                .map_err(|error| io::Error::other(format!("{name}: {error}")))?;
            // Recorded before waiting, so a failed stop is still restarted.
            if !stopped
                .iter()
                .any(|known| known.eq_ignore_ascii_case(&name))
            {
                stopped.push(name.clone());
            }
            change(&name, &service, deadline)?;
        }
        return Ok(());
    }

    let others = std::mem::take(&mut *stopped);
    drop(stopped);
    for name in start_order(&others) {
        let required =
            name.eq_ignore_ascii_case(ENDPOINT_BUILDER) || name.eq_ignore_ascii_case(WINDOWS_AUDIO);
        let service = match open(&name, QUERY_STATUS | SERVICE_START) {
            Ok(service) => service,
            Err(error) if required => return Err(io::Error::other(format!("{name}: {error}"))),
            Err(_) => continue,
        };
        if required {
            change(&name, &service, deadline)?;
        } else {
            // Other audio services (MIDI, vendor services) are asked to start
            // but not waited on: many are trigger-started and stop again
            // when idle, and audio works without them.
            let _ = unsafe { StartServiceW(service.0, 0, std::ptr::null()) };
        }
    }
    Ok(())
}

/// Finish writing a payload before replacing the previous installed file.
pub fn replace_file(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let written = write(&mut file).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{lock_file, start_order, stop_installed_app, stop_order};
    use std::time::Duration;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn dependents_stop_before_the_endpoint_builder() {
        // Windows lists dependents of dependents first (stop order).
        let order = stop_order(names(&["RtkAudioUniversalService", "Audiosrv", "midisrv"]));
        assert_eq!(
            order,
            names(&[
                "RtkAudioUniversalService",
                "Audiosrv",
                "midisrv",
                "AudioEndpointBuilder"
            ])
        );
        assert_eq!(stop_order(Vec::new()), names(&["AudioEndpointBuilder"]));
    }

    #[test]
    fn audio_starts_first_then_stopped_dependents_come_back() {
        let stopped = names(&[
            "RtkAudioUniversalService",
            "Audiosrv",
            "midisrv",
            "AudioEndpointBuilder",
        ]);
        assert_eq!(
            start_order(&stopped),
            names(&[
                "AudioEndpointBuilder",
                "Audiosrv",
                "midisrv",
                "RtkAudioUniversalService"
            ])
        );
        // A start without a recorded stop still starts Windows Audio.
        assert_eq!(
            start_order(&[]),
            names(&["AudioEndpointBuilder", "Audiosrv"])
        );
    }

    #[test]
    fn setup_lock_waits_for_the_current_holder() {
        let path = std::env::temp_dir().join(format!("hush-setup-lock-{}", std::process::id()));
        let holder = lock_file(&path, Duration::ZERO).unwrap();
        // A second run gives up when it may not wait...
        assert!(lock_file(&path, Duration::from_millis(50)).is_err());
        // ...and gets the lock once the holder finishes.
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(holder);
        });
        assert!(lock_file(&path, Duration::from_secs(5)).is_ok());
        release.join().unwrap();
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn held_setup_lock_can_be_removed_by_its_holder() {
        let path = std::env::temp_dir().join(format!("hush-setup-unlock-{}", std::process::id()));
        let holder = lock_file(&path, Duration::ZERO).unwrap();
        std::fs::remove_file(&path).unwrap();
        drop(holder);
        assert!(!path.exists());
    }

    #[test]
    fn stopping_the_app_closes_every_copy_and_tolerates_exited_ones() {
        let dir = std::env::temp_dir().join(format!("hush-stop-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("hush-stop-test.exe");
        let system = std::env::var_os("SystemRoot").unwrap();
        std::fs::copy(
            std::path::Path::new(&system).join(r"System32\ping.exe"),
            &exe,
        )
        .unwrap();
        let spawn = || {
            std::process::Command::new(&exe)
                .args(["-n", "60", "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        // Nothing running is fine.
        stop_installed_app(&exe).unwrap();
        let mut first = spawn();
        let mut second = spawn();
        // One copy exits on its own while the other is still running.
        second.kill().unwrap();
        stop_installed_app(&exe).unwrap();
        assert!(first.try_wait().unwrap().is_some());
        let _ = second.wait();
        // The executable is no longer in use.
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
