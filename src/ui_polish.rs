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
            // Frame margins sit outside this width; leave room for them.
            ui.set_width((ui.available_width() - 24.).max(0.));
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
    let value = value.into();
    let width = ui.available_width();
    let height = ui.spacing().interact_size.y;
    let gap = 8.;
    // Value is measured and shown in full; the label takes whatever is
    // left and only truncates when genuinely out of room. (A fixed 45/55
    // split truncated "Total integrity" beside a short number.)
    let value_width = (text_width(ui, &value) + 2.).min((width - gap - 40.).max(0.));
    let label_width = (width - value_width - gap).max(0.);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    paint_truncated(
        ui,
        egui::Rect::from_min_size(rect.min, egui::vec2(label_width, height)),
        RichText::new(label).color(MUTED),
        false,
    );
    paint_truncated(
        ui,
        egui::Rect::from_min_size(
            egui::pos2(rect.right() - value_width, rect.top()),
            egui::vec2(value_width, height),
        ),
        RichText::new(value).strong().color(color),
        true,
    );
}

/// Measure one line of body text without wrapping.
pub fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            egui::TextStyle::Body.resolve(ui.style()),
            Color32::WHITE,
        )
        .size()
        .x
}

/// Paint one line of text inside `rect`, truncating with an ellipsis.
/// Manual painting: `allocate_ui_at_rect` with a right-to-left layout
/// does not constrain the child width, so labels escape their rect.
pub fn paint_truncated(ui: &egui::Ui, rect: egui::Rect, text: RichText, right: bool) {
    let color = ui.style().visuals.text_color();
    let job = egui::WidgetText::from(text).into_layout_job(
        ui.style(),
        egui::FontSelection::Style(egui::TextStyle::Body),
        egui::Align::Center,
    );
    let mut job = (*job).clone();
    job.wrap.max_width = rect.width().max(0.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let x = if right {
        rect.right() - galley.size().x
    } else {
        rect.left()
    };
    let pos = egui::pos2(x, rect.center().y - galley.size().y / 2.);
    ui.painter().galley(pos, galley, color);
}

/// Label, progress bar and status text on one row with exact rects.
///
/// Percentage/status text sits outside the bar, never inside it: egui
/// paints bar text at the left edge, where the animated-bar spinner arc
/// and the minimum filled width paint over it at low progress. The label
/// truncates and the bar flexes, so nothing overlaps at any width.
pub fn bar_row(
    ui: &mut egui::Ui,
    label: Option<&str>,
    fraction: Option<f32>,
    status: &str,
    bar_height: f32,
) {
    let width = ui.available_width();
    let height = bar_height.max(ui.spacing().interact_size.y);
    let gap = 8.;
    let status_width = (text_width(ui, status) + 2.).min(width * 0.4);
    let label_width = label.map_or(0., |_| {
        (width * 0.32)
            .clamp(0., 230.)
            .min((width - status_width - gap * 2. - 80.).max(0.))
    });
    let bar_width =
        (width - status_width - label_width - gap * if label.is_some() { 2. } else { 1. }).max(24.);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let mut x = rect.left();
    if let Some(label) = label {
        let label_rect =
            egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(label_width, height));
        paint_truncated(ui, label_rect, RichText::new(label), false);
        x += label_width + gap;
    }
    let bar_rect = egui::Rect::from_min_size(
        egui::pos2(x, rect.center().y - bar_height / 2.),
        egui::vec2(bar_width, bar_height),
    );
    ui.put(
        bar_rect,
        egui::ProgressBar::new(fraction.map_or(0., |f| f.clamp(0., 1.)))
            .desired_width(bar_width)
            .desired_height(bar_height),
    );
    let status_rect = egui::Rect::from_min_size(
        egui::pos2(rect.right() - status_width, rect.top()),
        egui::vec2(status_width, height),
    );
    paint_truncated(ui, status_rect, RichText::new(status), true);
}

/// Slider whose rail flexes so rail + value + text fit the available width.
pub fn slider(ui: &mut egui::Ui, slider: egui::Slider<'_>, text_chars: usize) -> egui::Response {
    let reserved = 64. + text_chars as f32 * 7.5;
    let previous = ui.spacing().slider_width;
    ui.spacing_mut().slider_width = (ui.available_width() - reserved).clamp(48., 640.);
    let response = ui.add(slider);
    ui.spacing_mut().slider_width = previous;
    response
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
    sidebar_scroll_pill(ui, id, true, content)
}

