//! Crafting screen: item selection, icon caching, and two views of one material plan.
use crate::crafting_model::{Catalog, Item, Node, Plan};
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;
const CYAN: Color32 = Color32::from_rgb(73, 218, 225);
const MUTED: Color32 = Color32::from_rgb(143, 172, 192);
#[derive(Default)]
struct CategoryNode {
    children: std::collections::BTreeMap<String, CategoryNode>,
    items: Vec<Item>,
}
// Preserve the imported game menu hierarchy rather than deriving categories from item names.
fn category_path(item: &Item) -> Vec<&str> {
    if item.legacy {
        return vec!["Legacy recipes", &item.category];
    }
    match item.category.as_str() {
        "Raw materials" => vec!["Raw materials"],
        "Cooked Food" => vec!["Fabricator", "Food", "Cooked food"],
        "Cured Food" => vec!["Fabricator", "Food", "Cured food"],
        "Water" => vec!["Fabricator", "Water"],
        "Basic Materials" | "Advanced Materials" | "Electronics" => {
            vec!["Fabricator", "Resources", &item.category]
        }
        "Equipment" | "Tools" => vec!["Fabricator", "Personal", &item.category],
        "Machines" => vec!["Fabricator", "Deployables"],
        "Interior Module" => vec!["Builder Tool", "Interior Modules"],
        "Interior Piece" | "Interior Room" => vec!["Builder Tool", "Interior Pieces"],
        "Exterior Module" | "Exterior Other" | "Exterior Light" => {
            vec!["Builder Tool", "Exterior Modules"]
        }
        "Base Piece" | "Base Room" | "Base Wall" => {
            vec!["Builder Tool", "Base Pieces"]
        }
        "Misc" => vec!["Builder Tool", "Miscellaneous"],
        "Workbench" => vec!["Modification Station"],
        "Vehicle Upgrades" => vec!["Vehicle Upgrade Console"],
        "Map Room Upgrades" => vec!["Scanner Room"],
        "Cyclops Upgrades" => vec!["Cyclops Fabricator"],
        "Constructor" if item.id.starts_with("rocket_") && item.id != "rocket_base" => {
            vec!["Neptune Launch Platform"]
        }
        "Constructor" | "Cyclops" => vec!["Mobile Vehicle Bay"],
        _ => vec!["Other", &item.category],
    }
}
pub struct Crafting {
    data_dir: PathBuf,
    state_file: PathBuf,
    error: Option<String>,
    catalog: Catalog,
    plan: Plan,
    search: String,
    selected_only: bool,
    show_legacy: bool,
    show_icons: bool,
    totals: bool,
    categories: bool,
    icons: std::collections::BTreeMap<String, Option<egui::TextureHandle>>,
}
impl Crafting {
    pub fn new(data_dir: PathBuf, state_dir: PathBuf) -> Self {
        let state_file = state_dir.join("crafting.json");
        let plan = std::fs::read(&state_file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut app = Self {
            data_dir,
            state_file,
            error: None,
            catalog: Catalog {
                items: Default::default(),
            },
            plan,
            search: String::new(),
            selected_only: false,
            show_legacy: false,
            show_icons: true,
            totals: false,
            categories: true,
            icons: Default::default(),
        };
        app.reload();
        app
    }
    pub fn reload(&mut self) {
        self.icons.clear();
        match std::fs::read_to_string(self.data_dir.join("recipes.json"))
            .map_err(|e| e.to_string())
            .and_then(|s| Catalog::parse(&s))
        {
            Ok(catalog) => {
                self.catalog = catalog;
                self.error = None;
                self.plan.selected.retain(|id, quantity| {
                    *quantity = (*quantity).min(9999);
                    *quantity > 0 && self.catalog.items.contains_key(id)
                });
                self.plan
                    .gathered
                    .retain(|id| self.catalog.items.contains_key(id));
            }
            Err(e) => self.error = Some(e),
        }
    }
    pub fn save(&self) {
        if let Some(parent) = self.state_file.parent()
            && let Ok(bytes) = serde_json::to_vec_pretty(&self.plan)
            && std::fs::create_dir_all(parent).is_ok()
        {
            let temporary = self.state_file.with_extension("json.tmp");
            if std::fs::write(&temporary, bytes).is_ok() {
                let _ = std::fs::rename(temporary, &self.state_file);
            }
        }
    }
    fn icon(&mut self, ui: &mut egui::Ui, name: Option<&str>, size: f32) {
        if !self.show_icons {
            return;
        }
        let Some(name) = name else {
            return;
        };
        if !self.icons.contains_key(name) {
            // Keep GPU memory bounded even if the catalog grows substantially.
            if self.icons.len() >= 512 {
                self.icons.clear();
            }
            self.icons
                .insert(name.into(), load_icon(ui.ctx(), &self.data_dir, name).ok());
        }
        if let Some(Some(texture)) = self.icons.get(name) {
            ui.add(egui::Image::new(texture).fit_to_exact_size(egui::vec2(size, size)));
        }
    }
    fn item_row(&mut self, ui: &mut egui::Ui, item: &Item) {
        let mut count = self.plan.selected.get(&item.id).copied().unwrap_or(0);
        ui.push_id(&item.id, |ui| {
            egui::Frame::new()
                .fill(if count > 0 {
                    Color32::from_rgb(21, 63, 77)
                } else {
                    Color32::from_rgb(14, 37, 53)
                })
                .inner_margin(10.0)
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        self.icon(ui, item.icon.as_deref(), 44.0);
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 145.0).max(90.0));
                            ui.label(RichText::new(&item.name).strong());
                            ui.label(
                                RichText::new(if item.legacy {
                                    format!("{} · Legacy", item.category)
                                } else {
                                    item.category.clone()
                                })
                                .small()
                                .color(MUTED),
                            );
                        });
                        if ui.small_button("−").clicked() {
                            count = count.saturating_sub(1);
                        }
                        ui.add(egui::DragValue::new(&mut count).range(0..=9999).speed(0.2));
                        if ui.small_button("+").clicked() {
                            count = count.saturating_add(1).min(9999);
                        }
                    });
                });
        });
        if count == 0 {
            self.plan.selected.remove(&item.id);
        } else {
            self.plan.selected.insert(item.id.clone(), count);
        }
    }
    fn category_tree(
        &mut self,
        ui: &mut egui::Ui,
        tree: &CategoryNode,
        path: &str,
        searching: bool,
    ) {
        for (name, child) in &tree.children {
            let path = format!("{path}/{name}");
            let mut header = egui::CollapsingHeader::new(name).id_salt(&path);
            if searching {
                header = header.open(Some(true));
            }
            header.show(ui, |ui| self.category_tree(ui, child, &path, searching));
        }
        for item in &tree.items {
            self.item_row(ui, item);
        }
    }
    fn check_item(&mut self, ui: &mut egui::Ui, id: &str, label: &str) {
        let mut checked = self.catalog.checked_items(&self.plan).contains(id);
        ui.horizontal(|ui| {
            if ui.checkbox(&mut checked, label).changed() {
                self.catalog.set_checked(&mut self.plan, id, checked);
            }
        });
    }

    fn tree(&mut self, ui: &mut egui::Ui, node: &Node, path: String) {
        let item = self.catalog.items[&node.id].clone();
        if node.children.is_empty() {
            ui.horizontal(|ui| {
                self.check_item(ui, &node.id, &item.name);
                ui.label(
                    RichText::new(format!("× {}", node.quantity))
                        .color(CYAN)
                        .strong(),
                );
                ui.label(RichText::new("RAW").small().color(MUTED));
            });
        } else {
            let state = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                ui.make_persistent_id(path.clone()),
                true,
            );
            state
                .show_header(ui, |ui| {
                    self.check_item(
                        ui,
                        &node.id,
                        &format!("{}   × {}", item.name, node.quantity),
                    );
                })
                .body(|ui| {
                    if item.output > 1 {
                        ui.label(
                            RichText::new(format!(
                                "{} craft(s) · {} produced · {} spare",
                                node.batches,
                                node.batches * item.output,
                                node.batches * item.output - node.quantity
                            ))
                            .small()
                            .color(MUTED),
                        );
                    }
                    if !item.linked_items.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "Also produces per craft: {}",
                                item.linked_items.join(", ")
                            ))
                            .small()
                            .color(MUTED),
                        );
                    }
                    for (i, child) in node.children.iter().enumerate() {
                        self.tree(ui, child, format!("{path}/{i}"));
                    }
                });
        }
    }
}
impl Crafting {
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        if self.error.is_some() {
            let mut import = false;
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("Crafting");
                ui.label("Import recipes from your installed game to plan builds and materials.");
                import = ui.button("Import crafting recipes").clicked();
                if !self.data_dir.join("recipes.json").exists() {
                    return;
                }
                if let Some(error) = &self.error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
            });
            return import;
        }
        let mut import_icons = false;
        egui::SidePanel::left("catalog")
            .default_width(420.0)
            .width_range(300.0..=650.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.add_space(14.0);
                if !self.catalog.items.values().any(|item| item.icon.is_some()) {
                    import_icons = ui.button("Import item icons").clicked();
                }
                ui.horizontal(|ui| {
                    ui.checkbox(&mut self.show_icons, "Show icons");
                    if ui.button("Reset all").clicked() {
                        self.plan = Plan::default();
                    }
                });
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.categories, false, "All items");
                    ui.selectable_value(&mut self.categories, true, "By category");
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(
                            egui::RichText::new("Search items or categories…")
                                .color(egui::Color32::from_rgb(144, 164, 176)),
                        )
                        .desired_width(f32::INFINITY),
                );
                ui.checkbox(&mut self.selected_only, "Show selected only");
                ui.checkbox(&mut self.show_legacy, "Show legacy recipes");
                let query = self.search.to_lowercase();
                let mut items: Vec<_> = self
                    .catalog
                    .items
                    .values()
                    .filter(|i| {
                        (!i.legacy
                            || self.show_legacy
                            || self.plan.selected.get(&i.id).copied().unwrap_or(0) > 0)
                            && (i.name.to_lowercase().contains(&query)
                                || i.category.to_lowercase().contains(&query)
                                || category_path(i).join(" ").to_lowercase().contains(&query))
                            && (!self.selected_only
                                || self.plan.selected.get(&i.id).copied().unwrap_or(0) > 0)
                    })
                    .cloned()
                    .collect();
                items.sort_by(|a, b| a.name.cmp(&b.name));
                ui.label(
                    RichText::new(format!(
                        "{} items   ·   Set quantity to add to your plan",
                        items.len()
                    ))
                    .small()
                    .color(MUTED),
                );
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("crafting-items")
                    .show(ui, |ui| {
                        if items.is_empty() {
                            ui.label("No matching items.");
                        }
                        if self.categories {
                            let mut tree = CategoryNode::default();
                            for item in items {
                                let mut branch = &mut tree;
                                for part in category_path(&item) {
                                    branch = branch.children.entry(part.into()).or_default();
                                }
                                branch.items.push(item);
                            }
                            self.category_tree(ui, &tree, "categories", !query.is_empty());
                        } else {
                            for item in items {
                                self.item_row(ui, &item);
                            }
                        }
                    });
            });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(14.0);
            let nodes: Vec<_> = self.plan.selected.iter().filter_map(|(id,q)| self.catalog.expand(id,*q).ok()).collect();
            ui.label(RichText::new(format!("{} selected items · {} total requested", nodes.len(), nodes.iter().map(|n| n.quantity).sum::<u64>())).color(MUTED));
            ui.horizontal(|ui| { ui.selectable_value(&mut self.totals, false, "Crafting hierarchy"); ui.selectable_value(&mut self.totals, true, "Materials by step"); });
            ui.separator();
            egui::ScrollArea::vertical().id_salt("crafting-plan").show(ui, |ui| {
                if nodes.is_empty() { ui.label("Choose items on the left to see their ingredients and raw materials."); }
                else if self.totals {
                    ui.label(RichText::new("Checking an item completes its ingredients in both views.").color(MUTED));
                    let levels = Catalog::levels(&nodes);
                    let highest_step = levels.keys().next_back().copied().unwrap_or(0);
                    for (step, entries) in levels.into_iter().rev() {
                        let indent = (highest_step - step) as f32 * 24.0;
                        for (id, quantity) in entries {
                            let name = self.catalog.items[&id].name.clone();
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                if indent > 0.0 { ui.add_space(indent); }
                                self.check_item(ui, &id, &format!("{name}   × {quantity}"));
                            });
                        }
                    }
                    if ui.button("Clear checklist").clicked() { self.plan.gathered.clear(); }
                } else {
                    ui.label(RichText::new("Checking an item completes its ingredients in both views. Click an arrow to collapse a branch.").small().color(MUTED));
                    for node in &nodes {
                        egui::Frame::new().fill(Color32::from_rgb(14, 37, 53)).inner_margin(14.0).corner_radius(8).show(ui, |ui| { ui.set_min_width(ui.available_width()); self.tree(ui, node, node.id.clone()); });
                    }
                }
            });
        });
        import_icons
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_recipes_render_a_multiple_item_plan_at_large_text_size() {
        let Some(root) = std::env::var_os("ATLAS_TEST_DATA").map(PathBuf::from) else {
            return;
        };
        if !root.join("recipes.json").is_file() {
            return;
        }
        let mut app = Crafting::new(
            root,
            std::env::temp_dir().join("atlas-crafting-readonly-integration"),
        );
        assert!(app.error.is_none(), "{:?}", app.error);
        app.plan.selected.clear();
        app.plan.selected.insert("titanium".into(), 5);
        app.plan.selected.insert("glass".into(), 2);
        let catalog = &app.catalog;
        let titanium = catalog.expand("titanium", 5).unwrap();
        assert_eq!(titanium.batches, 2);
        assert_eq!(titanium.children.iter().map(|n| n.quantity).sum::<u64>(), 2);
        let ctx = egui::Context::default();
        crate::configure_reading_text(&ctx, 22.0);
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1450.0, 930.0),
                )),
                ..Default::default()
            },
            |ctx| {
                app.ui(ctx);
            },
        );
        assert!(!output.shapes.is_empty());
        assert_eq!(app.plan.selected["titanium"], 5);
    }
    #[test]
    fn plan_rows_do_not_request_icons_but_selector_rows_do() {
        let root =
            std::env::temp_dir().join(format!("atlas-icon-placement-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let icon = format!("crafting-icons/{}.png", "a".repeat(64));
        std::fs::write(root.join("recipes.json"),serde_json::json!([{"id":"raw","tech_type":"Raw","name":"Raw","category":"Materials","icon":icon}]).to_string()).unwrap();
        let mut app = Crafting::new(root.clone(), root.join("state"));
        let item = app.catalog.items["raw"].clone();
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.check_item(ui, "raw", "Raw"));
        });
        assert!(app.icons.is_empty());
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.item_row(ui, &item));
        });
        assert!(app.icons.contains_key(&icon));
        app.icons.clear();
        app.show_icons = false;
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.item_row(ui, &item));
        });
        assert!(app.icons.is_empty(), "Hidden icons must not be loaded");
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn game_categories_group_builder_modules_and_launch_parts() {
        let item = |category: &str, id: &str| Item {
            id: id.into(),
            name: "Synthetic item".into(),
            category: category.into(),
            icon: None,
            output: 1,
            ingredients: vec![],
            linked_items: vec![],
            legacy: false,
        };
        assert_eq!(
            category_path(&item("Exterior Light", "light")),
            ["Builder Tool", "Exterior Modules"]
        );
        assert_eq!(
            category_path(&item("Constructor", "rocket_stage")),
            ["Neptune Launch Platform"]
        );
        assert_eq!(
            category_path(&item("Water", "drink")),
            ["Fabricator", "Water"]
        );
    }
    #[test]
    fn standalone_recipe_cache_and_state_render_without_map() {
        let temp = std::env::temp_dir().join(format!(
            "atlas-crafting-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let data = temp.join("data");
        let state = temp.join("state");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(
            data.join("recipes.json"),
            r#"[{"id":"raw","name":"Synthetic raw material","category":"Raw materials"}]"#,
        )
        .unwrap();
        let mut app = Crafting::new(data.clone(), state.clone());
        assert!(app.error.is_none());
        app.plan.selected.insert("raw".into(), 3);
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(!app.ui(ctx));
        });
        app.save();
        let reloaded = Crafting::new(data, state.clone());
        assert_eq!(reloaded.plan.selected["raw"], 3);
        assert!(state.join("crafting.json").is_file());
        std::fs::remove_dir_all(temp).unwrap();
    }
    #[test]
    fn imported_item_icons_decode_to_textures() {
        let Some(root) = std::env::var_os("ATLAS_TEST_DATA").map(PathBuf::from) else {
            return;
        };
        let app = Crafting::new(
            root.clone(),
            std::env::temp_dir().join("atlas-icon-test-state"),
        );
        let ctx = egui::Context::default();
        for item in app.catalog.items.values() {
            if let Some(path) = &item.icon {
                assert!(load_icon(&ctx, &root, path).is_ok(), "{}", item.name);
            }
        }
    }
    #[test]
    fn missing_or_corrupt_cache_is_an_import_screen() {
        let temp =
            std::env::temp_dir().join(format!("atlas-crafting-missing-{}", std::process::id()));
        let mut app = Crafting::new(temp.join("data"), temp.join("state"));
        assert!(app.error.is_some());
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(!app.ui(ctx));
        });
    }
}

// Decode imported icons lazily so selecting the crafting tab does not load every image at once.
fn load_icon(
    ctx: &egui::Context,
    root: &std::path::Path,
    name: &str,
) -> Result<egui::TextureHandle, String> {
    if !crate::crafting_model::valid_icon_path(name) {
        return Err("Invalid icon path".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let path = root.join(name).canonicalize().map_err(|e| e.to_string())?;
    if !path.starts_with(&root)
        || std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 4 * 1024 * 1024
    {
        return Err("Invalid icon file".into());
    }
    let mut reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if reader.format() != Some(image::ImageFormat::Png) {
        return Err("Expected PNG icon".into());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|e| e.to_string())?
        .thumbnail(128, 128)
        .to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    Ok(ctx.load_texture(
        format!("crafting/{name}"),
        egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw()),
        egui::TextureOptions::LINEAR,
    ))
}
