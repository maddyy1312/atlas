//! Shared reading surfaces, compact states and aligned statistics.
use eframe::egui::{self, Color32, RichText};
pub const MUTED: Color32 = Color32::from_rgb(151, 176, 189);
pub const ACCENT: Color32 = Color32::from_rgb(65, 211, 223);
pub const GREEN: Color32 = Color32::from_rgb(91, 220, 155);
pub const GOLD: Color32 = Color32::from_rgb(248, 197, 95);
pub const RED: Color32 = Color32::from_rgb(247, 124, 128);
pub fn card<R>(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let result = egui::Frame::new()
        .fill(Color32::from_rgb(6, 35, 48))
        .stroke(egui::Stroke::new(1_f32, Color32::from_rgb(30, 64, 77)))
        .inner_margin(12.)
        .corner_radius(6.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
            content(ui)
        })
        .inner;
    ui.add_space(8.);
    result
}
/// Total horizontal padding a badge adds around its text.
pub const BADGE_HORIZONTAL_PADDING: f32 = 14.0;
pub fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .inner_margin(egui::Margin::symmetric(
            (BADGE_HORIZONTAL_PADDING / 2.0) as i8,
            3,
        ))
        .corner_radius(4.)
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().strong().color(color));
        });
}
pub fn stat(ui: &mut egui::Ui, label: &str, value: impl Into<String>, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value.into()).strong().color(color));
        });
    });
}
pub fn section(ui: &mut egui::Ui, title: &str, body: &str) {
    if body.trim().is_empty() {
        return;
    }
    card(ui, |ui| {
        ui.strong(title);
        ui.add(egui::Label::new(body).wrap().halign(egui::Align::Min));
    });
}
/// Keep map labels readable against pale sand as well as dark depth shading.
pub fn map_caption(
    painter: &egui::Painter,
    pos: egui::Pos2,
    anchor: egui::Align2,
    text: &str,
    font: egui::FontId,
) {
    let galley = painter.layout_no_wrap(text.into(), font, Color32::WHITE);
    let rect = anchor.anchor_size(pos, galley.size());
    painter.rect_filled(
        rect.expand2(egui::vec2(5., 3.)),
        3.,
        Color32::from_rgba_unmultiplied(2, 17, 25, 205),
    );
    painter.galley(rect.min, galley, Color32::WHITE);
}
pub fn coordinates(ui: &mut egui::Ui, p: [f32; 3]) {
    ui.horizontal_wrapped(|ui| {
        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(p) {
            ui.label(RichText::new(axis).small().color(MUTED));
            ui.label(RichText::new(format!("{value:.1}")).monospace());
        }
    });
    if p[1].is_finite() {
        stat(
            ui,
            if p[1] > 0. { "Elevation" } else { "Depth" },
            format!("{:.1} m", p[1].abs()),
            ACCENT,
        );
    }
}

/// Keep a resizable sidebar's outer viewport independent of its content width.
/// Text wraps first; unusually wide controls remain reachable by scrolling.
pub fn sidebar_scroll<R>(
    ui: &mut egui::Ui,
    id: &str,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let width = ui.available_width();
    egui::ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        .max_width(width)
        .max_height(ui.available_height())
        .show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.spacing_mut().text_edit_width = (width - 24.).max(24.);
            ui.spacing_mut().slider_width = (width - 110.).clamp(32., 160.);
            content(ui)
        })
        .inner
}

/// A list scroll area whose viewport cannot be widened by its contents.
/// A vertical-only ScrollArea reports its content width as its minimum
/// width; inside a resizable SidePanel that lets one overflowing row expand
/// the panel frame, which egui stores and re-applies wider next frame,
/// squeezing the central panel. Scrolling both ways caps the viewport at
/// the available width and leaves any overflow reachable instead.
pub fn bounded_list_scroll<R>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash,
    max_height: Option<f32>,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let mut area = egui::ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        .max_width(ui.available_width());
    if let Some(max_height) = max_height {
        area = area.max_height(max_height);
    }
    area.show(ui, content).inner
}
