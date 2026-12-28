//! Shared Hush colours and controls for Windows light and dark themes.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Response,
    RichText, Sense, Stroke, StrokeKind, TextStyle, Theme, Ui, Vec2,
};
use std::sync::Arc;

pub const SPACE_4: f32 = 4.0;
pub const SPACE_8: f32 = 8.0;
pub const SPACE_12: f32 = 12.0;
pub const SPACE_16: f32 = 16.0;
pub const SPACE_20: f32 = 20.0;
pub const SPACE_24: f32 = 24.0;
pub const SPACE_32: f32 = 32.0;
pub const CONTROL: f32 = 34.0;
pub const COMPACT: f32 = 28.0;
pub const CONTROL_RADIUS: u8 = 6;
pub const CARD_RADIUS: u8 = 8;
pub const SHEET_RADIUS: u8 = 10;
// egui caps corner radii at 255, enough to round both ends of any chip.
pub const PILL_RADIUS: u8 = u8::MAX;
pub const BODY: f32 = 14.0;
pub const SECONDARY: f32 = 12.0;
pub const METADATA: f32 = 11.0;
pub const SECTION: f32 = 16.0;
pub const TITLE: f32 = 30.0;
pub const ICON: f32 = 16.0;
pub const SIDEBAR: f32 = 176.0;
pub const COLLAPSED_SIDEBAR: f32 = 56.0;
pub const MAX_CONTENT: f32 = 1320.0;

pub fn margin(size: f32) -> Margin {
    Margin::same(size as i8)
}

pub fn page_padding(width: f32) -> i8 {
    (width * 0.03).clamp(SPACE_20, SPACE_32 + SPACE_8).round() as i8
}

const fn color(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Semantic colours for the current theme.
#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    pub raised: Color32,
    pub muted: Color32,
    /// Empty part of a slider rail, meter or switch (visible on the card).
    pub track: Color32,
    pub border: Color32,
    pub control_border: Color32,
    /// Inputs and selects (`field`).
    pub field: Color32,
    /// Fill behind accent states (`accent-soft`).
    pub accent_soft: Color32,
    pub foreground: Color32,
    pub muted_foreground: Color32,
    pub primary: Color32,
    pub primary_foreground: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub destructive: Color32,
}

pub const DARK: Palette = Palette {
    background: color(0x111113),
    sidebar: color(0x171719),
    card: color(0x1a1a1d),
    raised: color(0x252529),
    muted: color(0x2e2e33),
    track: color(0x44444c),
    border: color(0x333338),
    control_border: color(0x72727a),
    field: color(0x141416),
    accent_soft: color(0x173b46),
    foreground: color(0xf5f5f6),
    muted_foreground: color(0xb0b0b9),
    primary: color(0x55c9dc),
    primary_foreground: color(0x071b21),
    success: color(0x91d8ad),
    warning: color(0xf5ca76),
    destructive: color(0xffa5ac),
};

pub const LIGHT: Palette = Palette {
    background: color(0xf3f3f6),
    sidebar: color(0xebebf0),
    card: Color32::WHITE,
    raised: color(0xf2f2f5),
    muted: color(0xe5e5eb),
    track: color(0xd4d4dc),
    border: color(0xdadae1),
    control_border: color(0x84848f),
    field: Color32::WHITE,
    accent_soft: color(0xdcf1f5),
    foreground: color(0x17171b),
    muted_foreground: color(0x595965),
    primary: color(0x0b7487),
    primary_foreground: Color32::WHITE,
    success: color(0x1d7340),
    warning: color(0x8a5a00),
    destructive: color(0xb3261e),
};

pub fn palette(ui: &Ui) -> Palette {
    let base = if ui.visuals().dark_mode { DARK } else { LIGHT };
    Palette {
        primary: ui.visuals().hyperlink_color,
        primary_foreground: ui.visuals().selection.stroke.color,
        ..base
    }
}

