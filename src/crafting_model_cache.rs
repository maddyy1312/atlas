//! Reusable material expansion and checklist caches for crafting and base planning.
use crate::crafting_model::{Catalog, Node, Plan};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
pub(crate) struct Calculation {
    pub(crate) nodes: Vec<Node>,
    pub(crate) levels: BTreeMap<usize, BTreeMap<String, u64>>,
}
#[derive(Default)]
pub(crate) struct CalculationCache {
    key: Option<(BTreeMap<String, u64>, u64, bool)>,
    result: Option<Result<Arc<Calculation>, String>>,
}
impl CalculationCache {
    pub(crate) fn get(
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
pub(crate) struct ChecklistCache {
    seeds: BTreeSet<String>,
    pub(crate) checked: BTreeSet<String>,
}
impl ChecklistCache {
    pub(crate) fn refresh(&mut self, catalog: &Catalog, plan: &Plan) {
        if self.seeds != plan.gathered {
            self.checked = catalog.checked_items(plan);
            self.seeds = plan.gathered.clone();
        }
    }
}
