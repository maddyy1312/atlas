//! Inventory icons shared by food and renewal cards. File revisions are part of
//! the texture key so replacing an import also retries previously missing files.
use super::*;
pub(super) fn path<'a>(data: &'a Knowledge, tech: &str) -> Option<&'a str> {
    let direct = |tech: &str| {
        data.icons
            .get(tech)
            .and_then(Value::as_str)
            .or_else(|| {
                data.icons
                    .get(tech.to_ascii_lowercase())
                    .and_then(Value::as_str)
            })
            .or_else(|| {
                data.icons
                    .as_object()?
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(tech))
                    .and_then(|(_, v)| v.as_str())
            })
    };
    direct(tech).or_else(|| {
        // A world plant may only have an inventory sprite for its seed/cutting.
        // This is an authored relationship recovered from planting/harvest data.
        data.guide
            .foods
            .iter()
            .filter(|f| {
                f.map_tech.as_deref() == Some(tech) || f.plant_tech.as_deref() == Some(tech)
            })
            .find_map(|f| direct(&f.tech))
    })
}
impl Dashboard {
    pub(super) fn item_icon(
        &mut self,
        ui: &mut egui::Ui,
        data: &Knowledge,
        root: &Path,
        tech: &str,
        category: &str,
    ) {
        let texture = path(data, tech).and_then(|path| {
            if Path::new(path)
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                return None;
            }
            let file = root.join(path);
            let metadata = std::fs::metadata(&file).ok()?;
            if metadata.len() > 16 * 1024 * 1024 {
                return None;
            }
            let key = format!(
                "{}:{}:{:?}",
                file.display(),
                metadata.len(),
                metadata.modified().ok()
            );
            self.icons
                .entry(key.clone())
                .or_insert_with(|| {
                    let dimensions = image::ImageReader::open(&file)
                        .ok()?
                        .into_dimensions()
                        .ok()?;
                    if dimensions.0 == 0
                        || dimensions.1 == 0
                        || dimensions.0 > 2048
                        || dimensions.1 > 2048
                    {
                        return None;
                    }
                    let image = image::ImageReader::open(&file)
                        .ok()?
                        .decode()
                        .ok()?
                        .to_rgba8();
                    Some(ui.ctx().load_texture(
                        key,
                        egui::ColorImage::from_rgba_unmultiplied(
                            [dimensions.0 as usize, dimensions.1 as usize],
                            &image,
                        ),
                        egui::TextureOptions::LINEAR,
                    ))
                })
                .clone()
        });
        if let Some(texture) = texture {
            ui.image((texture.id(), egui::vec2(42., 42.)));
            return;
        }
        // Many world-only prefabs have no inventory sprite. A static category
        // symbol keeps the list aligned without borrowing an unrelated game icon.
        let (r, response) = ui.allocate_exact_size(egui::vec2(42., 42.), egui::Sense::hover());
        let c = r.center();
        let p = ui.painter();
        if matches!(category, "grow" | "regrow" | "food") {
            let color = GREEN;
            p.line_segment(
                [c + egui::vec2(0., 14.), c - egui::vec2(0., 11.)],
                Stroke::new(2_f32, color),
            );
            for sign in [-1., 1.] {
                p.add(egui::Shape::convex_polygon(
                    vec![
                        c + egui::vec2(0., 3.),
                        c + egui::vec2(sign * 13., -11.),
                        c + egui::vec2(sign * 13., 0.),
                    ],
                    color.gamma_multiply(0.5),
                    Stroke::new(1_f32, color),
                ));
            }
        } else if matches!(category, "breeding" | "creature-produced") {
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + egui::vec2(-14., 0.),
                    c + egui::vec2(-3., -9.),
                    c + egui::vec2(9., 0.),
                    c + egui::vec2(-3., 9.),
                ],
                ACCENT.gamma_multiply(0.4),
                Stroke::new(1_f32, ACCENT),
            ));
            p.line_segment(
                [c + egui::vec2(9., 0.), c + egui::vec2(15., -8.)],
                Stroke::new(2_f32, ACCENT),
            );
            p.line_segment(
                [c + egui::vec2(9., 0.), c + egui::vec2(15., 8.)],
                Stroke::new(2_f32, ACCENT),
            );
        } else {
            p.add(egui::Shape::convex_polygon(
                vec![
                    c - egui::vec2(0., 14.),
                    c + egui::vec2(13., -3.),
                    c + egui::vec2(8., 12.),
                    c + egui::vec2(-9., 12.),
                    c + egui::vec2(-13., -4.),
                ],
                GOLD.gamma_multiply(0.3),
                Stroke::new(1.5_f32, GOLD),
            ));
        }
        response.on_hover_text("Category symbol — no inventory icon in the imported data");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_item_casing_and_verified_plant_links() {
        let mut data = Knowledge::default();
        data.icons = serde_json::json!({"HaNgInGfRuIt":"crafting-icons/fruit.png","seed":"crafting-icons/seed.png"});
        data.guide.foods.push(crate::companion_data::Food {
            tech: "Seed".into(),
            map_tech: Some("Plant".into()),
            ..Default::default()
        });
        assert_eq!(
            path(&data, "HangingFruit"),
            Some("crafting-icons/fruit.png")
        );
        assert_eq!(path(&data, "Plant"), Some("crafting-icons/seed.png"));
        assert_eq!(path(&data, "Unknown"), None);
    }
}
