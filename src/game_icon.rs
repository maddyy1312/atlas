//! Per-game switcher icons sourced from the player's own installation.
//!
//! Resolution order, all on a background worker and cached as textures:
//! `game-icon.png` in the import cache, then the installed game's own icon
//! (macOS `.icns`, Windows `.ico`/executable icon resource, or a loose
//! PNG) located via the manifest's recorded `source_game` path. A game
//! with no import manifest reports `imported: false` so the switcher can
//! draw its import placeholder instead. Any failure degrades to the
//! monogram; nothing here runs on a UI frame after the first request.
use eframe::egui;
use std::{
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
};

pub struct Loaded {
    pub imported: bool,
    pub image: Option<egui::ColorImage>,
}
enum Slot {
    Unknown,
    Loading(Receiver<Loaded>),
    Ready {
        imported: bool,
        texture: Option<egui::TextureHandle>,
    },
}
/// What the switcher should draw for one game.
pub enum Face<'a> {
    /// Still resolving; draw the monogram meanwhile.
    Pending,
    Imported(Option<&'a egui::TextureHandle>),
    NotImported,
}
pub struct Icons {
    slots: [Slot; 2],
}
impl Default for Icons {
    fn default() -> Self {
        Self {
            slots: [Slot::Unknown, Slot::Unknown],
        }
    }
}
impl Icons {
    /// Forget resolved icons, e.g. after an import completes.
    pub fn invalidate(&mut self) {
        *self = Self::default();
    }
    fn index(game: crate::game_profile::Game) -> usize {
        usize::from(game == crate::game_profile::Game::BelowZero)
    }
    /// Poll workers and start resolving any unknown game. Cheap per frame:
    /// a channel poll, never disk access.
    pub fn poll(&mut self, ctx: &egui::Context) {
        for (index, game) in [
            crate::game_profile::Game::Subnautica,
            crate::game_profile::Game::BelowZero,
        ]
        .into_iter()
        .enumerate()
        {
            match &mut self.slots[index] {
                Slot::Unknown => {
                    let data = crate::storage::data_dir_for(game);
                    self.slots[index] =
                        Slot::Loading(crate::worker::spawn(ctx.clone(), move || load(&data, game)));
                }
                Slot::Loading(receiver) => match receiver.try_recv() {
                    Ok(loaded) => {
                        let texture = loaded.image.map(|image| {
                            ctx.load_texture(
                                format!("game-icon-{}", game.id()),
                                image,
                                egui::TextureOptions::LINEAR,
                            )
                        });
                        self.slots[index] = Slot::Ready {
                            imported: loaded.imported,
                            texture,
                        };
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.slots[index] = Slot::Ready {
                            imported: false,
                            texture: None,
                        };
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                },
                Slot::Ready { .. } => {}
            }
        }
    }
    pub fn face(&self, game: crate::game_profile::Game) -> Face<'_> {
        match &self.slots[Self::index(game)] {
            Slot::Unknown | Slot::Loading(_) => Face::Pending,
            Slot::Ready {
                imported: true,
                texture,
            } => Face::Imported(texture.as_ref()),
            Slot::Ready {
                imported: false, ..
            } => Face::NotImported,
        }
    }
}
fn load(data: &Path, game: crate::game_profile::Game) -> Loaded {
    let manifest = std::fs::metadata(data.join("manifest.json"))
        .ok()
        .filter(|meta| meta.len() <= 4 * 1024 * 1024)
        .and_then(|_| std::fs::read(data.join("manifest.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(|manifest| crate::game_profile::validate_manifest(manifest, game).is_ok());
    let Some(manifest) = manifest else {
        return Loaded {
            imported: false,
            image: None,
        };
    };
    let mut candidates = vec![data.join("game-icon.png")];
    if let Some(source) = manifest["source_game"].as_str() {
        candidates.extend(install_icon_candidates(Path::new(source)));
    }
    let image = candidates.iter().find_map(|path| decode_icon(path));
    Loaded {
        imported: true,
        image,
    }
}
/// Icon files an installed Unity game ships, best first.
fn install_icon_candidates(source: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    fn dir_icons(dir: &Path) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut found: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        ["icns", "ico", "png"].contains(&ext.to_ascii_lowercase().as_str())
                    })
            })
            .collect();
        // Prefer files that name themselves icons/logos, then largest.
        found.sort_by_key(|path| {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase();
            let named = name.contains("icon") || name.contains("logo") || name.contains("app");
            let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            (!named, std::cmp::Reverse(size))
        });
        found
    }
    if source.extension().is_some_and(|ext| ext == "app") {
        candidates.extend(dir_icons(&source.join("Contents/Resources")));
    } else if source.is_file() {
        // The executable itself carries the icon resource on Windows.
        candidates.push(source.to_path_buf());
        if let Some(parent) = source.parent() {
            candidates.extend(dir_icons(parent));
        }
    } else {
        candidates.extend(dir_icons(source));
        // Windows install root: the game executable's icon resource.
        for exe in ["Subnautica.exe", "SubnauticaZero.exe"] {
            let path = source.join(exe);
            if path.is_file() {
                candidates.push(path);
            }
        }
        // A nested .app bundle (selected folder containing the app).
        if let Ok(entries) = std::fs::read_dir(source) {
            for entry in entries.flatten() {
                if entry.path().extension().is_some_and(|ext| ext == "app") {
                    candidates.extend(dir_icons(&entry.path().join("Contents/Resources")));
                }
            }
        }
    }
    candidates
}
fn decode_icon(path: &Path) -> Option<egui::ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() > 64 * 1024 * 1024 {
        return None;
    }
    let png = extract_png(&bytes)?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(png))
        .with_guessed_format()
        .ok()?;
    if reader.format() != Some(image::ImageFormat::Png) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.thumbnail(128, 128).to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        image.as_raw(),
    ))
}
/// Pull the largest embedded PNG out of a PNG, `.icns`, `.ico`, or Windows
/// executable. Legacy BMP-format icon entries are skipped; Unity ships
/// PNG-compressed icons at the sizes that matter here.
fn extract_png(bytes: &[u8]) -> Option<&[u8]> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(bytes);
    }
    if bytes.starts_with(b"icns") {
        return extract_icns_png(bytes);
    }
    if bytes.starts_with(&[0, 0, 1, 0]) {
        return extract_ico_png(bytes);
    }
    if bytes.starts_with(b"MZ") {
        return extract_pe_icon_png(bytes);
    }
    None
}
fn png_entries<'a>(entries: impl Iterator<Item = &'a [u8]>) -> Option<&'a [u8]> {
    entries
        .filter(|entry| entry.starts_with(b"\x89PNG\r\n\x1a\n"))
        .max_by_key(|entry| entry.len())
}
fn extract_icns_png(bytes: &[u8]) -> Option<&[u8]> {
    let mut entries = Vec::new();
    let mut offset = 8usize;
    while offset + 8 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        if length < 8 || offset + length > bytes.len() {
            break;
        }
        entries.push(&bytes[offset + 8..offset + length]);
        offset += length;
    }
    png_entries(entries.into_iter())
}
fn extract_ico_png(bytes: &[u8]) -> Option<&[u8]> {
    let count = u16::from_le_bytes(bytes.get(4..6)?.try_into().ok()?) as usize;
    let mut entries = Vec::new();
    for index in 0..count {
        let entry = 6 + index * 16;
        let size = u32::from_le_bytes(bytes.get(entry + 8..entry + 12)?.try_into().ok()?) as usize;
        let offset =
            u32::from_le_bytes(bytes.get(entry + 12..entry + 16)?.try_into().ok()?) as usize;
        if let Some(image) = bytes.get(offset..offset + size) {
            entries.push(image);
        }
    }
    png_entries(entries.into_iter())
}
fn u16le(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}
fn u32le(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}
/// Largest PNG icon image from a PE executable's RT_ICON resources.
fn extract_pe_icon_png(bytes: &[u8]) -> Option<&[u8]> {
    let pe = u32le(bytes, 0x3c)? as usize;
    if bytes.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let sections = u16le(bytes, pe + 6)? as usize;
    let optional_size = u16le(bytes, pe + 20)? as usize;
    let optional = pe + 24;
    let magic = u16le(bytes, optional)?;
    // Data directories follow the fixed optional-header fields.
    let directories = optional + if magic == 0x20b { 112 } else { 96 };
    let resource_rva = u32le(bytes, directories + 2 * 8)? as usize;
    let section_table = optional + optional_size;
    let rva_to_offset = |rva: usize| -> Option<usize> {
        for index in 0..sections {
            let section = section_table + index * 40;
            let virtual_size = u32le(bytes, section + 8)? as usize;
            let virtual_address = u32le(bytes, section + 12)? as usize;
            let raw_size = u32le(bytes, section + 16)? as usize;
            let raw_offset = u32le(bytes, section + 20)? as usize;
            let span = virtual_size.max(raw_size);
            if (virtual_address..virtual_address + span).contains(&rva) {
                return Some(raw_offset + (rva - virtual_address));
            }
        }
        None
    };
    let resource = rva_to_offset(resource_rva)?;
    // Walk type -> name -> language directories collecting RT_ICON data.
    fn walk<'a>(
        bytes: &'a [u8],
        resource: usize,
        dir: usize,
        depth: usize,
        rva_to_offset: &dyn Fn(usize) -> Option<usize>,
        out: &mut Vec<&'a [u8]>,
    ) -> Option<()> {
        let named = u16le(bytes, dir + 12)? as usize;
        let ids = u16le(bytes, dir + 14)? as usize;
        for index in 0..named + ids {
            let entry = dir + 16 + index * 8;
            let name = u32le(bytes, entry)?;
            let target = u32le(bytes, entry + 4)? as usize;
            if depth == 0 && name != 3 {
                continue; // RT_ICON only
            }
            if target & 0x8000_0000 != 0 {
                walk(
                    bytes,
                    resource,
                    resource + (target & 0x7fff_ffff),
                    depth + 1,
                    rva_to_offset,
                    out,
                )?;
            } else {
                let data_entry = resource + target;
                let rva = u32le(bytes, data_entry)? as usize;
                let size = u32le(bytes, data_entry + 4)? as usize;
                let offset = rva_to_offset(rva)?;
                out.push(bytes.get(offset..offset + size)?);
            }
        }
        Some(())
    }
    let mut images = Vec::new();
    walk(bytes, resource, resource, 0, &rva_to_offset, &mut images)?;
    png_entries(images.into_iter())
}
#[cfg(test)]
mod tests {
    use super::*;
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake";
    #[test]
    fn extracts_largest_png_from_icns_and_ico() {
        let mut icns = b"icns".to_vec();
        icns.extend(0u32.to_be_bytes());
        for payload in [PNG, b"\x89PNG\r\n\x1a\nlarger-entry".as_slice(), b"junk"] {
            icns.extend(b"ic09");
            icns.extend(((payload.len() + 8) as u32).to_be_bytes());
            icns.extend(payload);
        }
        assert_eq!(extract_png(&icns).unwrap().len(), 20);
        let mut ico = vec![0, 0, 1, 0, 2, 0];
        let first = 6 + 32;
        ico.extend([0; 8]);
        ico.extend((PNG.len() as u32).to_le_bytes());
        ico.extend((first as u32).to_le_bytes());
        ico.extend([0; 8]);
        ico.extend(22u32.to_le_bytes());
        ico.extend(((first + PNG.len()) as u32).to_le_bytes());
        ico.extend(PNG);
        ico.extend(b"\x89PNG\r\n\x1a\nlarger-entry!!");
        assert_eq!(extract_png(&ico).unwrap().len(), 22);
        assert!(extract_png(b"not an icon").is_none());
        assert!(extract_png(&[0, 0, 1, 0]).is_none());
    }
    #[test]
    fn unimported_and_corrupt_icons_degrade_gracefully() {
        let dir = std::env::temp_dir().join(format!("atlas-icon-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let game = crate::game_profile::Game::BelowZero;
        assert!(!load(&dir, game).imported);
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"game_id":"below-zero","source_game":"/nonexistent/SubnauticaZero.app"}"#,
        )
        .unwrap();
        std::fs::write(dir.join("game-icon.png"), b"corrupt").unwrap();
        let loaded = load(&dir, game);
        assert!(loaded.imported);
        assert!(loaded.image.is_none());
        // A manifest for the other game is not an import of this one.
        std::fs::write(dir.join("manifest.json"), r#"{"game_id":"subnautica"}"#).unwrap();
        assert!(!load(&dir, game).imported);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
