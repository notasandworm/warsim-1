use coffeebean::toolkit::prelude::*;

pub use crate::ui::icon_atlas_gen::IconId;
use crate::ui::icon_atlas_gen::icon_source_rect;

const HUD_ATLAS_PNG: &[u8] = include_bytes!("../../assets/icons/hud_atlas.png");

/// Pre-baked HUD & map icon sprite sheet loaded once at startup.
pub struct IconAtlas {
    texture: Texture2D,
}

impl IconAtlas {
    /// Decodes the embedded PNG sprite sheet into a GPU texture with linear filtering.
    pub fn load_embedded() -> Self {
        let texture = Texture2D::from_file_with_format(HUD_ATLAS_PNG, Some(ImageFormat::Png));
        texture.set_filter(FilterMode::Linear);
        Self { texture }
    }

    /// Returns the pixel source rectangle for `icon` inside the atlas.
    #[inline]
    pub fn source_rect(&self, icon: IconId) -> Rect {
        let (x, y, w, h) = icon_source_rect(icon);
        Rect::new(x, y, w, h)
    }

    /// Draws `icon` aspect-fit and centered inside `dest` with `tint`.
    pub fn draw(&self, icon: IconId, dest: Rect, tint: Color) {
        if dest.w <= 0.0 || dest.h <= 0.0 {
            return;
        }
        let src = self.source_rect(icon);
        let scale = (dest.w / src.w).min(dest.h / src.h);
        let draw_w = src.w * scale;
        let draw_h = src.h * scale;
        let draw_x = dest.x + (dest.w - draw_w) * 0.5;
        let draw_y = dest.y + (dest.h - draw_h) * 0.5;
        draw_texture_ex(
            &self.texture,
            draw_x,
            draw_y,
            tint,
            DrawTextureParams {
                dest_size: Some(vec2(draw_w, draw_h)),
                source: Some(src),
                ..Default::default()
            },
        );
    }

    /// Draws `icon` at a square `size` centered on `center`.
    #[inline]
    pub fn draw_centered(&self, icon: IconId, center: Vec2, size: f32, tint: Color) {
        let half = size * 0.5;
        self.draw(icon, Rect::new(center.x - half, center.y - half, size, size), tint);
    }
}