pub fn accent(ctx: &egui::Context, chosen: Option<[u8; 3]>) {
    for (theme, mut p, dark) in [(Theme::Dark, DARK, true), (Theme::Light, LIGHT, false)] {
        if let Some([r, g, b]) = chosen {
            let custom = Color32::from_rgb(r, g, b);
            // Keep focus and links visible in both themes, even with extreme colours.
            let ink = p.foreground;
            let mut adjusted = custom;
            for _ in 0..16 {
                if contrast(adjusted, p.background) >= 4.5 && contrast(adjusted, p.card) >= 4.5 {
                    break;
                }
                adjusted = adjusted.lerp_to_gamma(ink, 0.25);
            }
            p.primary = adjusted;
            p.accent_soft = p
                .card
                .lerp_to_gamma(adjusted, if dark { 0.25 } else { 0.15 });
            p.primary_foreground = if contrast(adjusted, Color32::WHITE) >= 4.5 {
                Color32::WHITE
            } else {
                Color32::BLACK
            };
        }
        ctx.set_visuals_of(theme, visuals_for(p, dark));
    }
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let linear = |v: u8| {
            let n = f32::from(v) / 255.0;
            if n <= 0.04045 {
                n / 12.92
            } else {
                ((n + 0.055) / 1.055).powf(2.4)
            }
        };
        linear(c.r()) * 0.2126 + linear(c.g()) * 0.7152 + linear(c.b()) * 0.0722
    };
    let (x, y) = (light(a), light(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

pub const SEMIBOLD: &str = "semibold";

fn semibold() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// Segoe UI (Windows' UI font) when available; egui's bundled fonts remain
/// as fallbacks for symbols.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let read = |name: &str| std::fs::read(format!(r"C:\Windows\Fonts\{name}")).ok();
    // Windows 11: Segoe UI Variable, one variable file for both weights.
    if let Some(variable) = read("SegUIVar.ttf") {
        let weight = |wght: f32| egui::FontTweak {
            coords: egui::epaint::text::VariationCoords::new([("wght", wght)]),
            ..Default::default()
        };
        fonts.font_data.insert(
            "segoe".into(),
            Arc::new(FontData::from_owned(variable.clone()).tweak(weight(400.0))),
        );
        fonts.font_data.insert(
            "segoe-semibold".into(),
            Arc::new(FontData::from_owned(variable).tweak(weight(600.0))),
        );
        let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
        let mut semibold_stack = proportional.clone();
        proportional.insert(0, "segoe".into());
        semibold_stack.insert(0, "segoe-semibold".into());
        fonts.families.insert(semibold(), semibold_stack);
        ctx.set_fonts(fonts);
        return;
    }
    // Windows 10: the static Segoe UI files.
    if let Some(regular) = read("segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe".into(), Arc::new(FontData::from_owned(regular)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe".into());
    }
    let mut semibold_stack = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(bold) = read("seguisb.ttf") {
        fonts.font_data.insert(
            "segoe-semibold".into(),
            Arc::new(FontData::from_owned(bold)),
        );
        semibold_stack.insert(0, "segoe-semibold".into());
    }
    fonts.families.insert(semibold(), semibold_stack);
    ctx.set_fonts(fonts);
}

fn visuals_for(p: Palette, dark: bool) -> egui::Visuals {
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let radius = CornerRadius::same(CONTROL_RADIUS);
    v.panel_fill = p.sidebar;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(CARD_RADIUS);
    v.extreme_bg_color = p.field;
    v.faint_bg_color = p.raised;
    v.code_bg_color = p.muted;
    v.hyperlink_color = p.primary;
    v.selection.bg_fill = p.primary;
    v.selection.stroke = Stroke::new(1.0, p.primary_foreground);
    v.override_text_color = Some(p.foreground);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.card;
    w.noninteractive.weak_bg_fill = p.card;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.foreground);
    w.noninteractive.corner_radius = radius;
    // Outline-style controls at rest; slider rails use `bg_fill`.
    w.inactive.bg_fill = p.track;
    w.inactive.weak_bg_fill = p.card;
    w.inactive.bg_stroke = Stroke::new(1.0, p.control_border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.foreground);
    w.inactive.corner_radius = radius;
    w.hovered.bg_fill = p.track;
    w.hovered.weak_bg_fill = p.raised;
    w.hovered.bg_stroke = Stroke::new(1.0, p.control_border);
    w.hovered.fg_stroke = Stroke::new(1.0, p.foreground);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;
    w.active.bg_fill = p.track;
    w.active.weak_bg_fill = p.muted;
    w.active.bg_stroke = Stroke::new(1.0, p.primary);
    w.active.fg_stroke = Stroke::new(1.0, p.foreground);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;
    w.open = w.active;
    v
}

pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_theme(egui::ThemePreference::System);
    accent(ctx, None);
    for theme in [Theme::Dark, Theme::Light] {
        ctx.style_mut_of(theme, |style| {
            style.spacing.item_spacing = Vec2::splat(SPACE_8);
            style.spacing.button_padding = Vec2::new(SPACE_12, SPACE_8);
            style.spacing.interact_size = Vec2::new(76.0, CONTROL);
            style.spacing.slider_width = 224.0;
            style.spacing.combo_width = 248.0;
            style.text_styles = [
                (TextStyle::Heading, FontId::new(TITLE, semibold())),
                (TextStyle::Body, FontId::new(BODY, FontFamily::Proportional)),
                (
                    TextStyle::Button,
                    FontId::new(BODY, FontFamily::Proportional),
                ),
                (
                    TextStyle::Small,
                    FontId::new(SECONDARY, FontFamily::Proportional),
                ),
                (
                    TextStyle::Monospace,
                    FontId::new(SECONDARY, FontFamily::Monospace),
                ),
            ]
            .into();
        });
    }
}

