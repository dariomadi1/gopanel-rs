//! Visual design system for the desktop app.
//!
//! The goal is a dense, calm, enterprise control-plane look: a dark shell,
//! clear hierarchy, restrained accent color, rounded cards, and line icons.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontFamily, FontId, Margin, Painter, Pos2, Rect, Response,
    RichText, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, Vec2,
};
use std::f32::consts::TAU;

// ---------------------------------------------------------------------------
// Palette and global style
// ---------------------------------------------------------------------------

pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub panel2: Color32,
    pub input: Color32,
    pub border: Color32,
    pub divider: Color32,
    pub hover: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_dim: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

impl Palette {
    pub fn for_mode(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                bg: Color32::from_rgb(11, 15, 20),
                panel: Color32::from_rgb(21, 26, 34),
                panel2: Color32::from_rgb(27, 33, 43),
                input: Color32::from_rgb(14, 18, 25),
                border: Color32::from_rgba_unmultiplied(255, 255, 255, 68),
                divider: Color32::from_rgba_unmultiplied(255, 255, 255, 110),
                hover: Color32::from_rgb(35, 43, 55),
                text: Color32::from_rgb(234, 238, 246),
                muted: Color32::from_rgb(154, 165, 182),
                accent: Color32::from_rgb(59, 130, 246),
                accent_dim: Color32::from_rgb(30, 58, 95),
                success: Color32::from_rgb(52, 199, 123),
                warning: Color32::from_rgb(245, 166, 35),
                danger: Color32::from_rgb(239, 91, 91),
            }
        } else {
            Self {
                dark,
                bg: Color32::from_rgb(243, 245, 249),
                panel: Color32::from_rgb(255, 255, 255),
                panel2: Color32::from_rgb(248, 250, 253),
                input: Color32::from_rgb(246, 249, 253),
                border: Color32::from_rgb(214, 220, 230),
                divider: Color32::from_rgb(214, 220, 230),
                hover: Color32::from_rgb(238, 242, 248),
                text: Color32::from_rgb(24, 30, 41),
                muted: Color32::from_rgb(92, 103, 120),
                accent: Color32::from_rgb(37, 99, 235),
                accent_dim: Color32::from_rgb(219, 231, 255),
                success: Color32::from_rgb(22, 163, 74),
                warning: Color32::from_rgb(217, 119, 6),
                danger: Color32::from_rgb(220, 38, 38),
            }
        }
    }
}

pub fn palette_for(ui: &Ui) -> Palette {
    Palette::for_mode(ui.visuals().dark_mode)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FontSize {
    #[default]
    Small,
    Medium,
    Large,
}

impl FontSize {
    pub const ALL: [FontSize; 3] = [FontSize::Small, FontSize::Medium, FontSize::Large];

    pub fn label(self) -> &'static str {
        match self {
            FontSize::Small => "Small",
            FontSize::Medium => "Medium",
            FontSize::Large => "Large",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            FontSize::Small => "S",
            FontSize::Medium => "M",
            FontSize::Large => "L",
        }
    }

    /// Point delta added to every font size across the app.
    /// Small = 14pt (+0), Medium = 16pt (+2), Large = 18pt (+4).
    pub fn delta(self) -> f32 {
        match self {
            FontSize::Small => 0.0,
            FontSize::Medium => 2.0,
            FontSize::Large => 4.0,
        }
    }

    pub fn body_pt(self) -> f32 {
        14.0 + self.delta()
    }

    pub fn id(self) -> &'static str {
        match self {
            FontSize::Small => "small",
            FontSize::Medium => "medium",
            FontSize::Large => "large",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "small" | "s" => Some(FontSize::Small),
            "medium" | "m" => Some(FontSize::Medium),
            "large" | "l" => Some(FontSize::Large),
            _ => None,
        }
    }

    pub fn increase(self) -> Self {
        match self {
            FontSize::Small => FontSize::Medium,
            FontSize::Medium | FontSize::Large => FontSize::Large,
        }
    }

    pub fn decrease(self) -> Self {
        match self {
            FontSize::Small | FontSize::Medium => FontSize::Small,
            FontSize::Large => FontSize::Medium,
        }
    }
}

