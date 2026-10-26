//! Local, game-extracted PDA encyclopedia. No game content is embedded in the app.
use eframe::egui::{self, RichText};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
};

#[derive(Deserialize)]
struct Document {
    schema_version: u32,
    entries: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    id: String,
    title: String,
    category: Vec<String>,
    body: String,
    image: Option<String>,
    #[serde(default, flatten)]
    details: EntryDetails,
}
#[derive(Deserialize, Default)]
struct EntryDetails {
    #[serde(default)]
    sections: Vec<DetailSection>,
    #[serde(default)]
    acquisition: Vec<Acquisition>,
    #[serde(default)]
    techtypes: Vec<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    models: Vec<ModelChoice>,
}
#[derive(Deserialize)]
struct ModelChoice {
    name: String,
    path: String,
}
#[derive(Deserialize)]
struct DetailsDocument {
    #[serde(default = "details_version")]
    schema_version: u32,
    #[serde(default)]
    entries: HashMap<String, EntryDetails>,
    #[serde(default)]
    extra_entries: Vec<Entry>,
}
#[derive(Debug)]
enum Node {
    Category {
        name: String,
        key: usize,
        children: Vec<Node>,
    },
    Entry(usize),
}

pub struct Encyclopedia {
    data_dir: PathBuf,
    pub save: Option<std::sync::Arc<serde_json::Value>>,
    pub models_enabled: bool,
    pub display: crate::identifiers::DisplayOptions,
    entries: Vec<Entry>,
    tree: Vec<Node>,
    open: HashSet<usize>,
    selected: Option<usize>,
    search: String,
    last_query: String,
    saved_open: Option<HashSet<usize>>,
    error: Option<String>,
    image: Option<(String, Result<egui::TextureHandle, String>)>,
    enlarged: bool,
    zoom: f32,
    fit: bool,
    model_choice: usize,
    preview: crate::map3d::ModelPreview,
    details_status: Option<String>,
}
impl Encyclopedia {
    pub fn new(data_dir: PathBuf) -> Self {
        let mut result = Self {
            preview: crate::map3d::ModelPreview::new(data_dir.clone()),
            data_dir,
            save: None,
            models_enabled: false,
            display: Default::default(),
            entries: vec![],
            tree: vec![],
            open: HashSet::new(),
            selected: None,
            search: String::new(),
            last_query: String::new(),
            saved_open: None,
            error: None,
            image: None,
            enlarged: false,
            zoom: 1.0,
            fit: true,
            model_choice: 0,
            details_status: None,
        };
        result.reload();
        result
    }
    pub fn reload(&mut self) {
        self.preview.reload();
        self.entries.clear();
        self.tree.clear();
        self.selected = None;
        self.image = None;
        self.enlarged = false;
        self.open.clear();
        self.last_query.clear();
        self.saved_open = None;
        match load_document(&self.data_dir) {
            Ok(mut doc) => {
                self.details_status = match load_details(&self.data_dir) {
                    Ok(Some(mut details)) => {
                        let mut ids: HashSet<String> = doc.entries.iter().map(|entry| entry.id.clone()).collect();
                        doc.entries.extend(details.extra_entries.drain(..).filter(|entry| ids.insert(entry.id.clone())));
                        for entry in &mut doc.entries {
                            if let Some(value) = details.entries.remove(&entry.id) { entry.details = value; }
                        }
                        None
                    }
                    Ok(None) => Some("Import encyclopedia details to add game statistics, behavior and unlock information.".into()),
                    Err(error) => Some(format!("Game details unavailable: {error}. Import encyclopedia details again.")),
                };
                self.tree = build_tree(&doc.entries);
                self.entries = doc.entries;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
    /// Returns true when the user requests extraction from their installation.
    #[cfg(test)]
    pub fn ui(&mut self, ctx: &egui::Context) -> bool {
        self.show(ctx, None)
    }
    pub fn ui_with_frame(&mut self, ctx: &egui::Context, frame: &eframe::Frame) -> bool {
        self.show(ctx, frame.gl())
    }
    pub fn destroy(&mut self, gl: &eframe::glow::Context) {
        self.preview.destroy(gl);
    }
    fn show(
        &mut self,
        ctx: &egui::Context,
        gl: Option<&std::sync::Arc<eframe::glow::Context>>,
    ) -> bool {
        let mut import = false;
        if let Some(error) = &self.error {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("PDA Encyclopedia");
                ui.label(error);
                ui.label("Import the encyclopedia from your installed Subnautica game to read entries and view their images.");
                import = ui.button("Import encyclopedia…").clicked();
            });
            return import;
        }
        let query = self.search.trim().to_lowercase();
        let query_changed = query != self.last_query;
        if query_changed {
            if query.is_empty() {
                if let Some(previous) = self.saved_open.take() {
                    self.open = previous;
                }
            } else {
                if self.last_query.is_empty() {
                    self.saved_open = Some(self.open.clone());
                }
                all_keys(&self.tree, &mut self.open);
            }
            self.last_query = query.clone();
        }
        let previous_selection = self.selected;
        let matches: Vec<bool> = self
            .entries
            .iter()
            .map(|entry| matches_query(entry, &query))
            .collect();
        egui::SidePanel::left("encyclopedia_sidebar")
            .default_width(310.0)
            .width_range(220.0..=480.0)
            .show(ctx, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(
                            egui::RichText::new("Search entries…")
                                .color(egui::Color32::from_rgb(144, 164, 176)),
                        )
                        .desired_width(f32::INFINITY),
                );
                // A one-frame override updates each header's own persistent state.
                let mut panel_open = (query_changed && !query.is_empty()).then_some(true);
                ui.horizontal(|ui| {
                    if ui.small_button("Expand all").clicked() {
                        all_keys(&self.tree, &mut self.open);
                        panel_open = Some(true);
                    }
                    if ui.small_button("Collapse all").clicked() {
                        self.open.clear();
                        panel_open = Some(false);
                    }
                });
                ui.separator();
                let pda_matches: Vec<bool> = matches
                    .iter()
                    .enumerate()
                    .map(|(i, m)| *m && !self.entries[i].id.starts_with("tech:"))
                    .collect();
                let reference_matches: Vec<bool> = matches
                    .iter()
                    .enumerate()
                    .map(|(i, m)| *m && self.entries[i].id.starts_with("tech:"))
                    .collect();
                let max_height = (ui.available_height() * 0.6).max(100.0);
                egui::CollapsingHeader::new("PDA Entries")
                    .id_salt("encyclopedia_pda_panel")
                    .default_open(true)
                    .open(panel_open)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("encyclopedia_tree_scroll")
                            .max_height(max_height)
                            .show(ui, |ui| {
                                if !pda_matches.iter().any(|m| *m) {
                                    ui.weak("No matching PDA entries.");
                                }
                                tree_ui(
                                    ui,
                                    &self.tree,
                                    &self.entries,
                                    &pda_matches,
                                    &mut self.open,
                                    &mut self.selected,
                                    self.save.as_deref(),
                                );
                            });
                    });
                ui.separator();
                egui::CollapsingHeader::new("Game Reference")
                    .id_salt("encyclopedia_reference_panel")
                    .default_open(false)
                    .open(panel_open)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("encyclopedia_reference_scroll")
                            .show(ui, |ui| {
                                if !reference_matches.iter().any(|m| *m) {
                                    ui.weak("No matching game reference entries.");
                                }
                                for node in &self.tree {
                                    let nodes = match node {
                                        Node::Category { name, children, .. }
                                            if name.eq_ignore_ascii_case("Game reference") =>
                                        {
                                            children.as_slice()
                                        }
                                        _ => std::slice::from_ref(node),
                                    };
                                    tree_ui(
                                        ui,
                                        nodes,
                                        &self.entries,
                                        &reference_matches,
                                        &mut self.open,
                                        &mut self.selected,
                                        self.save.as_deref(),
                                    );
                                }
                            });
                    });
            });
        if self.selected != previous_selection {
            self.model_choice = 0;
            self.enlarged = false;
            self.image = None;
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            let Some(index) = self.selected else {
                ui.label("Select an encyclopedia entry.");
                return;
            };
            let entry = &self.entries[index];
            ui.add_space(6.0);
            ui.heading(&entry.title);
            if let Some(save) = &self.save
                && !entry.id.starts_with("tech:")
            {
                let obtained = crate::saves::contains(save, "encyclopedia", &entry.id);
                ui.label(
                    RichText::new(if obtained {
                        "✓ Obtained in save"
                    } else {
                        "Not obtained in this save"
                    })
                    .color(if obtained {
                        egui::Color32::LIGHT_GREEN
                    } else {
                        ui.visuals().weak_text_color()
                    }),
                );
            }
            if !entry.category.is_empty() {
                ui.label(RichText::new(entry.category.join(" › ")).small().weak());
            }
            ui.separator();
            let show_pda_image = !entry.id.starts_with("tech:") && entry.image.is_some();
            let image_name = entry.image.clone().filter(|_| show_pda_image);
            if let Some(name) = &image_name {
                if self.image.as_ref().is_none_or(|(loaded, _)| loaded != name) {
                    self.image = Some((name.clone(), load_texture(ctx, &self.data_dir, name)));
                }
            } else {
                self.image = None;
            }
            // Media stays outside the text scroller so wheel gestures cannot move both.
            let has_model = self.models_enabled
                && (entry.details.model.is_some() || !entry.details.models.is_empty());
            if show_pda_image || has_model {
                ui.columns(if show_pda_image && has_model { 2 } else { 1 }, |columns| {
                    if show_pda_image {
                        let ui = &mut columns[0];
                        ui.strong("PDA image");
                        if let Some((_, image)) = &self.image {
                            match image {
                                Ok(texture) => {
                                    let size = fit_size(
                                        texture.size_vec2(),
                                        egui::vec2(ui.available_width(), 400.0),
                                    );
                                    if ui
                                        .add(
                                            egui::Image::new(texture)
                                                .fit_to_exact_size(size)
                                                .sense(egui::Sense::click()),
                                        )
                                        .on_hover_text("Click to enlarge")
                                        .clicked()
                                    {
                                        self.enlarged = true;
                                        self.fit = true;
                                    }
                                    ui.add_space(12.0);
                                }
                                Err(error) => {
                                    ui.colored_label(
                                        ui.visuals().error_fg_color,
                                        format!("Image unavailable: {error}"),
                                    );
                                }
                            }
                        }
                    }
                    if has_model {
                        let ui = &mut columns[usize::from(show_pda_image)];
                        ui.strong("3D model");
                        let choices = &entry.details.models;
                        if choices.len() > 1 {
                            self.model_choice = self.model_choice.min(choices.len() - 1);
                            egui::ComboBox::from_id_salt("entry_model_choice")
                                .selected_text(&choices[self.model_choice].name)
                                .show_ui(ui, |ui| {
                                    for (i, model) in choices.iter().enumerate() {
                                        ui.selectable_value(&mut self.model_choice, i, &model.name);
                                    }
                                });
                        }
                        if let Some(model) = choices
                            .get(self.model_choice)
                            .map(|m| &m.path)
                            .or(entry.details.model.as_ref())
                        {
                            self.preview.show(ui, gl, model);
                        } else {
                            ui.weak("No imported model.");
                        }
                    }
                });
                ui.separator();
            }
            egui::ScrollArea::vertical()
                .id_salt(("encyclopedia_entry", &entry.id))
                .show(ui, |ui| {
                    ui.add_space(10.0);
                    if !entry.body.trim().is_empty() {
                        egui::CollapsingHeader::new("PDA entry")
                            .id_salt(("entry_body", &entry.id))
                            .default_open(true)
                            .show(ui, |ui| {
                                ui.label(rich_text(&entry.body, ui));
                            });
                    }
                    ui.add_space(12.0);
                    ui.push_id(&entry.id, |ui| {
                        acquisition_ui(ui, &entry.details.acquisition, self.display.file_paths);
                        sections_ui(ui, &entry.details.sections, self.display);
                        if self.display.tech_name && !entry.details.techtypes.is_empty() {
                            egui::CollapsingHeader::new("Technical identifiers").show(ui, |ui| {
                                ui.label(entry.details.techtypes.join(", "));
                            });
                        }
                    });
                    if self.details_status.is_none()
                        && entry.details.sections.is_empty()
                        && entry.details.acquisition.is_empty()
                    {
                        ui.weak("No additional game data was found for this entry.");
                    }
                    if let Some(status) = &self.details_status {
                        ui.add_space(12.0);
                        ui.weak(status);
                        if ui.small_button("Import encyclopedia details…").clicked() {
                            import = true;
                        }
                    }
                });
        });
        if self.enlarged
            && let Some((_, Ok(texture))) = &self.image
        {
            egui::Window::new("Encyclopedia image")
                .id(egui::Id::new("encyclopedia_image_window"))
                .open(&mut self.enlarged)
                .resizable(true)
                .default_size([900.0, 650.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(self.fit, "Fit").clicked() {
                            self.fit = true;
                        }
                        if ui.button("Actual size").clicked() {
                            self.fit = false;
                            self.zoom = 1.0;
                        }
                        if ui
                            .add(egui::Slider::new(&mut self.zoom, 0.25..=4.0).text("Zoom"))
                            .changed()
                        {
                            self.fit = false;
                        }
                    });
                    let size = if self.fit {
                        fit_size(texture.size_vec2(), ui.available_size())
                    } else {
                        texture.size_vec2() * self.zoom
                    };
                    egui::ScrollArea::both().show(ui, |ui| {
                        ui.add(egui::Image::new(texture).fit_to_exact_size(size));
                    });
                });
        }
        import
    }
}
#[derive(Deserialize, Default)]
struct DetailSection {
    title: String,
    #[serde(default)]
    rows: Vec<DetailRow>,
    #[serde(default)]
    notes: Vec<DetailNote>,
    #[serde(default)]
    source: Option<String>,
}
#[derive(Deserialize)]
struct DetailRow {
    label: String,
    value: String,
    #[serde(default)]
    source: Option<String>,
}
#[derive(Deserialize)]
struct DetailNote {
    text: String,
    #[serde(default)]
    source: Option<String>,
}
#[derive(Deserialize)]
struct Acquisition {
    method: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    source: Option<String>,
}
fn matches_query(entry: &Entry, query: &str) -> bool {
    let contains = |value: &str| value.to_lowercase().contains(query);
    query.is_empty()
        || contains(&entry.title)
        || contains(&plain_text(&entry.body))
        || entry.category.iter().any(|value| contains(value))
        || entry.details.techtypes.iter().any(|value| contains(value))
        || entry
            .details
            .acquisition
            .iter()
            .any(|item| contains(&item.method) || contains(&item.description))
        || entry.details.sections.iter().any(|section| {
            contains(&section.title)
                || section
                    .rows
                    .iter()
                    .any(|row| contains(&row.label) || contains(&row.value))
                || section.notes.iter().any(|note| contains(&note.text))
        })
}
fn source_label(ui: &mut egui::Ui, source: Option<&str>) {
    if let Some(source) = source.filter(|s| !s.trim().is_empty()) {
        ui.small("Source").on_hover_text(source);
    }
}
fn acquisition_ui(ui: &mut egui::Ui, items: &[Acquisition], paths: bool) {
    if items.is_empty() {
        return;
    }
    egui::CollapsingHeader::new("Acquisition & unlock")
        .id_salt("entry_acquisition")
        .default_open(true)
        .show(ui, |ui| {
            for item in items {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&item.method);
                    if paths {
                        source_label(ui, item.source.as_deref());
                    }
                });
                if !item.description.is_empty() {
                    ui.label(&item.description);
                }
                ui.add_space(6.0);
            }
        });
}
fn sections_ui(
    ui: &mut egui::Ui,
    sections: &[DetailSection],
    display: crate::identifiers::DisplayOptions,
) {
    for (index, section) in sections.iter().enumerate() {
        egui::CollapsingHeader::new(&section.title)
            .id_salt(("entry_details", index))
            .default_open(true)
            .show(ui, |ui| {
                egui::Grid::new(("entry_detail_rows", index))
                    .num_columns(2)
                    .max_col_width((ui.available_width() - 24.0) * 0.5)
                    .striped(true)
                    .spacing([24.0, 7.0])
                    .show(ui, |ui| {
                        for row in &section.rows {
                            if !display.allows_field(&row.label, &row.value) {
                                continue;
                            }
                            let response = ui.label(RichText::new(&row.label).weak());
                            if let Some(source) = row.source.as_ref().filter(|_| display.file_paths)
                            {
                                response.on_hover_text(source);
                            }
                            let response = ui.label(&row.value);
                            if let Some(source) = row.source.as_ref().filter(|_| display.file_paths)
                            {
                                response.on_hover_text(source);
                            }
                            ui.end_row();
                        }
                    });
                for note in &section.notes {
                    ui.add_space(5.0);
                    let response = ui.label(&note.text);
                    if let Some(source) = note.source.as_ref().filter(|_| display.file_paths) {
                        response.on_hover_text(source);
                    }
                }
                if display.file_paths {
                    source_label(ui, section.source.as_deref());
                }
            });
        ui.add_space(8.0);
    }
}