pub fn toast_frame(p: Palette, tone: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(p.card.lerp_to_gamma(tone, 0.07))
        .stroke(Stroke::new(1.0, p.border.lerp_to_gamma(tone, 0.40)))
        .corner_radius(CARD_RADIUS)
        .inner_margin(margin(SPACE_16))
        .shadow(egui::Shadow {
            offset: [0, SPACE_4 as i8],
            blur: SPACE_16 as u8,
            spread: 0,
            color: Color32::from_black_alpha(80),
        })
}

pub fn inspect_label(ui: &mut Ui, label: RichText, full: &str) {
    let response = ui.add(egui::Label::new(label).truncate().sense(Sense::click()));
    if response.has_focus() && !response.clicked() {
        egui::Tooltip::for_widget(&response).show(|ui| {
            ui.label(full);
        });
    } else {
        response.clone().on_hover_text(full);
    }
    egui::Popup::from_toggle_button_response(&response).show(|ui| {
        ui.set_max_width(280.0);
        ui.label(full);
    });
}

/// Segmented control: the options sit together on one tinted track and the
/// selected one is a raised pill. 34 px tall overall. Returns the option
/// that was clicked, if it differs from `current`.
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, current: T, options: &[(T, &str)]) -> Option<T> {
    let p = palette(ui);
    let dark = ui.visuals().dark_mode;
    let (track, pill) = if dark {
        (p.raised, p.muted.lerp_to_gamma(p.foreground, 0.06))
    } else {
        (p.muted, p.card)
    };
    let mut picked = None;
    egui::Frame::new()
        .fill(track)
        .corner_radius(CARD_RADIUS)
        .inner_margin(margin(SPACE_4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = SPACE_4;
                ui.spacing_mut().button_padding = Vec2::new(SPACE_12, 0.0);
                // Inside a right-aligned row egui lays items out right to
                // left; walk the options backwards so they still read in order.
                let rtl = ui.layout().main_dir() == egui::Direction::RightToLeft;
                let ordered: Vec<_> = if rtl {
                    options.iter().rev().collect()
                } else {
                    options.iter().collect()
                };
                for &(value, label) in ordered {
                    let selected = value == current;
                    let text = if selected {
                        RichText::new(label).family(semibold()).color(p.foreground)
                    } else {
                        RichText::new(label).color(p.muted_foreground)
                    };
                    let mut button = egui::Button::selectable(selected, text)
                        .min_size(Vec2::new(0.0, COMPACT - 2.0))
                        .corner_radius(CONTROL_RADIUS)
                        .frame_when_inactive(selected);
                    if selected {
                        button = button.fill(pill).stroke(Stroke::new(
                            1.0,
                            if dark { Color32::TRANSPARENT } else { p.border },
                        ));
                    }
                    let response = ui
                        .add(button)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.has_focus() {
                        ui.painter().rect_stroke(
                            response.rect,
                            CONTROL_RADIUS,
                            Stroke::new(2.0, p.primary),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if response.clicked() && !selected {
                        picked = Some(value);
                    }
                }
            });
        });
    picked
}

pub fn accent_picker(ui: &mut Ui, rgb: &mut [u8; 3]) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.x = COMPACT;
        ui.color_edit_button_srgb(rgb)
            .on_hover_text("Choose an accent colour")
    })
    .inner
}