/// Returns the active text-size delta in points (+0 for Small, +2 for Medium, +4 for Large).
pub fn font_delta(ui: &Ui) -> f32 {
    let body = ui
        .style()
        .text_styles
        .get(&TextStyle::Body)
        .map(|f| f.size)
        .unwrap_or(14.0);
    (body - 14.0).max(0.0)
}

/// Scales an explicit base font size according to the active application-wide `FontSize`.
pub fn fs(ui: &Ui, base: f32) -> f32 {
    base + font_delta(ui)
}

pub fn apply(ctx: &egui::Context, dark: bool, font_size: FontSize) {
    let d = font_size.delta();
    ctx.set_zoom_factor(1.0);
    let dark_palette = Palette::for_mode(true);
    let light_palette = Palette::for_mode(false);
    ctx.set_visuals_of(egui::Theme::Dark, build_visuals(&dark_palette));
    ctx.set_visuals_of(egui::Theme::Light, build_visuals(&light_palette));
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = Vec2::new(10.0, 9.0);
        style.spacing.button_padding = Vec2::new(14.0, 8.0);
        style.spacing.interact_size = Vec2::new(0.0, 32.0 + d * 1.5);
        style.spacing.indent = 18.0;
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.animation_time = 0.15;
        style.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(26.0 + d, FontFamily::Proportional),
            ),
            (
                TextStyle::Body,
                FontId::new(14.0 + d, FontFamily::Proportional),
            ),
            (
                TextStyle::Button,
                FontId::new(14.0 + d, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(11.5 + d, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.0 + d, FontFamily::Monospace),
            ),
        ]
        .into();
    });
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
}

fn build_visuals(p: &Palette) -> egui::Visuals {
    let mut visuals = if p.dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = p.dark;
    visuals.panel_fill = p.bg;
    visuals.window_fill = p.panel;
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.extreme_bg_color = p.input;
    visuals.text_edit_bg_color = Some(p.input);
    visuals.faint_bg_color = p.panel2;
    visuals.code_bg_color = p.panel2;
    visuals.weak_text_color = Some(p.muted);
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;
    visuals.striped = true;
    visuals.slider_trailing_fill = true;
    visuals.window_highlight_topmost = false;
    let shadow_color = if p.dark {
        Color32::from_black_alpha(90)
    } else {
        Color32::from_black_alpha(28)
    };
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: shadow_color,
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: shadow_color,
    };

    visuals.widgets.noninteractive.bg_fill = p.panel;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.divider);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    visuals.widgets.inactive.bg_fill = p.panel2;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.inactive.weak_bg_fill = p.panel2;

    visuals.widgets.hovered.bg_fill = p.hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.weak_bg_fill = p.hover;

    visuals.widgets.active.bg_fill = p.accent_dim;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);
    visuals.widgets.active.weak_bg_fill = p.accent_dim;

    visuals.widgets.open.bg_fill = p.panel;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    visuals
}

// ---------------------------------------------------------------------------
// Surfaces and controls
// ---------------------------------------------------------------------------

pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> Response {
    let p = palette_for(ui);
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(12))
        .shadow(egui::epaint::Shadow {
            offset: [0, 2],
            blur: if p.dark { 10 } else { 8 },
            spread: 0,
            color: Color32::from_black_alpha(if p.dark { 38 } else { 14 }),
        })
        .inner_margin(Margin::same(16))
        .show(ui, add)
        .response
}

pub fn subtle_card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> Response {
    let p = palette_for(ui);
    egui::Frame::new()
        .fill(p.panel2)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, add)
        .response
}

/// Anchored surface for top-of-page action bars so controls feel organized and separated.
pub fn toolbar(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> Response {
    let p = palette_for(ui);
    egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        })
        .response
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerKind {
    Info,
    Success,
    Warning,
    Danger,
}

