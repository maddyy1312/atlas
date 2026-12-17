//! Recipe graph, quantity expansion, and shared material checklist logic.
//! Keep calculations independent from egui so plans remain testable and reusable.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tech_type: String,
    pub category: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default = "one")]
    pub output: u64,
    #[serde(default)]
    pub ingredients: Vec<Ingredient>,
    #[serde(default)]
    pub linked_items: Vec<String>,
    #[serde(default)]
    pub linked_item_ids: Vec<String>,
    #[serde(default)]
    pub legacy: bool,
}
fn one() -> u64 {
    1
}
#[derive(Clone, Deserialize)]
pub struct Ingredient {
    pub item: String,
    pub quantity: u64,
}
#[derive(Clone)]
pub struct Node {
    pub id: String,
    pub quantity: u64,
    pub batches: u64,
    pub children: Vec<Node>,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Plan {
    pub selected: BTreeMap<String, u64>,
    pub gathered: BTreeSet<String>,
}
pub struct Catalog {
    pub items: BTreeMap<String, Item>,
}
impl Catalog {
    pub fn parse(json: &str) -> Result<Self, String> {
        let list: Vec<Item> = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let mut items = BTreeMap::new();
        for item in list {
            if let Some(icon) = &item.icon
                && !valid_icon_path(icon)
            {
                return Err("Invalid crafting icon path".into());
            }
            if item.output == 0 {
                return Err(format!("Zero output: {}", item.id));
            }
            if items.insert(item.id.clone(), item).is_some() {
                return Err("Duplicate item ID".into());
            }
        }
        let catalog = Self { items };
        for id in catalog.items.keys() {
            catalog.expand(id, 1)?;
        }
        Ok(catalog)
    }
    fn dependencies(&self, id: &str, result: &mut BTreeSet<String>) {
        if result.len() >= 10000 || !result.insert(id.into()) {
            return;
        }
        if let Some(item) = self.items.get(id) {
            for ingredient in &item.ingredients {
                self.dependencies(&ingredient.item, result);
            }
        }
    }
    // Explicit checks imply all recipe descendants; both checklist views read this shared result.
    pub fn checked_items(&self, plan: &Plan) -> BTreeSet<String> {
        let mut checked = BTreeSet::new();
        for id in &plan.gathered {
            self.dependencies(id, &mut checked);
        }
        checked
    }
    pub fn set_checked(&self, plan: &mut Plan, id: &str, checked: bool) {
        if checked {
            plan.gathered.insert(id.into());
        } else {
            // Remove every explicit completion that implies this ingredient is complete.
            plan.gathered.retain(|seed| {
                let mut implied = BTreeSet::new();
                self.dependencies(seed, &mut implied);
                !implied.contains(id)
            });
        }
    }
    pub fn expand(&self, id: &str, quantity: u64) -> Result<Node, String> {
        self.walk(id, quantity, &mut BTreeSet::new())
    }
    // Track only the active recursion path, allowing shared ingredients while rejecting recipe cycles.
    fn walk(&self, id: &str, quantity: u64, path: &mut BTreeSet<String>) -> Result<Node, String> {
        let item = self
            .items
            .get(id)
            .ok_or_else(|| format!("Unknown ingredient: {id}"))?;
        if path.len() >= 128 {
            return Err("Recipe chain is too deep".into());
        }
        if !path.insert(id.into()) {
            return Err(format!("Recipe cycle at {id}"));
        }
        // Recipes produce whole batches, so surplus output still requires a full set of ingredients.
        let batches = quantity.div_ceil(item.output);
        let mut children = Vec::new();
        for ingredient in &item.ingredients {
            let count = batches
                .checked_mul(ingredient.quantity)
                .ok_or("Quantity overflow")?;
            if ingredient.quantity == 0 {
                return Err("Ingredient quantity must be positive".into());
            }
            children.push(self.walk(&ingredient.item, count, path)?);
        }
        path.remove(id);
        Ok(Node {
            id: id.into(),
            quantity,
            batches,
            children,
        })
    }
    /// Allocate actual owned items once across the complete plan. Finished
    /// intermediates replace their ingredients; spare batch output is reused.
    pub fn with_inventory(
        &self,
        plan: &Plan,
        stock: &BTreeMap<String, u64>,
    ) -> Result<Vec<Node>, String> {
        fn walk(
            catalog: &Catalog,
            id: &str,
            wanted: u64,
            stock: &mut BTreeMap<String, u64>,
            path: &mut BTreeSet<String>,
        ) -> Result<Option<Node>, String> {
            let have = stock.entry(id.into()).or_default();
            let used = wanted.min(*have);
            *have -= used;
            let quantity = wanted - used;
            if quantity == 0 {
                return Ok(None);
            }
            if path.len() >= 128 {
                return Err("Recipe chain is too deep".into());
            }
            if !path.insert(id.into()) {
                return Err(format!("Recipe cycle at {id}"));
            }
            let item = catalog
                .items
                .get(id)
                .ok_or_else(|| format!("Unknown ingredient {id}"))?;
            let batches = quantity.div_ceil(item.output);
            let mut children = vec![];
            for ingredient in &item.ingredients {
                let count = batches
                    .checked_mul(ingredient.quantity)
                    .ok_or("Quantity overflow")?;
                if let Some(node) = walk(catalog, &ingredient.item, count, stock, path)? {
                    children.push(node)
                }
            }
            if !item.ingredients.is_empty() {
                let spare = batches
                    .checked_mul(item.output)
                    .ok_or("Quantity overflow")?
                    - quantity;
                let owned = stock.entry(id.into()).or_default();
                *owned = owned.checked_add(spare).ok_or("Quantity overflow")?;
                let linked_ids = if item.linked_item_ids.is_empty() {
                    item.linked_items
                        .iter()
                        .filter_map(|label| {
                            catalog
                                .items
                                .values()
                                .find(|i| {
                                    i.id == *label || i.name == *label || i.tech_type == *label
                                })
                                .map(|i| i.id.clone())
                        })
                        .collect::<Vec<_>>()
                } else {
                    item.linked_item_ids.clone()
                };
                for linked in linked_ids {
                    let owned = stock.entry(linked).or_default();
                    *owned = owned.checked_add(batches).ok_or("Quantity overflow")?;
                }
            }
            path.remove(id);
            Ok(Some(Node {
                id: id.into(),
                quantity,
                batches,
                children,
            }))
        }
        let mut stock = stock.clone();
        let mut result = vec![];
        for (id, count) in &plan.selected {
            if let Some(node) = walk(self, id, *count, &mut stock, &mut BTreeSet::new())? {
                result.push(node)
            }
        }
        Ok(result)
    }
    /// Reference implementation for tests; production uses inventory-aware levels.
    #[cfg(test)]
    pub fn levels(nodes: &[Node]) -> BTreeMap<usize, BTreeMap<String, u64>> {
        fn visit(node: &Node, levels: &mut BTreeMap<usize, BTreeMap<String, u64>>) -> usize {
            let step = node
                .children
                .iter()
                .map(|child| visit(child, levels) + 1)
                .max()
                .unwrap_or(0);
            *levels
                .entry(step)
                .or_default()
                .entry(node.id.clone())
                .or_default() += node.quantity;
            step
        }
        let mut levels = BTreeMap::new();
        for node in nodes {
            visit(node, &mut levels);
        }
        levels
    }
    pub fn remaining_levels(&self, nodes: &[Node]) -> BTreeMap<usize, BTreeMap<String, u64>> {
        fn visit(
            catalog: &Catalog,
            node: &Node,
            out: &mut BTreeMap<usize, BTreeMap<String, u64>>,
        ) -> usize {
            let step = if catalog.items[&node.id].ingredients.is_empty() {
                0
            } else {
                node.children
                    .iter()
                    .map(|c| visit(catalog, c, out))
                    .max()
                    .unwrap_or(0)
                    + 1
            };
            *out.entry(step)
                .or_default()
                .entry(node.id.clone())
                .or_default() += node.quantity;
            step
        }
        let mut out = BTreeMap::new();
        for node in nodes {
            visit(self, node, &mut out);
        }
        out
    }
    pub fn totals(nodes: &[Node]) -> BTreeMap<String, u64> {
        fn add(node: &Node, totals: &mut BTreeMap<String, u64>) {
            if node.children.is_empty() {
                *totals.entry(node.id.clone()).or_default() += node.quantity;
            } else {
                for child in &node.children {
                    add(child, totals);
                }
            }
        }
        let mut totals = BTreeMap::new();
        for node in nodes {
            add(node, &mut totals);
        }
        totals
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn catalog() -> Catalog {
        Catalog::parse(r#"[
            {"id":"salvage","name":"Salvage","category":"Raw materials"},
            {"id":"ore","name":"Ore","category":"Raw materials"},
            {"id":"alloy","name":"Alloy","category":"Resources","output":4,"ingredients":[{"item":"salvage","quantity":1}]},
            {"id":"part","name":"Part","category":"Tools","ingredients":[{"item":"alloy","quantity":5},{"item":"ore","quantity":2}]}
        ]"#).unwrap()
    }
    #[test]
    fn roots_batches_leftovers_and_multiple_selections() {
        let c = catalog();
        let alloy = c.expand("alloy", 5).unwrap();
        assert_eq!(alloy.batches, 2);
        assert_eq!(alloy.batches * c.items["alloy"].output - alloy.quantity, 3);
        assert_eq!(alloy.children[0].quantity, 2);
        let nodes = [c.expand("part", 2).unwrap(), c.expand("alloy", 1).unwrap()];
        assert_eq!(nodes[0].id, "part");
        assert_eq!(Catalog::totals(&nodes)["salvage"], 4);
        assert_eq!(Catalog::totals(&nodes)["ore"], 4);
        let levels = Catalog::levels(&nodes);
        assert_eq!(levels[&2]["part"], 2);
        assert_eq!(levels[&1]["alloy"], 11);
        assert_eq!(levels[&0]["salvage"], 4);
    }
    #[test]
    fn owned_intermediates_and_shared_stock_are_allocated_once() {
        let c = catalog();
        let mut p = Plan::default();
        p.selected.insert("part".into(), 2);
        let nodes = c
            .with_inventory(
                &p,
                &BTreeMap::from([("alloy".into(), 6), ("ore".into(), 3)]),
            )
            .unwrap();
        let totals = Catalog::totals(&nodes);
        assert_eq!(nodes[0].children[0].quantity, 4);
        assert_eq!(totals["salvage"], 1);
        assert_eq!(totals["ore"], 1);
        p.selected.insert("alloy".into(), 1);
        let nodes = c
            .with_inventory(&p, &BTreeMap::from([("salvage".into(), 1)]))
            .unwrap();
        // Batch surplus from the first selected output is reused by the next.
        assert_eq!(Catalog::totals(&nodes)["salvage"], 2);
        assert!(
            c.with_inventory(
                &p,
                &BTreeMap::from([("alloy".into(), 1), ("part".into(), 2)])
            )
            .unwrap()
            .is_empty()
        );
    }
    #[test]
    fn shared_batch_surplus_and_linked_outputs_are_reused() {
        let c = catalog();
        let mut p = Plan::default();
        p.selected.insert("alloy".into(), 1);
        p.selected.insert("part".into(), 1);
        let nodes = c.with_inventory(&p, &BTreeMap::new()).unwrap();
        assert_eq!(Catalog::totals(&nodes)["salvage"], 2);
        for field in [r#""linked_item_ids":["ore"]"#, r#""linked_items":["Ore"]"#] {
            let json = format!(
                r#"[{{"id":"a","name":"A","category":"x","ingredients":[{{"item":"raw","quantity":1}}],{field}}},{{"id":"ore","name":"Ore","category":"x"}},{{"id":"raw","name":"Raw","category":"x"}}]"#
            );
            let c = Catalog::parse(&json).unwrap();
            let mut p = Plan::default();
            p.selected.insert("a".into(), 1);
            p.selected.insert("ore".into(), 1);
            let nodes = c.with_inventory(&p, &BTreeMap::new()).unwrap();
            assert_eq!(nodes.len(), 1);
            assert_eq!(Catalog::totals(&nodes)["raw"], 1);
        }
    }
    #[test]
    fn both_checklists_share_cascading_completion() {
        let c = catalog();
        let mut plan = Plan::default();
        c.set_checked(&mut plan, "ore", true);
        c.set_checked(&mut plan, "part", true);
        assert_eq!(c.checked_items(&plan).len(), 4);
        c.set_checked(&mut plan, "part", false);
        assert!(c.checked_items(&plan).contains("ore"));
        assert!(!c.checked_items(&plan).contains("alloy"));
        c.set_checked(&mut plan, "part", true);
        c.set_checked(&mut plan, "salvage", false);
        assert!(!c.checked_items(&plan).contains("part"));
        assert!(!c.checked_items(&plan).contains("salvage"));
    }
    #[test]
    fn rejects_invalid_graphs_and_overflow() {
        assert!(Catalog::parse(r#"[{"id":"x","name":"X","category":"x","ingredients":[{"item":"x","quantity":1}]}]"#).is_err());
        assert!(Catalog::parse(r#"[{"id":"x","name":"X","category":"x","ingredients":[{"item":"absent","quantity":1}]}]"#).is_err());
        assert!(Catalog::parse(r#"[{"id":"x","name":"X","category":"x","output":0}]"#).is_err());
        assert!(catalog().expand("part", u64::MAX).is_err());
    }
}

pub fn valid_icon_path(name: &str) -> bool {
    name.strip_prefix("crafting-icons/").is_some_and(|file| {
        file.len() == 68
            && file.ends_with(".png")
            && file[..64].bytes().all(|c| c.is_ascii_hexdigit())
    })
}
