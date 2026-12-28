//! Window chrome shared by every page: sidebar, header, health banner,
//! the "Hold to hear original" button and the recording toast.

use super::{open_in_shell, HushApp, Page};
use crate::{
    health,
    theme::{self, palette},
};
use eframe::egui::{self, RichText};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::Duration;

fn nav_icon(painter: &egui::Painter, page: Page, center: egui::Pos2, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.35, color);
    let point = |x, y| center + egui::vec2(x, y);
    let line = |x1, y1, x2, y2| {
        painter.line_segment([point(x1, y1), point(x2, y2)], stroke);
    };
    let path = |points: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| point(x, y)).collect(),
            stroke,
        ));
    };
    let rect =
        |x, y, width, height| egui::Rect::from_min_size(point(x, y), egui::vec2(width, height));
    match page {
        Page::Microphone => {
            painter.rect_stroke(
                rect(-2.5, -7.0, 5.0, 10.0),
                2,
                stroke,
                egui::StrokeKind::Middle,
            );
            path(&[
                (-5.0, -1.0),
                (-5.0, 1.0),
                (-4.0, 4.0),
                (0.0, 5.5),
                (4.0, 4.0),
                (5.0, 1.0),
                (5.0, -1.0),
            ]);
            line(0.0, 5.5, 0.0, 7.0);
            line(-2.5, 7.0, 2.5, 7.0);
        }
        Page::Noise => path(&[
            (-7.0, 1.0),
            (-4.0, 1.0),
            (-2.5, -4.5),
            (0.0, 5.5),
            (2.5, -5.5),
            (4.0, 1.0),
            (7.0, 1.0),
        ]),
        Page::Voice => {
            for (x, low, high) in [(-5.0, -2.0, 5.0), (0.0, -6.0, 5.0), (5.0, -4.0, 5.0)] {
                line(x, low, x, high);
            }
            line(-7.0, 7.0, 7.0, 7.0);
        }
        Page::Test => {
            path(&[
                (-6.5, 3.0),
                (-6.5, -1.5),
                (-5.0, -5.0),
                (-2.0, -7.0),
                (2.0, -7.0),
                (5.0, -5.0),
                (6.5, -1.5),
                (6.5, 3.0),
            ]);
            for x in [-6.5, 3.0] {
                painter.rect_stroke(rect(x, 0.0, 3.5, 5.5), 1, stroke, egui::StrokeKind::Middle);
            }
        }
        Page::Settings => {
            for (y, x) in [(-5.0, -3.0), (0.0, 3.0), (5.0, -1.0)] {
                line(-6.5, y, x - 1.5, y);
                line(x + 1.5, y, 6.5, y);
                painter.circle_stroke(point(x, y), 1.5, stroke);
            }
        }
        Page::About => {
            painter.circle_stroke(center, 6.5, stroke);
            line(0.0, -0.5, 0.0, 3.5);
            painter.circle_filled(point(0.0, -3.0), 0.75, color);
        }
    }
}

impl HushApp {
    pub(in crate::ui) fn sync_caption(
        &mut self,
        ctx: &egui::Context,
        window: &impl HasWindowHandle,
    ) {
        use windows::Win32::{
            Foundation::HWND,
            Graphics::Dwm::{
                DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
            },
        };
        let current = ctx.theme();
        if self.caption_theme == Some(current) {
            return;
        }
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(window) = handle.as_raw() else {
            return;
        };
        let colors = match current {
            egui::Theme::Dark => theme::DARK,
            egui::Theme::Light => theme::LIGHT,
        };
        let colorref =
            |color: egui::Color32| u32::from_le_bytes([color.r(), color.g(), color.b(), 0]);
        for (attribute, value) in [
            (
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                u32::from(current == egui::Theme::Dark),
            ),
            (DWMWA_CAPTION_COLOR, colorref(colors.sidebar)),
            (DWMWA_BORDER_COLOR, colorref(colors.sidebar)),
            (DWMWA_TEXT_COLOR, colorref(colors.foreground)),
        ] {
            // Older Windows versions may ignore these colour attributes.
            let _ = unsafe {
                DwmSetWindowAttribute(
                    HWND(window.hwnd.get() as *mut _),
                    attribute,
                    (&raw const value).cast(),
                    std::mem::size_of_val(&value) as u32,
                )
            };
        }
        self.caption_theme = Some(current);
    }