/// Structured callout banner with an accent stripe, icon, title, and detail text.
pub fn banner(ui: &mut Ui, kind: BannerKind, title: &str, detail: &str) {
    let p = palette_for(ui);
    let (color, icon) = match kind {
        BannerKind::Info => (p.accent, Icon::Dot),
        BannerKind::Success => (p.success, Icon::Check),
        BannerKind::Warning => (p.warning, Icon::Warning),
        BannerKind::Danger => (p.danger, Icon::Warning),
    };
    egui::Frame::new()
        .fill(color.gamma_multiply(0.10))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.42)))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
                    icon,
                    color,
                );
                ui.vertical(|ui| {
                    if !title.is_empty() {
                        ui.label(
                            RichText::new(title)
                                .size(fs(ui, 12.0))
                                .strong()
                                .color(color),
                        );
                    }
                    if !detail.is_empty() {
                        ui.label(
                            RichText::new(detail)
                                .size(fs(ui, 11.5))
                                .color(if title.is_empty() { color } else { p.text }),
                        );
                    }
                });
            });
        });
}

/// Compact KPI tile with a tinted icon badge, label, prominent value, and muted caption.
pub fn kpi_card(ui: &mut Ui, icon: Icon, label: &str, value: &str, detail: &str, accent: Color32) {
    let p = palette_for(ui);
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, 8, accent.gamma_multiply(0.15));
            paint_icon(
                ui.painter(),
                Rect::from_center_size(rect.center(), Vec2::splat(17.0)),
                icon,
                accent,
            );
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(label.to_ascii_uppercase())
                        .size(fs(ui, 9.5))
                        .strong()
                        .color(p.muted),
                );
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(value)
                            .size(fs(ui, 18.0))
                            .strong()
                            .color(p.text),
                    );
                    if !detail.is_empty() {
                        ui.label(RichText::new(detail).size(fs(ui, 10.5)).color(p.muted));
                    }
                });
            });
        });
    });
}

/// Small tinted icon badge for card section headers.
pub fn badge_icon(ui: &mut Ui, icon: Icon, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, 6, color.gamma_multiply(0.15));
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(13.0)),
        icon,
        color,
    );
}

pub fn primary_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    primary_button_enabled(ui, true, label)
}

