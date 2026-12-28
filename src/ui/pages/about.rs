//! About page: what is inside, status and help links.

use super::super::{open_in_shell, HushApp};
use crate::{
    theme::{self, palette},
    updates,
};
use eframe::egui::{self, RichText};

impl HushApp {
    pub(in crate::ui) fn about_page(&mut self, ui: &mut egui::Ui) {
        theme::page_header(
            ui,
            "About",
            "What Hush is, how it's running, and where to get help.",
        );
        let logo = self.logo_texture(ui.ctx()).id();
        theme::card(ui, None, None, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_16;
                ui.add(egui::Image::new((logo, egui::Vec2::splat(64.0))));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::SPACE_4;
                    ui.label(theme::semibold_text("Hush").size(22.0));
                    let version = env!("CARGO_PKG_VERSION");
                    ui.label(match build_date() {
                        Some(date) => format!("Version {version} · built {date}"),
                        None => format!("Version {version}"),
                    });
                    theme::hint(
                        ui,
                        "Removes background noise from the microphone you already use, inside Windows' own audio engine, so every app that records it sounds cleaner.",
                    );
                });
            });
        });
        ui.add_space(theme::SPACE_16);
        theme::card(ui, Some("What's inside"), None, |ui| {
            theme::hint(
                ui,
                "Noise removal: DeepFilterNet 3 (MIT / Apache-2.0), running on your CPU.",
            );
            theme::hint(ui, "Audio plugin: runs inside Windows' audio engine (audiodg.exe) on the selected microphone.");
            theme::hint(
                ui,
                "No virtual devices and no kernel drivers are installed.",
            );
        });
        ui.add_space(theme::SPACE_16);
        theme::card(ui, Some("Status"), None, |ui| {
            // Facts on the left, the action in the right-hand strip.
            ui.horizontal_top(|ui| {
                let facts_width = (ui.available_width() - 160.0).max(0.0);
                ui.vertical(|ui| {
                    ui.set_width(facts_width);
                    self.status_facts(ui);
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    theme::compact(ui, |ui| self.diagnostics_button(ui));
                });
            });
        });
        ui.add_space(theme::SPACE_16);
        theme::card(ui, Some("Help"), None, |ui| {
            let program_dir = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()));
            let notices = program_dir
                .as_ref()
                .map(|dir| dir.join("THIRD-PARTY-NOTICES.txt"))
                .filter(|path| path.exists());
            let repository = env!("CARGO_PKG_REPOSITORY");
            let mut first = true;
            let mut divider = |ui: &mut egui::Ui| {
                if !std::mem::take(&mut first) {
                    theme::separator(ui);
                }
            };
            if !repository.is_empty() {
                divider(ui);
                theme::row_sized(
                    ui,
                    "Report a problem",
                    "Opens the issue tracker on GitHub.",
                    160.0,
                    |ui| {
                        if theme::outline_button(ui, "Report a problem").clicked() {
                            open_in_shell(&format!("{repository}/issues"));
                        }
                    },
                );
            }
            if let Some(notices) = &notices {
                divider(ui);
                theme::row(
                    ui,
                    "Licenses",
                    "Third-party notices for this build.",
                    |ui| {
                        if theme::outline_button(ui, "Licenses").clicked() {
                            open_in_shell(&notices.display().to_string());
                        }
                    },
                );
            }
            // Only offered when the build knows its GitHub repository.
            if updates::parse_repository(repository).is_some() {
                divider(ui);
                theme::row_sized(
                    ui,
                    "Updates",
                    "Checks GitHub once when you click. Hush never checks on its own.",
                    160.0,
                    |ui| {
                        if self.jobs.update.is_some() {
                            theme::hint(ui, "Checking\u{2026}");
                        } else if theme::outline_button(ui, "Check for updates").clicked() {
                            self.jobs.update_result = None;
                            self.jobs.update = updates::check(repository);
                        }
                    },
                );
                match &self.jobs.update_result {
                    Some(Ok(updates::Outcome::UpToDate)) => {
                        ui.label(
                            RichText::new("You have the latest version.")
                                .small()
                                .color(palette(ui).success),
                        );
                    }
                    Some(Ok(updates::Outcome::Available { version, url })) => {
                        let url = url.clone();
                        theme::row(ui, &format!("Hush {version} is available"), "", |ui| {
                            if theme::primary_button(ui, "Open release page").clicked() {
                                open_in_shell(&url);
                            }
                        });
                    }
                    Some(Err(error)) => {
                        ui.label(RichText::new(error).small().color(palette(ui).destructive));
                    }
                    None => {}
                }
            }
            divider(ui);
            theme::hint(
                ui,
                "To uninstall Hush completely, use Windows Settings > Apps > Installed apps.",
            );
        });
    }

    fn status_facts(&self, ui: &mut egui::Ui) {
        let attached = if self.state.attached.is_empty() {
            "none".to_string()
        } else {
            self.state.attached.join(", ")
        };
        theme::hint(ui, &format!("Installed on: {attached}"));
        theme::hint(
            ui,
            &format!(
                "Audio engine: {}",
                if self.state.running {
                    "processing"
                } else {
                    "idle"
                }
            ),
        );
        if let Some(permille) = self.state.cpu_permille {
            theme::hint(
                ui,
                &format!(
                    "Estimated noise removal load: {}.{}% of one core",
                    permille / 10,
                    permille % 10
                ),
            );
        }
        theme::hint(
            ui,
            &format!(
                "Audio gaps since Windows audio started: {}",
                self.state.glitches
            ),
        );
    }
}

