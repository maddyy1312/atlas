//! Bounded access to imported reference data and authored/probabilistic locations.
use super::*;
use atlas_core::{biome_at, display_name, expected_candidates};
use std::collections::{BTreeSet, BinaryHeap};
pub const DATASETS: &[(&str, &str)] = &[
    ("encyclopedia", "encyclopedia.json"),
    ("recipes", "recipes.json"),
    ("events", "events.json"),
    ("planning", "planning.json"),
    ("field-guide", "field-guide.json"),
    ("base-planner", "base-planner.json"),
    ("world-features", "world-features.json"),
    ("sites", "overlay-sites.json"),
    ("tech-info", "tech-info.json"),
];
fn read(dataset: &str) -> Result<Value, String> {
    let file = DATASETS
        .iter()
        .find(|(k, _)| *k == dataset)
        .ok_or("Unknown dataset; call atlas_datasets")?
        .1;
    let path = storage::data_dir().join(file);
    let meta = std::fs::metadata(&path).map_err(|_| format!("Import {dataset} data first"))?;
    if meta.len() > 64 * 1024 * 1024 {
        return Err("Reference dataset exceeds 64 MiB".into());
    }
    serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
fn records(v: &Value) -> Vec<(String, &Value)> {
    match v {
        Value::Array(a) => a
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v))
            .collect(),
        Value::Object(o) => {
            let mut rows = vec![];
            for (k, v) in o {
                match v {
                    Value::Array(a) => {
                        rows.extend(a.iter().enumerate().map(|(i, v)| (format!("{k}/{i}"), v)))
                    }
                    Value::Object(m) => {
                        rows.extend(m.iter().map(|(id, v)| (format!("{k}/{id}"), v)))
                    }
                    _ => rows.push((k.clone(), v)),
                }
            }
            rows
        }
        _ => vec![("root".into(), v)],
    }
}
pub fn datasets() -> Value {
    json!({"game":game_profile::active().id(),"datasets":DATASETS.iter().map(|(key,file)|json!({"id":key,"source":file,"available":storage::data_dir().join(file).is_file()})).collect::<Vec<_>>()})
}
pub fn data(args: &Value) -> Result<Value, String> {
    let key = string(args, "dataset")?;
    let value = read(key)?;
    let query = args["query"].as_str().unwrap_or("").to_lowercase();
    let offset = args["offset"].as_u64().unwrap_or(0).min(100000) as usize;
    let exact = args["record"].as_str();
    let rows = records(&value);
    let matching: Vec<_> = rows
        .into_iter()
        .filter(|(path, v)| {
            exact.is_none_or(|id| path == id)
                && (query.is_empty() || format!("{path} {v}").to_lowercase().contains(&query))
        })
        .collect();
    let total = matching.len();
    let rows: Vec<_> = matching
        .into_iter()
        .skip(offset)
        .take(limit(args))
        .map(|(record, value)| json!({"record":record,"value":value}))
        .collect();
    Ok(
        json!({"game":game_profile::active().id(),"dataset":key,"source":DATASETS.iter().find(|(k,_)|*k==key).unwrap().1,"total":total,"offset":offset,"next_offset":if offset+rows.len()<total{Some(offset+rows.len())}else{None},"records":rows}),
    )
}
pub fn search(args: &Value) -> Result<Value, String> {
    let query = string(args, "query")?.to_lowercase();
    let scope = args["dataset"].as_str().unwrap_or("all");
    if scope != "all" && !DATASETS.iter().any(|(k, _)| *k == scope) {
        return Err("Unknown dataset".into());
    }
    let mut out = vec![];
    let mut total = 0;
    let mut unavailable = vec![];
    for (key, file) in DATASETS
        .iter()
        .filter(|(k, _)| scope == "all" || *k == scope)
    {
        let value = match read(key) {
            Ok(v) => v,
            Err(e) => {
                unavailable.push(json!({"dataset":key,"error":e}));
                continue;
            }
        };
        for (record, value) in records(&value) {
            if format!("{record} {value}").to_lowercase().contains(&query) {
                total += 1;
                if out.len() < limit(args) {
                    out.push(json!({"dataset":key,"source":file,"record":record,"value":value}));
                }
            }
        }
    }
    Ok(
        json!({"game":game_profile::active().id(),"total":total,"results":out,"truncated":total>out.len(),"unavailable":unavailable}),
    )
}
struct Hit {
    distance: f32,
    value: Value,
}
impl PartialEq for Hit {
    fn eq(&self, o: &Self) -> bool {
        self.distance == o.distance
    }
}
impl Eq for Hit {}
impl PartialOrd for Hit {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Hit {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.distance.total_cmp(&o.distance)
    }
}
fn keep(heap: &mut BinaryHeap<Hit>, value: Value, distance: f32, n: usize) {
    heap.push(Hit { distance, value });
    if heap.len() > n {
        heap.pop();
    }
}
pub fn locations(app: &DistributionApp, args: &Value) -> Result<Value, String> {
    if app.map_restart {
        return Err(
            "The map import changed. Reload Atlas before querying current locations.".into(),
        );
    }
    let atlas = app
        .atlas
        .as_ref()
        .ok_or("Import and load the 2D map first")?;
    let query = string(args, "query")?.to_lowercase();
    let near = if args.get("near").is_some() {
        point(&args["near"])?
    } else {
        [0.; 3]
    };
    let biome = args["biome"].as_str().unwrap_or("").to_lowercase();
    let ids: BTreeSet<_> = atlas
        .meta
        .types
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            format!("{} {} {}", e.tech, e.id, display_name(e))
                .to_lowercase()
                .contains(&query)
        })
        .map(|(i, _)| i)
        .collect();
    let mut heap = BinaryHeap::new();
    let mut total = 0;
    let n = limit(args);
    let mut add = |entity: usize,
                   pos: [f32; 3],
                   kind: &str,
                   expected: Option<f64>,
                   source: usize,
                   slot_biome: Option<u32>| {
        let name = biome_at(&atlas.meta, &atlas.map_biomes, pos[0], pos[2])
            .and_then(|i| atlas.meta.biomes.get(i))
            .cloned()
            .unwrap_or_default();
        if !biome.is_empty() && !matches_text(&name, &biome) {
            return;
        }
        let distance = (0..3).map(|i| (pos[i] - near[i]).powi(2)).sum::<f32>();
        total += 1;
        if heap.len() == n && heap.peek().is_some_and(|h: &Hit| h.distance <= distance) {
            return;
        }
        let e = &atlas.meta.types[entity];
        keep(
            &mut heap,
            json!({"tech":e.tech,"name":display_name(e),"prefab_id":e.id,"position_xyz":pos,"depth_metres":(-pos[1]).max(0.),"biome":name,"kind":kind,"expected_count":expected,"distance_metres":distance.sqrt(),"source":if kind=="fixed_placement"{"objects.bin"}else{"slots.bin + metadata.json/candidates"},"source_batch":atlas.meta.sources.get(source),"slot_biome":slot_biome}),
            distance,
            n,
        );
    };
    for o in &atlas.objects {
        if ids.contains(&o.entity) {
            add(
                o.entity,
                o.position,
                "fixed_placement",
                None,
                o.source,
                None,
            )
        }
    }
    if args["include_slots"].as_bool().unwrap_or(true) {
        let groups: BTreeSet<u32> = atlas
            .meta
            .candidates
            .iter()
            .filter(|(_, c)| c.iter().any(|c| ids.contains(&c.entity)))
            .filter_map(|(k, _)| k.parse().ok())
            .collect();
        for s in &atlas.slots {
            if !groups.contains(&s.biome) {
                continue;
            }
            if let Some(c) = atlas.meta.candidates.get(&s.biome.to_string()) {
                for (c, expected) in expected_candidates(c, s) {
                    if ids.contains(&c.entity) {
                        add(
                            c.entity,
                            s.position,
                            "possible_spawn_slot",
                            Some(expected),
                            s.source,
                            Some(s.biome),
                        )
                    }
                }
            }
        }
    }
    let mut hits = heap.into_vec();
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    Ok(
        json!({"game":game_profile::active().id(),"query":query,"near":near,"total":total,"locations":hits.into_iter().map(|h|h.value).collect::<Vec<_>>(),"limitations":"Static installed-game data. Fixed placements are authored locations, not a check of the player's save. Spawn slots are probabilistic; expected_count is not a guarantee. Coordinates are world XYZ metres."}),
    )
}
pub fn biomes(app: &DistributionApp, args: &Value) -> Result<Value, String> {
    if app.map_restart {
        return Err("The map import changed. Reload Atlas before querying current biomes.".into());
    }
    let atlas = app.atlas.as_ref().ok_or("Load a map first")?;
    let query = args["query"].as_str().unwrap_or("").to_lowercase();
    let mut counts = vec![0usize; atlas.meta.biomes.len()];
    let mut first = vec![None; counts.len()];
    for (i, b) in atlas.map_biomes.iter().enumerate() {
        let b = *b as usize;
        if b < counts.len() {
            counts[b] += 1;
            if first[b].is_none() {
                first[b] = Some(i)
            }
        }
    }
    let step = atlas.meta.world_size / atlas.meta.width as f32;
    let rows: Vec<_> = atlas
        .meta
        .biomes
        .iter()
        .enumerate()
        .filter(|(_, n)| matches_text(n, &query))
        .map(|(i, name)| {
            let point = first[i].map(|p| {
                [
                    atlas.meta.origin[0] + (p % atlas.meta.width) as f32 * step,
                    atlas.meta.origin[2] + atlas.meta.world_size
                        - (p / atlas.meta.width) as f32 * step,
                ]
            });
            json!({"id":i,"name":name,"raster_cells":counts[i],"sample_xz":point})
        })
        .collect();
    Ok(
        json!({"game":game_profile::active().id(),"source":"metadata.json + biomes.bin","biomes":rows,"layers":(0..6).map(|i|atlas.meta.layer_name(i)).collect::<Vec<_>>(),"limitations":"Raster biome boundaries are horizontal samples. Use location/temperature tools and inspect the chosen site; this does not validate base support or collision."}),
    )
}
pub fn crafting(args: &Value) -> Result<Value, String> {
    use crate::crafting_model::{Catalog, Plan};
    let value = read("recipes")?;
    let catalog = Catalog::parse(&value.to_string())?;
    let selected: std::collections::BTreeMap<String, u64> =
        serde_json::from_value(args["items"].clone())
            .map_err(|_| "items must map recipe IDs to positive quantities".to_string())?;
    if selected.is_empty()
        || selected.len() > 100
        || selected.values().any(|q| *q == 0 || *q > 100000)
    {
        return Err("Provide 1–100 recipes with quantities 1–100000".into());
    }
    let stock: std::collections::BTreeMap<String, u64> =
        serde_json::from_value(args.get("inventory").cloned().unwrap_or(json!({})))
            .map_err(|_| "Invalid inventory".to_string())?;
    let plan = Plan {
        selected,
        gathered: Default::default(),
    };
    let nodes = catalog.with_inventory(&plan, &stock)?;
    fn node(n: &crate::crafting_model::Node, c: &Catalog) -> Value {
        json!({"id":n.id,"name":c.items.get(&n.id).map(|i|i.name.as_str()),"quantity":n.quantity,"batches":n.batches,"children":n.children.iter().map(|n|node(n,c)).collect::<Vec<_>>()})
    }
    Ok(
        json!({"game":game_profile::active().id(),"source":"recipes.json","trees":nodes.iter().map(|n|node(n,&catalog)).collect::<Vec<_>>(),"materials_by_step":catalog.remaining_levels(&nodes),"raw_materials":Catalog::totals(&nodes)}),
    )
}

