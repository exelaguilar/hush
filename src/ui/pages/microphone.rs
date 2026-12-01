//! Microphone page: choose the microphone and set up noise removal on it.

use super::super::{open_in_shell, HushApp};
use crate::{
    level_watch,
    theme::{self, palette},
};
use eframe::egui::{self, RichText};

impl HushApp {
    pub(in crate::ui) fn microphone_page(&mut self, ui: &mut egui::Ui) {
        theme::page_header(
            ui,
            "Microphone",
            "Choose your microphone and set up noise removal on it. Apps keep using that microphone as usual.",
        );
        self.health_banner(ui);
        let attached_here = self.attached_here();
        let mut refresh = false;
        theme::card(ui, Some("Device"), None, |ui| {
            theme::row_sized(
                ui,
                "Microphone",
                "The physical microphone to clean up.",
                theme::COMBO_WIDTH + 196.0,
                |ui| {
                    if theme::outline_button(ui, "Refresh")
                        .on_hover_text("Rescan microphones")
                        .clicked()
                    {
                        refresh = true;
                    }
                    if let Some(name) = self.selected_mic_name() {
                        if theme::outline_button(ui, "Copy name")
                            .on_hover_text("Copy the device name")
                            .clicked()
                        {
                            let copied = crate::clipboard::copy(name);
                            let message = if copied {
                                "Device name copied."
                            } else {
                                "Could not open the clipboard."
                            };
                            self.show_notice((message.into(), copied));
                        }
                    }
                    let width = ui.available_width().min(ui.spacing().combo_width);
                    let mut chosen = self.selected_mic.clone();
                    egui::ComboBox::from_id_salt("mic")
                        .width(width)
                        .selected_text(self.selected_mic_name().unwrap_or("No microphone found"))
                        .truncate()
                        .show_ui(ui, |ui| {
                            for mic in &self.mics {
                                let same_name = self
                                    .mics
                                    .iter()
                                    .filter(|other| other.name == mic.name)
                                    .count()
                                    > 1;
                                let label = if same_name {
                                    let suffix: String = mic
                                        .id
                                        .chars()
                                        .rev()
                                        .take(7)
                                        .collect::<Vec<_>>()
                                        .into_iter()
                                        .rev()
                                        .collect();
                                    format!("{} · {suffix}", mic.name)
                                } else {
                                    mic.name.clone()
                                };
                                ui.selectable_value(&mut chosen, mic.id.clone(), label);
                            }
                        });
                    if chosen != self.selected_mic {
                        self.selected_mic = chosen;
                        self.mute.set_device(&self.selected_mic);
                        if self.test_state.mic.take().is_some() {
                            self.start_test();
                        }
                    }
                },
            );
            theme::separator(ui);
            theme::row_sized(
                ui,
                "Mic position",
                "On the desk gives a distant mic more boost and protects softer word endings.",
                theme::MIC_POSITION_WIDTH,
                |ui| {
                    let mut position = Some(self.settings.desk_mic);
                    theme::mic_position(ui, &mut position, false);
                    if let Some(desk_mic) =
                        position.filter(|&desk_mic| desk_mic != self.settings.desk_mic)
                    {
                        self.settings.desk_mic = desk_mic;
                        self.mark_dirty();
                    }
                },
            );
            theme::separator(ui);
            let busy = self.jobs.setup.is_some();
            theme::row(
                ui,
                "Noise removal",
                if attached_here {
                    "Installed on this microphone."
                } else {
                    "Not installed on this microphone yet."
                },
                |ui| {
                    if busy {
                        ui.spinner();
                    } else if attached_here {
                        if theme::destructive_button(ui, "Remove").clicked() {
                            self.run_setup(vec!["uninstall".into()]);
                        }
                    } else if self.selected_mic.is_empty() {
                        ui.add_enabled(false, egui::Button::new("Install"));
                    } else if theme::primary_button(
                        ui,
                        if self.state.capture_ids.is_empty() {
                            "Install"
                        } else {
                            "Move it here"
                        },
                    )
                    .clicked()
                    {
                        let args = vec![
                            "install".into(),
                            "--mic".into(),
                            self.selected_mic.clone(),
                            "--replace-mic".into(),
                        ];
                        self.run_setup(args);
                    }
                },
            );
            if let Some(message) = &self.jobs.setup_message {
                theme::hint(ui, message);
            }
        });
        if refresh {
            self.refresh_mics();
        }
        if let Some(warning) = self.level_warning {
            ui.add_space(theme::SPACE_16);
            let p = palette(ui);
            let message = match warning {
                level_watch::LevelWarning::Clipping => "Your microphone is clipping. Lower its input level in Windows Sound settings (or the mic's own gain) until loud words stay below the top.",
                level_watch::LevelWarning::TooQuiet => "Your microphone is very quiet. Raise its input level in Windows Sound settings so Hush can tell your voice from noise.",
            };
            theme::card(ui, None, None, |ui| {
                ui.horizontal(|ui| {
                    let text_width = (ui.available_width() - 130.0).max(150.0);
                    ui.vertical(|ui| {
                        ui.set_width(text_width);
                        ui.label(RichText::new(message).small().color(p.warning));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::outline_button(ui, "Sound settings").clicked() {
                            open_in_shell("ms-settings:sound");
                        }
                    });
                });
            });
        }
        ui.add_space(theme::SPACE_16);
        theme::card(ui, Some("How it works"), None, |ui| {
            theme::hint(
                ui,
                "Noise removal runs in Windows and keeps working when this window is closed. Apps that request raw capture can bypass it.",
            );
            theme::hint(
                ui,
                &format!(
                    "In Discord and games, select \"{}\" directly, not another app's virtual microphone (such as SteelSeries Sonar), or your voice will be processed twice.",
                    self.selected_mic_name().unwrap_or("your microphone")
                ),
            );
            theme::hint(
                ui,
                "Installing asks for administrator permission once and restarts Windows audio for a moment.",
            );
        });
        if attached_here && self.state.glitches > 0 {
            ui.add_space(theme::SPACE_16);
            let p = palette(ui);
            theme::card(ui, Some("Audio gaps detected"), None, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} short gaps since Windows audio started. If you hear crackles, close heavy background apps and tell us.",
                        self.state.glitches
                    ))
                    .small()
                    .color(p.warning),
                );
            });
        }
    }
}
