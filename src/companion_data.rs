//! Small, lazily refreshed reference tables. A missing dataset is distinct from
//! a zero-valued statistic; generated game data stays outside the application.
use serde::Deserialize;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};
#[derive(Default, Deserialize, Clone)]
#[serde(default)]
pub struct Food {
    pub tech: String,
    pub name: String,
    pub food: Option<f64>,
    pub water: Option<f64>,
    pub stomach_volume: Option<f64>,
    pub decay_rate: Option<f64>,
    pub decomposes: Option<bool>,
    pub growth_seconds: Option<f64>,
    pub plant_tech: Option<String>,
    pub map_tech: Option<String>,
    pub land: Option<bool>,
    pub water_crop: Option<bool>,
    pub seedling: Option<bool>,
    pub fruit_interval: Option<f64>,
    pub harvest_count: Option<u32>,
    pub growth_variants: Vec<f64>,
}
#[derive(Default, Deserialize, Clone)]
#[serde(default)]
pub struct Resource {
    pub tech: String,
    pub name: String,
    pub category: String,
    pub rule: String,
    pub statistics: std::collections::BTreeMap<String, Value>,
}
/// Missing extracted rates remain unknown rather than becoming zero.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SurvivalRules {
    pub food_per_second: Option<f64>,
    pub water_per_second: Option<f64>,
    pub decay_floor: Option<f64>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Guide {
    pub schema_version: u32,
    pub foods: Vec<Food>,
    pub resources: Vec<Resource>,
    pub survival: SurvivalRules,
    pub coverage: Value,
}
#[derive(Default)]
pub struct Knowledge {
    pub guide: Guide,
    pub entries: Vec<Value>,
    pub events: Vec<Value>,
    pub sites: Vec<Value>,
    pub solar: Value,
    pub icons: Value,
    pub icons_revision: u64,
    pub acquisition: std::collections::BTreeSet<String>,
    pub default_entries: std::collections::BTreeSet<String>,
    pub craftable: std::collections::BTreeSet<String>,
}
const FILES: [&str; 8] = [
    "field-guide.json",
    "encyclopedia.json",
    "events.json",
    "overlay-sites.json",
    "base-planner.json",
    "crafting-icons.json",
    "encyclopedia-details.json",
    "recipes.json",
];
fn read(path: &Path) -> Value {
    if std::fs::metadata(path).is_ok_and(|m| m.len() <= 64 * 1024 * 1024) {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    } else {
        Value::Null
    }
}
#[derive(Default)]
pub struct Cache {
    root: PathBuf,
    stamp: Vec<Option<SystemTime>>,
    checked: Option<Instant>,
    data: Arc<Knowledge>,
}
impl Cache {
    pub fn get(&mut self, root: &Path) -> Arc<Knowledge> {
        if self.root == root
            && self
                .checked
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return self.data.clone();
        }
        self.checked = Some(Instant::now());
        let stamp = FILES
            .iter()
            .map(|n| {
                std::fs::metadata(root.join(n))
                    .and_then(|m| m.modified())
                    .ok()
            })
            .collect::<Vec<_>>();
        if self.root != root || self.stamp != stamp {
            self.root = root.to_owned();
            self.stamp = stamp;
            let guide = serde_json::from_value(read(&root.join(FILES[0]))).unwrap_or_default();
            let list = |name: &str, key: &str| {
                read(&root.join(name))[key]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            };
            let solar = read(&root.join(FILES[4]))["rules"]["energy"]["solar"].clone();
            let details = read(&root.join(FILES[6]));
            let mut acquisition = std::collections::BTreeSet::new();
            let mut default_entries = std::collections::BTreeSet::new();
            if let Some(entries) = details["entries"].as_object() {
                for (id, entry) in entries {
                    if entry["acquisition"]
                        .as_array()
                        .is_some_and(|v| !v.is_empty())
                    {
                        acquisition.insert(id.clone());
                    }
                    if entry["acquisition"]
                        .as_array()
                        .is_some_and(|v| v.iter().any(|a| a["method"] == "Default"))
                    {
                        default_entries.insert(id.clone());
                    }
                }
            }
            let events = list(FILES[2], "events");
            for event in &events {
                for effect in event["effects"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    if let Some(id) = effect
                        .strip_prefix("Add encyclopedia entry ")
                        .and_then(|s| s.strip_suffix('.'))
                    {
                        acquisition.insert(id.to_owned());
                    }
                }
            }
            let recipes = read(&root.join(FILES[7]));
            let craftable = recipes
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| {
                    r["legacy"] != true
                        && r["ingredients"].as_array().is_some_and(|v| !v.is_empty())
                })
                .filter_map(|r| r["tech_type"].as_str().map(str::to_owned))
                .collect();
            self.data = Arc::new(Knowledge {
                guide,
                acquisition,
                default_entries,
                craftable,
                entries: list(FILES[1], "entries"),
                events,
                sites: list(FILES[3], "sites"),
                solar,
                icons: read(&root.join(FILES[5])),
                icons_revision: self.data.icons_revision.wrapping_add(1),
            });
        }
        self.data.clone()
    }
}
pub fn label(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or("").to_owned()
}
pub fn pretty(s: &str) -> String {
    let mut out = String::new();
    let mut previous = false;
    for c in s.chars() {
        if c == '_' {
            out.push(' ');
            previous = false;
            continue;
        }
        if c.is_uppercase() && previous {
            out.push(' ')
        }
        out.push(c);
        previous = c.is_lowercase() || c.is_ascii_digit();
    }
    if let Some(first) = out.chars().next() {
        out.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_survival_rates_remain_unknown() {
        let guide: Guide = serde_json::from_value(
            serde_json::json!({"survival":{"decay_floor":-25,"future_rate":1}}),
        )
        .unwrap();
        assert_eq!(guide.survival.decay_floor, Some(-25.));
        assert!(guide.survival.food_per_second.is_none());
        assert!(guide.survival.water_per_second.is_none());
    }
    #[test]
    fn unavailable_food_fields_are_not_a_broken_document() {
        let guide:Guide=serde_json::from_value(serde_json::json!({"schema_version":1,"foods":[{"tech":"Water","name":"Water","plant_tech":null,"food":0,"water":20,"growth_seconds":null,"harvest_count":null}]})).unwrap();
        assert_eq!(guide.foods.len(), 1);
        assert_eq!(guide.foods[0].water, Some(20.));
    }
    #[test]
    fn selected_local_reference_deserializes() {
        if let Some(path) = std::env::var_os("ATLAS_FIELD_GUIDE_TEST") {
            let guide: Guide = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            assert!(guide.foods.len() > 0);
            assert!(guide.resources.len() > 0);
        }
    }
}