pub fn two_columns(ui: &mut Ui, show: impl FnOnce(&mut [Ui])) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = SPACE_16;
        ui.columns(2, |columns| {
            for column in columns.iter_mut() {
                column.spacing_mut().item_spacing.x = SPACE_8;
            }
            show(columns);
        });
    });
}

pub fn compact<R>(ui: &mut Ui, show: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        let spacing = ui.spacing_mut();
        spacing.interact_size.y = COMPACT;
        spacing.button_padding.y = SPACE_4;
        show(ui)
    })
    .inner
}

// ---------------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------------

/// Page title with a muted description underneath.
pub fn page_header(ui: &mut Ui, title: &str, description: &str) {
    let p = palette(ui);
    ui.add_space(SPACE_8);
    ui.label(RichText::new(title).heading());
    ui.add_space(SPACE_4);
    ui.label(RichText::new(description).color(p.muted_foreground));
    ui.add_space(SPACE_8);
    ui.add(egui::Separator::default().spacing(2.0));
    ui.add_space(SPACE_16);
}

/// Bordered card with optional title and description.
pub fn card<R>(
    ui: &mut Ui,
    title: Option<&str>,
    description: Option<&str>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let p = palette(ui);
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .inner_margin(margin(SPACE_16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(title) = title {
                ui.label(RichText::new(title).family(semibold()).size(SECTION));
            }
            if let Some(description) = description {
                ui.label(RichText::new(description).color(p.muted_foreground).small());
            }
            if title.is_some() || description.is_some() {
                ui.add_space(SPACE_12);
            }
            add(ui)
        })
        .inner
}

/// Settings row: title + muted description on the left, a small control
/// (switch, button) on the right.
pub fn row<R>(
    ui: &mut Ui,
    title: &str,
    description: &str,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    row_sized(ui, title, description, 140.0, control)
}

/// Width reserved for a slider with its value box.
pub const SLIDER_WIDTH: f32 = 340.0;
/// Width reserved for a drop-down.
pub const COMBO_WIDTH: f32 = 290.0;

/// Settings row reserving `control_width` on the right for the control.
pub fn row_sized<R>(
    ui: &mut Ui,
    title: &str,
    description: &str,
    control_width: f32,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let p = palette(ui);
    let label = |ui: &mut Ui| {
        ui.label(RichText::new(title).family(semibold()));
        if !description.is_empty() {
            ui.label(RichText::new(description).color(p.muted_foreground).small());
        }
    };
    compact(ui, |ui| {
        if ui.available_width() < control_width + 162.0 {
            label(ui);
            ui.add_space(4.0);
            let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
            return ui
                .allocate_ui_with_layout(
                    size,
                    egui::Layout::right_to_left(egui::Align::Center),
                    control,
                )
                .inner;
        }
        ui.horizontal(|ui| {
            let text_width = ui.available_width() - control_width - 12.0;
            ui.vertical(|ui| {
                ui.set_width(text_width);
                label(ui);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), control)
                .inner
        })
        .inner
    })
}

pub fn separator(ui: &mut Ui) {
    let p = palette(ui);
    ui.add_space(SPACE_8);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.border);
    ui.add_space(SPACE_8);
}

/// shadcn-style switch. Returns a response that is `changed()` on toggle.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let p = palette(ui);
    let size = Vec2::new(40.0, ui.spacing().interact_size.y);
    let (hit, mut response) = ui.allocate_exact_size(size, Sense::click());
    let rect = egui::Rect::from_center_size(hit.center(), Vec2::new(size.x, 20.0));
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let enabled = ui.is_enabled();
    let track = if *on { p.primary } else { p.track };
    let track = if enabled {
        track
    } else {
        track.gamma_multiply(0.5)
    };
    let radius = rect.height() / 2.0;
    ui.painter().rect(
        rect,
        radius,
        track,
        if enabled && !*on {
            Stroke::new(1.0, p.muted_foreground)
        } else {
            Stroke::NONE
        },
        StrokeKind::Inside,
    );
    let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
    let knob = if ui.visuals().dark_mode && !*on {
        p.foreground.gamma_multiply(0.9)
    } else {
        Color32::WHITE
    };
    ui.painter()
        .circle_filled(egui::pos2(knob_x, rect.center().y), radius - 3.0, knob);
    // Keyboard focus (Tab, then Space or Enter toggles it).
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(3.0),
            radius + 3.0,
            Stroke::new(2.0, p.primary),
            StrokeKind::Outside,
        );
    }
    // Screen readers announce it as an on/off switch.
    let state = *on;
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, enabled, state, label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub const MIC_POSITION_WIDTH: f32 = 136.0;

