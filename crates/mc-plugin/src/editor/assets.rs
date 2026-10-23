//! Logo textures: PNGs are embedded, decoded once and uploaded on the first frame.

use nih_plug_egui::egui::{ColorImage, Context, TextureHandle, TextureOptions};

static MICROCOSM_PNG: &[u8] = include_bytes!("../../assets/microcosm_logo.png");
static HOLOGRAM_PNG: &[u8] = include_bytes!("../../assets/hologram_logo.png");

pub struct Logos {
    pub microcosm: TextureHandle,
    pub hologram: TextureHandle,
}

fn decode(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

impl Logos {
    /// Decodes and uploads both logos; `None` if either PNG is unreadable (the editor then draws without logos).
    pub fn load(ctx: &Context) -> Option<Logos> {
        let opts = TextureOptions::LINEAR;
        Some(Logos {
            microcosm: ctx.load_texture("microcosm_logo", decode(MICROCOSM_PNG)?, opts),
            hologram: ctx.load_texture("hologram_logo", decode(HOLOGRAM_PNG)?, opts),
        })
    }
}