// Validate the entry document at the boundary, keeping rendering code focused on navigation.
fn load_document(root: &Path) -> Result<Document, String> {
    let path = safe_path(root, "encyclopedia.json")
        .map_err(|_| "Encyclopedia has not been imported yet.".to_string())?;
    if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
        return Err("The local encyclopedia file is too large. Import it again.".into());
    }
    let doc: Document = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("Could not read the local encyclopedia: {e}. Import it again."))?;
    if doc.schema_version != 1 || doc.entries.is_empty() || doc.entries.len() > 20_000 {
        return Err(
            "The local encyclopedia format is unsupported or empty. Import it again.".into(),
        );
    }
    let mut ids = HashSet::new();
    for entry in &doc.entries {
        if entry.id.is_empty()
            || entry.title.is_empty()
            || !ids.insert(&entry.id)
            || entry.category.len() > 20
        {
            return Err("The local encyclopedia contains invalid entries. Import it again.".into());
        }
        validate_model(&entry.details)?;
        if let Some(name) = &entry.image
            && (!relative_path(name) || !name.starts_with("encyclopedia-images/"))
        {
            return Err(
                "The local encyclopedia contains an invalid image path. Import it again.".into(),
            );
        }
    }
    Ok(doc)
}
fn details_version() -> u32 {
    1
}
fn load_details(root: &Path) -> Result<Option<DetailsDocument>, String> {
    if !root.join("encyclopedia-details.json").exists() {
        return Ok(None);
    }
    let path = safe_path(root, "encyclopedia-details.json")?;
    if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
        return Err("Details file is too large".into());
    }
    let doc: DetailsDocument =
        serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    if doc.schema_version != 1 {
        return Err("Unsupported details format".into());
    }
    for entry in doc.entries.values() {
        validate_model(entry)?;
    }
    if doc.extra_entries.len() > 20_000 {
        return Err("Too many game reference entries".into());
    }
    for entry in &doc.extra_entries {
        if entry.id.is_empty() || entry.title.is_empty() || entry.category.len() > 20 {
            return Err("Invalid game reference entry".into());
        }
        if let Some(image) = &entry.image
            && (!relative_path(image) || !image.starts_with("encyclopedia-images/"))
        {
            return Err("Invalid game reference image".into());
        }
        validate_model(&entry.details)?;
    }
    Ok(Some(doc))
}
fn validate_model(entry: &EntryDetails) -> Result<(), String> {
    for model in entry
        .model
        .iter()
        .chain(entry.models.iter().map(|m| &m.path))
    {
        if !relative_path(model)
            || !model.starts_with("encyclopedia-models/")
            || !model.ends_with(".bin")
        {
            return Err("Invalid model path".into());
        }
    }
    Ok(())
}
fn relative_path(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('\\')
        && !name.contains(':')
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}
// Resolve imported image paths inside the dataset directory before loading them.
fn safe_path(root: &Path, name: &str) -> Result<PathBuf, String> {
    if !relative_path(name) {
        return Err("Invalid local file path".into());
    }
    let canonical_root = root.canonicalize().map_err(|e| e.to_string())?;
    let canonical = canonical_root
        .join(name)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if !canonical.starts_with(&canonical_root) || !canonical.is_file() {
        return Err("File is outside the imported data folder".into());
    }
    Ok(canonical)
}
fn load_texture(
    ctx: &egui::Context,
    root: &Path,
    name: &str,
) -> Result<egui::TextureHandle, String> {
    let path = safe_path(root, name)?;
    if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
        return Err("Image is too large".into());
    }
    let mut reader = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    if reader.format() != Some(image::ImageFormat::Png) {
        return Err("Expected a PNG image".into());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|e| e.to_string())?;
    let limit = ctx.input(|input| input.max_texture_side).clamp(1, 4096) as u32;
    let decoded = if decoded.width() > limit || decoded.height() > limit {
        decoded.thumbnail(limit, limit)
    } else {
        decoded
    }
    .to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    Ok(ctx.load_texture(
        format!("encyclopedia/{name}"),
        egui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw()),
        egui::TextureOptions::LINEAR,
    ))
}
fn fit_size(image: egui::Vec2, available: egui::Vec2) -> egui::Vec2 {
    image
        * (available.x.max(1.0) / image.x)
            .min(available.y.max(1.0) / image.y)
            .min(1.0)
}
fn build_tree(entries: &[Entry]) -> Vec<Node> {
    fn insert(nodes: &mut Vec<Node>, categories: &[String], entry: usize, key: &mut usize) {
        if categories.is_empty() {
            nodes.push(Node::Entry(entry));
            return;
        }
        let index = nodes
            .iter()
            .position(|n| matches!(n, Node::Category{name, ..} if name == &categories[0]));
        let index = index.unwrap_or_else(|| {
            let index = nodes.len();
            nodes.push(Node::Category {
                name: categories[0].clone(),
                key: *key,
                children: vec![],
            });
            *key += 1;
            index
        });
        if let Node::Category { children, .. } = &mut nodes[index] {
            insert(children, &categories[1..], entry, key);
        }
    }
    let mut result = vec![];
    let mut key = 0;
    for (index, entry) in entries.iter().enumerate() {
        insert(&mut result, &entry.category, index, &mut key);
    }
    fn sort_nodes(nodes: &mut [Node], entries: &[Entry]) {
        for node in nodes.iter_mut() {
            if let Node::Category { children, .. } = node {
                sort_nodes(children, entries);
            }
        }
        fn label<'a>(node: &'a Node, entries: &'a [Entry]) -> &'a str {
            match node {
                Node::Category { name, .. } => name,
                Node::Entry(index) => &entries[*index].title,
            }
        }
        nodes.sort_by_cached_key(|node| label(node, entries).to_lowercase());
    }
    sort_nodes(&mut result, entries);
    result
}
fn all_keys(nodes: &[Node], open: &mut HashSet<usize>) {
    for node in nodes {
        if let Node::Category { key, children, .. } = node {
            open.insert(*key);
            all_keys(children, open);
        }
    }
}
fn visible(node: &Node, matches: &[bool]) -> bool {
    match node {
        Node::Entry(index) => matches[*index],
        Node::Category { children, .. } => children.iter().any(|n| visible(n, matches)),
    }
}
fn tree_ui(
    ui: &mut egui::Ui,
    nodes: &[Node],
    entries: &[Entry],
    matches: &[bool],
    open: &mut HashSet<usize>,
    selected: &mut Option<usize>,
    save: Option<&serde_json::Value>,
) {
    for node in nodes {
        if !visible(node, matches) {
            continue;
        }
        match node {
            Node::Entry(index) => {
                let entry = &entries[*index];
                let label = if let Some(save) = save.filter(|_| !entry.id.starts_with("tech:")) {
                    let color = if crate::saves::contains(save, "encyclopedia", &entry.id) {
                        egui::Color32::LIGHT_GREEN
                    } else {
                        egui::Color32::LIGHT_RED
                    };
                    RichText::new(&entry.title).color(color)
                } else {
                    RichText::new(&entry.title)
                };
                if ui
                    .selectable_label(*selected == Some(*index), label)
                    .clicked()
                {
                    *selected = Some(*index);
                }
            }
            Node::Category {
                name,
                key,
                children,
            } => {
                let expanded = open.contains(key);
                let response = egui::CollapsingHeader::new(name)
                    .id_salt(("encyclopedia_category", key))
                    .open(Some(expanded))
                    .show(ui, |ui| {
                        tree_ui(ui, children, entries, matches, open, selected, save)
                    });
                if response.header_response.clicked() {
                    if expanded {
                        open.remove(key);
                    } else {
                        open.insert(*key);
                    }
                }
            }
        }
    }
}
/// Unity rich-text tags are presentation instructions, not text to display.
fn plain_text(body: &str) -> String {
    text_parts(body).into_iter().map(|(text, _)| text).collect()
}
fn text_parts(body: &str) -> Vec<(String, bool)> {
    let mut parts = vec![];
    let mut rest = body;
    let mut bold = false;
    while let Some(start) = rest.find('<') {
        if start > 0 {
            parts.push((rest[..start].to_string(), bold));
        }
        let tail = &rest[start..];
        let Some(end) = tail.find('>') else {
            parts.push((tail.to_string(), bold));
            return parts;
        };
        let tag = tail[1..end].trim().to_lowercase();
        match tag.as_str() {
            "b" => bold = true,
            "/b" => bold = false,
            "br" | "br/" | "br /" | "/p" => parts.push(("\n".into(), bold)),
            _ => {
                // Preserve ordinary comparisons, but omit Unity's formatting/sprite tags.
                if !(tag.starts_with("color")
                    || tag.starts_with("/color")
                    || tag.starts_with("size")
                    || tag.starts_with("/size")
                    || tag == "i"
                    || tag == "/i"
                    || tag == "p"
                    || tag.starts_with("sprite")
                    || tag.starts_with("align")
                    || tag.starts_with("/align"))
                {
                    parts.push((tail[..=end].to_string(), bold));
                }
            }
        }
        rest = &tail[end + 1..];
    }
    parts.push((rest.to_string(), bold));
    for (text, _) in &mut parts {
        *text = text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
            .replace("&quot;", "\"")
            .replace("&nbsp;", " ");
    }
    parts
}
fn rich_text(body: &str, ui: &egui::Ui) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    for (text, bold) in text_parts(body) {
        let mut font = egui::TextStyle::Body.resolve(ui.style());
        if bold {
            font.size += 1.0;
        }
        job.append(
            &text,
            0.0,
            egui::TextFormat {
                font_id: font,
                color: if bold {
                    ui.visuals().strong_text_color()
                } else {
                    ui.visuals().text_color()
                },
                ..Default::default()
            },
        );
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    fn labels(output: &egui::FullOutput) -> Vec<(String, egui::Pos2)> {
        fn collect(shape: &egui::Shape, result: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::Shape::Text(t) => {
                    result.push((t.galley.job.text.clone(), t.pos + t.galley.size() * 0.5))
                }
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, result)
                    }
                }
                _ => {}
            }
        }
        let mut result = vec![];
        for s in &output.shapes {
            collect(&s.shape, &mut result);
        }
        result
    }
    fn render(
        app: &mut Encyclopedia,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1100., 800.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.ui(ctx);
            },
        )
    }
    fn click_label(app: &mut Encyclopedia, ctx: &egui::Context, label: &str) {
        let out = render(app, ctx, vec![]);
        let pos = labels(&out)
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("Missing {label}"))
            .1;
        for pressed in [true, false] {
            render(
                app,
                ctx,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
    }
    #[test]
    fn pda_and_reference_panels_expand_and_collapse_independently() {
        let ctx = egui::Context::default();
        ctx.style_mut(|s| s.animation_time = 0.0);
        let mut app = Encyclopedia::new(std::env::temp_dir().join("atlas-empty-panels-test"));
        app.error = None;
        app.entries = vec![
            entry("Fish", &["Life"]),
            entry("tech:Knife", &["Game reference", "Tools"]),
        ];
        app.tree = build_tree(&app.entries);
        render(&mut app, &ctx, vec![]);
        let out = render(&mut app, &ctx, vec![]);
        let text = labels(&out);
        assert!(text.iter().any(|(s, _)| s == "PDA Entries"));
        assert!(text.iter().any(|(s, _)| s == "Game Reference"));
        assert!(!text.iter().any(|(s, _)| s == "tech:Knife"));
        click_label(&mut app, &ctx, "Expand all");
        let out = render(&mut app, &ctx, vec![]);
        let text = labels(&out);
        assert!(text.iter().any(|(s, _)| s == "Life"));
        assert!(text.iter().any(|(s, _)| s == "tech:Knife"), "{text:?}");
        click_label(&mut app, &ctx, "Life");
        let out = render(&mut app, &ctx, vec![]);
        let text = labels(&out);
        assert!(text.iter().any(|(s, _)| s == "Life"));
        assert!(!text.iter().any(|(s, _)| s == "Fish"));
        assert!(text.iter().any(|(s, _)| s == "tech:Knife"), "{text:?}");
        click_label(&mut app, &ctx, "Collapse all");
        let out = render(&mut app, &ctx, vec![]);
        assert!(!labels(&out).iter().any(|(s, _)| s == "tech:Knife"));
    }
    #[test]
    fn models_stay_hidden_until_enabled() {
        let ctx = egui::Context::default();
        let mut app = Encyclopedia::new(std::env::temp_dir().join("atlas-empty-model-toggle-test"));
        app.error = None;
        let mut e = entry("Fish", &["Life"]);
        e.details.model = Some("encyclopedia-models/fish.bin".into());
        app.entries = vec![e];
        app.tree = build_tree(&app.entries);
        app.selected = Some(0);
        assert!(!app.models_enabled);
        let out = render(&mut app, &ctx, vec![]);
        assert!(!labels(&out).iter().any(|(s, _)| s == "3D model"));
        app.models_enabled = true;
        let out = render(&mut app, &ctx, vec![]);
        assert!(labels(&out).iter().any(|(s, _)| s == "3D model"));
    }
    fn entry(id: &str, category: &[&str]) -> Entry {
        Entry {
            id: id.into(),
            title: id.into(),
            category: category.iter().map(|s| s.to_string()).collect(),
            body: "Body".into(),
            image: None,
            details: EntryDetails::default(),
        }
    }
    #[test]
    fn tree_matches_game_alphabetical_sibling_order() {
        let entries = vec![
            entry("z", &["Life", "Fauna"]),
            entry("a", &["Technical"]),
            entry("b", &["Life", "Flora"]),
            entry("c", &["Life", "Fauna"]),
        ];
        let tree = build_tree(&entries);
        let Node::Category { name, children, .. } = &tree[0] else {
            panic!()
        };
        assert_eq!(name, "Life");
        let Node::Category { name, children, .. } = &children[0] else {
            panic!()
        };
        assert_eq!(name, "Fauna");
        assert!(matches!(children[..], [Node::Entry(3), Node::Entry(0)]));
        let mut open = HashSet::new();
        all_keys(&tree, &mut open);
        assert_eq!(open.len(), 4);
        assert!(visible(&tree[0], &[false, false, false, true]));
        assert!(!visible(&tree[1], &[false, false, false, true]));
    }
    #[test]
    fn unity_text_preserves_lines_unicode_and_comparisons() {
        assert_eq!(
            plain_text("<color=#fff><b>生命</b></color><br>One\nTwo &amp; Three < 5 > 2"),
            "生命\nOne\nTwo & Three < 5 > 2"
        );
        assert_eq!(text_parts("<b>Strong</b>")[0], ("Strong".into(), true));
    }
    #[test]
    fn paths_cannot_escape_cache() {
        for path in [
            "../secret",
            "/tmp/secret",
            "encyclopedia-images/../../secret",
            "C:\\secret",
            "encyclopedia-images\\x.png",
        ] {
            assert!(!relative_path(path), "{path}");
        }
        assert!(relative_path("encyclopedia-images/fish.png"));
    }
    #[test]
    fn missing_data_renders_import_action_without_map_data() {
        let mut app =
            Encyclopedia::new(std::env::temp_dir().join("atlas-nonexistent-encyclopedia-fixture"));
        let ctx = egui::Context::default();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            assert!(!app.ui(ctx));
        });
        assert!(app.error.is_some());
        assert!(!output.shapes.is_empty());
    }
    #[test]
    fn fit_image_preserves_aspect_and_never_upscales() {
        assert_eq!(
            fit_size(egui::vec2(200.0, 100.0), egui::vec2(100.0, 100.0)),
            egui::vec2(100.0, 50.0)
        );
        assert_eq!(
            fit_size(egui::vec2(200.0, 100.0), egui::vec2(1000.0, 1000.0)),
            egui::vec2(200.0, 100.0)
        );
    }
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "atlas-encyclopedia-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::create_dir_all(path.join("encyclopedia-images")).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn local_png_decodes_to_texture_and_bad_images_fail() {
        let fixture = Fixture::new();
        let pixels = image::RgbaImage::from_pixel(4, 2, image::Rgba([10, 20, 30, 255]));
        pixels
            .save(fixture.0.join("encyclopedia-images/fish.png"))
            .unwrap();
        let ctx = egui::Context::default();
        let texture = load_texture(&ctx, &fixture.0, "encyclopedia-images/fish.png").unwrap();
        assert_eq!(texture.size(), [4, 2]);
        std::fs::write(fixture.0.join("encyclopedia-images/bad.png"), b"not a PNG").unwrap();
        assert!(load_texture(&ctx, &fixture.0, "encyclopedia-images/bad.png").is_err());
        assert!(load_texture(&ctx, &fixture.0, "../fish.png").is_err());
    }
    #[cfg(unix)]
    #[test]
    fn symlink_to_outside_data_is_rejected() {
        let fixture = Fixture::new();
        let outside = Fixture::new();
        std::fs::write(outside.0.join("secret.png"), b"secret").unwrap();
        std::os::unix::fs::symlink(
            outside.0.join("secret.png"),
            fixture.0.join("encyclopedia-images/escape.png"),
        )
        .unwrap();
        assert!(safe_path(&fixture.0, "encyclopedia-images/escape.png").is_err());
    }
    #[test]
    fn category_name_click_opens_and_closes_children() {
        let ctx = egui::Context::default();
        let entries = vec![entry("Peeper", &["Life"])];
        let tree = build_tree(&entries);
        let mut open = HashSet::new();
        let mut selected = None;
        let mut render = |events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 480.0),
                )),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    tree_ui(ui, &tree, &entries, &[true], &mut open, &mut selected, None)
                });
            });
            !open.is_empty()
        };
        assert!(!render(vec![]));
        let click = || {
            vec![
                egui::Event::PointerMoved(egui::pos2(35.0, 18.0)),
                egui::Event::PointerButton {
                    pos: egui::pos2(35.0, 18.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
                egui::Event::PointerButton {
                    pos: egui::pos2(35.0, 18.0),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ]
        };
        assert!(render(click()));
        // A second click closes it again; selection remains independent.
        assert!(!render(click()));
        drop(render);
        assert!(open.is_empty());
        assert!(selected.is_none());
    }
    #[test]
    fn search_expands_categories_then_restores_user_collapse_state() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("encyclopedia.json"), r#"{"schema_version":1,"entries":[{"id":"Fish","title":"Peeper","category":["Life","Fauna"],"body":"Strong fins"}]}"#).unwrap();
        let mut app = Encyclopedia::new(fixture.0.clone());
        let ctx = egui::Context::default();
        assert!(app.open.is_empty());
        app.search = "fins".into();
        let _ = ctx.run(Default::default(), |ctx| {
            app.ui(ctx);
        });
        assert_eq!(app.open.len(), 2);
        app.search.clear();
        let _ = ctx.run(Default::default(), |ctx| {
            app.ui(ctx);
        });
        assert!(app.open.is_empty());
        assert!(app.error.is_none());
    }
    #[test]
    fn selected_entry_and_enlarged_image_render_from_local_files() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("encyclopedia.json"), r#"{"schema_version":1,"entries":[{"id":"Fish","title":"Peeper","category":["Life"],"body":"<b>Fins</b>\nStrong","image":"encyclopedia-images/fish.png"}]}"#).unwrap();
        image::RgbaImage::from_pixel(10, 5, image::Rgba([0, 100, 200, 255]))
            .save(fixture.0.join("encyclopedia-images/fish.png"))
            .unwrap();
        let mut app = Encyclopedia::new(fixture.0.clone());
        app.selected = Some(0);
        let ctx = egui::Context::default();
        let output = ctx.run(Default::default(), |ctx| {
            app.ui(ctx);
        });
        assert!(matches!(app.image, Some((_, Ok(_)))));
        assert!(!output.textures_delta.set.is_empty());
        app.enlarged = true;
        app.fit = false;
        app.zoom = 2.0;
        let output = ctx.run(Default::default(), |ctx| {
            app.ui(ctx);
        });
        assert!(app.enlarged);
        assert!(!output.shapes.is_empty());
    }
    #[test]
    fn imported_game_entry_image_opens_by_clicking() {
        let Some(root) = std::env::var_os("ATLAS_TEST_DATA").map(PathBuf::from) else {
            return;
        };
        if !root.join("encyclopedia.json").is_file() {
            return;
        }
        let mut app = Encyclopedia::new(root);
        assert!(app.error.is_none(), "{:?}", app.error);
        app.selected = app.entries.iter().position(|entry| entry.id == "Peeper");
        assert!(app.selected.is_some());
        let ctx = egui::Context::default();
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1450.0, 930.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.ui(ctx);
                },
            )
        };
        frame(vec![]);
        let output = frame(vec![]);
        let position = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default() => {
                    Some(mesh.calc_bounds().center())
                }
                egui::Shape::Rect(rect) if rect.brush.is_some() => Some(rect.rect.center()),
                _ => None,
            })
            .expect("Entry image must be displayed");
        frame(vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            },
        ]);
        frame(vec![egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        assert!(app.enlarged);
        assert!(matches!(app.image, Some((_, Ok(_)))));
    }
    #[test]
    fn duplicate_entries_and_invalid_image_paths_need_reimport() {
        let fixture = Fixture::new();
        for json in [
            r#"{"schema_version":1,"entries":[{"id":"A","title":"A","category":[],"body":"","image":"../secret.png"}]}"#,
            r#"{"schema_version":1,"entries":[{"id":"A","title":"A","category":[],"body":""},{"id":"A","title":"B","category":[],"body":""}]}"#,
        ] {
            std::fs::write(fixture.0.join("encyclopedia.json"), json).unwrap();
            assert!(load_document(&fixture.0).is_err());
        }
    }
    #[test]
    fn optional_sourced_details_merge_without_requiring_media() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("encyclopedia.json"), r#"{"schema_version":1,"entries":[{"id":"Fish","title":"Fish","category":["Life"],"body":"Entry"}]}"#).unwrap();
        std::fs::write(fixture.0.join("encyclopedia-details.json"), r#"{"entries":{"Fish":{"sections":[{"title":"Stats","rows":[{"label":"Health","value":"80","source":"Test fixture component"}],"notes":[{"text":"Synthetic rule","source":"Test fixture rule"}]}],"acquisition":[{"method":"Scan","description":"Synthetic scan target","source":"Test fixture scanner"}],"techtypes":["Fish"]}}}"#).unwrap();
        let mut app = Encyclopedia::new(fixture.0.clone());
        assert!(app.error.is_none());
        assert!(app.details_status.is_none());
        assert_eq!(app.entries[0].details.sections[0].rows[0].value, "80");
        assert_eq!(app.entries[0].details.acquisition[0].method, "Scan");
        assert!(matches_query(&app.entries[0], "health"));
        assert!(matches_query(&app.entries[0], "synthetic rule"));
        assert!(!matches_query(&app.entries[0], "absentword"));
        app.selected = Some(0);
        let ctx = egui::Context::default();
        let output = ctx.run(Default::default(), |ctx| {
            app.ui(ctx);
        });
        assert!(!output.shapes.is_empty());
        fn text(shape: &egui::epaint::Shape) -> String {
            match shape {
                egui::epaint::Shape::Text(shape) => shape.galley.job.text.clone(),
                egui::epaint::Shape::Vec(shapes) => {
                    shapes.iter().map(text).collect::<Vec<_>>().join("\n")
                }
                _ => String::new(),
            }
        }
        let rendered = output
            .shapes
            .iter()
            .map(|shape| text(&shape.shape))
            .collect::<Vec<_>>()
            .join("\n");
        for expected in [
            "Acquisition & unlock",
            "Scan",
            "Health",
            "80",
            "Synthetic rule",
        ] {
            assert!(
                rendered.contains(expected),
                "missing visible {expected}: {rendered}"
            );
        }
    }
    #[test]
    fn invalid_optional_details_preserve_original_entry() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("encyclopedia.json"), r#"{"schema_version":1,"entries":[{"id":"Fish","title":"Fish","category":[],"body":"Original entry"}]}"#).unwrap();
        std::fs::write(
            fixture.0.join("encyclopedia-details.json"),
            r#"{"entries":{"Fish":{"model":"encyclopedia-models/../../private.bin"}}}"#,
        )
        .unwrap();
        let app = Encyclopedia::new(fixture.0.clone());
        assert!(app.error.is_none());
        assert!(
            app.details_status
                .as_ref()
                .unwrap()
                .contains("Invalid model path")
        );
        assert_eq!(app.entries[0].body, "Original entry");
        assert!(app.entries[0].details.model.is_none());
    }
    #[test]
    fn game_reference_entries_without_pda_text_receive_stats() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("encyclopedia.json"), r#"{"schema_version":1,"entries":[{"id":"Fish","title":"Fish","category":[],"body":"Entry"}]}"#).unwrap();
        std::fs::write(fixture.0.join("encyclopedia-details.json"), r#"{"schema_version":1,"extra_entries":[{"id":"tech:Knife","title":"Knife","category":["Game reference","Tools"],"body":"","image":null}],"entries":{"tech:Knife":{"sections":[{"title":"Tool","rows":[{"label":"Damage","value":"Synthetic value","source":"Test rule"}]}]}}}"#).unwrap();
        let mut app = Encyclopedia::new(fixture.0.clone());
        assert_eq!(app.entries.len(), 2);
        assert!(app.details_status.is_none());
        assert_eq!(app.entries[1].details.sections[0].rows[0].label, "Damage");
        assert!(matches_query(&app.entries[1], "damage"));
        app.selected = Some(1);
        let ctx = egui::Context::default();
        let output = ctx.run(Default::default(), |ctx| {
            app.ui(ctx);
        });
        assert!(!output.shapes.is_empty());
    }
    #[test]
    fn model_preview_without_graphics_keeps_entry_readable() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("encyclopedia.json"), r#"{"schema_version":1,"entries":[{"id":"Fish","title":"Fish","category":[],"body":"Original entry"}]}"#).unwrap();
        std::fs::write(
            fixture.0.join("encyclopedia-details.json"),
            r#"{"entries":{"Fish":{"model":"encyclopedia-models/fish.bin"}}}"#,
        )
        .unwrap();
        let mut app = Encyclopedia::new(fixture.0.clone());
        app.selected = Some(0);
        let ctx = egui::Context::default();
        let output = ctx.run(Default::default(), |ctx| {
            app.ui(ctx);
        });
        assert!(app.entries[0].details.model.is_some());
        assert!(app.error.is_none());
        assert!(!output.shapes.is_empty());
    }
}