/// Setup can also leave the previously saved position alone.
pub fn mic_position(ui: &mut Ui, desk_mic: &mut Option<bool>, keep_saved: bool) {
    egui::ComboBox::from_id_salt("mic_position")
        .width(MIC_POSITION_WIDTH)
        .selected_text(match desk_mic {
            Some(true) => "On the desk",
            Some(false) => "Near my mouth",
            None => "Keep saved position",
        })
        .show_ui(ui, |ui| {
            if keep_saved {
                ui.selectable_value(desk_mic, None, "Keep saved position");
            }
            ui.selectable_value(desk_mic, Some(false), "Near my mouth");
            ui.selectable_value(desk_mic, Some(true), "On the desk");
        });
}

/// Primary action button: inverse neutral per the family default —
/// background and border `text`, foreground `bg` — with hover/press steps
/// toward the soft neutral and a 2 px accent focus ring. One per screen,
/// for the main action. A custom accent leaves these resting colors
/// unchanged; teal stays reserved for focus, selection and emphasis.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    let enabled = ui.is_enabled();
    let rest = if enabled {
        p.foreground
    } else {
        p.foreground.gamma_multiply(0.55)
    };
    let hover = rest.lerp_to_gamma(p.muted, 0.16);
    let press = rest.lerp_to_gamma(p.muted, 0.34);
    let ink = if enabled {
        p.background
    } else {
        p.muted_foreground
    };
    let response = ui
        .scope(|ui| {
            let w = &mut ui.visuals_mut().widgets;
            for (state, fill) in [
                (&mut w.inactive, rest),
                (&mut w.hovered, hover),
                (&mut w.active, press),
            ] {
                // Button frames read `weak_bg_fill`; `bg_fill` is set too so
                // the override holds whichever the style resolves.
                state.bg_fill = fill;
                state.weak_bg_fill = fill;
                state.bg_stroke = Stroke::new(1.0, fill);
                state.fg_stroke = Stroke::new(1.0, ink);
            }
            w.open = w.active;
            ui.add(
                egui::Button::new(RichText::new(text).color(ink).family(semibold()))
                    .corner_radius(CornerRadius::same(CONTROL_RADIUS)),
            )
        })
        .inner;
    if response.has_focus() {
        // Family focus contract: 2 px accent ring at a 2 px offset.
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CONTROL_RADIUS + 2,
            Stroke::new(2.0, p.primary),
            StrokeKind::Outside,
        );
    }
    response
}

/// Outline button.
pub fn outline_button(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    ui.add(
        egui::Button::new(text)
            .fill(p.card)
            .stroke(Stroke::new(1.0, p.control_border))
            .corner_radius(CornerRadius::same(CONTROL_RADIUS)),
    )
}

/// Destructive outline button (e.g. Remove).
pub fn destructive_button(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    ui.add(
        egui::Button::new(RichText::new(text).color(p.destructive))
            .fill(p.card)
            .stroke(Stroke::new(1.0, p.control_border))
            .corner_radius(CornerRadius::same(CONTROL_RADIUS)),
    )
}

/// Small pill with a coloured dot, e.g. "● Running".
pub fn badge(ui: &mut Ui, color: Color32, text: &str) -> egui::Response {
    let p = palette(ui);
    egui::Frame::new()
        .fill(
            p.muted
                .gamma_multiply(if ui.visuals().dark_mode { 0.6 } else { 1.0 }),
        )
        .corner_radius(CornerRadius::same(PILL_RADIUS))
        .inner_margin(Margin::symmetric(SPACE_8 as i8, SPACE_4 as i8))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, color);
                ui.label(RichText::new(text).small().family(semibold()));
            });
        })
        .response
}

/// Muted helper text.
pub fn hint(ui: &mut Ui, text: &str) {
    let p = palette(ui);
    ui.label(RichText::new(text).small().color(p.muted_foreground));
}

pub fn semibold_text(text: &str) -> RichText {
    RichText::new(text).family(semibold())
}
