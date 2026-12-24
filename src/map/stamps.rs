use coffeebean::toolkit::prelude::*;

pub use crate::map::stamp_atlas_gen::StampId;
use crate::map::stamp_atlas_gen::stamp_source_rect;

const TERRAIN_ATLAS_PNG: &[u8] = include_bytes!("../../assets/map/terrain_atlas.png");

/// Pre-baked cartographic terrain & bridge stamp sprite sheet loaded once at startup.
pub struct TerrainStampAtlas {
    texture: Texture2D,
}

impl TerrainStampAtlas {
    /// Decodes the embedded PNG sprite sheet into a GPU texture with linear filtering.
    pub fn load_embedded() -> Self {
        let texture = Texture2D::from_file_with_format(TERRAIN_ATLAS_PNG, Some(ImageFormat::Png));
        texture.set_filter(FilterMode::Linear);
        Self { texture }
    }

    /// Returns the pixel source rectangle for `stamp` inside the atlas.
    #[inline]
    pub fn source_rect(&self, stamp: StampId) -> Rect {
        let (x, y, w, h) = stamp_source_rect(stamp);
        Rect::new(x, y, w, h)
    }

    /// Draws `stamp` centered on `center` with `size`, optional `rotation` (radians),
    /// `flip_x`, and `tint`.
    #[inline]
    pub fn draw_centered_rotated(
        &self,
        stamp: StampId,
        center: Vec2,
        size: Vec2,
        rotation: f32,
        flip_x: bool,
        tint: Color,
    ) {
        if size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let src = self.source_rect(stamp);
        draw_texture_ex(
            &self.texture,
            center.x - size.x * 0.5,
            center.y - size.y * 0.5,
            tint,
            DrawTextureParams {
                dest_size: Some(size),
                source: Some(src),
                rotation,
                flip_x,
                ..Default::default()
            },
        );
    }
}
