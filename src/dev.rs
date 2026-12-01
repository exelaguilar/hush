//! Developer aids driven by environment variables. They exist only in debug
//! builds: a release build never reads them.
//!
//! * `HUSH_SHOT=<file.png>` saves a screenshot and exits (and runs beside an
//!   installed Hush). The window renders off-screen without focus or a
//!   taskbar button, at the saved window size. `HUSH_SHOT_DELAY` (ms),
//!   `HUSH_SHOT_SCALE`, `HUSH_SHOT_SIZE=820x760` and `HUSH_SHOT_TEST=1` (open
//!   the mic so the meters move) tune it.
//! * `HUSH_SIDEBAR=collapsed` starts with the sidebar collapsed.
//! * `HUSH_PAGE=microphone|noise|voice|test|settings|about` opens a page.
//! * `HUSH_THEME=light|dark` overrides the Windows theme.
//! * `HUSH_DEMO_TOAST=1` shows the "recording saved" toast.

use eframe::egui;
use std::path::PathBuf;

#[cfg(debug_assertions)]
fn var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

#[cfg(not(debug_assertions))]
fn var(_name: &str) -> Option<String> {
    None
}

pub fn shot_path() -> Option<PathBuf> {
    var("HUSH_SHOT").map(PathBuf::from)
}

pub fn shot_delay_ms() -> u64 {
    var("HUSH_SHOT_DELAY")
        .and_then(|ms| ms.parse().ok())
        .unwrap_or(1500)
}

pub fn shot_scale() -> Option<f32> {
    var("HUSH_SHOT_SCALE").and_then(|s| s.parse().ok())
}

pub fn shot_test() -> bool {
    var("HUSH_SHOT_TEST").is_some()
}

pub fn demo_toast() -> bool {
    var("HUSH_DEMO_TOAST").is_some()
}

/// Page name from `HUSH_PAGE`, lower case.
pub fn page() -> Option<String> {
    var("HUSH_PAGE")
}

pub fn settings_tab() -> Option<String> {
    var("HUSH_SETTINGS_TAB")
}

pub fn theme() -> Option<egui::ThemePreference> {
    match var("HUSH_THEME")?.as_str() {
        "light" => Some(egui::ThemePreference::Light),
        "dark" => Some(egui::ThemePreference::Dark),
        _ => None,
    }
}

/// `HUSH_SIDEBAR=collapsed` opens with the sidebar collapsed.
pub fn sidebar_collapsed() -> bool {
    var("HUSH_SIDEBAR").as_deref() == Some("collapsed")
}

/// Explicit size from `HUSH_SHOT_SIZE` (`1080x720`), if set.
pub fn shot_size() -> Option<[f32; 2]> {
    let s = var("HUSH_SHOT_SIZE")?;
    let (w, h) = s.split_once('x')?;
    Some([w.parse().ok()?, h.parse().ok()?])
}

/// Window size: 1080x720 by default, or `HUSH_SHOT_SIZE` times `HUSH_SHOT_SCALE`.
pub fn window_size() -> [f32; 2] {
    let scale = shot_scale().unwrap_or(1.0);
    let [w, h] = shot_size().unwrap_or([1080.0, 720.0]);
    [w * scale, h * scale]
}
