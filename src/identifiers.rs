//! Resolve display names and optional TechType identifiers from imported metadata.
use std::collections::BTreeMap;
use subnautica_atlas::Entity;
#[derive(serde::Deserialize)]
pub struct Identifier {
    pub tech_name: Option<String>,
    pub tech_id: Option<u32>,
}
pub struct Names {
    pub show_techtype: bool,
    pub entries: BTreeMap<String, Identifier>,
}
impl Names {
    pub fn load() -> Self {
        Self {
            show_techtype: false,
            entries: serde_json::from_str(subnautica_atlas::assets::text(
                "entity-identifiers.json",
            ))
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
        if self.show_techtype {
            self.internal(entity)
        } else {
            subnautica_atlas::display_name(entity).into()
        }
    }
    pub fn row(
        &self,
        regular: &str,
        entities: impl Iterator<Item = impl std::borrow::Borrow<Entity>>,
    ) -> String {
        if !self.show_techtype {
            return regular.into();
        }
        let names: std::collections::BTreeSet<_> =
            entities.map(|e| self.internal(e.borrow())).collect();
        let mut name = names.into_iter().collect::<Vec<_>>().join(" / ");
        if let Some((_, variant)) = regular.split_once(" · Variant ") {
            name.push_str(&format!(" · Variant {variant}"));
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
        assert_eq!(names.label(&e), "PrecursorIonCrystal [42]");
        assert_eq!(
            names.row("Ion cube · Variant 2", std::iter::once(&e)),
            "PrecursorIonCrystal [42] · Variant 2"
        );
        let unknown = Entity {
            id: "other".into(),
            name: "Unknown".into(),
            tech: "".into(),
            prefab: "World/ControlRoom.prefab".into(),
        };
        assert_eq!(names.label(&unknown), "ControlRoom [Prefab ID: other]");
    }
}