    /// The app logo, rendered once at 256 px so it stays sharp at any size
    /// and display scale.
    pub(in crate::ui) fn logo_texture(&mut self, ctx: &egui::Context) -> &egui::TextureHandle {
        const SIZE: u32 = 256;
        self.logo.get_or_insert_with(|| {
            ctx.load_texture(
                "hush-logo",
                egui::ColorImage::from_rgba_unmultiplied(
                    [SIZE as usize; 2],
                    &crate::icon_art::render_icon(SIZE),
                ),
                egui::TextureOptions {
                    mipmap_mode: Some(egui::TextureFilter::Linear),
                    ..egui::TextureOptions::LINEAR
                },
            )
        })
    }

    pub(in crate::ui) fn sidebar(&mut self, ui: &mut egui::Ui, expanded: bool) {
        let p = palette(ui);
        let brand_gap = if expanded {
            theme::SPACE_20
        } else {
            theme::SPACE_8
        };
        ui.add_space(brand_gap);
        if !expanded {
            ui.spacing_mut().button_padding.x = theme::SPACE_4;
            ui.spacing_mut().item_spacing.y = theme::SPACE_4;
        }
        let logo = self.logo_texture(ui.ctx()).id();
        let brand = |ui: &mut egui::Ui| {
            ui.add(egui::Image::new((logo, egui::Vec2::splat(theme::COMPACT))));
            if expanded {
                ui.label(theme::semibold_text("Hush").size(theme::SECTION));
            }
        };
        if expanded {
            // Family frame contract: the toggle sits at the trailing edge of
            // the brand row.
            ui.horizontal(|ui| {
                brand(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.sidebar_toggle(ui, true);
                });
            });
        } else {
            // Rail mode: the same toggle, centered below the mark.
            ui.vertical_centered(|ui| {
                brand(ui);
                self.sidebar_toggle(ui, false);
            });
        }
        ui.add_space(brand_gap);
        if expanded {
            ui.label(
                RichText::new("Audio")
                    .size(theme::METADATA)
                    .color(p.muted_foreground),
            );
        }
        let attention = self.health.current().needs_attention();
        let mut nav = |ui: &mut egui::Ui, page: Page| {
            let selected = self.page == page;
            let icon_color = if selected {
                p.primary
            } else {
                p.muted_foreground
            };
            let icon = egui::Atom::paint(egui::Vec2::splat(theme::ICON), move |ui, args| {
                nav_icon(ui.painter(), page, args.rect.center(), icon_color);
            });
            let text = if selected {
                theme::semibold_text(page.label())
            } else {
                RichText::new(page.label()).color(p.muted_foreground)
            };
            // Collapsed: grow on both sides so the icon sits in the middle.
            let atoms = if expanded {
                egui::Atoms::from(vec![icon, text.into()])
            } else {
                egui::Atoms::from(vec![egui::Atom::grow(), icon, egui::Atom::grow()])
            };
            let button = egui::Button::selectable(selected, atoms)
                .gap(theme::SPACE_8)
                .frame_when_inactive(selected)
                .stroke(egui::Stroke::NONE)
                .corner_radius(theme::CONTROL_RADIUS)
                .min_size(egui::vec2(ui.available_width(), theme::COMPACT));
            let button = if selected {
                button.fill(p.muted)
            } else {
                button
            };
            let mut response = ui
                .add(button)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if !expanded {
                response = response.on_hover_text(page.label());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, selected, page.label())
                });
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    response.rect,
                    theme::CONTROL_RADIUS,
                    egui::Stroke::new(2.0, p.primary),
                    egui::StrokeKind::Inside,
                );
            }
            if page == Page::Microphone && attention {
                let r = response.rect;
                ui.painter().circle_filled(
                    egui::pos2(r.right() - 12.0, r.center().y),
                    3.0,
                    p.warning,
                );
                response = response.on_hover_text(self.health.current().short());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        true,
                        selected,
                        format!("Microphone, {}", self.health.current().short()),
                    )
                });
            }
            if response.clicked() {
                self.page = page;
            }
        };
        for page in Page::MAIN {
            nav(ui, page);
        }
        ui.add_space(theme::SPACE_4);
        ui.separator();
        ui.add_space(theme::SPACE_4);
        if expanded {
            ui.label(
                RichText::new("App")
                    .size(theme::METADATA)
                    .color(p.muted_foreground),
            );
        }
        for page in Page::SECONDARY {
            nav(ui, page);
        }
        let align = if expanded {
            egui::Align::Min
        } else {
            egui::Align::Center
        };
        ui.with_layout(egui::Layout::bottom_up(align), |ui| {
            ui.add_space(theme::SPACE_12);
            let show_action = attention && self.page != Page::Microphone;
            // Fixed heights keep the card pinned to the bottom: two text
            // lines plus padding, and room for the action when it shows.
            let height = match (expanded, show_action) {
                (false, _) => theme::COMPACT,
                (true, false) => 68.0,
                (true, true) => 68.0 + theme::COMPACT + theme::SPACE_8,
            };
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), height),
                egui::Layout::top_down(align),
                |ui| self.sidebar_status(ui, expanded, show_action),
            );
        });
    }

    /// The live status for the sidebar card: colour, headline and the line
    /// under it ("Ready" over "Mic idle", "Talking" over "Discord").
    fn status_summary(&self, p: theme::Palette) -> (egui::Color32, String, String) {
        let health = self.health.current();
        let mic = self.selected_mic_name().unwrap_or("No microphone");
        if health.needs_attention() {
            return (p.warning, health.short().into(), mic.into());
        }
        if self.mute.is_muted() {
            return (p.destructive, "Mic muted".into(), mic.into());
        }
        let (color, status) = self.status();
        let talking = self
            .live_levels
            .is_some_and(|levels| levels.voice && levels.age_ms() < 1500);
        let (title, detail) = match status {
            "Active" => (
                if talking { "Talking" } else { "Active" },
                self.apps_label().unwrap_or_else(|| "Processing".into()),
            ),
            "Ready (mic idle)" => ("Ready", "Mic idle".into()),
            "Off" => ("Noise removal off", "Your mic is unprocessed".into()),
            "Not installed" => ("Not set up", "Set it up on Microphone".into()),
            other => (other, mic.into()),
        };
        (color, title.into(), detail)
    }

    fn sidebar_status(&mut self, ui: &mut egui::Ui, expanded: bool, show_action: bool) {
        let p = palette(ui);
        let attention = self.health.current().needs_attention();
        let (color, title, detail) = self.status_summary(p);
        let status = format!("{title} · {detail}");
        let status = status.as_str();
        if !expanded {
            let icon = egui::Atom::paint(egui::Vec2::splat(theme::ICON), |ui, args| {
                let center = args.rect.center();
                ui.painter()
                    .circle_stroke(center, 6.0, egui::Stroke::new(1.0, color));
                let mark = if attention {
                    "!"
                } else if self.mute.is_muted() {
                    "−"
                } else if color == p.success {
                    "✓"
                } else {
                    // Off or not set up: an empty ring.
                    ""
                };
                ui.painter().text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    mark,
                    egui::FontId::proportional(theme::METADATA),
                    color,
                );
            });
            let response = ui.add(
                egui::Button::new(icon)
                    .min_size(egui::Vec2::splat(theme::COMPACT))
                    .frame_when_inactive(false),
            );
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, status));
            if response.has_focus() && !response.clicked() {
                egui::Tooltip::for_widget(&response).show(|ui| {
                    ui.label(status);
                });
            } else {
                response.clone().on_hover_text(status);
            }
            egui::Popup::from_toggle_button_response(&response).show(|ui| {
                ui.label(status);
            });
            return;
        }
        let (fill, border) = if attention {
            (
                p.card.lerp_to_gamma(color, 0.07),
                p.border.lerp_to_gamma(color, 0.40),
            )
        } else {
            (p.card, p.border)
        };
        egui::Frame::new()
            .fill(fill)
            .stroke(egui::Stroke::new(1.0, border))
            .corner_radius(theme::CARD_RADIUS)
            .inner_margin(theme::margin(theme::SPACE_12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().interact_size.y = theme::ICON;
                ui.spacing_mut().item_spacing.y = theme::SPACE_4;
                // Headline with its colour dot, the detail stacked underneath.
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::SPACE_8;
                    let (dot, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.0, color);
                    ui.add(egui::Label::new(theme::semibold_text(&title)).truncate())
                        .on_hover_text(&title);
                });
                let full = if self.apps_label().is_some_and(|apps| apps == detail) {
                    self.health.agent.apps.join(", ")
                } else {
                    detail.clone()
                };
                ui.horizontal(|ui| {
                    ui.add_space(theme::SPACE_16);
                    theme::inspect_label(
                        ui,
                        RichText::new(&detail).small().color(p.muted_foreground),
                        &full,
                    );
                });
                if show_action
                    && ui
                        .add_sized(
                            [ui.available_width(), theme::COMPACT],
                            egui::Button::new("View microphone"),
                        )
                        .clicked()
                {
                    self.page = Page::Microphone;
                }
            });
    }

    /// One row: the microphone on the left, the noise removal switch on the
    /// right. Live status lives in the sidebar card; the sidebar toggle lives
    /// in the sidebar's brand row.
    pub(in crate::ui) fn header(&mut self, ui: &mut egui::Ui) {
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), theme::CONTROL),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_8;
                if theme::switch(ui, &mut self.settings.enabled, "Noise removal")
                    .on_hover_text("Turn noise removal and voice processing on or off")
                    .changed()
                {
                    self.mark_dirty();
                }
                ui.label(theme::semibold_text("Noise removal"));
                ui.add_space(theme::SPACE_8);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let mic = self.selected_mic_name().unwrap_or("No microphone selected");
                    theme::inspect_label(ui, theme::semibold_text(mic), mic);
                });
            },
        );
    }

    fn sidebar_toggle(&mut self, ui: &mut egui::Ui, expanded: bool) {
        let label = if expanded {
            "Collapse sidebar"
        } else {
            "Expand sidebar"
        };
        let p = palette(ui);
        let icon = egui::Atom::paint(egui::Vec2::splat(theme::ICON), |ui, args| {
            let rect = args.rect.shrink(1.5);
            let stroke = egui::Stroke::new(1.0, p.muted_foreground);
            ui.painter()
                .rect_stroke(rect, 2, stroke, egui::StrokeKind::Inside);
            ui.painter()
                .vline(rect.left() + 4.0, rect.y_range(), stroke);
        });
        let response = ui
            .add(
                egui::Button::new(icon)
                    .min_size(egui::Vec2::splat(theme::COMPACT))
                    .frame_when_inactive(false),
            )
            .on_hover_text(label);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        if response.clicked() {
            self.sidebar_open = Some(!expanded);
        }
    }

    pub(in crate::ui) fn health_banner(&mut self, ui: &mut egui::Ui) {
        let fixing = self.health.repairing();
        let current = self.health.current().clone();
        if current == health::Health::Healthy && !fixing {
            return;
        }
        let p = palette(ui);
        let informational = !current.needs_attention();
        let message = if fixing {
            "Fixing noise removal…".to_string()
        } else {
            current.message(self.health.target())
        };
        let fix = current.fix().filter(|_| !fixing);
        let sound_settings = current == health::Health::EnhancementsOff && !fixing;
        let mut clicked = false;
        theme::card(ui, None, None, |ui| {
            ui.horizontal(|ui| {
                let text_width = (ui.available_width() - 110.0).max(150.0);
                ui.vertical(|ui| {
                    ui.set_width(text_width);
                    let color = if informational {
                        p.muted_foreground
                    } else {
                        p.warning
                    };
                    ui.label(RichText::new(message).small().color(color));
                    if let Some(note) = self.health.note() {
                        theme::hint(ui, note);
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if fixing {
                        ui.spinner();
                    } else if sound_settings {
                        if theme::outline_button(ui, "Sound settings").clicked() {
                            open_in_shell("ms-settings:sound");
                        }
                    } else if fix.is_some() && theme::outline_button(ui, "Fix now").clicked() {
                        clicked = true;
                    }
                });
            });
        });
        ui.add_space(theme::SPACE_16);
        if let (true, Some(kind)) = (clicked, fix) {
            // The user asked for it, so the UAC fallback is allowed.
            self.fix_now(kind);
        }
    }

    /// "Hold to hear original" button. Returns while pressed.
    pub(in crate::ui) fn compare_button(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        let label = if self.compare.is_some() {
            theme::semibold_text("Hearing original…").color(p.primary_foreground)
        } else {
            RichText::new("Hold to hear original")
        };
        let response = ui.add(
            egui::Button::new(label)
                .fill(if self.compare.is_some() {
                    p.primary
                } else {
                    p.background
                })
                .stroke(egui::Stroke::new(
                    1.0,
                    if self.compare.is_some() {
                        p.primary
                    } else {
                        p.border
                    },
                ))
                .corner_radius(theme::CONTROL_RADIUS)
                .sense(egui::Sense::click_and_drag()),
        );
        let held = response.is_pointer_button_down_on()
            || (response.has_focus()
                && ui.input(|input| {
                    input.key_down(egui::Key::Space) || input.key_down(egui::Key::Enter)
                }));
        match (held, self.compare.is_some()) {
            (true, false) => match hush_apo::settings::CompareLease::begin() {
                Ok(lease) => self.compare = Some((lease, std::time::Instant::now(), self.page)),
                Err(error) => self.save_error = Some(format!("Could not compare: {error}")),
            },
            (false, true) => self.compare = None,
            _ => {}
        }
    }

    pub(in crate::ui) fn diagnostics_button(&mut self, ui: &mut egui::Ui) {
        let copied = self
            .diag_copied
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2));
        let label = if copied { "Copied" } else { "Copy diagnostics" };
        if theme::outline_button(ui, label).clicked() {
            self.copy_diagnostics();
        }
    }

    pub(in crate::ui) fn show_notice(&mut self, (message, ok): (String, bool)) {
        self.notice = Some((message, ok, std::time::Instant::now()));
    }

    pub(in crate::ui) fn notice_toast(&mut self, ctx: &egui::Context) {
        let Some((message, ok, started)) = &self.notice else {
            return;
        };
        let seconds = Duration::from_secs(5);
        if *ok && started.elapsed() >= seconds {
            self.notice = None;
            return;
        }
        let closed = egui::Area::new(egui::Id::unique("notice-toast"))
            .anchor(
                egui::Align2::RIGHT_BOTTOM,
                egui::Vec2::splat(-theme::SPACE_20),
            )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let p = palette(ui);
                let tone = if *ok { p.success } else { p.destructive };
                theme::toast_frame(p, tone)
                    .show(ui, |ui| {
                        ui.set_max_width(360.0);
                        ui.label(message);
                        theme::compact(ui, |ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                theme::outline_button(ui, "Dismiss").clicked()
                            })
                            .inner
                        })
                    })
                    .inner
            })
            .inner;
        if closed {
            self.notice = None;
        } else if *ok {
            ctx.request_repaint_after(seconds.saturating_sub(started.elapsed()));
        }
    }

    /// Toast in the bottom-right corner after "Save" in Mic Test: the file
    /// path with Copy / Show in folder. Closes itself after 10 s unless the
    /// pointer is over it.
    pub(in crate::ui) fn recording_toast(&mut self, ctx: &egui::Context) {
        let Some((result, shown)) = &self.test_state.saved else {
            return;
        };
        let p = if ctx.global_style().visuals.dark_mode {
            theme::DARK
        } else {
            theme::LIGHT
        };
        let mut close = false;
        let response = egui::Area::new(egui::Id::unique("recording-toast"))
            .anchor(
                egui::Align2::RIGHT_BOTTOM,
                egui::Vec2::splat(-theme::SPACE_20),
            )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let tone = if result.is_ok() {
                    p.success
                } else {
                    p.destructive
                };
                theme::toast_frame(p, tone).show(ui, |ui| {
                    ui.set_max_width(380.0);
                    ui.horizontal(|ui| {
                        let title = if result.is_ok() {
                            "Recording saved"
                        } else {
                            "Could not save recording"
                        };
                        ui.label(theme::semibold_text(title));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new("×").frame(false))
                                .on_hover_text("Close")
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    match result {
                        Ok(path) => {
                            let text = path.display().to_string();
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&text).small().color(p.muted_foreground),
                                )
                                .wrap(),
                            );
                            ui.add_space(theme::SPACE_4);
                            ui.horizontal(|ui| {
                                if theme::primary_button(ui, "Copy path").clicked() {
                                    close = crate::clipboard::copy(&text);
                                }
                                if theme::outline_button(ui, "Show in folder").clicked() {
                                    let _ = std::process::Command::new("explorer.exe")
                                        .arg(format!("/select,{text}"))
                                        .spawn();
                                }
                            });
                        }
                        Err(error) => {
                            ui.label(RichText::new(error).small().color(p.destructive));
                        }
                    }
                });
            })
            .response;
        let hovered = response.contains_pointer();
        if close || (!hovered && shown.elapsed() > Duration::from_secs(10)) {
            self.test_state.saved = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}
