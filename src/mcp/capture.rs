//! Renderer-provided snapshots, without desktop-wide screen capture or input injection.
use super::*;
use std::collections::BTreeMap;
#[derive(Default)]
pub struct Captures {
    next: u64,
    pending: BTreeMap<u64, std::time::Instant>,
    images: BTreeMap<u64, Value>,
}
impl Captures {
    pub fn request(&mut self, ctx: &egui::Context) -> Result<Value, String> {
        if self.pending.len() >= 4 {
            return Err("Four captures are already pending".into());
        }
        self.next += 1;
        let id = self.next;
        self.pending.insert(id, std::time::Instant::now());
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(id)));
        ctx.request_repaint();
        Ok(
            json!({"ticket":id,"status":"pending","next":"Call atlas_capture_result with this ticket after the next rendered frame"}),
        )
    }
    pub fn result(&self, id: u64) -> Result<Value, String> {
        if let Some(image) = self.images.get(&id) {
            Ok(image.clone())
        } else if self.pending.contains_key(&id) {
            Ok(json!({"ticket":id,"status":"pending"}))
        } else {
            Err("Unknown or expired capture ticket".into())
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.pending
            .retain(|_, time| time.elapsed() < std::time::Duration::from_secs(15));
        let images = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| {
                    if let egui::Event::Screenshot {
                        user_data, image, ..
                    } = e
                    {
                        user_data
                            .data
                            .as_ref()?
                            .downcast_ref::<u64>()
                            .map(|id| (*id, image.clone()))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        });
        for (id, image) in images {
            if self.pending.remove(&id).is_none() {
                continue;
            }
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
            let Some(image) =
                image::RgbaImage::from_raw(image.size[0] as u32, image.size[1] as u32, bytes)
            else {
                continue;
            };
            let mut current = image::DynamicImage::ImageRgba8(image).resize(
                1280,
                1280,
                image::imageops::FilterType::Triangle,
            );
            let encoded = loop {
                let mut out = std::io::Cursor::new(Vec::new());
                if current.write_to(&mut out, image::ImageFormat::Png).is_err() {
                    break vec![];
                }
                let bytes = out.into_inner();
                if bytes.len() <= 500000 || current.width() <= 320 {
                    break bytes;
                }
                current = current.resize(
                    (current.width() * 2 / 3).max(1),
                    (current.height() * 2 / 3).max(1),
                    image::imageops::FilterType::Triangle,
                );
            };
            self.images.insert(id,json!({"ticket":id,"status":"ready","width":current.width(),"height":current.height(),"image_base64":base64(&encoded)}));
            while self.images.len() > 4 {
                self.images.pop_first();
            }
        }
    }
}
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let x = ((c[0] as u32) << 16)
            | ((c.get(1).copied().unwrap_or(0) as u32) << 8)
            | c.get(2).copied().unwrap_or(0) as u32;
        out.push(TABLE[(x >> 18) as usize] as char);
        out.push(TABLE[((x >> 12) & 63) as usize] as char);
        out.push(if c.len() > 1 {
            TABLE[((x >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            TABLE[(x & 63) as usize] as char
        } else {
            '='
        })
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn image_encoding_uses_standard_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(&[255, 255, 255]), "////");
    }
}