pub fn primary_button_enabled(ui: &mut Ui, enabled: bool, label: impl Into<String>) -> Response {
    let p = palette_for(ui);
    let h = 32.0 + font_delta(ui) * 1.5;
    let resp = ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label.into()).color(Color32::WHITE).strong())
            .fill(p.accent)
            .corner_radius(CornerRadius::same(8))
            .min_size(Vec2::new(0.0, h)),
    );
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn danger_button(ui: &mut Ui, label: impl Into<String>) -> Response {
    let p = palette_for(ui);
    let h = 32.0 + font_delta(ui) * 1.5;
    ui.add(
        egui::Button::new(RichText::new(label.into()).color(p.danger).strong())
            .fill(p.danger.gamma_multiply(0.12))
            .stroke(Stroke::new(1.0, p.danger.gamma_multiply(0.5)))
            .corner_radius(CornerRadius::same(8))
            .min_size(Vec2::new(0.0, h)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn icon_button(ui: &mut Ui, icon: Icon, tooltip: &str) -> Response {
    let p = palette_for(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 8, p.hover);
    }
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
        icon,
        if response.hovered() { p.text } else { p.muted },
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

pub fn tab(ui: &mut Ui, selected: bool, label: &str) -> Response {
    let p = palette_for(ui);
    let d = font_delta(ui);
    ui.add(
        egui::Button::new(RichText::new(label).size(12.5 + d).color(if selected {
            if p.dark { Color32::WHITE } else { p.accent }
        } else {
            p.muted
        }))
        .fill(if selected {
            p.accent_dim
        } else {
            Color32::TRANSPARENT
        })
        .stroke(if selected {
            Stroke::new(1.0, p.accent)
        } else {
            Stroke::NONE
        })
        .corner_radius(7)
        .min_size(Vec2::new(0.0, 28.0 + d * 1.5)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn font_size_selector(ui: &mut Ui, current: &mut FontSize, compact: bool) -> bool {
    let p = palette_for(ui);
    let d = font_delta(ui);
    let mut changed = false;
    egui::Frame::new()
        .fill(p.panel2)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(if compact { 3 } else { 4 }, 2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for size in FontSize::ALL {
                    let selected = *current == size;
                    let text = if compact {
                        size.short_label().to_string()
                    } else {
                        format!("{} ({}pt)", size.label(), size.body_pt() as u32)
                    };
                    let font_pt = if compact { 11.5 + d * 0.5 } else { 12.5 + d };
                    let min_size = if compact {
                        Vec2::new(22.0 + d * 1.5, 24.0 + d)
                    } else {
                        Vec2::new(0.0, 28.0 + d * 1.5)
                    };
                    let tip = match size {
                        FontSize::Small => "Font size: Small (14pt · default · ⌘0)",
                        FontSize::Medium => "Font size: Medium (16pt)",
                        FontSize::Large => "Font size: Large (18pt)",
                    };
                    let resp = ui
                        .add(
                            egui::Button::new(RichText::new(text).size(font_pt).strong().color(
                                if selected {
                                    if p.dark { Color32::WHITE } else { p.accent }
                                } else {
                                    p.muted
                                },
                            ))
                            .fill(if selected {
                                p.accent_dim
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(if selected {
                                Stroke::new(1.0, p.accent)
                            } else {
                                Stroke::NONE
                            })
                            .corner_radius(6)
                            .min_size(min_size),
                        )
                        .on_hover_text(tip);
                    if resp.clicked() && *current != size {
                        *current = size;
                        changed = true;
                    }
                }
            });
        });
    changed
}

pub fn toggle(ui: &mut Ui, value: &mut bool) -> Response {
    let p = palette_for(ui);
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let how_on = ui.ctx().animate_bool_responsive(response.id, *value);
    let fill = if *value { p.accent } else { p.border };
    ui.painter().rect_filled(rect, 11, fill);
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_stroke(rect, 11, Stroke::new(1.2, p.accent), StrokeKind::Outside);
    }
    let knob_x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), how_on);
    let knob_color = if *value || !p.dark {
        Color32::WHITE
    } else {
        p.text
    };
    ui.painter()
        .circle_filled(egui::pos2(knob_x, rect.center().y), 8.0, knob_color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn status_pill(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let font_pt = fs(ui, 11.0);
    egui::Frame::new()
        .fill(color.gamma_multiply(0.14))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color).size(font_pt).strong());
        })
        .response
}

pub fn section_label(ui: &mut Ui, text: &str) {
    let p = palette_for(ui);
    ui.add_space(2.0);
    ui.label(
        RichText::new(text.to_ascii_uppercase())
            .size(fs(ui, 10.5))
            .strong()
            .color(p.muted),
    );
    ui.add_space(2.0);
}

pub fn page_header(ui: &mut Ui, title: &str, subtitle: &str) {
    let p = palette_for(ui);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(title)
                    .size(fs(ui, 26.0))
                    .strong()
                    .color(p.text),
            );
            ui.label(RichText::new(subtitle).size(fs(ui, 13.0)).color(p.muted));
        });
    });
    ui.add_space(10.0);
    let rect = ui.available_rect_before_wrap();
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.top()),
            egui::pos2(rect.right(), rect.top()),
        ],
        Stroke::new(1.0, p.divider),
    );
    ui.add_space(8.0);
}