pub fn temperature(args: &Value) -> Result<Value, String> {
    let value = read("planning")?;
    let data: crate::planning::Data = serde_json::from_value(value).map_err(|e| e.to_string())?;
    let biome = string(args, "biome")?;
    let base = data
        .base_temperature(biome)
        .ok_or("No imported temperature rule for that biome; use its exact atlas_biomes name")?;
    let depth = args["depth"].as_f64().ok_or("Missing depth")? as f32;
    let time = args["time"].as_f64().ok_or("Missing time")? as f32;
    Ok(
        json!({"game":game_profile::active().id(),"source":"planning.json/temperature","biome":biome,"depth":depth,"day_cycle_fraction":time,"temperature_celsius":data.adjusted_temperature(base,depth,time),"limitations":"Authored biome/depth/day model, not a live probe of local thermal sources or weather."}),
    )
}

fn matches_text(text: &str, query: &str) -> bool {
    if text.to_lowercase().contains(&query.to_lowercase()) {
        return true;
    }
    let normalize = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    normalize(text).contains(&normalize(query))
}

/// Reuse the map/site estimator's recovered yields, and the actual recipe graph.
/// This is not an exhaustive loot simulator: absent extraction stays unknown.
pub fn resource_sources(app: &DistributionApp, args: &Value) -> Result<Value, String> {
    let query = string(args, "query")?;
    let mut names = std::collections::BTreeMap::<String, String>::new();
    if let Ok(value) = read("planning") {
        if let Some(table) = value["names"].as_object() {
            for (k, v) in table {
                if let Some(name) = v.as_str() {
                    names.insert(k.clone(), name.into());
                }
            }
        }
    }
    let mut result = vec![];
    let mut total = 0;
    if let Some(atlas) = app.atlas.as_ref().filter(|_| !app.map_restart) {
        for entity in &atlas.meta.types {
            let info = &atlas.tech_info["by_entity"][&entity.id];
            if let Some(yields) = crate::resource_estimates::from_info(info, &names) {
                let outputs: std::collections::BTreeMap<_, _> = yields
                    .outputs
                    .into_iter()
                    .filter(|(tech, _)| {
                        matches_text(tech, query)
                            || names.get(tech).is_some_and(|n| matches_text(n, query))
                    })
                    .collect();
                if !outputs.is_empty() {
                    total += 1;
                    if result.len() < limit(args) {
                        result.push(json!({"kind":"harvest_source","source_tech":entity.tech,"source_name":display_name(entity),"source_prefab_id":entity.id,"expected_outputs":outputs,"provenance":format!("tech-info.json/by_entity/{}",entity.id)}));
                    }
                }
            }
        }
    }
    if let Ok(value) = read("recipes") {
        let catalog = crate::crafting_model::Catalog::parse(&value.to_string())?;
        for item in catalog.items.values().filter(|i| {
            !i.legacy
                && !i.ingredients.is_empty()
                && (matches_text(&i.tech_type, query) || matches_text(&i.name, query))
        }) {
            total += 1;
            if result.len() < limit(args) {
                result.push(json!({"kind":"crafting_source","output_tech":item.tech_type,"output_name":item.name,"output_count":item.output,"recipe_id":item.id,"ingredients":item.ingredients.iter().map(|ingredient|json!({"recipe_id":ingredient.item,"quantity":ingredient.quantity,"tech":catalog.items.get(&ingredient.item).map(|i|i.tech_type.as_str()),"name":catalog.items.get(&ingredient.item).map(|i|i.name.as_str())})).collect::<Vec<_>>(),"provenance":format!("recipes.json/{}",item.id)}));
            }
        }
    }
    Ok(
        json!({"game":game_profile::active().id(),"query":query,"total":total,"sources":result,"truncated":total>result.len(),"map_reload_required":app.map_restart,"limitations":"Only recovered harvest/drop rules and non-legacy crafting recipes are included. Missing loot rules remain unknown. Expected yield is not a guaranteed individual drop. Locate returned source TechTypes or prefab IDs with atlas_find_locations."}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_reference_records_keep_source_paths() {
        let v = json!({"entries":[{"id":"a"}],"names":{"Peeper":"Peeper"}});
        let r = records(&v);
        assert_eq!(r[0].0, "entries/0");
        assert_eq!(r[1].0, "names/Peeper");
    }
    #[test]
    fn nearest_hits_are_bounded_and_sorted() {
        let mut h = BinaryHeap::new();
        for n in [9, 2, 6, 1] {
            keep(&mut h, json!(n), n as f32, 2)
        }
        let mut values = h.into_vec();
        values.sort();
        assert_eq!(
            values.iter().map(|h| h.value.clone()).collect::<Vec<_>>(),
            vec![json!(1), json!(2)]
        );
    }
}
