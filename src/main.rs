//! Hush: system-tray app with live controls for the clean-mic APO and
//! a built-in microphone test.
//!
//! One executable, two roles: `hush.exe` is the tray agent (always
//! running, no graphics) and `hush.exe --window` is the window, started by
//! the agent while it is open. See `ipc`.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod agent;
#[cfg(windows)]
mod app_names;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod dev;
#[cfg(windows)]
mod diagnostics;
#[cfg(windows)]
mod endpoints;
#[cfg(windows)]
mod health;
#[cfg(windows)]
mod icon_art;
#[cfg(windows)]
mod install_state;
#[cfg(windows)]
mod instance;
#[cfg(windows)]
mod ipc;
#[cfg(windows)]
mod level_watch;
#[cfg(windows)]
mod mic_test;
#[cfg(windows)]
mod mute;
#[cfg(windows)]
mod notify;
#[cfg(windows)]
mod prefs;
#[cfg(windows)]
mod settings_io;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod updates;

#[cfg(not(windows))]
fn main() {
    println!("Hush is Windows-only.");
}

#[cfg(windows)]
fn uninstall() {
    use std::os::windows::process::CommandExt;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO};
    let answer = unsafe {
        MessageBoxW(
            None,
            windows_core::w!(
                "Remove Hush and its noise removal from this PC?\n\nWindows audio restarts for a moment."
            ),
            windows_core::w!("Uninstall Hush"),
            MB_YESNO | MB_ICONQUESTION,
        )
    };
    if answer != IDYES {
        return;
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.to_path_buf()))
    {
        let result = std::process::Command::new(dir.join("hush-setup.exe"))
            .args(["uninstall-app", "--from-app", "--quiet"])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        let message = if result.is_ok_and(|code| code.success()) {
            ipc::signal(ipc::EV_QUIT);
            ipc::signal(ipc::EV_WINDOW_CLOSE);
            prefs::cleanup_install();
            windows_core::w!(
                "Hush was removed. Windows may finish removing in-use files after a restart."
            )
        } else {
            windows_core::w!("Windows did not finish uninstalling Hush.")
        };
        unsafe {
            MessageBoxW(
                None,
                message,
                windows_core::w!("Uninstall Hush"),
                windows::Win32::UI::WindowsAndMessaging::MB_OK,
            );
        }
    }
}

#[cfg(windows)]
fn main() -> eframe::Result {
    // Windows "Installed apps" > Uninstall runs `hush.exe --uninstall`:
    // confirm in a normal dialog, then remove everything without a console.
    if std::env::args_os().any(|arg| arg == "--uninstall") {
        uninstall();
        return Ok(());
    }
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let page = args
        .iter()
        .position(|arg| arg == ipc::PAGE_FLAG)
        .and_then(|i| args.get(i + 1))
        .cloned();
    // Developer aid (debug builds): HUSH_SHOT runs a window beside an
    // installed Hush.
    if dev::shot_path().is_some() {
        return ui::run(page);
    }
    if args.iter().any(|arg| arg == ipc::WINDOW_FLAG) {
        // If a window is already open, it comes forward instead.
        hush_apo::settings::trace_event(&format!(
            "window: process starting (pid {})",
            std::process::id()
        ));
        let Some(_window) = instance::acquire(r"Local\Hush.Window", ipc::EV_WINDOW_SHOW) else {
            hush_apo::settings::trace_error("window: a window instance already exists; this --window process exits without creating a window");
            return Ok(());
        };
        return ui::run(page);
    }
    // Second launch (Start menu, shortcut, or a clicked toast, which runs
    // `hush.exe --show`): the running agent shows the window, and this one
    // exits. When none is running this one becomes the agent.
    let Some(_agent) = instance::acquire(r"Local\Hush.App", ipc::EV_SHOW) else {
        return Ok(());
    };
    let show = args
        .iter()
        .any(|arg| arg == notify::SHOW_FLAG || arg.starts_with("hush:"));
    let start_hidden = !show && args.iter().any(|arg| arg == prefs::MINIMIZED_FLAG);
    prefs::initialize_startup();
    agent::run(!start_hidden, page);
    Ok(())
}