/// `sidebar_scroll` where `pill_overlaps` says whether the floating
/// game switcher (bottom-right) can cover this panel's last rows.
/// Left-hand panels pass false: no clearance gap at their bottom.
pub fn sidebar_scroll_pill<R>(
    ui: &mut egui::Ui,
    id: &str,
    pill_overlaps: bool,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let width = ui.available_width();
    egui::ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        .max_width(width)
        .max_height(ui.available_height())
        .show(ui, |ui| {
            // Pin content to the viewport so rows size to the panel
            // instead of widening the scroll content frame by frame.
            // Full width: separators and bars span the whole column;
            // the floating scrollbar overlays the right edge.
            ui.set_width(width.max(24.));
            ui.set_max_width(width.max(24.));
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.spacing_mut().text_edit_width = (width - 24.).max(24.);
            ui.spacing_mut().slider_width = (width - 150.).clamp(32., 640.);
            let result = content(ui);
            if pill_overlaps {
                // The floating game switcher overlays the bottom-right;
                // pad so the last rows can scroll clear of it.
                ui.add_space(crate::game_profile::switcher_clearance());
            }
            result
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

/// A collapsible section whose body height the user can drag-resize.
/// Height persists in egui memory; the body scrolls internally (bounded
/// both ways, so content can never widen or black out the panel). The
/// divider under the section is the separator between stacked sections:
/// callers must not add `ui.separator()` between resizable sections.
pub fn resizable_section<R>(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    default_height: f32,
    min_height: f32,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    resizable_section_state(
        ui,
        id,
        title,
        default_height,
        min_height,
        true,
        None,
        content,
    )
    .0
}

/// `resizable_section` with explicit default/override open state (for
/// Expand/Collapse-all controls). Returns the body result and whether
/// the header was clicked this frame.
#[allow(clippy::too_many_arguments)]
pub fn resizable_section_state<R>(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    default_height: f32,
    min_height: f32,
    default_open: bool,
    open: Option<bool>,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> (Option<R>, bool) {
    resizable_section_enabled(
        ui,
        id,
        title,
        default_height,
        min_height,
        default_open,
        open,
        true,
        None,
        content,
    )
}

/// Like `resizable_section_state`, but a disabled section cannot be
/// expanded: greyed header, forced closed, optional hint beside the title.
#[allow(clippy::too_many_arguments)]
pub fn resizable_section_enabled<R>(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    default_height: f32,
    min_height: f32,
    default_open: bool,
    open: Option<bool>,
    enabled: bool,
    hint: Option<&str>,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> (Option<R>, bool) {
    let height_id = ui.make_persistent_id(("resizable-section-height", id));
    let mut height = ui
        .ctx()
        .data_mut(|data| data.get_persisted::<f32>(height_id))
        .unwrap_or(default_height)
        .clamp(min_height, 900.);
    // Never let a persisted height push following sections off a
    // non-scrolling panel; the stored height itself is kept.
    let available = ui.available_height();
    let shown_height = if available.is_finite() {
        height.min((available - 64.).max(min_height))
    } else {
        height
    };
    let mut result = None;
    let heading = match hint {
        Some(hint) if !enabled => format!("{title} — {hint}"),
        _ => title.to_owned(),
    };
    let response = ui
        .add_enabled_ui(enabled, |ui| {
            egui::CollapsingHeader::new(heading)
                .id_salt(("resizable-section", id))
                .default_open(default_open && enabled)
                .open(if enabled { open } else { Some(false) })
                .show(ui, |ui| {
                    result = Some(
                        egui::ScrollArea::both()
                            .id_salt(("resizable-section-scroll", id))
                            .auto_shrink([false, false])
                            .max_width(ui.available_width())
                            .max_height(shown_height)
                            .show(ui, |ui| {
                                ui.set_width((ui.available_width() - 14.).max(24.));
                                ui.set_max_width((ui.available_width() - 14.).max(24.));
                                content(ui)
                            })
                            .inner,
                    );
                })
        })
        .inner;
    // Drag divider under the section, rendered whether open or closed so
    // it can serve as the one separator line between stacked sections.
    let (rect, divider) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.), egui::Sense::drag());
    let hovered = divider.hovered() || divider.dragged();
    let separator = ui.style().visuals.widgets.noninteractive.bg_stroke;
    ui.painter().line_segment(
        [
            egui::pos2(rect.left(), rect.center().y),
            egui::pos2(rect.right(), rect.center().y),
        ],
        if hovered {
            egui::Stroke::new(2.5_f32, ACCENT)
        } else {
            separator
        },
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if divider.dragged() {
        height = (height + divider.drag_delta().y).clamp(min_height, 900.);
        ui.ctx()
            .data_mut(|data| data.insert_persisted(height_id, height));
    }
    divider.on_hover_text("Drag to resize section");
    (result, response.header_response.clicked())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_width_measures() {
        let ctx = egui::Context::default();
        let mut width = 0.;
        for _ in 0..3 {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400., 200.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        width = text_width(ui, "Preparing…");
                    });
                },
            );
        }
        assert!(width > 40., "width {width}");
    }

    #[test]
    fn stat_and_slider_fit_narrow_sidebar() {
        let ctx = egui::Context::default();
        let mut depth = 0f32;
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(280., 300.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        sidebar_scroll(ui, "test-sidebar", |ui| {
                            slider(
                                ui,
                                egui::Slider::new(&mut depth, 0.0..=2000.0)
                                    .text("Base depth")
                                    .suffix(" m"),
                                10,
                            );
                            card(ui, |ui| {
                                stat(ui, "Total integrity", "12.34", GREEN);
                                stat(ui, "Production", "1234.56 /s", GREEN);
                                stat(ui, "Consumption", "9876.54 /s", GOLD);
                                stat(ui, "Capacity", "100000 power", ACCENT);
                            });
                        });
                    });
                },
            ));
        }
        let output = output.unwrap();
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                let right = text.pos.x + text.galley.size().x;
                assert!(right <= 281., "{:?} extends to {right}", text.galley.text());
            }
        }
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Text(text) if text.galley.text() == "100000 power"
        )));
        // Label takes the space the measured value leaves: no truncation
        // beside a short value even in a narrow sidebar.
        assert!(
            output.shapes.iter().any(|shape| matches!(
                &shape.shape,
                egui::Shape::Text(text) if text.galley.text() == "Total integrity"
            )),
            "label truncated despite room"
        );
    }

    #[test]
    fn divider_spans_column_and_left_sidebar_has_no_pill_gap() {
        let ctx = egui::Context::default();
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320., 400.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::SidePanel::left("test-left")
                        .exact_width(300.)
                        .show(ctx, |ui| {
                            sidebar_scroll_pill(ui, "test-left-scroll", false, |ui| {
                                resizable_section(ui, "test-span", "Section", 60., 40., |ui| {
                                    ui.label("body");
                                });
                                ui.label("last row");
                            });
                        });
                },
            ));
        }
        let output = output.unwrap();
        // Divider line spans (nearly) the whole 300px column.
        let widest = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::LineSegment { points, .. } => Some((points[1].x - points[0].x).abs()),
                _ => None,
            })
            .fold(0f32, f32::max);
        assert!(widest > 270., "widest line {widest}");
        // Last row sits near the top: no switcher-clearance gap below it
        // is not directly observable, but content must not be pushed
        // down by clearance padding.
        let last_y = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "last row" => Some(text.pos.y),
                _ => None,
            })
            .unwrap();
        assert!(last_y < 200., "last row at {last_y}");
    }

    #[test]
    fn disabled_section_cannot_expand() {
        let ctx = egui::Context::default();
        let render = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(360., 400.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        resizable_section_enabled(
                            ui,
                            "test-disabled",
                            "Save Data",
                            120.,
                            60.,
                            true,
                            None,
                            false,
                            Some("load a save first"),
                            |ui| {
                                ui.label("secret body");
                            },
                        );
                    });
                },
            )
        };
        let has_body = |output: &egui::FullOutput| {
            output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "secret body")
            })
        };
        assert!(!has_body(&render(vec![])));
        // Clicking the header must not expand it.
        let pos = egui::pos2(60., 20.);
        render(vec![egui::Event::PointerMoved(pos)]);
        render(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        let output = render(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(!has_body(&output));
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains("load a save first"))
        }));
    }

    #[test]
    fn resizable_section_divider_drag_changes_height() {
        let ctx = egui::Context::default();
        let render = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(360., 700.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        resizable_section(ui, "test-a", "Section A", 120., 60., |ui| {
                            for i in 0..40 {
                                ui.label(format!("row {i}"));
                            }
                        });
                        ui.label("Section B marker");
                    });
                },
            )
        };
        let marker_y = |output: &egui::FullOutput| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == "Section B marker" => {
                        Some(text.pos.y)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let before = marker_y(&render(vec![]));
        // Divider sits just under the 120px body, below the header.
        let start = egui::pos2(180., before - 6.);
        let end = start + egui::vec2(0., 80.);
        render(vec![egui::Event::PointerMoved(start)]);
        render(vec![egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        render(vec![egui::Event::PointerMoved(end)]);
        render(vec![egui::Event::PointerButton {
            pos: end,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        let after = marker_y(&render(vec![]));
        assert!(after > before + 40., "marker {before} -> {after}");
    }
}