/// When this executable was linked, from the timestamp in its PE header, as
/// "November 30, 2026". `None` when the stamp is missing or not a real date
/// (reproducible builds store a hash there).
fn build_date() -> Option<String> {
    use std::io::Read;
    let mut header = [0_u8; 1024];
    let mut file = std::fs::File::open(std::env::current_exe().ok()?).ok()?;
    let read = file.read(&mut header).ok()?;
    let at = |offset: usize| -> Option<u32> {
        let bytes = header.get(offset..offset + 4)?;
        (offset + 4 <= read).then(|| u32::from_le_bytes(bytes.try_into().unwrap()))
    };
    let pe = at(0x3c)? as usize;
    if header.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let stamp = u64::from(at(pe + 8)?);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    // Hush did not exist before 2024; a future stamp is a hash.
    if !(1_704_067_200..=now + 86_400).contains(&stamp) {
        return None;
    }
    local_date(stamp)
}

/// Unix seconds to the local calendar date, "November 30, 2026".
fn local_date(unix: u64) -> Option<String> {
    use windows::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    // FILETIME counts 100 ns ticks since 1601-01-01.
    let ticks = (unix + 11_644_473_600) * 10_000_000;
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&file_time, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    format_date(local.wYear, local.wMonth, local.wDay)
}

fn format_date(year: u16, month: u16, day: u16) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let name = MONTHS.get(usize::from(month).checked_sub(1)?)?;
    Some(format!("{name} {day}, {year}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn dates_read_like_people_write_them() {
        assert_eq!(
            super::format_date(2026, 11, 30).as_deref(),
            Some("November 30, 2026")
        );
        assert_eq!(
            super::format_date(2024, 2, 29).as_deref(),
            Some("February 29, 2024")
        );
        assert_eq!(super::format_date(2026, 0, 1), None);
        assert_eq!(super::format_date(2026, 13, 1), None);
    }

    #[test]
    fn unix_zero_is_a_real_local_date() {
        // 1970-01-01 UTC is Dec 31 or Jan 1 depending on the time zone.
        let date = super::local_date(0).unwrap();
        assert!(
            date == "January 1, 1970" || date == "December 31, 1969",
            "{date}"
        );
    }
}
