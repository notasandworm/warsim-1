use coffeebean::toolkit::prelude::*;

use crate::map::grid::{
    CELL_SIZE, FactionId, MapGrid, RegionId, RegionKind, Terrain, TileOverlay, accent_color,
    territory_color,
};

const RIVER_COLOR: Color = Color {
    r: 0.24,
    g: 0.36,
    b: 0.46,
    a: 1.0,
};
const CLIFF_COLOR: Color = Color {
    r: 0.22,
    g: 0.20,
    b: 0.19,
    a: 1.0,
};
const BRIDGE_COLOR: Color = Color {
    r: 0.54,
    g: 0.45,
    b: 0.34,
    a: 1.0,
};
const FOREST_TINT: Color = Color {
    r: 0.14,
    g: 0.28,
    b: 0.14,
    a: 1.0,
};
const HILLS_TINT: Color = Color {
    r: 0.76,
    g: 0.72,
    b: 0.62,
    a: 1.0,
};
const ROAD_TINT: Color = Color {
    r: 0.36,
    g: 0.28,
    b: 0.20,
    a: 1.0,
};

#[inline]
fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    Color::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a,
    )
}
const BORDER_DARKEN: f32 = 0.72;
const FLOOD_SPEED_CELLS_PER_SEC: f32 = 85.0;
const FLOOD_WAVE_THICKNESS: f32 = 2.8;

#[derive(Clone, Debug)]
struct CaptureFlood {
    region_id: RegionId,
    origin_cell: Vec2,
    radius_cells: f32,
    max_radius_cells: f32,
    old_owner: Option<FactionId>,
    new_owner: FactionId,
}

pub struct MapRenderer {
    pub image: Image,
    texture: Option<Texture2D>,
    dirty: bool,
    floods: Vec<CaptureFlood>,
    border_mask: Vec<bool>,
    region_cells: Vec<Vec<(usize, usize)>>,
}

