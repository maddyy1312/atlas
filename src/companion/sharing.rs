use super::*;
use std::io::{Read, Write};
impl Dashboard {
    pub(super) fn poll_picker(&mut self) {
        let result = self.picker.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(v) => Some(v),
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("File picker stopped.".into())),
            _ => None,
        });
        if let Some(result) = result {
            self.picker = None;
            match result {
                Ok(Some(path)) => {
                    self.share_path = path;
                    if !self.picker_save {
                        self.read_shared();
                    }
                }
                Ok(None) => {}
                Err(e) => self.status = Some(e),
            }
        }
    }
    pub(super) fn read_shared(&mut self) {
        let result = (|| {
            let p = Path::new(self.share_path.trim());
            let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
            if meta.len() > crate::companion_model::MAX_SHARE_BYTES as u64 {
                return Err("Plan exceeds the 16 MB limit.".into());
            }
            let mut bytes = Vec::new();
            std::fs::File::open(p)
                .map_err(|e| e.to_string())?
                .take(crate::companion_model::MAX_SHARE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            base_only(SharedPlan::decode(&bytes)?)
        })();
        match result {
            Ok(plan) => {
                self.shared = Some(plan);
                self.status = None;
            }
            Err(e) => {
                self.shared = None;
                self.status = Some(e)
            }
        }
    }
    pub(super) fn sharing_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        input: Option<ShareInput>,
        action: &mut Option<Action>,
    ) {
        egui::ScrollArea::vertical()
            .id_salt("base-sharing-page")
            .show(ui, |ui| {
                let pieces = input
                    .as_ref()
                    .and_then(|i| i.base["placements"].as_array())
                    .map(Vec::len)
                    .unwrap_or(0);
                card(ui, |ui| {
                    ui.strong("Share a base design");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.share_name)
                            .hint_text("Base plan name")
                            .desired_width(ui.available_width()),
                    );
                    ui.weak("One file containing base designs only. No game assets or save data.");
                    metrics(ui, &[("Base pieces", pieces.to_string())]);
                });
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.share_path)
                                .hint_text("Path to a .atlasplan file")
                                .desired_width((ui.available_width() - 140.).max(120.)),
                        );
                        if ui
                            .add_enabled(self.picker.is_none(), egui::Button::new("Choose export path…"))
                            .clicked()
                        {
                            self.picker_save = true;
                            self.picker = Some(crate::plan_dialog::pick(true, ctx.clone()));
                        }
                        if ui
                            .add_enabled(self.picker.is_none(), egui::Button::new("Open…"))
                            .clicked()
                        {
                            self.picker_save = false;
                            self.picker = Some(crate::plan_dialog::pick(false, ctx.clone()));
                        }
                    });
                    if self.picker.is_some() {
                        ui.spinner();
                        ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(pieces > 0, egui::Button::new("Export base .atlasplan"))
                            .clicked()
                        {
                            let mut plan = SharedPlan::empty(self.share_name.trim().into());
                            plan.base = input.map(|i| i.base);
                            self.status = Some(
                                match write_share(Path::new(self.share_path.trim()), &plan) {
                                    Ok(()) => "Base design exported.".into(),
                                    Err(e) => e,
                                },
                            );
                        }
                        if ui.button("Read file").clicked() {
                            self.read_shared();
                        }
                    });
                });
                if let Some(plan) = &self.shared {
                    if let Some(base) = &plan.base {
                        card(ui, |ui| {
                            ui.strong(format!("Ready to load: {}", plan.name));
                            let count =
                                |key| base[key].as_array().map(Vec::len).unwrap_or(0).to_string();
                            metrics(
                                ui,
                                &[
                                    ("Base pieces", count("placements")),
                                    ("Interior pieces", count("attachments")),
                                ],
                            );
                            base_diagram(ui, base);
                            ui.checkbox(&mut self.replace, "Replace current base plan");
                            if ui
                                .button(if self.replace {
                                    "Replace current base plan"
                                } else {
                                    "Add to current base plan"
                                })
                                .clicked()
                            {
                                *action = Some(Action::Base {
                                    plan: base.clone(),
                                    replace: self.replace,
                                });
                            }
                            ui.weak("Base changes remain unsaved until you save them.");
                        });
                    }
                }
            });
    }
}
/// Accept older files, but only expose their base design. The removed sharing
/// sections can never modify food, garden, crafting, markers or locations.
fn base_only(mut plan: SharedPlan) -> Result<SharedPlan, String> {
    if !plan
        .base
        .as_ref()
        .is_some_and(|b| b["placements"].as_array().is_some_and(|v| !v.is_empty()))
    {
        return Err("This file contains no base design.".into());
    }
    plan.crafting.clear();
    plan.markers.clear();
    plan.sites.clear();
    plan.farm = None;
    Ok(plan)
}
/// Use a same-directory private temporary file. Renaming never follows a target
/// symlink; failures leave an existing export intact.
fn write_share(path: &Path, plan: &SharedPlan) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("Choose an export filename.".into());
    }
    let bytes = plan.encode()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !parent.is_dir() {
        return Err("Choose an existing export folder.".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = parent.join(format!(".atlas-plan-{}-{stamp}.tmp", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(|e| format!("Cannot export this plan: {e}"))
}
pub(super) fn base_diagram(ui: &mut egui::Ui, plan: &Value) {
    let Some(pieces) = plan["placements"].as_array().filter(|v| !v.is_empty()) else {
        return;
    };
    let points = pieces
        .iter()
        .filter_map(|p| {
            let v = p["position"].as_array()?;
            Some((
                v.first()?.as_f64()? as f32,
                v.get(2)?.as_f64()? as f32,
                label(p, "tech"),
            ))
        })
        .collect::<Vec<_>>();
    if points.is_empty() {
        return;
    }
    let minx = points.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
    let maxx = points.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
    let minz = points.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    let maxz = points.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 180.), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6., Color32::from_rgb(3, 24, 35));
    let scale = ((rect.width() - 30.) / (maxx - minx + 15.))
        .min((rect.height() - 30.) / (maxz - minz + 15.));
    let center = [(minx + maxx) / 2., (minz + maxz) / 2.];
    for (x, z, tech) in points.iter().take(5000) {
        let p = rect.center() + egui::vec2((x - center[0]) * scale, -(z - center[1]) * scale);
        let r = (scale * 2.).clamp(2., 12.);
        if tech.contains("Room") || tech.contains("Moonpool") {
            painter.circle_filled(p, r, Color32::from_rgb(38, 99, 114));
            painter.circle_stroke(p, r, Stroke::new(1_f32, ACCENT));
        } else {
            painter.rect_filled(
                egui::Rect::from_center_size(p, egui::vec2(r * 1.5, r * 1.5)),
                2.,
                ACCENT,
            );
        }
    }
    painter.text(
        rect.left_bottom() + egui::vec2(8., -8.),
        egui::Align2::LEFT_BOTTOM,
        "Layout preview · top down",
        egui::FontId::proportional(11.),
        MUTED,
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_shares_only_load_base_designs() {
        let mut plan=SharedPlan::empty("Legacy".into());
        plan.base=Some(serde_json::json!({"placements":[{"tech":"BaseRoom","position":[0,0,0]}]}));
        plan.crafting.insert("recipe".into(),12);
        plan.markers.push(crate::companion_model::Marker::default());
        plan.sites.push(crate::companion_model::Site::default());
        plan.farm=Some(Farm::default());
        let plan=base_only(plan).unwrap();
        assert!(plan.base.is_some());assert!(plan.crafting.is_empty());assert!(plan.markers.is_empty());assert!(plan.sites.is_empty());assert!(plan.farm.is_none());
        let json:Value=serde_json::from_slice(&plan.encode().unwrap()).unwrap();
        assert!(json.get("crafting").is_none());assert!(json.get("markers").is_none());assert!(json.get("sites").is_none());assert!(json.get("farm").is_none());
        assert!(base_only(SharedPlan::empty("No base".into())).is_err());
    }
    #[test]
    fn share_file_is_single_document_without_asset_data() {
        let dir = std::env::temp_dir().join(format!("atlas-share-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.atlasplan");
        let p = SharedPlan::empty("My plan".into());
        write_share(&path, &p).unwrap();
        assert_eq!(
            SharedPlan::decode(&std::fs::read(path).unwrap())
                .unwrap()
                .name,
            "My plan"
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
