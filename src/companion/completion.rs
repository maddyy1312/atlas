use super::*;
#[derive(Clone)]
struct Row {
    id: String,
    title: String,
    category: String,
    obtained: Option<bool>,
    position: Option<[f32; 3]>,
    tech: Option<String>,
    manual: bool,
}
impl Dashboard {
    pub(super) fn completion_ui(
        &mut self,
        ui: &mut egui::Ui,
        data: &Knowledge,
        rules: &crate::planning::Data,
        save: Option<&Value>,
        action: &mut Option<Action>,
    ) {
        ui.horizontal_wrapped(|ui| {
            for group in [
                "PDA entries",
                "Blueprints",
                "Story & radio",
                "PDAs",
                "Data boxes",
            ] {
                ui.selectable_value(&mut self.completion_group, group.into(), group);
            }
        });
        if save.is_none() {
            ui.weak("Load a save for recorded progress, or mark items manually.");
        }
        if matches!(self.completion_group.as_str(), "PDA entries" | "Blueprints") {
            ui.checkbox(&mut self.include_unknown,"Include unverified entries").on_hover_text("Includes database records without a recovered unlock route or active crafting recipe. Some may be unused.");
        }
        let group = self.completion_group.clone();
        let mut rows = Vec::new();
        match group.as_str() {
            "PDA entries" => {
                for e in &data.entries {
                    let id = label(e, "id");
                    let recorded =
                        save.is_some_and(|s| crate::saves::contains(s, "encyclopedia", &id));
                    if !self.include_unknown && !recorded && !data.acquisition.contains(&id) {
                        continue;
                    }
                    rows.push(Row {
                        id: format!("entry:{id}"),
                        title: label(e, "title"),
                        category: e["category"]
                            .as_array()
                            .map(|v| {
                                v.iter()
                                    .filter_map(Value::as_str)
                                    .collect::<Vec<_>>()
                                    .join(" › ")
                            })
                            .unwrap_or_default(),
                        obtained: if data.default_entries.contains(&id) {
                            Some(true)
                        } else {
                            save.map(|s| crate::saves::contains(s, "encyclopedia", &id))
                        },
                        position: None,
                        tech: None,
                        manual: false,
                    });
                }
            }
            "Blueprints" => {
                for tech in rules
                    .blueprints
                    .keys()
                    .chain(rules.default_blueprints.iter())
                    .collect::<BTreeSet<_>>()
                {
                    if !self.include_unknown && !data.craftable.contains(tech) {
                        continue;
                    }
                    rows.push(Row {
                        id: format!("blueprint:{tech}"),
                        title: rules.name(tech).into(),
                        category: "Blueprints".into(),
                        obtained: if rules.known(save, tech) {
                            Some(true)
                        } else {
                            save.map(|_| false)
                        },
                        position: None,
                        tech: Some(tech.clone()),
                        manual: false,
                    });
                }
            }
            "Story & radio" => {
                for e in &data.events {
                    let category = label(e, "category");
                    if !matches!(category.as_str(), "Story" | "Radio" | "Contacts") {
                        continue;
                    }
                    let id = label(e, "id");
                    rows.push(Row {
                        id: format!("event:{id}"),
                        title: label(e, "title"),
                        category: category.clone(),
                        obtained: save.map(|s| {
                            (category != "Radio"
                                && crate::saves::contains(s, "completed_goals", &id))
                                || crate::saves::contains(
                                    s,
                                    "completed_goals",
                                    &format!("OnPlay{id}"),
                                )
                                || crate::saves::contains(s, "pda_log", &id)
                        }),
                        position: None,
                        tech: None,
                        manual: false,
                    });
                }
            }
            _ => {
                let kind = if group == "PDAs" { "PDA" } else { "DataBox" };
                for site in data.sites.iter().filter(|s| s["kind"] == kind) {
                    let id = label(site, "id");
                    let log = site["properties"]["Story log key"].as_str();
                    let obtained = if kind == "PDA" {
                        save.zip(log)
                            .map(|(s, key)| crate::saves::contains(s, "pda_log", key))
                    } else {
                        None
                    };
                    rows.push(Row {
                        id: format!("site:{id}"),
                        title: label(site, "name"),
                        category: group.clone(),
                        obtained,
                        position: point(site, "position_xyz"),
                        tech: None,
                        manual: false,
                    });
                }
            }
        }
        let prefix = save.and_then(|s| s["folder"].as_str()).unwrap_or("manual");
        for row in &mut rows {
            row.manual = self.manual.contains(&format!("{prefix}|{}", row.id));
        }
        if rows.is_empty() {
            if !self.include_unknown
                && ((group == "PDA entries" && !data.entries.is_empty())
                    || (group == "Blueprints" && !rules.blueprints.is_empty()))
            {
                ui.weak("No verified routes are available. Include unverified entries or import Encyclopedia statistics and crafting recipes.");
                return;
            }
            Self::import_hint(
                ui,
                "Import this reference data to start tracking.",
                match group.as_str() {
                    "PDA entries" => "encyclopedia-entries",
                    "Blueprints" => "planning",
                    "Story & radio" => "event-entries",
                    _ => "sites",
                },
                action,
            );
            return;
        }
        let recorded = rows.iter().filter(|r| r.obtained == Some(true)).count();
        let marked = rows
            .iter()
            .filter(|r| r.manual && r.obtained != Some(true))
            .count();
        let done = recorded + marked;
        let total = rows.len();
        metrics(
            ui,
            &[
                ("Recorded", recorded.to_string()),
                ("Manually marked", marked.to_string()),
                ("Remaining", (total - done).to_string()),
            ],
        );
        ui.add(
            egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                .fill(ACCENT)
                .text(format!("{done} / {total}")),
        );
        ui.horizontal(|ui|{ui.checkbox(&mut self.only_missing,"Show remaining only");if group=="Data boxes"{ui.weak("Visited checkmarks are manual; an unlocked blueprint does not prove a particular box was opened.");}});
        self.search(ui, "Search progress…");
        let query = self.search.to_lowercase();
        let mut categories = std::collections::BTreeMap::<String, Vec<Row>>::new();
        for row in rows {
            if (!self.only_missing || !(row.obtained == Some(true) || row.manual))
                && format!("{} {}", row.title, row.category)
                    .to_lowercase()
                    .contains(&query)
            {
                categories
                    .entry(row.category.clone())
                    .or_default()
                    .push(row);
            }
        }
        egui::ScrollArea::vertical()
            .id_salt("completion-list")
            .show(ui, |ui| {
                for (category, rows) in categories {
                    egui::CollapsingHeader::new(category)
                        .id_salt(("completion", &group, &rows[0].category))
                        .default_open(true)
                        .show(ui, |ui| {
                            for row in rows {
                                ui.horizontal(|ui| {
                                    let key = format!("{prefix}|{}", row.id);
                                    let mut checked = row.manual || row.obtained == Some(true);
                                    if ui
                                        .checkbox(&mut checked, "")
                                        .on_hover_text("Manual checkmark")
                                        .changed()
                                    {
                                        if checked {
                                            self.manual.insert(key);
                                        } else {
                                            self.manual.remove(&key);
                                        }
                                        if let Some(parent) = self.manual_path.parent() {
                                            let _ = std::fs::create_dir_all(parent);
                                        }
                                        if let Err(e) = std::fs::write(
                                            &self.manual_path,
                                            serde_json::to_vec(&self.manual).unwrap_or_default(),
                                        ) {
                                            self.status =
                                                Some(format!("Cannot save checkmarks: {e}"));
                                        }
                                    }
                                    ui.colored_label(
                                        if row.obtained == Some(true) {
                                            GREEN
                                        } else if row.manual {
                                            GOLD
                                        } else if row.obtained == Some(false) {
                                            RED
                                        } else {
                                            MUTED
                                        },
                                        &row.title,
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if (row.position.is_some() || row.tech.is_some())
                                                && ui.small_button("Map").clicked()
                                            {
                                                *action = Some(Action::Map {
                                                    tech: row.tech.clone(),
                                                    position: row.position,
                                                });
                                            }
                                            badge(
                                                ui,
                                                if row.obtained == Some(true) {
                                                    "Recorded"
                                                } else if row.manual {
                                                    "Marked"
                                                } else if row.obtained == Some(false) {
                                                    "Not recorded"
                                                } else {
                                                    "Manual"
                                                },
                                                MUTED,
                                            );
                                        },
                                    );
                                });
                                ui.add_space(4.);
                            }
                        });
                }
            });
    }
}
pub(super) fn point(value: &Value, key: &str) -> Option<[f32; 3]> {
    let p = value[key].as_array()?;
    if p.len() != 3 {
        return None;
    }
    let p = [
        p[0].as_f64()? as f32,
        p[1].as_f64()? as f32,
        p[2].as_f64()? as f32,
    ];
    p.iter().all(|v| v.is_finite()).then_some(p)
}
