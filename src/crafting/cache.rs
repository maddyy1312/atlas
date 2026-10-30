//! Derived crafting data is rebuilt only when its input key changes.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[derive(Default)]
pub(super) struct BrowseIndex {
    ordered: Vec<Arc<Item>>,
    pub(super) by_id: BTreeMap<String, Arc<Item>>,
    text: BTreeMap<String, [String; 3]>,
    cached: Option<(FilterKey, Arc<BrowseResult>)>,
}
#[derive(PartialEq, Eq)]
struct FilterKey {
    query: String,
    legacy: bool,
    selected_only: bool,
    selected: BTreeSet<String>,
}
#[derive(Default)]
pub(super) struct BrowseResult {
    pub(super) items: Vec<Arc<Item>>,
    pub(super) tree: CategoryNode,
}
impl BrowseIndex {
    pub(super) fn new(catalog: &Catalog) -> Self {
        let mut index = Self::default();
        for item in catalog.items.values() {
            index.text.insert(
                item.id.clone(),
                [
                    item.name.to_lowercase(),
                    item.category.to_lowercase(),
                    category_path(item).join(" ").to_lowercase(),
                ],
            );
            let item = Arc::new(item.clone());
            index.by_id.insert(item.id.clone(), item.clone());
            index.ordered.push(item);
        }
        index.ordered.sort_by(|a, b| a.name.cmp(&b.name));
        index
    }
    pub(super) fn filter(
        &mut self,
        plan: &Plan,
        query: String,
        legacy: bool,
        selected_only: bool,
    ) -> Arc<BrowseResult> {
        let key = FilterKey {
            query,
            legacy,
            selected_only,
            selected: plan.selected.keys().cloned().collect(),
        };
        if let Some((previous, result)) = &self.cached {
            if previous == &key {
                return result.clone();
            }
        }
        let mut result = BrowseResult::default();
        for item in &self.ordered {
            let selected = key.selected.contains(&item.id);
            if (!item.legacy || legacy || selected)
                && (!selected_only || selected)
                && self.text[&item.id]
                    .iter()
                    .any(|text| text.contains(&key.query))
            {
                result.items.push(item.clone());
                let mut branch = &mut result.tree;
                for part in category_path(item) {
                    branch = branch.children.entry(part.into()).or_default();
                }
                branch.items.push(item.clone());
            }
        }
        let result = Arc::new(result);
        self.cached = Some((key, result.clone()));
        result
    }
}
pub(super) struct Calculation {
    pub(super) nodes: Vec<Node>,
    pub(super) levels: BTreeMap<usize, BTreeMap<String, u64>>,
}
#[derive(Default)]
pub(super) struct CalculationCache {
    key: Option<(BTreeMap<String, u64>, u64, bool)>,
    result: Option<Result<Arc<Calculation>, String>>,
}
impl CalculationCache {
    pub(super) fn get(
        &mut self,
        catalog: &Catalog,
        plan: &Plan,
        stock: &BTreeMap<String, u64>,
        stock_revision: u64,
        use_stock: bool,
    ) -> Result<Arc<Calculation>, String> {
        if self.key.as_ref().is_none_or(|(selected, revision, used)| {
            selected != &plan.selected || *revision != stock_revision || *used != use_stock
        }) {
            let result = catalog
                .with_inventory(
                    plan,
                    if use_stock {
                        stock
                    } else {
                        const { &BTreeMap::new() }
                    },
                )
                .map(|nodes| {
                    let levels = catalog.remaining_levels(&nodes);
                    Arc::new(Calculation { nodes, levels })
                });
            self.key = Some((plan.selected.clone(), stock_revision, use_stock));
            self.result = Some(result);
        }
        self.result.as_ref().unwrap().clone()
    }
}
#[derive(Default)]
pub(super) struct ChecklistCache {
    seeds: BTreeSet<String>,
    pub(super) checked: BTreeSet<String>,
}
impl ChecklistCache {
    pub(super) fn refresh(&mut self, catalog: &Catalog, plan: &Plan) {
        if self.seeds != plan.gathered {
            self.checked = catalog.checked_items(plan);
            self.seeds = plan.gathered.clone();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_calculation_benchmark_when_requested() {
        let Some(root) = std::env::var_os("ATLAS_TEST_DATA").map(PathBuf::from) else {
            return;
        };
        let catalog =
            Catalog::parse(&std::fs::read_to_string(root.join("recipes.json")).unwrap()).unwrap();
        let mut plan = Plan::default();
        for item in catalog
            .items
            .values()
            .filter(|i| !i.legacy && !i.ingredients.is_empty())
            .take(40)
        {
            plan.selected.insert(item.id.clone(), 10);
        }
        let stock = BTreeMap::new();
        let start = std::time::Instant::now();
        for _ in 0..100 {
            let nodes = catalog.with_inventory(&plan, &stock).unwrap();
            std::hint::black_box(catalog.remaining_levels(&nodes));
        }
        let baseline = start.elapsed().as_secs_f64() * 1e6 / 100.;
        let mut cache = CalculationCache::default();
        cache.get(&catalog, &plan, &stock, 0, false).unwrap();
        let start = std::time::Instant::now();
        for _ in 0..1000 {
            std::hint::black_box(cache.get(&catalog, &plan, &stock, 0, false).unwrap());
        }
        println!(
            "crafting calculation: uncached {baseline:.3} us/call; cached {:.3} us/call",
            start.elapsed().as_secs_f64() * 1e6 / 1000.
        );
    }
    #[test]
    fn unchanged_inputs_reuse_results_and_edits_invalidate_the_right_cache() {
        let c=Catalog::parse(r#"[{"id":"a","name":"A","category":"Tools","ingredients":[{"item":"raw","quantity":2}]},{"id":"raw","name":"Raw","category":"Raw materials"}]"#).unwrap();
        let mut p = Plan::default();
        p.selected.insert("a".into(), 1);
        let stock = BTreeMap::new();
        let mut cache = CalculationCache::default();
        let a = cache.get(&c, &p, &stock, 1, false).unwrap();
        let b = cache.get(&c, &p, &stock, 1, false).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        p.gathered.insert("a".into());
        assert!(Arc::ptr_eq(
            &a,
            &cache.get(&c, &p, &stock, 1, false).unwrap()
        ));
        p.selected.insert("a".into(), 2);
        let b = cache.get(&c, &p, &stock, 1, false).unwrap();
        assert!(!Arc::ptr_eq(&a, &b));
        assert_eq!(b.nodes[0].quantity, 2);
        let owned = BTreeMap::from([("a".into(), 2)]);
        assert!(cache.get(&c, &p, &owned, 2, true).unwrap().nodes.is_empty());
        assert!(
            !cache
                .get(&c, &p, &owned, 2, false)
                .unwrap()
                .nodes
                .is_empty()
        );
        let mut check = ChecklistCache::default();
        check.refresh(&c, &p);
        assert!(check.checked.contains("raw"));
        c.set_checked(&mut p, "raw", false);
        check.refresh(&c, &p);
        assert!(!check.checked.contains("a"));
        let mut index = BrowseIndex::new(&c);
        let a = index.filter(&p, "".into(), false, false);
        let b = index.filter(&p, "".into(), false, false);
        assert!(Arc::ptr_eq(&a, &b));
        let b = index.filter(&p, "raw".into(), false, false);
        assert_eq!(b.items.len(), 1);
        assert_eq!(b.items[0].id, "raw");
    }
}
