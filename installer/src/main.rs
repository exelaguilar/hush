//! Hush installer: a small wizard that installs the app to
//! Program Files, attaches Clean Mic to the chosen microphone, adds a Start
//! menu shortcut and an "Installed apps" entry, and optionally starts
//! Hush with Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
#[path = "../../src/machine_state.rs"]
#[allow(dead_code)]
mod machine_state;

#[cfg(windows)]
#[path = "../../src/device_registry.rs"]
mod device_registry;

#[cfg(windows)]
#[path = "../../src/virtual_output.rs"]
mod virtual_output;

/// The embedded payload: each file is brotli-compressed by build.rs behind
/// an 8-byte little-endian header that holds the original length.
#[cfg_attr(not(windows), allow(dead_code))]
mod payload {
    pub struct Blob(pub &'static [u8]);

    impl Blob {
        /// Original (uncompressed) size in bytes.
        pub fn len(&self) -> usize {
            decode_header(self.0).map_or(0, |(len, _)| len)
        }

        /// Decompresses the file, checking the result against the stored length.
        pub fn unpack(&self) -> Result<Vec<u8>, String> {
            unpack(self.0)
        }
    }

    fn decode_header(blob: &[u8]) -> Option<(usize, &[u8])> {
        let (head, body) = blob.split_first_chunk::<8>()?;
        Some((usize::try_from(u64::from_le_bytes(*head)).ok()?, body))
    }

    pub fn unpack(blob: &[u8]) -> Result<Vec<u8>, String> {
        use std::io::Read;
        let (len, body) = decode_header(blob).ok_or("installer payload is corrupt")?;
        if len > 128 * 1024 * 1024 {
            return Err("installer payload is too large".into());
        }
        let mut out = Vec::new();
        out.try_reserve_exact(len)
            .map_err(|error| error.to_string())?;
        brotli_decompressor::Decompressor::new(body, 4096)
            .take(len as u64 + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("installer payload is corrupt: {e}"))?;
        if out.len() != len {
            return Err(format!(
                "installer payload is corrupt (expected {len} bytes, got {})",
                out.len()
            ));
        }
        Ok(out)
    }

    #[cfg(test)]
    mod tests {
        use std::io::Write;

        fn pack(data: &[u8]) -> Vec<u8> {
            let mut out = (data.len() as u64).to_le_bytes().to_vec();
            {
                let mut w = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
                w.write_all(data).unwrap();
            }
            out
        }

        #[test]
        fn round_trips() {
            let data: Vec<u8> = (0..100_000u32)
                .map(|i| (i.wrapping_mul(i) >> 5) as u8)
                .collect();
            let packed = pack(&data);
            assert!(packed.len() < data.len());
            assert_eq!(super::unpack(&packed).unwrap(), data);
            assert_eq!(super::unpack(&pack(b"")).unwrap(), b"");
        }

        #[test]
        fn rejects_wrong_length_and_truncation() {
            let mut packed = pack(b"hello hello hello hello");
            packed[0] ^= 1;
            assert!(super::unpack(&packed).is_err());
            let packed = pack(&vec![7u8; 50_000]);
            assert!(super::unpack(&packed[..packed.len() / 2]).is_err());
            assert!(super::unpack(&[1, 2, 3]).is_err());
        }

        #[test]
        fn embedded_payload_matches_fresh_binaries() {
            let dir = std::path::Path::new(env!("HUSH_PAYLOAD_DIR"));
            for (name, bytes) in [
                ("hush.exe", super::super::PAYLOAD_APP),
                ("hush-setup.exe", super::super::PAYLOAD_SETUP),
                ("hush_apo.dll", super::super::PAYLOAD_APO),
            ] {
                let actual = super::unpack(bytes).unwrap();
                let expected = std::fs::read(dir.join(name)).unwrap();
                assert!(
                    actual == expected,
                    "embedded {name} differs from the fresh build"
                );
            }
        }
    }
}

const PAYLOAD_APP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hush.exe.br"));
const PAYLOAD_SETUP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hush-setup.exe.br"));
const PAYLOAD_APO: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hush_apo.dll.br"));

/// `--silent` (or `/S`): install without any window. Returns the process
/// exit code. Windows only.
#[cfg(windows)]
fn silent_requested() -> bool {
    std::env::args_os()
        .skip(1)
        .any(|a| a.eq_ignore_ascii_case("--silent") || a.eq_ignore_ascii_case("/S"))
}

#[cfg(windows)]
#[path = "../../src/icon_art.rs"]
mod icon_art;
#[cfg(windows)]
#[path = "../../src/theme.rs"]
#[allow(dead_code)]
mod theme;

#[cfg(windows)]
fn main() -> eframe::Result {
    if silent_requested() {
        std::process::exit(install::run_silent());
    }
    let icon = eframe::egui::IconData {
        rgba: icon_art::render_icon(64),
        width: 64,
        height: 64,
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Hush Setup")
            .with_inner_size([600.0, 510.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Hush Setup",
        options,
        Box::new(|cc| Ok(Box::new(wizard::Wizard::new(&cc.egui_ctx)))),
    )
}

#[cfg(windows)]
#[path = "../../src/windows_setup_paths.rs"]
mod windows_setup_paths;

#[cfg(windows)]
mod install {
    //! The actual installation steps (run on a worker thread).
    use crate::windows_setup_paths::{program_files, replace_file, system_tool};
    use std::{
        fs,
        io::Write,
        os::windows::process::CommandExt,
        path::{Path, PathBuf},
        process::Command,
        sync::{Arc, Mutex},
    };
    use winreg::{
        enums::{HKEY_LOCAL_MACHINE, KEY_READ},
        RegKey,
    };

    const NO_WINDOW: u32 = 0x0800_0000;
    use crate::payload::Blob;
    const APP_EXE: Blob = Blob(crate::PAYLOAD_APP);
    const SETUP_EXE: Blob = Blob(crate::PAYLOAD_SETUP);
    const APO_DLL: Blob = Blob(crate::PAYLOAD_APO);
    pub const VERSION: &str = env!("CARGO_PKG_VERSION");
    /// Project page shown in Settings > Apps (empty until the repository
    /// URL in Cargo.toml is set).
    const HOMEPAGE: &str = env!("CARGO_PKG_REPOSITORY");
    const LICENSE: &str = include_str!("../../LICENSE");
    const NOTICES: &str = include_str!("../../THIRD-PARTY-NOTICES.txt");
    const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Hush";

    pub struct Options {
        pub microphone: Option<String>,
        pub desk_mic: Option<bool>,
        pub start_with_windows: bool,
    }

    pub struct Microphone {
        pub id: String,
        pub name: String,
    }

    pub type Log = Arc<Mutex<Vec<String>>>;
    /// `Ok(Some(warning))`: installed with a microphone setup warning.
    pub type Outcome = Result<Option<String>, String>;

    fn log(log: &Log, line: impl Into<String>) {
        log.lock().unwrap().push(line.into());
    }

    fn program_dir() -> std::io::Result<PathBuf> {
        Ok(program_files()?.join("Hush"))
    }

    fn data_dir() -> std::io::Result<PathBuf> {
        crate::windows_setup_paths::program_data()
    }

    pub fn has_saved_mic_settings() -> bool {
        let Ok(data) = data_dir() else {
            return false;
        };
        data.join(r"Hush\mic.conf").is_file()
            || (program_files()
                .is_ok_and(|root| root.join(r"SteelMixer\steelmixer-setup.exe").is_file())
                && data.join(r"SteelMixer\mic.conf").is_file())
    }

    pub fn start_with_windows_default() -> bool {
        crate::machine_state::read("StartOnFirstLaunch").is_ok_and(|choice| choice == "1")
    }

    /// Active physical microphones by friendly name (virtual devices from
    /// other products are left out). The microphone Hush is already
    /// attached to, if any, comes first.
    pub fn microphones() -> Vec<Microphone> {
        const MMDEVICES: &str =
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture";
        let Ok(root) =
            RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(MMDEVICES, KEY_READ)
        else {
            return Vec::new();
        };
        let attached =
            crate::machine_state::read(crate::machine_state::INSTALL_RECORD).unwrap_or_default();
        let mut mics: Vec<(bool, Microphone)> = Vec::new();
        for id in root.enum_keys().flatten() {
            let Ok(key) = root.open_subkey_with_flags(&id, KEY_READ) else {
                continue;
            };
            if key.get_value::<u32, _>("DeviceState").unwrap_or(0) != 1 {
                continue;
            }
            let Ok(props) = key.open_subkey_with_flags("Properties", KEY_READ) else {
                continue;
            };
            let Some(name) = crate::device_registry::label(&props) else {
                continue;
            };
            if crate::virtual_output::is_third_party_virtual_endpoint(&name)
                || crate::virtual_output::is_hush_virtual_input(&name)
                || crate::virtual_output::is_hush_virtual_output(&name)
            {
                continue;
            }
            mics.push((
                attached
                    .lines()
                    .any(|line| line.split('\t').nth(1) == Some(&id))
                    || matches!(
                        crate::device_registry::effect(&key),
                        crate::device_registry::Effect::Ready
                            | crate::device_registry::Effect::MissingModes
                            | crate::device_registry::Effect::Conflict
                    ),
                Microphone { id, name },
            ));
        }
        mics.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.name.cmp(&b.1.name)));
        mics.into_iter().map(|(_, mic)| mic).collect()
    }

    fn run_logged(log_to: &Log, command: &mut Command) -> Result<(), String> {
        let output = command
            .creation_flags(NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&output.stdout).to_string()
            + &String::from_utf8_lossy(&output.stderr);
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            log(log_to, format!("  {}", line.trim()));
        }
        if output.status.success() {
            Ok(())
        } else {
            Err(text
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("failed")
                .to_string())
        }
    }

    fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        replace_file(path, |file| file.write_all(bytes))
    }

    fn replace_program_files(dir: &Path, files: &[(&str, &[u8])]) -> Result<(), String> {
        let backups = files
            .iter()
            .map(|(name, _)| match fs::read(dir.join(name)) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(format!("backing up {name}: {error}")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (index, (name, bytes)) in files.iter().enumerate() {
            if let Err(error) = write_file(&dir.join(name), bytes) {
                let mut error = format!("replacing {name}: {error}");
                for ((previous, _), backup) in files[..index].iter().zip(&backups).rev() {
                    let path = dir.join(previous);
                    let restore = match backup {
                        Some(bytes) => write_file(&path, bytes),
                        None => fs::remove_file(&path),
                    };
                    if let Err(restore) = restore {
                        error.push_str(&format!(". Could not restore {previous}: {restore}"));
                    }
                }
                return Err(error);
            }
        }
        Ok(())
    }

    fn audio(log_to: &Log, start: bool) -> Result<(), String> {
        log(
            log_to,
            if start {
                "Starting Windows Audio"
            } else {
                "Stopping Windows Audio"
            },
        );
        crate::windows_setup_paths::audio_services(start).map_err(|error| error.to_string())
    }

    /// Hush was previously called SteelMixer. If that version is installed,
    /// keep the user's settings and remove it cleanly so there are not two
    /// copies. (Old names are spelled out here on purpose.)
    fn migrate_from_steelmixer(log_to: &Log) {
        let Ok(root) = program_files() else { return };
        let old_dir = root.join("SteelMixer");
        let old_setup = old_dir.join("steelmixer-setup.exe");
        if !old_setup.exists() {
            return;
        }
        log(
            log_to,
            "Found SteelMixer (the previous name of Hush): moving your settings",
        );
        let copy_if_missing = |from: PathBuf, to: PathBuf| -> std::io::Result<()> {
            use std::{
                io::Read,
                os::windows::fs::{MetadataExt, OpenOptionsExt},
            };
            let Some(from_dir) = from.parent() else {
                return Ok(());
            };
            let Some(to_dir) = to.parent() else {
                return Ok(());
            };
            let _from = crate::windows_setup_paths::pin_directory(from_dir)?;
            fs::create_dir_all(to_dir)?;
            let _to = crate::windows_setup_paths::pin_directory(to_dir)?;
            crate::windows_setup_paths::ensure_protected(to_dir, false)?;
            let file = fs::OpenOptions::new()
                .read(true)
                .custom_flags(0x0020_0000)
                .open(from)?;
            let metadata = file.metadata()?;
            if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
                return Err(std::io::Error::other("Legacy tuning is not a regular file"));
            }
            let mut text = String::new();
            file.take(65_537).read_to_string(&mut text)?;
            if text.len() > 65_536 {
                return Err(std::io::Error::other("Legacy tuning is too large"));
            }
            match fs::OpenOptions::new().create_new(true).write(true).open(to) {
                Ok(mut file) => file.write_all(text.as_bytes()),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                Err(error) => Err(error),
            }
        };
        let Ok(data) = data_dir() else {
            return;
        };
        if crate::windows_setup_paths::ensure_plain_dir(&old_dir).is_err()
            || crate::windows_setup_paths::ensure_protected(&old_dir, true).is_err()
            || crate::windows_setup_paths::ensure_protected(&old_setup, true).is_err()
        {
            return;
        }
        for name in ["SteelMixer", "Hush"] {
            let candidate = data.join(name);
            if candidate.exists()
                && (crate::windows_setup_paths::ensure_plain_dir(&candidate).is_err()
                    || crate::windows_setup_paths::ensure_protected(&candidate, false).is_err())
            {
                return;
            }
        }
        let legacy_tuning = data.join(r"SteelMixer\mic.conf");
        if legacy_tuning.exists() {
            if let Err(error) = copy_if_missing(legacy_tuning, data.join(r"Hush\mic.conf")) {
                log(
                    log_to,
                    format!("Could not migrate SteelMixer tuning: {error}"),
                );
                return;
            }
        }
        log(log_to, "Removing SteelMixer");
        // The old app holds files in its folder open; close it first.
        if let Err(error) =
            crate::windows_setup_paths::stop_installed_app(&old_dir.join("steelmixer.exe"))
        {
            log(
                log_to,
                format!("Could not close the installed SteelMixer: {error}"),
            );
            return;
        }
        if run_logged(
            log_to,
            Command::new(&old_setup).args(["uninstall-app", "--quiet"]),
        )
        .is_err()
        {
            log(
                log_to,
                "SteelMixer could not be removed. Its installation was left in place.",
            );
        }
    }

    /// Installs Hush. `Ok(Some(warning))` means Hush itself is installed
    /// and removable, but part of microphone setup could not finish.
    pub fn run(options: Options, log_to: Log) -> Outcome {
        let outcome = install(options, &log_to);
        match &outcome {
            Ok(None) => {}
            Ok(Some(warning)) => log(&log_to, format!("WARNING: {warning}")),
            Err(error) => log(&log_to, format!("FAILED: {error}")),
        }
        if let Err(error) = save_log(&log_to) {
            log(&log_to, format!("Could not save the install log: {error}"));
        }
        outcome
    }

    fn save_log(log_to: &Log) -> std::io::Result<()> {
        let dir = program_dir()?;
        crate::windows_setup_paths::ensure_protected(&dir, true)?;
        let text = log_to.lock().unwrap().join("\r\n");
        write_file(&dir.join("install.log"), text.as_bytes())
    }

    fn install(options: Options, log_to: &Log) -> Outcome {
        let dir = program_dir().map_err(|e| e.to_string())?;
        // Decompress everything first so a damaged installer fails before
        // anything on this PC is touched.
        let app_exe = APP_EXE.unpack()?;
        let setup_exe = SETUP_EXE.unpack()?;
        let apo_dll = APO_DLL.unpack()?;
        let guard = crate::windows_setup_paths::setup_lock()
            .map_err(|e| format!("Another Hush setup or repair is running: {e}"))?;
        log(log_to, "Closing Hush if it is running");
        if dir.exists() {
            crate::windows_setup_paths::ensure_plain_dir(&dir).map_err(|e| e.to_string())?;
            crate::windows_setup_paths::ensure_protected(&dir, true).map_err(|e| e.to_string())?;
            crate::windows_setup_paths::stop_installed_app(&dir.join("hush.exe"))
                .map_err(|e| e.to_string())?;
        }

        migrate_from_steelmixer(log_to);

        log(log_to, format!("Copying files to {}", dir.display()));
        fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
        crate::windows_setup_paths::ensure_plain_dir(&dir).map_err(|e| e.to_string())?;
        crate::windows_setup_paths::ensure_protected(&dir, true).map_err(|e| e.to_string())?;
        replace_program_files(
            &dir,
            &[
                ("hush.exe", &app_exe),
                ("hush-setup.exe", &setup_exe),
                ("LICENSE.txt", LICENSE.as_bytes()),
                ("THIRD-PARTY-NOTICES.txt", NOTICES.as_bytes()),
            ],
        )?;
        log(log_to, "Registering in Installed apps");
        register_uninstall(&dir)?;

        drop(guard);
        // The plugin DLL may be loaded by Windows audio (upgrade): stage it
        // and let the setup tool swap it in while audio is stopped.
        let attached = match &options.microphone {
            Some(mic) => {
                // Setup executes these files elevated. Keep them under Program
                // Files and refuse to reuse a directory left by another run.
                let staging = dir.join(format!(".setup-{}", std::process::id()));
                fs::create_dir(&staging).map_err(|e| format!("Creating setup staging: {e}"))?;
                let result = (|| {
                    write_file(&staging.join("hush-setup.exe"), &setup_exe)
                        .map_err(|e| e.to_string())?;
                    write_file(&staging.join("hush_apo.dll"), &apo_dll)
                        .map_err(|e| e.to_string())?;
                    let mut setup = Command::new(staging.join("hush-setup.exe"));
                    setup.args(["install", "--mic", mic, "--replace-mic"]);
                    if let Some(desk) = options.desk_mic {
                        setup.args(["--desk-mic", if desk { "on" } else { "off" }]);
                    }
                    run_logged(log_to, &mut setup)
                })();
                let _ = fs::remove_dir_all(&staging);
                result.map_err(|e| format!("Noise removal setup could not finish: {e}"))
            }
            None => Ok(()),
        };
        // Without a successful attach the DLL is not in place yet; the app's
        // Clean Mic switch installs it from the program folder later.
        if attached.is_err() || options.microphone.is_none() {
            let _guard = crate::windows_setup_paths::setup_lock()
                .map_err(|e| format!("Another Hush setup or repair is running: {e}"))?;
            let target = dir.join("hush_apo.dll");
            if write_file(&target, &apo_dll).is_err() {
                let written = audio(log_to, false).and_then(|()| {
                    write_file(&target, &apo_dll).map_err(|e| format!("hush_apo.dll: {e}"))
                });
                let restarted = audio(log_to, true);
                match (written, restarted) {
                    (Err(write), Err(restart)) => {
                        return Err(format!("{write}. Windows Audio restart: {restart}"))
                    }
                    (Err(error), _) | (_, Err(error)) => return Err(error),
                    _ => {}
                }
            }
        }
        let mut warning = attached.err();

        // Automatic repairs (after a replug) run through two scheduled
        // tasks. Only the installed hush-setup.exe may create them, so this
        // runs after the staging copy is gone. Without them Hush still
        // works and asks for permission to repair.
        log(log_to, "Creating the repair tasks");
        if let Err(error) = run_logged(
            log_to,
            Command::new(dir.join("hush-setup.exe")).arg("create-repair-tasks"),
        ) {
            let task_warning = format!(
                "Could not create the automatic repair tasks ({error}). Fix now may ask for administrator permission."
            );
            warning = Some(match warning {
                Some(previous) => format!("{previous}\n{task_warning}"),
                None => task_warning,
            });
        }

        log(log_to, "Adding Start menu shortcut");
        let shortcut = data_dir()
            .map_err(|e| e.to_string())?
            .join(r"Microsoft\Windows\Start Menu\Programs\Hush.lnk");
        create_shortcut(&shortcut, &dir).map_err(|e| format!("creating shortcut: {e}"))?;

        crate::machine_state::write(
            "StartOnFirstLaunch",
            if options.start_with_windows { "1" } else { "0" },
        )
        .map_err(|error| format!("saving the startup preference: {error}"))?;
        log(log_to, "Done");
        Ok(warning)
    }

    /// Unattended install for `--silent` / `/S` (winget, scripts): no window,
    /// the microphone Hush is already attached to (else the first physical
    /// one, if any), the same defaults the wizard offers, and the app is not
    /// launched. Needs elevation (the manifest asks for it). Returns the
    /// process exit code: 0 for success, 1 when setup fails or is incomplete.
    /// A log is written to
    /// `%ProgramFiles%\Hush\install.log` when the program folder is available.
    pub fn run_silent() -> i32 {
        let options = Options {
            microphone: microphones().into_iter().next().map(|mic| mic.id),
            desk_mic: (!has_saved_mic_settings()).then_some(true),
            start_with_windows: start_with_windows_default(),
        };
        let log_to = Arc::new(Mutex::new(Vec::new()));
        match run(options, log_to) {
            Ok(None) => 0,
            Ok(Some(_)) | Err(_) => 1,
        }
    }

    fn create_shortcut(shortcut: &Path, dir: &Path) -> windows::core::Result<()> {
        use windows::{
            core::{w, Interface, HSTRING},
            Win32::{
                System::Com::{
                    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
                    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
                },
                UI::Shell::{IShellLinkW, ShellLink},
            },
        };
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        let result = (|| unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let executable = HSTRING::from(dir.join("hush.exe").as_os_str());
            link.SetPath(&executable)?;
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
            link.SetIconLocation(&executable, 0)?;
            link.SetDescription(w!("Hush"))?;
            link.cast::<IPersistFile>()?
                .Save(&HSTRING::from(shortcut.as_os_str()), true)
        })();
        unsafe { CoUninitialize() };
        result
    }

    #[cfg(test)]
    #[test]
    fn writes_a_shell_link_to_a_temporary_file() {
        let dir = std::env::temp_dir().join(format!("hush-installer-link-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let target = dir.join("hush.exe");
        fs::write(&target, []).unwrap();
        let shortcut = dir.join("Hush.lnk");
        let created = create_shortcut(&shortcut, &dir);
        let bytes = fs::read(&shortcut);
        let _ = fs::remove_file(shortcut);
        fs::remove_file(target).unwrap();
        fs::remove_dir(dir).unwrap();
        created.unwrap();
        assert!(bytes.unwrap().starts_with(&[0x4c, 0, 0, 0, 1, 0x14, 2, 0]));
    }

    fn register_uninstall(dir: &Path) -> Result<(), String> {
        let (key, _) = RegKey::predef(HKEY_LOCAL_MACHINE)
            .create_subkey(UNINSTALL_KEY)
            .map_err(|e| e.to_string())?;
        let setup = dir.join("hush-setup.exe");
        let size_kb = ((APP_EXE.len() + SETUP_EXE.len() + APO_DLL.len()) / 1024) as u32;
        let values: [(&str, String); 8] = [
            ("DisplayName", "Hush".into()),
            ("DisplayVersion", VERSION.into()),
            ("Publisher", "Exel".into()),
            ("DisplayIcon", dir.join("hush.exe").display().to_string()),
            ("InstallLocation", dir.display().to_string()),
            ("URLInfoAbout", HOMEPAGE.into()),
            (
                "UninstallString",
                format!("\"{}\" --uninstall", dir.join("hush.exe").display()),
            ),
            (
                "QuietUninstallString",
                format!("\"{}\" uninstall-app --quiet", setup.display()),
            ),
        ];
        for (name, value) in values {
            if value.is_empty() {
                continue;
            }
            key.set_value(name, &value).map_err(|e| e.to_string())?;
        }
        for (name, value) in [
            ("NoModify", 1_u32),
            ("NoRepair", 1),
            ("EstimatedSize", size_kb),
        ] {
            key.set_value(name, &value).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Starts the installed app as the signed-in user (not elevated), by
    /// asking Explorer to open it.
    pub fn launch_app() {
        if let (Ok(mut explorer), Ok(dir)) = (system_tool(r"..\explorer.exe"), program_dir()) {
            let _ = explorer.arg(dir.join("hush.exe")).spawn();
        }
    }
}

#[cfg(windows)]
mod wizard {
    use crate::{icon_art, install, theme};
    use eframe::egui::{self, RichText, TextureHandle};
    use std::sync::{mpsc, Arc, Mutex};

    #[derive(PartialEq, Clone, Copy)]
    enum Step {
        Welcome,
        Options,
        Installing,
        Done,
    }

    pub struct Wizard {
        step: Step,
        logo: TextureHandle,
        mics: Vec<install::Microphone>,
        mic_index: usize,
        attach: bool,
        desk_mic: Option<bool>,
        has_saved_mic_settings: bool,
        start_with_windows: bool,
        launch: bool,
        log: install::Log,
        job: Option<mpsc::Receiver<install::Outcome>>,
        result: Option<install::Outcome>,
    }

    impl Wizard {
        pub fn new(ctx: &egui::Context) -> Self {
            theme::install(ctx);
            let logo = ctx.load_texture(
                "logo",
                egui::ColorImage::from_rgba_unmultiplied([96, 96], &icon_art::render_icon(96)),
                egui::TextureOptions::LINEAR,
            );
            let mics = install::microphones();
            let has_saved_mic_settings = install::has_saved_mic_settings();
            Self {
                // Developer aid for screenshots: HUSH_SETUP_STEP=options.
                step: if std::env::var("HUSH_SETUP_STEP").as_deref() == Ok("options") {
                    Step::Options
                } else {
                    Step::Welcome
                },
                logo,
                attach: !mics.is_empty(),
                mics,
                mic_index: 0,
                desk_mic: (!has_saved_mic_settings).then_some(true),
                has_saved_mic_settings,
                start_with_windows: install::start_with_windows_default(),
                launch: true,
                log: Arc::new(Mutex::new(Vec::new())),
                job: None,
                result: None,
            }
        }

        fn start_install(&mut self, ctx: &egui::Context) {
            self.step = Step::Installing;
            let options = install::Options {
                microphone: if self.attach {
                    self.mics.get(self.mic_index).map(|mic| mic.id.clone())
                } else {
                    None
                },
                desk_mic: self.desk_mic,
                start_with_windows: self.start_with_windows,
            };
            let (sender, receiver) = mpsc::channel();
            let (log, ctx) = (self.log.clone(), ctx.clone());
            match std::thread::Builder::new().spawn(move || {
                let _ = sender.send(install::run(options, log));
                ctx.request_repaint();
            }) {
                Ok(_) => self.job = Some(receiver),
                Err(error) => {
                    self.result = Some(Err(format!("Could not start installation: {error}")));
                    self.step = Step::Done;
                }
            }
        }

        fn header(&self, ui: &mut egui::Ui, title: &str, subtitle: &str) {
            let p = theme::palette(ui);
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(44.0, 44.0)));
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).heading());
                    ui.label(RichText::new(subtitle).color(p.muted_foreground));
                });
            });
            ui.add_space(16.0);
        }

        fn footer(&mut self, ui: &mut egui::Ui) {
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| match self.step {
                            Step::Welcome => {
                                if theme::primary_button(ui, "Next").clicked() {
                                    self.step = Step::Options;
                                }
                                if theme::outline_button(ui, "Cancel").clicked() {
                                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                            Step::Options => {
                                if theme::primary_button(ui, "Install").clicked() {
                                    let ctx = ui.ctx().clone();
                                    self.start_install(&ctx);
                                }
                                if theme::outline_button(ui, "Back").clicked() {
                                    self.step = Step::Welcome;
                                }
                            }
                            Step::Installing => {
                                ui.spinner();
                            }
                            Step::Done => {
                                let ok = matches!(self.result, Some(Ok(_)));
                                if theme::primary_button(ui, "Finish").clicked() {
                                    if ok && self.launch {
                                        install::launch_app();
                                    }
                                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                        },
                    );
                });
            });
        }
    }

    impl eframe::App for Wizard {
        fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
            if let Some(job) = &self.job {
                let outcome = match job.try_recv() {
                    Ok(outcome) => outcome,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Err("The installer worker exited unexpectedly.".into())
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        if ctx.input(|input| input.viewport().close_requested()) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                        }
                        return;
                    }
                };
                self.result = Some(outcome);
                self.job = None;
                self.step = Step::Done;
            }
        }

        fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
            let p = theme::palette(ui);
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(p.background)
                        .inner_margin(egui::Margin::same(28)),
                )
                .show(ui, |ui| {
                    egui::Panel::bottom("footer")
                        .frame(
                            egui::Frame::new()
                                .fill(p.background)
                                .inner_margin(egui::Margin {
                                    left: 0,
                                    right: 0,
                                    top: 14,
                                    bottom: 0,
                                }),
                        )
                        .show(ui, |ui| self.footer(ui));
                    egui::CentralPanel::default()
                        .frame(egui::Frame::new().fill(p.background))
                        .show(ui, |ui| match self.step {
                            Step::Welcome => self.welcome(ui),
                            Step::Options => self.options(ui),
                            Step::Installing | Step::Done => self.progress(ui),
                        });
                });
            if self.step == Step::Installing {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    impl Wizard {
        fn welcome(&mut self, ui: &mut egui::Ui) {
            self.header(ui, "Install Hush", &format!("Version {}", install::VERSION));
            theme::card(ui, None, None, |ui| {
                ui.label(theme::semibold_text("A clean microphone in every app"));
                theme::hint(ui, "AI noise removal, a voice gate that closes your mic between words, and voice EQ, applied inside Windows' own audio engine.");
                ui.add_space(6.0);
                theme::hint(ui, "No virtual devices or drivers are installed. Discord, games and other apps keep using your microphone as usual.");
                ui.add_space(6.0);
                theme::hint(ui, "Setup briefly restarts Windows audio. You can remove Hush at any time from Settings > Apps.");
            });
        }

        fn options(&mut self, ui: &mut egui::Ui) {
            self.header(ui, "Options", "You can change all of these later in Hush.");
            theme::card(ui, None, None, |ui| {
                if self.mics.is_empty() {
                    theme::hint(ui, "No microphone found. You can turn on noise removal later from the Hush window.");
                    self.attach = false;
                } else {
                    theme::row(
                        ui,
                        "Clean up my microphone",
                        "Set up noise removal on the microphone below.",
                        |ui| {
                            theme::switch(ui, &mut self.attach, "Clean up my microphone");
                        },
                    );
                    ui.add_enabled_ui(self.attach, |ui| {
                        egui::ComboBox::from_id_salt("mic")
                            .width(ui.available_width())
                            .selected_text(&self.mics[self.mic_index].name)
                            .show_ui(ui, |ui| {
                                for (index, mic) in self.mics.iter().enumerate() {
                                    ui.selectable_value(&mut self.mic_index, index, &mic.name);
                                }
                            });
                        ui.add_space(6.0);
                        theme::row_sized(
                            ui,
                            "Mic position",
                            "Choose how far the mic sits from your mouth.",
                            theme::MIC_POSITION_WIDTH,
                            |ui| {
                                theme::mic_position(
                                    ui,
                                    &mut self.desk_mic,
                                    self.has_saved_mic_settings,
                                )
                            },
                        );
                    });
                }
                theme::separator(ui);
                theme::row(
                    ui,
                    "Start with Windows",
                    "Runs quietly in the system tray.",
                    |ui| {
                        theme::switch(ui, &mut self.start_with_windows, "Start with Windows");
                    },
                );
                theme::separator(ui);
                theme::row(ui, "Open Hush when done", "", |ui| {
                    theme::switch(ui, &mut self.launch, "Open Hush when done");
                });
            });
        }

        fn progress(&mut self, ui: &mut egui::Ui) {
            let result = &self.result;
            let (title, subtitle) = match result {
                None => (
                    "Installing…",
                    "This takes a few seconds. Windows audio restarts briefly.",
                ),
                Some(Ok(None)) => (
                    "Hush is installed",
                    "Find it in the Start menu and the system tray.",
                ),
                Some(Ok(Some(_))) => (
                    "Hush is installed with a setup warning",
                    "Review the details below, then check the microphone in Hush.",
                ),
                Some(Err(_)) => (
                    "Installation failed",
                    "Run Setup again, or remove Hush from Settings > Apps.",
                ),
            };
            self.header(ui, title, subtitle);
            let p = theme::palette(ui);
            theme::card(ui, None, None, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in self.log.lock().unwrap().iter() {
                            ui.label(RichText::new(line).small().color(p.muted_foreground));
                        }
                        if let Some(Err(error) | Ok(Some(error))) = result {
                            ui.label(RichText::new(error).color(p.destructive));
                        }
                    });
            });
            if matches!(result, Some(Ok(None))) {
                ui.add_space(10.0);
                theme::hint(ui, "In Discord and games, select your microphone directly. In Hush, open Mic Test to hear the difference.");
            }
        }
    }
}
