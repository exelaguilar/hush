//! Settings page: startup, health, mute, tuning snapshot and support.

use super::super::HushApp;
use crate::{
    prefs, settings_io,
    theme::{self, palette},
};
use eframe::egui::{self, RichText};
use hush_apo::{dsp::MicSettings, settings};
use std::time::SystemTime;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::ui) enum SettingsTab {
    #[default]
    General,
    Shortcuts,
    Tuning,
    Support,
}

impl SettingsTab {
    const ALL: [Self; 4] = [Self::General, Self::Shortcuts, Self::Tuning, Self::Support];

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Shortcuts => "Shortcuts",
            Self::Tuning => "Tuning",
            Self::Support => "Support",
        }
    }

    pub(in crate::ui) fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tab| tab.label().eq_ignore_ascii_case(id))
    }
}

impl HushApp {
    pub(in crate::ui) fn settings_page(&mut self, ui: &mut egui::Ui) {
        theme::page_header(
            ui,
            "Settings",
            "Choose how Hush looks, starts, and behaves.",
        );
        theme::compact(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for tab in SettingsTab::ALL {
                    if theme::segment(ui, self.settings_tab == tab, tab.label()).clicked() {
                        self.reset_open = false;
                        self.settings_tab = tab;
                    }
                }
            });
        });
        ui.add_space(theme::SPACE_16);
        match self.settings_tab {
            SettingsTab::General => self.general_settings(ui),
            SettingsTab::Shortcuts => self.shortcut_settings(ui),
            SettingsTab::Tuning => self.tuning_settings(ui),
            SettingsTab::Support => self.support_settings(ui),
        }
    }

    fn appearance_settings(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        theme::card(ui, Some("Appearance"), None, |ui| {
            theme::row_sized(
                ui,
                "Theme",
                "System follows the Windows setting.",
                208.0,
                |ui| {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        for appearance in prefs::Appearance::ALL {
                            if theme::segment(
                                ui,
                                self.prefs.appearance == appearance,
                                appearance.label(),
                            )
                            .clicked()
                            {
                                self.prefs.appearance = appearance;
                                ui.ctx().set_theme(appearance.preference());
                                self.save_prefs();
                            }
                        }
                    });
                },
            );
            theme::separator(ui);
            theme::row_sized(
                ui,
                "Accent colour",
                "Used for focus and selected controls.",
                208.0,
                |ui| {
                    if theme::outline_button(ui, "Reset").clicked() {
                        self.accent_input.clear();
                        self.accent_invalid = false;
                        self.prefs.accent = None;
                        theme::accent(ui.ctx(), None);
                        self.save_prefs();
                    }
                    let mut rgb =
                        self.prefs
                            .accent
                            .unwrap_or([p.primary.r(), p.primary.g(), p.primary.b()]);
                    if theme::accent_picker(ui, &mut rgb).changed() {
                        self.accent_input = prefs::format_accent(rgb);
                        self.accent_invalid = false;
                        self.prefs.accent = Some(rgb);
                        theme::accent(ui.ctx(), Some(rgb));
                        self.save_prefs();
                    }
                    if ui
                        .add_sized(
                            [84.0, theme::COMPACT],
                            egui::TextEdit::singleline(&mut self.accent_input).hint_text(
                                prefs::format_accent([p.primary.r(), p.primary.g(), p.primary.b()]),
                            ),
                        )
                        .on_hover_text("Enter a six-digit hex colour")
                        .changed()
                    {
                        self.accent_invalid = prefs::parse_accent(&self.accent_input).is_none();
                        if let Some(rgb) = prefs::parse_accent(&self.accent_input) {
                            self.prefs.accent = Some(rgb);
                            theme::accent(ui.ctx(), Some(rgb));
                            self.save_prefs();
                        }
                    }
                },
            );
            if self.accent_invalid {
                ui.label(
                    RichText::new("Enter six hex digits, for example #55C9DC.")
                        .small()
                        .color(p.destructive),
                );
            }
        });
    }

    fn general_settings(&mut self, ui: &mut egui::Ui) {
        if ui.available_width() >= 800.0 {
            theme::two_columns(ui, |columns| {
                self.appearance_settings(&mut columns[0]);
                self.startup_settings(&mut columns[1]);
            });
        } else {
            self.appearance_settings(ui);
            ui.add_space(theme::SPACE_16);
            self.startup_settings(ui);
        }
        ui.add_space(theme::SPACE_16);
        theme::card(ui, Some("Microphone health"), None, |ui| {
            theme::row(
                ui,
                "Repair Clean Mic automatically",
                "If your mic reconnects without Clean Mic, Hush puts it back. This can briefly restart Windows audio.",
                |ui| {
                    if theme::switch(ui, &mut self.prefs.auto_repair, "Repair automatically")
                        .changed()
                    {
                        self.save_prefs();
                    }
                },
            );
            theme::separator(ui);
            theme::row(
                ui,
                "Notifications",
                "Tells you when your microphone disconnects or Clean Mic stops working.",
                |ui| {
                    if theme::switch(ui, &mut self.prefs.notifications, "Notifications").changed() {
                        self.save_prefs();
                    }
                },
            );
        });
    }

    fn startup_settings(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        theme::card(ui, Some("Startup"), None, |ui| {
            theme::row(
                ui,
                "Start with Windows",
                "Requests startup in the tray. You can also manage Hush in Windows Startup apps.",
                |ui| {
                    if theme::switch(ui, &mut self.start_with_windows, "Start with Windows")
                        .changed()
                    {
                        self.prefs_error = prefs::set_start_with_windows(self.start_with_windows)
                            .err()
                            .map(|e| format!("Could not change startup setting: {e}"));
                        self.start_with_windows = prefs::start_with_windows();
                    }
                },
            );
            theme::separator(ui);
            theme::row(
                ui,
                "Keep running in the tray",
                "Closing the window keeps Hush running in the tray instead of quitting.",
                |ui| {
                    if theme::switch(ui, &mut self.prefs.close_to_tray, "Close to tray").changed() {
                        self.save_prefs();
                    }
                },
            );
            if let Some(error) = &self.prefs_error {
                ui.label(RichText::new(error).small().color(p.destructive));
            }
        });
    }

    fn shortcut_settings(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        theme::card(ui, Some("Mute"), None, |ui| {
            theme::row(
                ui,
                "Mute hotkey",
                "Mutes your microphone in every app. Hush listens only for this key.",
                |ui| {
                    if theme::switch(ui, &mut self.prefs.mute_hotkey, "Mute hotkey").changed() {
                        self.save_prefs();
                    }
                },
            );
            if self.prefs.mute_hotkey {
                theme::separator(ui);
                theme::row_sized(ui, "Key", "", 160.0, |ui| {
                    let mut key = self.prefs.mute_key;
                    egui::ComboBox::from_id_salt("mute-key")
                        .selected_text(key.label())
                        .show_ui(ui, |ui| {
                            for option in prefs::MuteKey::ALL {
                                ui.selectable_value(&mut key, option, option.label());
                            }
                        });
                    if key != self.prefs.mute_key {
                        self.prefs.mute_key = key;
                        self.save_prefs();
                    }
                });
            }
            if let Some(error) = self
                .health
                .agent
                .hotkey_error
                .clone()
                .filter(|_| self.prefs.mute_hotkey)
            {
                ui.label(RichText::new(error).small().color(p.destructive));
            }
            theme::separator(ui);
            let muted = self.mute.is_muted();
            theme::row(
                ui,
                "Microphone",
                if self.selected_mic.is_empty() {
                    "Uses the Windows mute switch."
                } else {
                    "Uses the Windows mute switch of the selected microphone."
                },
                |ui| {
                    if muted {
                        if theme::outline_button(ui, "Unmute").clicked() {
                            self.mute.toggle();
                        }
                        theme::badge(ui, p.destructive, "Muted");
                    } else if theme::outline_button(ui, "Mute").clicked() {
                        self.mute.toggle();
                    }
                },
            );
            if let Some(error) = self.mute.error() {
                ui.label(RichText::new(error).small().color(p.destructive));
            }
        });
        ui.add_space(theme::SPACE_16);
        theme::card(ui, Some("Clean Mic hotkey"), None, |ui| {
            theme::row(
                ui,
                "Clean Mic on/off hotkey",
                "Turns Clean Mic on and off from anywhere, for a quick before and after in a call or game.",
                |ui| {
                    if theme::switch(ui, &mut self.prefs.toggle_hotkey, "Clean Mic hotkey")
                        .changed()
                    {
                        self.save_prefs();
                    }
                },
            );
            if self.prefs.toggle_hotkey {
                theme::separator(ui);
                theme::row_sized(ui, "Key", "", 160.0, |ui| {
                    let mut key = self.prefs.toggle_key;
                    egui::ComboBox::from_id_salt("clean-mic-key")
                        .selected_text(key.label())
                        .show_ui(ui, |ui| {
                            for option in prefs::MuteKey::ALL {
                                ui.selectable_value(&mut key, option, option.label());
                            }
                        });
                    if key != self.prefs.toggle_key {
                        self.prefs.toggle_key = key;
                        self.save_prefs();
                    }
                });
                if let Some(error) = self.health.agent.toggle_hotkey_error.clone() {
                    ui.label(RichText::new(error).small().color(p.destructive));
                }
            }
        });
    }

    fn tuning_settings(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        theme::card(ui, Some("Microphone settings"), None, |ui| {
            theme::row_sized(
                ui,
                "Reset to defaults",
                "Restores noise, gate and voice settings.",
                190.0,
                |ui| {
                    if theme::destructive_button(ui, "Reset").clicked() {
                        self.reset_open = true;
                    }
                },
            );
            theme::separator(ui);
            let snapshot_note = match self.snapshot_saved {
                Some(saved) => format!(
                    "Saved {}. Restoring keeps Clean Mic on or off as it is.",
                    settings_io::ago(
                        SystemTime::now()
                            .duration_since(saved)
                            .map(|d| d.as_secs())
                            .unwrap_or(0)
                    )
                ),
                None => "Keep a copy of your noise, gate and voice settings to come back to."
                    .to_string(),
            };
            theme::row_sized(ui, "Tuning snapshot", &snapshot_note, 250.0, |ui| {
                if ui
                    .add_enabled_ui(self.snapshot_saved.is_some(), |ui| {
                        theme::outline_button(ui, "Restore tuning")
                    })
                    .inner
                    .clicked()
                {
                    let notice = match settings_io::load_snapshot() {
                        Ok(snapshot) => {
                            self.apply_loaded_settings(snapshot);
                            ("Restored your saved tuning.".to_string(), true)
                        }
                        Err(message) => (message, false),
                    };
                    self.show_notice(notice);
                }
                if theme::outline_button(ui, "Save tuning").clicked() {
                    let notice = match settings_io::save_snapshot(&self.settings) {
                        Ok(()) => {
                            self.snapshot_saved = settings_io::snapshot_time();
                            ("Saved your tuning.".to_string(), true)
                        }
                        Err(e) => (format!("Could not save tuning: {e}"), false),
                    };
                    self.show_notice(notice);
                }
            });
            theme::separator(ui);
            theme::row_sized(
                ui,
                "Export or import",
                "Share your settings as a .conf file.",
                190.0,
                |ui| {
                    ui.add_enabled_ui(self.jobs.file.is_none(), |ui| {
                        if theme::outline_button(ui, "Import").clicked() {
                            self.jobs.file = Some(settings_io::import(self.wake()));
                        }
                        if theme::outline_button(ui, "Export").clicked() {
                            self.jobs.file = Some(settings_io::export(self.settings, self.wake()));
                        }
                    });
                },
            );
            theme::separator(ui);
            theme::row(
                ui,
                "Settings folder",
                "Where mic settings and diagnostics are stored.",
                |ui| {
                    if theme::outline_button(ui, "Open").clicked() {
                        let _ = std::process::Command::new("explorer.exe")
                            .arg(settings::settings_dir())
                            .spawn();
                    }
                },
            );
            if let Some(error) = &self.save_error {
                ui.label(RichText::new(error).small().color(p.destructive));
            }
        });
    }

    fn support_settings(&mut self, ui: &mut egui::Ui) {
        theme::card(ui, Some("Support"), None, |ui| {
            theme::row_sized(
                ui,
                "Diagnostics",
                "Copies a text summary to paste into a bug report. No audio is included.",
                160.0,
                |ui| self.diagnostics_button(ui),
            );
        });
    }

    pub(in crate::ui) fn reset_dialog(&mut self, ctx: &egui::Context) {
        if !self.reset_open {
            return;
        }
        let response = egui::Modal::new(egui::Id::unique("reset-tuning"))
            .frame(egui::Frame::window(&ctx.style_of(ctx.theme())).inner_margin(theme::margin(theme::SPACE_24)))
            .show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.label(theme::semibold_text("Reset microphone tuning?").size(theme::SECTION));
            ui.add_space(theme::SPACE_8);
            egui::ScrollArea::vertical().max_height(144.0).show(ui, |ui| {
                ui.label("This restores the default microphone settings. You can save a tuning snapshot first if you want to keep the current settings.");
            });
            ui.add_space(theme::SPACE_16);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let confirm = theme::destructive_button(ui, "Reset").clicked();
                let cancel = theme::outline_button(ui, "Cancel").clicked();
                (confirm, cancel)
            }).inner
        });
        let (confirm, cancel) = response.inner;
        if confirm {
            self.settings = MicSettings::default();
            self.mark_dirty();
        }
        if confirm || cancel || response.should_close() {
            self.reset_open = false;
        }
    }
}