impl MapRenderer {
    /// Creates a CPU-backed map image with lazy GPU texture initialization (headless-safe).
    pub fn new(map: &MapGrid) -> Self {
        let image = Image::gen_image_color(map.width as u16, map.height as u16, BLACK);
        let total = map.width * map.height;
        let mut border_mask = vec![false; total];
        let mut region_cells = vec![Vec::new(); map.regions.len()];

        for y in 0..map.height {
            for x in 0..map.width {
                let rid = map.cell(x, y).region_id;
                let idx = map.idx(x, y);
                let is_border = [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .any(|&(dx, dy)| {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        map.in_bounds(nx, ny)
                            && map.cell(nx as usize, ny as usize).region_id != rid
                    });
                border_mask[idx] = is_border;
                if let Some(cells) = region_cells.get_mut(rid as usize) {
                    cells.push((x, y));
                }
            }
        }

        let mut renderer = Self {
            image,
            texture: None,
            dirty: true,
            floods: Vec::new(),
            border_mask,
            region_cells,
        };
        renderer.rebuild_full(map);
        renderer
    }

    /// Recomputes every pixel in the CPU map image from `map`.
    pub fn rebuild_full(&mut self, map: &MapGrid) {
        for y in 0..map.height {
            for x in 0..map.width {
                let is_border = self.border_mask[map.idx(x, y)];
                let c = Self::compute_cell_color(map, x, y, is_border, None);
                self.image.set_pixel(x as u32, y as u32, c);
            }
        }
        self.dirty = true;
    }

    /// Recomputes pixels for a single region if it is not currently animating a capture flood.
    /// Returns `false` if the region is flooding and the caller should schedule a later rebuild.
    pub fn rebuild_region(&mut self, map: &MapGrid, region_id: RegionId) -> bool {
        if self.floods.iter().any(|f| f.region_id == region_id) {
            return false;
        }
        if let Some(cells) = self.region_cells.get(region_id as usize) {
            for &(x, y) in cells {
                let is_border = self.border_mask[map.idx(x, y)];
                let c = Self::compute_cell_color(map, x, y, is_border, None);
                self.image.set_pixel(x as u32, y as u32, c);
            }
            self.dirty = true;
        }
        true
    }

    /// Recomputes pixels for all regions that are not currently animating a capture flood.
    pub fn rebuild_non_flooding(&mut self, map: &MapGrid) {
        for (rid, cells) in self.region_cells.iter().enumerate() {
            let rid = rid as RegionId;
            if self.floods.iter().any(|f| f.region_id == rid) {
                continue;
            }
            for &(x, y) in cells {
                let is_border = self.border_mask[map.idx(x, y)];
                let c = Self::compute_cell_color(map, x, y, is_border, None);
                self.image.set_pixel(x as u32, y as u32, c);
            }
        }
        self.dirty = true;
    }

    /// Starts an animated radial color-flood wave inside `region_id`.
    pub fn trigger_capture_flood(
        &mut self,
        _map: &MapGrid,
        region_id: RegionId,
        origin_world: Vec2,
        old_owner: Option<FactionId>,
        new_owner: FactionId,
    ) {
        let origin_cell = vec2(origin_world.x / CELL_SIZE, origin_world.y / CELL_SIZE);
        let mut max_radius_sq = 1.0f32;
        if let Some(cells) = self.region_cells.get(region_id as usize) {
            for &(x, y) in cells {
                let dx = x as f32 + 0.5 - origin_cell.x;
                let dy = y as f32 + 0.5 - origin_cell.y;
                let d2 = dx * dx + dy * dy;
                if d2 > max_radius_sq {
                    max_radius_sq = d2;
                }
            }
        }

        // Remove any previous flood for this region so the latest capture wins cleanly.
        self.floods.retain(|f| f.region_id != region_id);
        self.floods.push(CaptureFlood {
            region_id,
            origin_cell,
            radius_cells: 0.0,
            max_radius_cells: max_radius_sq.sqrt() + FLOOD_WAVE_THICKNESS,
            old_owner,
            new_owner,
        });
    }

    /// Advances active radial flood animations and writes updated pixels to the CPU image.
    pub fn update(&mut self, dt: f32, map: &MapGrid) {
        if self.floods.is_empty() {
            return;
        }

        for flood in &mut self.floods {
            flood.radius_cells += dt * FLOOD_SPEED_CELLS_PER_SEC;
        }

        // Update only cells belonging to actively flooding regions.
        for flood in &self.floods {
            if let Some(cells) = self.region_cells.get(flood.region_id as usize) {
                for &(x, y) in cells {
                    let is_border = self.border_mask[map.idx(x, y)];
                    let c = Self::compute_cell_color(map, x, y, is_border, Some(flood));
                    self.image.set_pixel(x as u32, y as u32, c);
                }
            }
        }

        self.floods.retain(|f| f.radius_cells < f.max_radius_cells);
        self.dirty = true;
    }

    #[allow(dead_code)]
    pub fn active_flood_count(&self) -> usize {
        self.floods.len()
    }

    fn compute_cell_color(
        map: &MapGrid,
        x: usize,
        y: usize,
        is_border: bool,
        active_flood: Option<&CaptureFlood>,
    ) -> Color {
        let cell = map.cell(x, y);
        if cell.overlay == Some(TileOverlay::Bridge) {
            return BRIDGE_COLOR;
        }
        match cell.terrain {
            Terrain::River => RIVER_COLOR,
            Terrain::Cliff => CLIFF_COLOR,
            Terrain::Plains | Terrain::Forest | Terrain::Hills => {
                let region = map.region(cell.region_id);
                let mut color = if let Some(flood) = active_flood {
                    let dx = x as f32 + 0.5 - flood.origin_cell.x;
                    let dy = y as f32 + 0.5 - flood.origin_cell.y;
                    let dist = (dx * dx + dy * dy).sqrt();
                    if dist <= flood.radius_cells - FLOOD_WAVE_THICKNESS {
                        territory_color(Some(flood.new_owner), region.supplied)
                    } else if dist <= flood.radius_cells {
                        accent_color(Some(flood.new_owner))
                    } else {
                        territory_color(flood.old_owner, true)
                    }
                } else {
                    territory_color(region.owner, region.supplied)
                };

                // Subtle prototype terrain tints blended with territory ownership color.
                match cell.terrain {
                    Terrain::Forest => {
                        let t = if (x * 7 + y * 13).is_multiple_of(5) {
                            0.34
                        } else {
                            0.22
                        };
                        color = lerp_color(color, FOREST_TINT, t);
                    }
                    Terrain::Hills => {
                        let t = if (x + y * 2).is_multiple_of(4) { 0.34 } else { 0.22 };
                        color = lerp_color(color, HILLS_TINT, t);
                        if y + 1 < map.height && map.cell(x, y + 1).terrain != Terrain::Hills {
                            color.r *= 0.84;
                            color.g *= 0.84;
                            color.b *= 0.84;
                        }
                    }
                    _ => {}
                }

                if cell.overlay == Some(TileOverlay::Road) {
                    color = lerp_color(color, ROAD_TINT, 0.62);
                }

                if is_border {
                    color.r *= BORDER_DARKEN;
                    color.g *= BORDER_DARKEN;
                    color.b *= BORDER_DARKEN;
                }

                color
            }
        }
    }

    /// Lazily creates and updates the Nearest-filtered GPU texture, then draws the full map.
    pub fn draw(&mut self, map: &MapGrid) {
        if self.texture.is_none() {
            let tex = Texture2D::from_image(&self.image);
            tex.set_filter(FilterMode::Nearest);
            self.texture = Some(tex);
            self.dirty = false;
        }

        if let Some(ref tex) = self.texture {
            if self.dirty {
                tex.update(&self.image);
                self.dirty = false;
            }
            draw_texture_ex(
                tex,
                0.0,
                0.0,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(vec2(
                        map.width as f32 * CELL_SIZE,
                        map.height as f32 * CELL_SIZE,
                    )),
                    ..Default::default()
                },
            );
        }
    }

