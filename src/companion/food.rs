use super::*;
use crate::companion_model::nutrition;
impl Dashboard {
    pub(super) fn food_ui(
        &mut self,
        ui: &mut egui::Ui,
        data: &Knowledge,
        save: Option<&Value>,
        root: &Path,
        action: &mut Option<Action>,
    ) {
        if data.guide.schema_version == 0 {
            Self::import_hint(
                ui,
                "Import food and growing rules from your installed game.",
                "field-guide",
                action,
            );
            return;
        }
        ui.horizontal(|ui| {
            ui.label("Hours");
            ui.add(
                egui::DragValue::new(if self.food_mode == 0 {
                    &mut self.farm.hours
                } else {
                    &mut self.garden_hours
                })
                .range(0.1..=10000.)
                .speed(0.1),
            );
        });
        self.farm.people = 1; // Preserve old share-file schema while planning for one player.
        if self.food_mode == 0 {
            ui.horizontal(|ui| {
                ui.label("Food age");
                ui.add(egui::Slider::new(&mut self.age, 0.0..=120.).suffix(" min"));
            });
        }
        self.search(
            ui,
            if self.food_mode == 0 {
                "Search food and drinks…"
            } else {
                "Search crops and seeds…"
            },
        );
        let query = self.search.to_lowercase();
        let rows = data
            .guide
            .foods
            .iter()
            .filter(|f| {
                f.name.to_lowercase().contains(&query)
                    && if self.food_mode == 0 {
                        f.food.is_some() || f.water.is_some()
                    } else {
                        f.growth_seconds.is_some()
                            || f.land == Some(true)
                            || f.water_crop == Some(true)
                    }
            })
            .collect::<Vec<_>>();
        ui.columns(2, |columns| {
            let left = &mut columns[0];
            egui::ScrollArea::vertical()
                .id_salt("food-catalog")
                .show_rows(left, 88., rows.len(), |ui, range| {
                    for i in range {
                        let food = rows[i];
                        egui::Frame::new()
                            .fill(if self.selected == food.tech {
                                Color32::from_rgb(8, 66, 77)
                            } else {
                                Color32::from_rgb(6, 35, 48)
                            })
                            .corner_radius(5.)
                            .inner_margin(9.)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    self.item_icon(ui, data, root, &food.tech, "food");
                                    ui.vertical(|ui| {
                                        if ui
                                            .selectable_label(
                                                self.selected == food.tech,
                                                &food.name,
                                            )
                                            .clicked()
                                        {
                                            self.selected = food.tech.clone()
                                        }
                                        if self.food_mode == 0 {
                                            let at_age = |v| {
                                                nutrition(
                                                    v,
                                                    food.decay_rate,
                                                    food.decomposes.unwrap_or(true),
                                                    self.age * 60.,
                                                    data.guide.survival.decay_floor,
                                                )
                                            };
                                            let f = at_age(food.food);
                                            let w = at_age(food.water);
                                            ui.horizontal(|ui| {
                                                badge(
                                                    ui,
                                                    &format!("Food {}", amount(f, "")),
                                                    if f.is_some_and(|v| v < 0.) {
                                                        RED
                                                    } else {
                                                        GREEN
                                                    },
                                                );
                                                badge(
                                                    ui,
                                                    &format!("Water {}", amount(w, "")),
                                                    if w.is_some_and(|v| v < 0.) {
                                                        RED
                                                    } else {
                                                        ACCENT
                                                    },
                                                );
                                            });
                                        } else {
                                            ui.weak(format!(
                                                "{} · {}",
                                                if food.land == Some(true) {
                                                    "Land"
                                                } else if food.water_crop == Some(true) {
                                                    "Underwater"
                                                } else {
                                                    "Habitat unknown"
                                                },
                                                duration(food.growth_seconds)
                                            ));
                                        }
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let count = if self.food_mode == 0 {
                                                self.farm
                                                    .packed
                                                    .entry(food.tech.clone())
                                                    .or_default()
                                            } else {
                                                self.farm
                                                    .crops
                                                    .entry(food.tech.clone())
                                                    .or_default()
                                            };
                                            ui.add(
                                                egui::DragValue::new(count)
                                                    .range(0..=100000)
                                                    .prefix("× "),
                                            );
                                        },
                                    );
                                });
                            });
                        ui.add_space(6.);
                    }
                });
            let right = &mut columns[1];
            egui::ScrollArea::vertical()
                .id_salt("food-plan-detail")
                .show(right, |ui| {
                    let selected = data.guide.foods.iter().find(|f| f.tech == self.selected);
                    if let Some(food) = selected {
                        card(ui, |ui| {
                            ui.strong(&food.name);
                            egui::Grid::new("food-statistics")
                                .striped(true)
                                .num_columns(2)
                                .show(ui, |ui| {
                                    for (label, value) in [
                                        ("Fresh food", amount(food.food, "")),
                                        ("Fresh water", amount(food.water, "")),
                                        ("Growth time", duration(food.growth_seconds)),
                                        ("Fruit interval", duration(food.fruit_interval)),
                                        (
                                            "Fruit capacity",
                                            food.fruit_capacity
                                                .map(|n| n.to_string())
                                                .unwrap_or_else(|| "Unknown".into()),
                                        ),
                                        (
                                            "Items per harvest",
                                            food.harvest_count
                                                .map(|v| v.to_string())
                                                .unwrap_or_else(|| "—".into()),
                                        ),
                                        (
                                            "Spoilage",
                                            if food.decomposes == Some(false) {
                                                "Does not spoil".into()
                                            } else if food.decomposes == Some(true) {
                                                amount(food.decay_rate.map(|v| v * 60.), " / min")
                                            } else {
                                                "—".into()
                                            },
                                        ),
                                        (
                                            "Habitat",
                                            match (food.land, food.water_crop) {
                                                (Some(true), Some(true)) => "Land & underwater",
                                                (Some(true), _) => "Land",
                                                (_, Some(true)) => "Underwater",
                                                _ => "Unknown",
                                            }
                                            .into(),
                                        ),
                                        ("Stomach volume", amount(food.stomach_volume, "")),
                                    ] {
                                        let crop = food.land.is_some()
                                            || food.water_crop.is_some()
                                            || food.growth_seconds.is_some();
                                        if matches!(
                                            label,
                                            "Growth time"
                                                | "Fruit interval"
                                                | "Fruit capacity"
                                                | "Habitat"
                                        ) && !crop
                                        {
                                            continue;
                                        }
                                        if label == "Stomach volume" {
                                            continue;
                                        }
                                        ui.weak(label);
                                        ui.label(value);
                                        ui.end_row();
                                    }
                                });
                            egui::CollapsingHeader::new("More statistics").show(ui, |ui| {
                                if let Some(v) = food.stomach_volume {
                                    ui.label(format!("Stomach volume: {v:.1}"));
                                }
                                if food.growth_variants.len() > 1 {
                                    ui.label(format!(
                                        "Growth variants: {}",
                                        food.growth_variants
                                            .iter()
                                            .map(|v| duration(Some(*v)))
                                            .collect::<Vec<_>>()
                                            .join(", ")
                                    ));
                                }
                            });
                            if self.food_mode == 0 && food.decomposes == Some(true) {
                                ui.add_space(8.);
                                ui.strong("During the trip");
                                egui::Grid::new("food-spoilage-timeline")
                                    .num_columns(3)
                                    .show(ui, |ui| {
                                        ui.weak("");
                                        ui.weak("Departure");
                                        ui.weak("Arrival");
                                        ui.end_row();
                                        for (label, fresh) in
                                            [("Food", food.food), ("Water", food.water)]
                                        {
                                            ui.label(label);
                                            for seconds in [
                                                self.age * 60.,
                                                self.age * 60. + self.farm.hours * 3600.,
                                            ] {
                                                let value = nutrition(
                                                    fresh,
                                                    food.decay_rate,
                                                    true,
                                                    seconds,
                                                    data.guide.survival.decay_floor,
                                                );
                                                ui.colored_label(
                                                    if value.is_some_and(|v| v < 0.) {
                                                        RED
                                                    } else {
                                                        ACCENT
                                                    },
                                                    amount(value, ""),
                                                );
                                            }
                                            ui.end_row();
                                        }
                                    });
                            }
                            if ui.small_button("Find on map").clicked() {
                                *action = Some(Action::Map {
                                    tech: Some(map_tech(food).to_owned()),
                                    position: None,
                                })
                            }
                        });
                    }
                    if self.food_mode == 0 {
                        self.meal_summary(ui, data, save)
                    } else {
                        self.garden_summary(ui, data)
                    }
                });
        });
    }
    fn meal_summary(&mut self, ui: &mut egui::Ui, data: &Knowledge, save: Option<&Value>) {
        let floor = data.guide.survival.decay_floor;
        let mut food = 0.;
        let mut water = 0.;
        let mut unknown = false;
        let mut units = 0;
        for item in &data.guide.foods {
            let n = *self.farm.packed.get(&item.tech).unwrap_or(&0);
            if n == 0 {
                continue;
            }
            units += n;
            let value = |v| {
                crate::companion_model::meal_nutrition(
                    v,
                    item.decay_rate,
                    item.decomposes.unwrap_or(true),
                    self.age * 60.,
                    self.farm.hours * 3600.,
                    n,
                    floor,
                )
            };
            if let (Some(f), Some(w)) = (value(item.food), value(item.water)) {
                food += f;
                water += w;
            } else {
                unknown = true
            }
        }
        metrics(
            ui,
            &[
                ("Packed", units.to_string()),
                ("Food", format!("{food:.0}")),
                ("Water", format!("{water:.0}")),
            ],
        );
        card(ui, |ui| {
            ui.strong("Trip supplies");
            ui.horizontal(|ui| {
                ui.label("Starting food");
                ui.add(egui::DragValue::new(&mut self.starting_food).range(0.0..=200.));
                ui.label("Water");
                ui.add(egui::DragValue::new(&mut self.starting_water).range(0.0..=100.));
            });
            if let Some(s) = save {
                if ui.small_button("Use player condition").clicked() {
                    self.starting_food = s["condition"]["Food"]
                        .as_f64()
                        .unwrap_or(self.starting_food);
                    self.starting_water = s["condition"]["Water"]
                        .as_f64()
                        .unwrap_or(self.starting_water);
                }
            }
            for (label, rate, packed, starting, color) in [
                (
                    "Food",
                    data.guide.survival.food_per_second,
                    food,
                    self.starting_food,
                    GREEN,
                ),
                (
                    "Water",
                    data.guide.survival.water_per_second,
                    water,
                    self.starting_water,
                    ACCENT,
                ),
            ] {
                if let Some(rate) = rate {
                    let needed = (self.farm.hours * 3600. * rate - starting).max(0.);
                    let coverage = if needed > 0. {
                        (packed / needed).clamp(0., 1.)
                    } else {
                        1.
                    };
                    let status_color = if packed < needed { GOLD } else { color };
                    // Keep status on the dark panel instead of crossing the bright
                    // filled and unfilled portions of the meter.
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{label}: {packed:.0} packed / {needed:.0} needed"));
                        ui.label(
                            RichText::new(if packed >= needed {
                                "Covered".into()
                            } else {
                                format!("{:.0} short", needed - packed)
                            })
                            .strong()
                            .color(status_color),
                        );
                    });
                    ui.add(
                        egui::ProgressBar::new(coverage as f32)
                            .fill(status_color)
                            .desired_height(8.)
                            .corner_radius(3),
                    );
                    ui.add_space(5.);
                }
            }
            ui.weak("Spoilage included · meals spaced evenly through the trip, starting at the selected food age.");
            if unknown {
                ui.colored_label(GOLD, "Some packed items have unavailable nutrition values.");
            }
        });
    }
    fn garden_summary(&mut self, ui: &mut egui::Ui, data: &Knowledge) {
        let planned = self.farm.crops.values().copied().sum::<u32>();
        let mut first = 0.;
        let mut food_total = 0.;
        let mut water_total = 0.;
        let mut incomplete = false;
        card(ui, |ui| {
            ui.strong("Harvest plan");
            let chosen = self.farm.crops.clone();
            for (tech, count) in chosen.into_iter().filter(|(_, n)| *n > 0) {
                let Some(crop) = data.guide.foods.iter().find(|f| f.tech == tech) else {
                    continue;
                };
                ui.separator();
                ui.label(format!("{} × {count}", crop.name));
                let output = self.farm.outputs.entry(tech.clone()).or_insert_with(|| {
                    if crop.food.is_some() {
                        tech.clone()
                    } else {
                        String::new()
                    }
                });
                egui::ComboBox::from_id_salt(("harvest-food", &tech))
                    .selected_text(
                        data.guide
                            .foods
                            .iter()
                            .find(|f| f.tech == *output)
                            .map(|f| f.name.as_str())
                            .unwrap_or("Choose harvested food"),
                    )
                    .show_ui(ui, |ui| {
                        for f in data.guide.foods.iter().filter(|f| {
                            f.food.is_some() && (f.land == Some(true) || f.water_crop == Some(true))
                        }) {
                            ui.selectable_value(output, f.tech.clone(), &f.name);
                        }
                    });
                let quantity = self
                    .farm
                    .harvests
                    .entry(tech.clone())
                    .or_insert(crop.harvest_count.unwrap_or(1));
                ui.horizontal(|ui| {
                    ui.label("Food at first harvest");
                    ui.add(egui::DragValue::new(quantity).range(1..=100000));
                });
                let growth = crop.growth_seconds;
                first = f64::max(first, growth.unwrap_or(0.));
                if let Some(n) =
                    crate::companion_model::harvests(growth, crop.fruit_interval, self.garden_hours)
                {
                    let harvests = if n == 0 {
                        0.
                    } else {
                        count as f64 * (*quantity as f64 + (n - 1) as f64)
                    };
                    if let Some(product) = data.guide.foods.iter().find(|f| f.tech == *output) {
                        food_total += product.food.unwrap_or(0.) * harvests;
                        water_total += product.water.unwrap_or(0.) * harvests
                    } else {
                        incomplete = true
                    }
                    ui.weak(format!(
                        "First harvest {} · {n} harvest(s) in this plan",
                        duration(growth)
                    ));
                } else {
                    incomplete = true;
                    ui.colored_label(GOLD, "Growth time unavailable.");
                }
                if crop.fruit_interval.is_none() {
                    ui.weak(
                        "One harvest counted. Replanting or further fruit regrowth is not assumed.",
                    );
                }
            }
        });
        metrics(
            ui,
            &[
                ("Plants", planned.to_string()),
                ("Food", format!("{food_total:.0}")),
                ("Water", format!("{water_total:.0}")),
            ],
        );
        if planned > 0 {
            ui.weak(format!(
                "All known first harvests ready by {}",
                duration(Some(first))
            ));
            if incomplete {
                ui.colored_label(
                    GOLD,
                    "Estimate incomplete: choose a harvest food and check missing growth times.",
                );
            }
            ui.weak("Harvest quantities are editable assumptions. Assumes unobstructed plants; totals exclude reserved seeds.");
        }
    }
}

/// Plantable's serialized target links cuttings and seeds to their wild plant.
/// Keep the original item when no relationship was recovered; names are not IDs.
fn map_tech(food: &crate::companion_data::Food) -> &str {
    food.map_tech
        .as_deref()
        .filter(|s| !s.is_empty())
        .or(food.plant_tech.as_deref())
        .filter(|s| !s.is_empty())
        .unwrap_or(&food.tech)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn planting_material_uses_serialized_plant_identity() {
        let seed = crate::companion_data::Food {
            tech: "Seed".into(),
            plant_tech: Some("WildPlant".into()),
            ..Default::default()
        };
        assert_eq!(map_tech(&seed), "WildPlant");
        let cutting = crate::companion_data::Food {
            tech: "Cutting".into(),
            map_tech: Some("WorldCluster".into()),
            plant_tech: Some("IndividualPlant".into()),
            ..Default::default()
        };
        assert_eq!(map_tech(&cutting), "WorldCluster");
        let cooked = crate::companion_data::Food {
            tech: "CookedFish".into(),
            ..Default::default()
        };
        assert_eq!(map_tech(&cooked), "CookedFish");
    }
}
