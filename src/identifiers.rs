//! Resolve display names and optional TechType identifiers from imported metadata.
use atlas_core::Entity;
use std::collections::BTreeMap;
#[derive(serde::Deserialize)]
pub struct Identifier {
    pub tech_name: Option<String>,
    pub tech_id: Option<u32>,
}
/// App-wide presentation preferences; game data and identifiers remain intact.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DisplayOptions {
    pub tech_name: bool,
    pub tech_id: bool,
    pub prefab_info: bool,
    pub file_paths: bool,
}
impl DisplayOptions {
    pub fn allows_field(self, label: &str, value: &str) -> bool {
        let label = label.to_ascii_lowercase();
        let path = label.contains("path")
            || value.ends_with(".prefab")
            || value.starts_with("Assets/")
            || value.contains("WorldEntities/");
        if path {
            return self.file_paths;
        }
        if label.contains("prefab") || label.contains("class id") || label.contains("classid") {
            return self.prefab_info;
        }
        true
    }
    pub fn apply(self, names: &mut Names) {
        names.show_techtype = self.tech_name;
        names.show_techtype_id = self.tech_id;
        names.show_prefab = self.prefab_info;
        names.show_paths = self.file_paths;
    }
}
pub struct Names {
    pub show_techtype: bool,
    pub show_techtype_id: bool,
    pub show_prefab: bool,
    pub show_paths: bool,
    pub entries: BTreeMap<String, Identifier>,
}
impl Names {
    pub fn load() -> Self {
        Self {
            show_techtype: false,
            show_techtype_id: false,
            show_prefab: false,
            show_paths: false,
            entries: serde_json::from_str(atlas_core::assets::text("entity-identifiers.json"))
                .expect("Game TechType identifiers"),
        }
    }
    pub fn tech_name<'a>(&'a self, entity: &Entity) -> Option<&'a str> {
        self.entries.get(&entity.id)?.tech_name.as_deref()
    }
    pub fn internal(&self, entity: &Entity) -> String {
        if let Some(Identifier {
            tech_name: Some(name),
            tech_id: Some(id),
        }) = self.entries.get(&entity.id)
        {
            format!("{name} [{id}]")
        } else {
            let prefab = entity
                .prefab
                .rsplit('/')
                .next()
                .unwrap_or(&entity.prefab)
                .trim_end_matches(".prefab");
            format!("{prefab} [Prefab ID: {}]", entity.id)
        }
    }
    // Use the same naming mode for map inspectors, lists, and saved-object indexes.
    pub fn label(&self, entity: &Entity) -> String {
        let mut label = if self.show_techtype {
            self.tech_name(entity)
                .unwrap_or_else(|| atlas_core::display_name(entity))
                .to_owned()
        } else {
            atlas_core::display_name(entity).to_owned()
        };
        if self.show_techtype_id
            && let Some(id) = self.entries.get(&entity.id).and_then(|i| i.tech_id)
        {
            label.push_str(&format!(" [{id}]"));
        }
        label
    }
    pub fn row(
        &self,
        regular: &str,
        entities: impl Iterator<Item = impl std::borrow::Borrow<Entity>>,
    ) -> String {
        if !self.show_techtype && !self.show_techtype_id {
            // Imported names separate variants with a middle dot;
            // display uses a comma like every other list.
            return regular.replace(" · Variant ", ", Variant ");
        }
        let names: std::collections::BTreeSet<_> =
            entities.map(|e| self.label(e.borrow())).collect();
        let mut name = names.into_iter().collect::<Vec<_>>().join(" / ");
        if let Some((_, variant)) = regular.split_once(" · Variant ") {
            name.push_str(&format!(", Variant {variant}"));
        }
        name
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn name_toggle_retains_ids_and_distinct_variants_without_inventing_techtypes() {
        let mut names = Names {
            show_techtype: false,
            show_techtype_id: false,
            show_prefab: false,
            show_paths: false,
            entries: BTreeMap::from([(
                "one".into(),
                Identifier {
                    tech_name: Some("PrecursorIonCrystal".into()),
                    tech_id: Some(42),
                },
            )]),
        };
        let e = Entity {
            id: "one".into(),
            name: "Ion cube".into(),
            tech: "PrecursorIonCrystal".into(),
            prefab: "Ion.prefab".into(),
        };
        assert_eq!(names.label(&e), "Ion cube");
        names.show_techtype = true;
        assert_eq!(names.label(&e), "PrecursorIonCrystal");
        names.show_techtype_id = true;
        assert_eq!(names.label(&e), "PrecursorIonCrystal [42]");
        assert_eq!(
            names.row("Ion cube · Variant 2", std::iter::once(&e)),
            "PrecursorIonCrystal [42], Variant 2"
        );
        names.show_techtype = false;
        assert_eq!(names.label(&e), "Ion cube [42]");
        names.show_techtype_id = false;
        assert_eq!(names.label(&e), "Ion cube");
        DisplayOptions {
            tech_name: false,
            tech_id: false,
            prefab_info: true,
            file_paths: true,
        }
        .apply(&mut names);
        assert!(names.show_prefab && names.show_paths);
        assert_eq!(names.label(&e), "Ion cube");
        let paths_only = DisplayOptions {
            file_paths: true,
            ..Default::default()
        };
        assert!(paths_only.allows_field("Prefab path", "WorldEntities/Fish.prefab"));
        assert!(!paths_only.allows_field("Prefab ID", "abc"));
        assert!(DisplayOptions::default().allows_field("Health", "80"));
        let unknown = Entity {
            id: "other".into(),
            name: "Unknown".into(),
            tech: "".into(),
            prefab: "World/ControlRoom.prefab".into(),
        };
        assert_eq!(names.label(&unknown), "Unknown");
    }
}