    /// Draws Capitals (48x48), Strongholds (36x36), Mines (24x24), and hover highlights.
    pub fn draw_structures(
        map: &MapGrid,
        hovered_region: Option<RegionId>,
        fonts: &FontRegistry,
    ) {
        for region in &map.regions {
            let center = region.center_world;
            let accent = accent_color(region.owner);
            let is_hovered = hovered_region == Some(region.id);

            match region.kind {
                RegionKind::Capital => {
                    let size = 48.0;
                    let half = size * 0.5;
                    draw_rectangle(center.x - half, center.y - half, size, size, Color::from_rgba(24, 22, 20, 235));
                    draw_rectangle_lines(center.x - half, center.y - half, size, size, 3.0, Color::from_rgba(222, 192, 118, 255));
                    draw_rectangle_lines(
                        center.x - half + 5.0,
                        center.y - half + 5.0,
                        size - 10.0,
                        size - 10.0,
                        2.0,
                        accent,
                    );
                    draw_rectangle(center.x - 10.0, center.y - 10.0, 20.0, 20.0, accent);
                }
                RegionKind::Standard => {
                    let size = 36.0;
                    let half = size * 0.5;
                    draw_rectangle(center.x - half, center.y - half, size, size, Color::from_rgba(28, 26, 24, 220));
                    draw_rectangle_lines(center.x - half, center.y - half, size, size, 2.0, accent);
                    draw_rectangle(center.x - 7.0, center.y - 7.0, 14.0, 14.0, accent);
                }
                RegionKind::Mine => {
                    // Stronghold footprint (36x36) behind the gold mine marker (24x24).
                    let sh_size = 36.0;
                    let sh_half = sh_size * 0.5;
                    let mine_color = if region.owner.is_some() && !region.supplied {
                        Color::from_rgba(128, 108, 56, 255)
                    } else {
                        Color::from_rgba(242, 198, 66, 255)
                    };
                    draw_rectangle(
                        center.x - sh_half,
                        center.y - sh_half,
                        sh_size,
                        sh_size,
                        Color::from_rgba(26, 24, 22, 220),
                    );
                    draw_rectangle_lines(
                        center.x - sh_half,
                        center.y - sh_half,
                        sh_size,
                        sh_size,
                        2.0,
                        accent,
                    );
                    let m_size = 24.0;
                    let m_half = m_size * 0.5;
                    draw_rectangle(center.x - m_half, center.y - m_half, m_size, m_size, mine_color);
                    draw_rectangle_lines(
                        center.x - m_half,
                        center.y - m_half,
                        m_size,
                        m_size,
                        1.5,
                        Color::from_rgba(32, 26, 16, 255),
                    );
                }
            }

            if is_hovered {
                draw_rectangle_lines(
                    center.x - 28.0,
                    center.y - 28.0,
                    56.0,
                    56.0,
                    2.5,
                    Color::from_rgba(255, 250, 220, 235),
                );
            }

            // Compact region label underneath structure.
            let label = match region.kind {
                RegionKind::Capital => format!("CAP {}", region.id),
                RegionKind::Mine => {
                    if region.owner.is_some() && !region.supplied {
                        format!("MINE {} (CUT)", region.id)
                    } else {
                        format!("MINE {}", region.id)
                    }
                }
                RegionKind::Standard => format!("R{}", region.id),
            };
            let label_rect = Rect::new(center.x - 48.0, center.y + 26.0, 96.0, 18.0);
            draw_ui_text_in_rect(
                &label,
                label_rect,
                14.0,
                Color::from_rgba(242, 238, 226, 235),
                TextAlign::Center,
                Some(fonts),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;

    #[test]
    fn test_capture_flood_advances_and_completes_headless() {
        let mut map = generate_map(42);
        let target_id = map
            .regions
            .iter()
            .find(|r| r.owner.is_none())
            .expect("generated map has neutral regions")
            .id;

        let origin = map.region(target_id).center_world;
        let center_cell = map.region(target_id).center_cell;
        let mut renderer = MapRenderer::new(&map);

        let before = renderer.image.get_pixel(center_cell.0 as u32, center_cell.1 as u32);
        map.region_mut(target_id).owner = Some(FactionId(0));
        map.recompute_supply();

        renderer.trigger_capture_flood(&map, target_id, origin, None, FactionId(0));
        assert_eq!(renderer.active_flood_count(), 1);

        // Advance past wave thickness so center pixel flips to new owner/wave color.
        renderer.update(0.1, &map);
        let during = renderer.image.get_pixel(center_cell.0 as u32, center_cell.1 as u32);
        assert_ne!(before, during, "capture flood should visibly update CPU image pixels");

        // Advance until flood completes across the entire region.
        for _ in 0..30 {
            renderer.update(0.1, &map);
        }
        assert_eq!(renderer.active_flood_count(), 0, "capture flood should complete and prune itself");
    }

    #[test]
    fn test_supply_reconnection_updates_pixels_even_during_active_flood() {
        let mut map = generate_map(42);
        let cap = map
            .regions
            .iter()
            .find(|r| r.kind == RegionKind::Capital && r.owner == Some(FactionId(0)))
            .expect("map has faction 0 capital")
            .id;
        let cap_neighbors = map.region(cap).neighbors.clone();
        let (mid, outer) = cap_neighbors
            .iter()
            .copied()
            .find_map(|m| {
                let o = map
                    .region(m)
                    .neighbors
                    .iter()
                    .copied()
                    .find(|&n| n != cap && !cap_neighbors.contains(&n))?;
                Some((m, o))
            })
            .expect("map has a 2-hop region from faction 0 capital");

        map.region_mut(mid).owner = Some(FactionId(0));
        map.region_mut(outer).owner = Some(FactionId(0));
        map.recompute_supply();

        let outer_cell = map.region(outer).center_cell;
        let mid_origin = map.region(mid).center_world;
        let mut renderer = MapRenderer::new(&map);
        let supplied_px = renderer.image.get_pixel(outer_cell.0 as u32, outer_cell.1 as u32);

        for _ in 0..2 {
            // Cut off mid while triggering a capture flood on mid.
            map.region_mut(mid).owner = Some(FactionId(1));
            map.recompute_supply();
            renderer.trigger_capture_flood(&map, mid, mid_origin, Some(FactionId(0)), FactionId(1));
            renderer.rebuild_non_flooding(&map);
            let cutoff_px = renderer.image.get_pixel(outer_cell.0 as u32, outer_cell.1 as u32);
            assert!(renderer.active_flood_count() > 0);
            assert_ne!(cutoff_px, supplied_px, "cut-off outer region should dim immediately");

            // Reconnect mid while triggering a capture flood on mid.
            map.region_mut(mid).owner = Some(FactionId(0));
            map.recompute_supply();
            renderer.trigger_capture_flood(&map, mid, mid_origin, Some(FactionId(1)), FactionId(0));
            renderer.rebuild_non_flooding(&map);
            let reconnected_px =
                renderer.image.get_pixel(outer_cell.0 as u32, outer_cell.1 as u32);
            assert!(renderer.active_flood_count() > 0);
            assert_eq!(
                reconnected_px, supplied_px,
                "reconnected outer region should restore full color even during active flood"
            );
        }
    }
}