pub fn nav_row(ui: &mut Ui, selected: bool, icon: Icon, label: &str) -> Response {
    let p = palette_for(ui);
    let d = font_delta(ui);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0 + d * 1.5), Sense::click());
    let bg = if selected {
        p.accent_dim
    } else if response.hovered() {
        p.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 8, bg);
    if selected {
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())),
            2,
            p.accent,
        );
    }
    paint_icon(
        ui.painter(),
        Rect::from_center_size(
            egui::pos2(rect.left() + 18.0, rect.center().y),
            Vec2::splat(16.0),
        ),
        icon,
        if selected { p.accent } else { p.muted },
    );
    ui.painter().text(
        egui::pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(14.0 + d),
        if selected { p.text } else { p.muted },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn nav_rail_button(ui: &mut Ui, selected: bool, icon: Icon, label: &str) -> Response {
    let p = palette_for(ui);
    let width = ui.available_width().min(46.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    let bg = if selected {
        p.accent_dim
    } else if response.hovered() {
        p.hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 9, bg);
    if selected {
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height() - 12.0))
                .translate(Vec2::new(0.0, 6.0)),
            2,
            p.accent,
        );
    }
    paint_icon(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(17.0)),
        icon,
        if selected { p.accent } else { p.muted },
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

pub fn empty_state(ui: &mut Ui, icon: Icon, title: &str, body: &str, action: Option<&str>) -> bool {
    let p = palette_for(ui);
    let mut clicked = false;
    ui.vertical_centered(|ui| {
        ui.add_space(70.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(78.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, 20, p.accent_dim.gamma_multiply(0.6));
        paint_icon(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(38.0)),
            icon,
            p.accent,
        );
        ui.add_space(16.0);
        ui.label(
            RichText::new(title)
                .size(fs(ui, 20.0))
                .strong()
                .color(p.text),
        );
        ui.add_space(4.0);
        ui.label(RichText::new(body).size(fs(ui, 13.0)).color(p.muted));
        if let Some(label) = action {
            ui.add_space(14.0);
            clicked = primary_button(ui, label).clicked();
        }
    });
    clicked
}

pub fn gauge(ui: &mut Ui, label: &str, percent: u8, detail: &str) {
    let p = palette_for(ui);
    let d = font_delta(ui);
    let percent = percent.min(100);
    let color = if percent >= 90 {
        p.danger
    } else if percent >= 75 {
        p.warning
    } else {
        p.accent
    };
    card(ui, |ui| {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(150.0 + d * 8.0, 150.0 + d * 5.0), Sense::hover());
        let painter = ui.painter();
        let center = egui::pos2(rect.center().x, rect.top() + 58.0);
        let radius = 40.0;
        painter.circle_stroke(center, radius, Stroke::new(7.0, p.panel2));
        let start = -TAU / 4.0;
        let sweep = TAU * (percent as f32 / 100.0);
        let points = arc_points(center, radius, start, sweep, 64);
        if points.len() > 1 {
            painter.add(Shape::line(points, Stroke::new(7.0, color)));
        }
        painter.text(
            center,
            Align2::CENTER_CENTER,
            format!("{percent}%"),
            FontId::proportional(21.0 + d * 0.75),
            p.text,
        );
        painter.text(
            egui::pos2(rect.center().x, rect.top() + 106.0),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(13.0 + d),
            p.text,
        );
        painter.text(
            egui::pos2(rect.center().x, rect.top() + 126.0 + d * 1.5),
            Align2::CENTER_TOP,
            detail,
            FontId::proportional(10.5 + d),
            p.muted,
        );
    });
}

fn arc_points(center: Pos2, radius: f32, start: f32, sweep: f32, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let angle = start + sweep * (i as f32 / steps as f32);
            center + Vec2::new(angle.cos(), angle.sin()) * radius
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Line icons
// ---------------------------------------------------------------------------

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Dashboard,
    Server,
    Services,
    Globe,
    Bolt,
    Code,
    Cylinder,
    Mail,
    Folder,
    Clock,
    Shield,
    Lock,
    Box,
    Layers,
    List,
    Archive,
    Download,
    Logs,
    Gear,
    Refresh,
    Plus,
    Search,
    Terminal,
    Warning,
    Check,
    Dot,
    Sun,
    Moon,
    Play,
    ChevronLeft,
    ChevronRight,
}

pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let size = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), Vec2::splat(size));
    let stroke = Stroke::new(1.7, color);
    let p =
        |x: f32, y: f32| -> Pos2 { egui::pos2(r.left() + r.width() * x, r.top() + r.height() * y) };
    let rect_line = |x0: f32, y0: f32, x1: f32, y1: f32, radius: u8| {
        painter.rect_stroke(
            Rect::from_min_max(p(x0, y0), p(x1, y1)),
            CornerRadius::same(radius),
            stroke,
            StrokeKind::Inside,
        );
    };
    match icon {
        Icon::Dashboard => {
            rect_line(0.10, 0.10, 0.43, 0.43, 2);
            rect_line(0.57, 0.10, 0.90, 0.43, 2);
            rect_line(0.10, 0.57, 0.43, 0.90, 2);
            rect_line(0.57, 0.57, 0.90, 0.90, 2);
        }
        Icon::Server => {
            rect_line(0.10, 0.18, 0.90, 0.43, 2);
            rect_line(0.10, 0.57, 0.90, 0.82, 2);
            painter.circle_filled(p(0.24, 0.31), 1.3, color);
            painter.circle_filled(p(0.24, 0.70), 1.3, color);
        }
        Icon::Services => {
            rect_line(0.10, 0.10, 0.43, 0.43, 2);
            rect_line(0.57, 0.10, 0.90, 0.43, 2);
            rect_line(0.10, 0.57, 0.43, 0.90, 2);
            painter.line_segment([p(0.57, 0.735), p(0.90, 0.735)], stroke);
            painter.line_segment([p(0.735, 0.57), p(0.735, 0.90)], stroke);
        }
        Icon::Globe => {
            painter.circle_stroke(r.center(), r.width() * 0.38, stroke);
            painter.line_segment([p(0.10, 0.50), p(0.90, 0.50)], stroke);
            painter.line_segment([p(0.50, 0.12), p(0.50, 0.88)], stroke);
        }
        Icon::Bolt => {
            painter.add(Shape::line(
                vec![
                    p(0.56, 0.08),
                    p(0.28, 0.55),
                    p(0.48, 0.55),
                    p(0.40, 0.92),
                    p(0.72, 0.43),
                    p(0.52, 0.43),
                    p(0.60, 0.08),
                ],
                stroke,
            ));
        }
        Icon::Code => {
            painter.add(Shape::line(
                vec![p(0.40, 0.22), p(0.16, 0.50), p(0.40, 0.78)],
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.60, 0.22), p(0.84, 0.50), p(0.60, 0.78)],
                stroke,
            ));
        }
        Icon::Cylinder => {
            painter.add(Shape::line(
                ellipse_points(p(0.50, 0.24), r.width() * 0.32, r.height() * 0.11),
                stroke,
            ));
            painter.line_segment([p(0.18, 0.24), p(0.18, 0.76)], stroke);
            painter.line_segment([p(0.82, 0.24), p(0.82, 0.76)], stroke);
            painter.add(Shape::line(
                ellipse_points(p(0.50, 0.76), r.width() * 0.32, r.height() * 0.11)
                    .into_iter()
                    .take(13)
                    .collect(),
                stroke,
            ));
        }
        Icon::Mail => {
            rect_line(0.08, 0.22, 0.92, 0.78, 2);
            painter.add(Shape::line(
                vec![p(0.08, 0.24), p(0.50, 0.56), p(0.92, 0.24)],
                stroke,
            ));
        }
        Icon::Folder => {
            painter.add(Shape::line(
                vec![
                    p(0.08, 0.34),
                    p(0.40, 0.34),
                    p(0.48, 0.22),
                    p(0.92, 0.22),
                    p(0.92, 0.82),
                    p(0.08, 0.82),
                    p(0.08, 0.34),
                ],
                stroke,
            ));
        }
        Icon::Clock => {
            painter.circle_stroke(r.center(), r.width() * 0.38, stroke);
            painter.line_segment([r.center(), p(0.50, 0.26)], stroke);
            painter.line_segment([r.center(), p(0.70, 0.58)], stroke);
        }
        Icon::Shield => {
            painter.add(Shape::closed_line(
                vec![
                    p(0.50, 0.08),
                    p(0.84, 0.22),
                    p(0.78, 0.62),
                    p(0.50, 0.90),
                    p(0.22, 0.62),
                    p(0.16, 0.22),
                ],
                stroke,
            ));
        }
        Icon::Lock => {
            rect_line(0.20, 0.46, 0.80, 0.88, 3);
            painter.add(Shape::line(
                vec![
                    p(0.30, 0.46),
                    p(0.30, 0.30),
                    p(0.36, 0.18),
                    p(0.50, 0.14),
                    p(0.64, 0.18),
                    p(0.70, 0.30),
                    p(0.70, 0.46),
                ],
                stroke,
            ));
        }
        Icon::Box => {
            painter.add(Shape::closed_line(
                vec![
                    p(0.50, 0.10),
                    p(0.86, 0.30),
                    p(0.86, 0.70),
                    p(0.50, 0.90),
                    p(0.14, 0.70),
                    p(0.14, 0.30),
                ],
                stroke,
            ));
            painter.line_segment([p(0.14, 0.30), p(0.50, 0.50)], stroke);
            painter.line_segment([p(0.86, 0.30), p(0.50, 0.50)], stroke);
            painter.line_segment([p(0.50, 0.50), p(0.50, 0.90)], stroke);
        }
        Icon::Layers => {
            for offset in [0.0, 0.20, 0.40] {
                painter.add(Shape::line(
                    vec![
                        p(0.50, 0.12 + offset),
                        p(0.86, 0.30 + offset),
                        p(0.50, 0.48 + offset),
                        p(0.14, 0.30 + offset),
                    ],
                    stroke,
                ));
            }
        }
        Icon::List => {
            for y in [0.24, 0.50, 0.76] {
                painter.circle_filled(p(0.18, y), 1.4, color);
                painter.line_segment([p(0.34, y), p(0.88, y)], stroke);
            }
        }
        Icon::Archive => {
            rect_line(0.10, 0.34, 0.90, 0.86, 2);
            painter.line_segment([p(0.10, 0.34), p(0.90, 0.34)], stroke);
            painter.line_segment([p(0.30, 0.22), p(0.70, 0.22)], stroke);
            painter.line_segment([p(0.42, 0.54), p(0.58, 0.54)], stroke);
        }
        Icon::Download => {
            painter.line_segment([p(0.50, 0.12), p(0.50, 0.64)], stroke);
            painter.add(Shape::line(
                vec![p(0.32, 0.46), p(0.50, 0.64), p(0.68, 0.46)],
                stroke,
            ));
            painter.line_segment([p(0.18, 0.84), p(0.82, 0.84)], stroke);
        }
        Icon::Logs => {
            rect_line(0.16, 0.10, 0.84, 0.90, 2);
            for y in [0.30, 0.46, 0.62, 0.78] {
                painter.line_segment([p(0.28, y), p(0.72, y)], stroke);
            }
        }
        Icon::Gear => {
            painter.circle_stroke(r.center(), r.width() * 0.24, stroke);
            for i in 0..8 {
                let angle = TAU * (i as f32 / 8.0);
                let inner = r.center() + Vec2::new(angle.cos(), angle.sin()) * (r.width() * 0.30);
                let outer = r.center() + Vec2::new(angle.cos(), angle.sin()) * (r.width() * 0.44);
                painter.line_segment([inner, outer], stroke);
            }
        }
        Icon::Refresh => {
            painter.add(Shape::line(
                arc_points(r.center(), r.width() * 0.36, -TAU / 4.0, TAU * 0.78, 32),
                stroke,
            ));
            painter.add(Shape::line(
                vec![p(0.70, 0.10), p(0.80, 0.26), p(0.62, 0.30)],
                stroke,
            ));
        }
        Icon::Plus => {
            painter.line_segment([p(0.50, 0.16), p(0.50, 0.84)], stroke);
            painter.line_segment([p(0.16, 0.50), p(0.84, 0.50)], stroke);
        }
        Icon::Search => {
            painter.circle_stroke(p(0.42, 0.42), r.width() * 0.27, stroke);
            painter.line_segment([p(0.63, 0.63), p(0.86, 0.86)], stroke);
        }
        Icon::Terminal => {
            painter.add(Shape::line(
                vec![p(0.14, 0.26), p(0.38, 0.50), p(0.14, 0.74)],
                stroke,
            ));
            painter.line_segment([p(0.46, 0.74), p(0.86, 0.74)], stroke);
        }
        Icon::Warning => {
            painter.add(Shape::closed_line(
                vec![p(0.50, 0.10), p(0.92, 0.86), p(0.08, 0.86)],
                stroke,
            ));
            painter.line_segment([p(0.50, 0.38), p(0.50, 0.62)], stroke);
            painter.circle_filled(p(0.50, 0.74), 1.4, color);
        }
        Icon::Check => {
            painter.add(Shape::line(
                vec![p(0.16, 0.52), p(0.40, 0.76), p(0.84, 0.26)],
                Stroke::new(2.2, color),
            ));
        }
        Icon::Dot => {
            painter.circle_filled(r.center(), r.width() * 0.28, color);
        }
        Icon::Sun => {
            painter.circle_stroke(r.center(), r.width() * 0.20, stroke);
            for i in 0..8 {
                let angle = TAU * (i as f32 / 8.0);
                let a = r.center() + Vec2::new(angle.cos(), angle.sin()) * (r.width() * 0.30);
                let b = r.center() + Vec2::new(angle.cos(), angle.sin()) * (r.width() * 0.43);
                painter.line_segment([a, b], stroke);
            }
        }
        Icon::Moon => {
            painter.add(Shape::line(
                arc_points(r.center(), r.width() * 0.36, -TAU / 3.0, TAU * 0.67, 36),
                stroke,
            ));
            painter.add(Shape::line(
                arc_points(
                    r.center() + Vec2::new(r.width() * 0.18, 0.0),
                    r.width() * 0.30,
                    -TAU / 3.0,
                    TAU * 0.67,
                    36,
                ),
                stroke,
            ));
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(
                vec![p(0.30, 0.16), p(0.30, 0.84), p(0.82, 0.50)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::ChevronLeft => {
            painter.add(Shape::line(
                vec![p(0.62, 0.22), p(0.38, 0.50), p(0.62, 0.78)],
                stroke,
            ));
        }
        Icon::ChevronRight => {
            painter.add(Shape::line(
                vec![p(0.38, 0.22), p(0.62, 0.50), p(0.38, 0.78)],
                stroke,
            ));
        }
    }
}

fn ellipse_points(center: Pos2, rx: f32, ry: f32) -> Vec<Pos2> {
    (0..=28)
        .map(|i| {
            let angle = TAU * (i as f32 / 28.0);
            center + Vec2::new(angle.cos() * rx, angle.sin() * ry)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::FontSize;

    #[test]
    fn font_size_default_is_small_at_14pt_with_2pt_steps() {
        assert_eq!(FontSize::default(), FontSize::Small);
        assert_eq!(FontSize::Small.delta(), 0.0);
        assert_eq!(FontSize::Medium.delta(), 2.0);
        assert_eq!(FontSize::Large.delta(), 4.0);
        assert_eq!(FontSize::Small.body_pt(), 14.0);
        assert_eq!(FontSize::Medium.body_pt(), 16.0);
        assert_eq!(FontSize::Large.body_pt(), 18.0);
    }

    #[test]
    fn font_size_roundtrip_and_stepping() {
        for size in FontSize::ALL {
            assert_eq!(FontSize::from_id(size.id()), Some(size));
        }
        assert_eq!(FontSize::from_id("unknown"), None);
        assert_eq!(FontSize::Small.increase(), FontSize::Medium);
        assert_eq!(FontSize::Medium.increase(), FontSize::Large);
        assert_eq!(FontSize::Large.increase(), FontSize::Large);
        assert_eq!(FontSize::Large.decrease(), FontSize::Medium);
        assert_eq!(FontSize::Medium.decrease(), FontSize::Small);
        assert_eq!(FontSize::Small.decrease(), FontSize::Small);
    }
}
