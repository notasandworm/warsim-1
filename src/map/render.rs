use std::collections::VecDeque;
use std::f32::consts::FRAC_PI_2;

use coffeebean::toolkit::prelude::*;

use crate::map::grid::{
    CELL_SIZE, FactionId, MapGrid, RegionId, RegionKind, Terrain, TileOverlay, accent_color,
    territory_color,
};
use crate::map::stamps::{StampId, TerrainStampAtlas};
use crate::ui::icons::{IconAtlas, IconId};

const RIVER_CORE_COLOR: Color = Color {
    r: 0.26,
    g: 0.52,
    b: 0.68,
    a: 1.0,
};
const RIVER_BANK_COLOR: Color = Color {
    r: 0.14,
    g: 0.28,
    b: 0.40,
    a: 1.0,
};
const WATER_FOAM_COLOR: Color = Color {
    r: 0.48,
    g: 0.62,
    b: 0.70,
    a: 1.0,
};
const WATER_SHALLOW_COLOR: Color = Color {
    r: 0.32,
    g: 0.47,
    b: 0.58,
    a: 1.0,
};
const WATER_MID_COLOR: Color = Color {
    r: 0.19,
    g: 0.30,
    b: 0.41,
    a: 1.0,
};
const WATER_DEEP_COLOR: Color = Color {
    r: 0.12,
    g: 0.19,
    b: 0.28,
    a: 1.0,
};
const COASTLINE_EDGE_COLOR: Color = Color {
    r: 0.18,
    g: 0.16,
    b: 0.14,
    a: 1.0,
};
const CLIFF_HIGHLIGHT_COLOR: Color = Color {
    r: 0.62,
    g: 0.56,
    b: 0.48,
    a: 1.0,
};
const CLIFF_CORE_COLOR: Color = Color {
    r: 0.36,
    g: 0.32,
    b: 0.28,
    a: 1.0,
};
const CLIFF_SHADOW_COLOR: Color = Color {
    r: 0.12,
    g: 0.10,
    b: 0.09,
    a: 1.0,
};
const BRIDGE_COLOR: Color = Color {
    r: 0.68,
    g: 0.56,
    b: 0.40,
    a: 1.0,
};
const BRIDGE_PARAPET_COLOR: Color = Color {
    r: 0.24,
    g: 0.19,
    b: 0.14,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum StampKind {
    Hills,
    Forest,
    Bridge,
    Cliff,
}

#[derive(Clone, Copy, Debug)]
struct MapStamp {
    stamp: StampId,
    pos: Vec2,
    size: Vec2,
    rotation: f32,
    flip_x: bool,
    kind: StampKind,
}

pub struct MapRenderer {
    pub image: Image,
    texture: Option<Texture2D>,
    dirty: bool,
    floods: Vec<CaptureFlood>,
    region_border_mask: Vec<bool>,
    coastline_mask: Vec<bool>,
    region_cells: Vec<Vec<(usize, usize)>>,
    stamps: Vec<MapStamp>,
}

impl MapRenderer {
    /// Creates a CPU-backed map image with lazy GPU texture initialization (headless-safe).
    pub fn new(map: &MapGrid) -> Self {
        let image = Image::gen_image_color(map.width as u16, map.height as u16, BLACK);
        let total = map.width * map.height;
        let mut region_border_mask = vec![false; total];
        let mut coastline_mask = vec![false; total];
        let mut region_cells = vec![Vec::new(); map.regions.len()];

        for y in 0..map.height {
            for x in 0..map.width {
                let idx = map.idx(x, y);
                let Some(rid) = map.cell(x, y).region_id else {
                    continue;
                };
                let mut is_region_border = false;
                let mut is_coastline = false;
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if !map.in_bounds(nx, ny) {
                        continue;
                    }
                    match map.cell(nx as usize, ny as usize).region_id {
                        Some(nrid) if nrid != rid => is_region_border = true,
                        None => is_coastline = true,
                        _ => {}
                    }
                }
                region_border_mask[idx] = is_region_border;
                coastline_mask[idx] = is_coastline;
                if let Some(cells) = region_cells.get_mut(rid as usize) {
                    cells.push((x, y));
                }
            }
        }

        let stamps = build_terrain_stamps(map);

        let mut renderer = Self {
            image,
            texture: None,
            dirty: true,
            floods: Vec::new(),
            region_border_mask,
            coastline_mask,
            region_cells,
            stamps,
        };
        renderer.rebuild_full(map);
        renderer
    }

    /// Recomputes every pixel in the CPU map image from `map`.
    pub fn rebuild_full(&mut self, map: &MapGrid) {
        for y in 0..map.height {
            for x in 0..map.width {
                let idx = map.idx(x, y);
                let c = Self::compute_cell_color(
                    map,
                    x,
                    y,
                    self.region_border_mask[idx],
                    self.coastline_mask[idx],
                    None,
                );
                self.image.set_pixel(x as u32, y as u32, c);
            }
        }
        self.dirty = true;
    }

    /// Recomputes pixels for a single region if it is not currently animating a capture flood.
    /// Returns `false` if the region is flooding and the caller should schedule a later rebuild.
    #[allow(dead_code)]
    pub fn rebuild_region(&mut self, map: &MapGrid, region_id: RegionId) -> bool {
        if self.floods.iter().any(|f| f.region_id == region_id) {
            return false;
        }
        if let Some(cells) = self.region_cells.get(region_id as usize) {
            for &(x, y) in cells {
                let idx = map.idx(x, y);
                let c = Self::compute_cell_color(
                    map,
                    x,
                    y,
                    self.region_border_mask[idx],
                    self.coastline_mask[idx],
                    None,
                );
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
                let idx = map.idx(x, y);
                let c = Self::compute_cell_color(
                    map,
                    x,
                    y,
                    self.region_border_mask[idx],
                    self.coastline_mask[idx],
                    None,
                );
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
                    let idx = map.idx(x, y);
                    let c = Self::compute_cell_color(
                        map,
                        x,
                        y,
                        self.region_border_mask[idx],
                        self.coastline_mask[idx],
                        Some(flood),
                    );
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
        is_region_border: bool,
        is_coastline: bool,
        active_flood: Option<&CaptureFlood>,
    ) -> Color {
        let idx = map.idx(x, y);
        let cell = &map.cells[idx];
        if cell.overlay == Some(TileOverlay::Bridge) {
            let borders_river = [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                .iter()
                .any(|&(dx, dy)| {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    map.in_bounds(nx, ny) && {
                        let nc = map.cell(nx as usize, ny as usize);
                        nc.terrain == Terrain::River && nc.overlay != Some(TileOverlay::Bridge)
                    }
                });
            return if borders_river {
                BRIDGE_PARAPET_COLOR
            } else {
                BRIDGE_COLOR
            };
        }
        match cell.terrain {
            Terrain::ShallowWater | Terrain::DeepWater => {
                let depth = map.water_depth.get(idx).copied().unwrap_or(1);
                let mut water = match depth {
                    0 | 1 => WATER_FOAM_COLOR,
                    2 => WATER_SHALLOW_COLOR,
                    3..=5 => WATER_MID_COLOR,
                    _ => WATER_DEEP_COLOR,
                };
                // Subtle cartographic ripple variation in deeper water.
                if depth >= 3 && (x + y * 3).is_multiple_of(11) {
                    water = lerp_color(water, WATER_SHALLOW_COLOR, 0.08);
                }
                water
            }
            Terrain::River => {
                let borders_land = [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .any(|&(dx, dy)| {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        map.in_bounds(nx, ny) && {
                            let t = map.cell(nx as usize, ny as usize).terrain;
                            t != Terrain::River && !t.is_water()
                        }
                    });
                if borders_land {
                    RIVER_BANK_COLOR
                } else if (x + y * 2).is_multiple_of(7) {
                    lerp_color(RIVER_CORE_COLOR, WATER_FOAM_COLOR, 0.25)
                } else {
                    RIVER_CORE_COLOR
                }
            }
            Terrain::Cliff => {
                let lit_nw = (x > 0 && map.cell(x - 1, y).terrain != Terrain::Cliff)
                    || (y > 0 && map.cell(x, y - 1).terrain != Terrain::Cliff);
                let shadow_se = (x + 1 < map.width
                    && map.cell(x + 1, y).terrain != Terrain::Cliff)
                    || (y + 1 < map.height && map.cell(x, y + 1).terrain != Terrain::Cliff);
                if lit_nw && !shadow_se {
                    CLIFF_HIGHLIGHT_COLOR
                } else if shadow_se && !lit_nw {
                    CLIFF_SHADOW_COLOR
                } else if lit_nw {
                    lerp_color(CLIFF_CORE_COLOR, CLIFF_HIGHLIGHT_COLOR, 0.65)
                } else {
                    CLIFF_CORE_COLOR
                }
            }
            Terrain::Plains | Terrain::Forest | Terrain::Hills => {
                let Some(rid) = cell.region_id else {
                    return WATER_SHALLOW_COLOR;
                };
                let region = map.region(rid);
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

                // Soft ground wash so territory ownership reads clearly beneath cartographic stamps.
                match cell.terrain {
                    Terrain::Forest => {
                        let t = if (x * 7 + y * 13).is_multiple_of(5) {
                            0.20
                        } else {
                            0.14
                        };
                        color = lerp_color(color, FOREST_TINT, t);
                    }
                    Terrain::Hills => {
                        let t = if (x + y * 2).is_multiple_of(4) {
                            0.21
                        } else {
                            0.15
                        };
                        color = lerp_color(color, HILLS_TINT, t);
                        if y + 1 < map.height && map.cell(x, y + 1).terrain != Terrain::Hills {
                            color.r *= 0.88;
                            color.g *= 0.88;
                            color.b *= 0.88;
                        }
                    }
                    _ => {}
                }

                if cell.overlay == Some(TileOverlay::Road) {
                    color = lerp_color(color, ROAD_TINT, 0.62);
                }

                if is_region_border {
                    color.r *= BORDER_DARKEN;
                    color.g *= BORDER_DARKEN;
                    color.b *= BORDER_DARKEN;
                }

                if is_coastline {
                    color = lerp_color(color, COASTLINE_EDGE_COLOR, 0.65);
                }

                // Directional drop shadow cast SE from adjacent Cliffs.
                let cliff_cast = (x > 0 && map.cell(x - 1, y).terrain == Terrain::Cliff)
                    || (y > 0 && map.cell(x, y - 1).terrain == Terrain::Cliff);
                if cliff_cast {
                    color.r *= 0.80;
                    color.g *= 0.80;
                    color.b *= 0.80;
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

    /// Draws precomputed cartographic Forest, Hills, Bridge, and Cliff ink stamps above the
    /// base map texture and beneath Strongholds and units.
    pub fn draw_terrain_stamps(&self, zoom: f32, atlas: Option<&TerrainStampAtlas>) {
        let Some(atlas) = atlas else {
            return;
        };
        let detail_alpha = ((zoom - 0.25) / 0.40).clamp(0.45, 0.88);
        for s in &self.stamps {
            let alpha = match s.kind {
                StampKind::Hills | StampKind::Forest => detail_alpha,
                StampKind::Bridge | StampKind::Cliff => 0.96,
            };
            atlas.draw_centered_rotated(
                s.stamp,
                s.pos,
                s.size,
                s.rotation,
                s.flip_x,
                Color::new(1.0, 1.0, 1.0, alpha),
            );
        }
    }

    /// Draws Capitals (48x48), Strongholds (36x36), zoom-clamped Mines/Ports (underneath units),
    /// and hover/selection frames.
    pub fn draw_structures(
        map: &MapGrid,
        hovered_region: Option<RegionId>,
        selected_region: Option<RegionId>,
        zoom: f32,
        ui_scale: f32,
        icons: Option<&IconAtlas>,
    ) {
        let safe_zoom = zoom.max(0.05);
        let mine_screen_px = (32.0 * safe_zoom).clamp(20.0 * ui_scale, 32.0 * ui_scale);
        let mine_world_sz = mine_screen_px / safe_zoom;
        let mine_box_world_sz = (mine_screen_px + 4.0 * ui_scale) / safe_zoom;
        let port_screen_px = (28.0 * safe_zoom).clamp(18.0 * ui_scale, 28.0 * ui_scale);
        let port_world_sz = port_screen_px / safe_zoom;
        let port_box_world_sz = (port_screen_px + 5.0 * ui_scale) / safe_zoom;
        let port_hover_box_world_sz = (port_screen_px + 4.0 * ui_scale) / safe_zoom;
        let border_2px = 2.0 / safe_zoom;
        let border_15px = 1.5 / safe_zoom;

        for region in &map.regions {
            let center = region.center_world;
            let accent = accent_color(region.owner);
            let is_hovered = hovered_region == Some(region.id);
            let is_selected = selected_region == Some(region.id);

            if region.fort {
                let f_size = 44.0;
                let f_half = f_size * 0.5;
                let tower_sz = 8.0;
                let tower_off = 20.0;
                let frame_col = if region.supplied {
                    Color::from_rgba(218, 198, 138, 245)
                } else {
                    Color::from_rgba(148, 126, 88, 225)
                };
                draw_rectangle(
                    center.x - f_half,
                    center.y - f_half,
                    f_size,
                    f_size,
                    Color::from_rgba(30, 27, 24, 235),
                );
                draw_rectangle_lines(
                    center.x - f_half,
                    center.y - f_half,
                    f_size,
                    f_size,
                    2.0,
                    frame_col,
                );
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let tx = center.x + sx * tower_off - tower_sz * 0.5;
                    let ty = center.y + sy * tower_off - tower_sz * 0.5;
                    draw_rectangle(tx, ty, tower_sz, tower_sz, Color::from_rgba(34, 30, 26, 245));
                    draw_rectangle_lines(tx, ty, tower_sz, tower_sz, 1.5, frame_col);
                }
            }

            match region.kind {
                RegionKind::Capital => {
                    let size = 48.0;
                    let half = size * 0.5;
                    draw_rectangle(
                        center.x - half,
                        center.y - half,
                        size,
                        size,
                        Color::from_rgba(24, 22, 20, 235),
                    );
                    draw_rectangle_lines(
                        center.x - half,
                        center.y - half,
                        size,
                        size,
                        3.0,
                        Color::from_rgba(222, 192, 118, 255),
                    );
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
                    draw_rectangle(
                        center.x - half,
                        center.y - half,
                        size,
                        size,
                        Color::from_rgba(28, 26, 24, 220),
                    );
                    draw_rectangle_lines(center.x - half, center.y - half, size, size, 2.0, accent);
                    draw_rectangle(center.x - 7.0, center.y - 7.0, 14.0, 14.0, accent);
                }
                RegionKind::Mine => {
                    let cutoff = region.owner.is_some() && !region.supplied;
                    if let Some(atlas) = icons {
                        let half = mine_box_world_sz * 0.5;
                        draw_rectangle(
                            center.x - half,
                            center.y - half,
                            mine_box_world_sz,
                            mine_box_world_sz,
                            Color::from_rgba(24, 22, 20, 235),
                        );
                        draw_rectangle_lines(
                            center.x - half,
                            center.y - half,
                            mine_box_world_sz,
                            mine_box_world_sz,
                            border_2px,
                            accent,
                        );
                        let tint = if cutoff {
                            Color::from_rgba(145, 130, 95, 255)
                        } else {
                            WHITE
                        };
                        atlas.draw_centered(IconId::Mine, center, mine_world_sz, tint);
                    } else {
                        let sh_size = 36.0;
                        let sh_half = sh_size * 0.5;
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
                        let mine_color = if cutoff {
                            Color::from_rgba(128, 108, 56, 255)
                        } else {
                            Color::from_rgba(242, 198, 66, 255)
                        };
                        let m_size = 24.0;
                        let m_half = m_size * 0.5;
                        draw_rectangle(
                            center.x - m_half,
                            center.y - m_half,
                            m_size,
                            m_size,
                            mine_color,
                        );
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
            }

            if is_selected {
                draw_rectangle_lines(
                    center.x - 30.0,
                    center.y - 30.0,
                    60.0,
                    60.0,
                    3.0,
                    Color::from_rgba(255, 224, 110, 255),
                );
            } else if is_hovered {
                draw_rectangle_lines(
                    center.x - 28.0,
                    center.y - 28.0,
                    56.0,
                    56.0,
                    2.5,
                    Color::from_rgba(255, 250, 220, 235),
                );
            }

            if let Some(port) = region.port {
                let pw = port.world;
                if let Some(atlas) = icons {
                    if port.built {
                        let half = port_box_world_sz * 0.5;
                        draw_rectangle(
                            pw.x - half,
                            pw.y - half,
                            port_box_world_sz,
                            port_box_world_sz,
                            Color::from_rgba(20, 32, 44, 240),
                        );
                        draw_rectangle_lines(
                            pw.x - half,
                            pw.y - half,
                            port_box_world_sz,
                            port_box_world_sz,
                            border_2px,
                            accent,
                        );
                        atlas.draw_centered(IconId::Port, pw, port_world_sz, WHITE);
                    } else if is_hovered || is_selected {
                        let half = port_hover_box_world_sz * 0.5;
                        draw_rectangle(
                            pw.x - half,
                            pw.y - half,
                            port_hover_box_world_sz,
                            port_hover_box_world_sz,
                            Color::from_rgba(78, 62, 44, 200),
                        );
                        draw_rectangle_lines(
                            pw.x - half,
                            pw.y - half,
                            port_hover_box_world_sz,
                            port_hover_box_world_sz,
                            border_15px,
                            Color::from_rgba(218, 198, 152, 225),
                        );
                        atlas.draw_centered(
                            IconId::Port,
                            pw,
                            port_world_sz,
                            Color::from_rgba(235, 224, 196, 190),
                        );
                    }
                } else {
                    let s = 18.0;
                    let half = s * 0.5;
                    if port.built {
                        draw_rectangle(
                            pw.x - half,
                            pw.y - half,
                            s,
                            s,
                            Color::from_rgba(24, 34, 42, 240),
                        );
                        draw_rectangle_lines(pw.x - half, pw.y - half, s, s, 2.0, accent);
                        draw_line(
                            pw.x,
                            pw.y - 4.0,
                            pw.x,
                            pw.y + 4.0,
                            1.5,
                            Color::from_rgba(235, 242, 246, 255),
                        );
                        draw_line(
                            pw.x - 4.0,
                            pw.y - 1.0,
                            pw.x + 4.0,
                            pw.y - 1.0,
                            1.5,
                            Color::from_rgba(235, 242, 246, 255),
                        );
                    } else if is_hovered {
                        draw_rectangle(
                            pw.x - half + 1.0,
                            pw.y - half + 1.0,
                            s - 2.0,
                            s - 2.0,
                            Color::from_rgba(92, 74, 52, 180),
                        );
                        draw_rectangle_lines(
                            pw.x - half,
                            pw.y - half,
                            s,
                            s,
                            1.5,
                            Color::from_rgba(218, 198, 152, 220),
                        );
                    }
                }
            }
        }
    }
}

#[inline]
fn cell_hash(x: usize, y: usize, salt: u64) -> u64 {
    let mut z = ((x as u64) << 32) ^ (y as u64) ^ salt;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[inline]
fn hash_unit_f32(h: u64) -> f32 {
    ((h & 0xffff) as f32) / 65535.0
}

fn near_any_stronghold(map: &MapGrid, x: usize, y: usize, min_dist_cells: f32) -> bool {
    let max_d2 = min_dist_cells * min_dist_cells;
    let fx = x as f32;
    let fy = y as f32;
    map.regions.iter().any(|r| {
        let dx = fx - r.center_cell.0 as f32;
        let dy = fy - r.center_cell.1 as f32;
        dx * dx + dy * dy <= max_d2
    })
}

struct StampLayerSpec {
    min_dist_cells: f32,
    kind: StampKind,
    variants: [StampId; 3],
    base_size: f32,
    size_jitter: f32,
    salt: u64,
}

fn place_spaced_stamps<F>(
    map: &MapGrid,
    spec: StampLayerSpec,
    out: &mut Vec<MapStamp>,
    eligible: F,
) where
    F: Fn(usize, usize) -> bool,
{
    let w = map.width;
    let h = map.height;
    let min_d2 = spec.min_dist_cells * spec.min_dist_cells;
    let check_r = spec.min_dist_cells.ceil() as i32;
    let mut occupied = vec![false; w * h];

    // Two-pass order: try cells with hashed priority so placement looks organic rather than scanline-gridded.
    let mut candidates: Vec<(u64, usize, usize)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if eligible(x, y) {
                candidates.push((cell_hash(x, y, spec.salt), x, y));
            }
        }
    }
    candidates.sort_unstable_by_key(|c| c.0);

    for (hash, x, y) in candidates {
        let mut blocked = false;
        'scan: for dy in -check_r..=check_r {
            for dx in -check_r..=check_r {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                if (dx * dx + dy * dy) as f32 <= min_d2 && occupied[map.idx(nx as usize, ny as usize)]
                {
                    blocked = true;
                    break 'scan;
                }
            }
        }
        if blocked {
            continue;
        }
        occupied[map.idx(x, y)] = true;

        let variant = spec.variants[(hash % 3) as usize];
        let jx = (hash_unit_f32(hash >> 8) - 0.5) * 0.45 * CELL_SIZE;
        let jy = (hash_unit_f32(hash >> 24) - 0.5) * 0.45 * CELL_SIZE;
        let sz = spec.base_size + hash_unit_f32(hash >> 40) * spec.size_jitter;
        let flip_x = ((hash >> 56) & 1) == 1;
        out.push(MapStamp {
            stamp: variant,
            pos: vec2(
                (x as f32 + 0.5) * CELL_SIZE + jx,
                (y as f32 + 0.5) * CELL_SIZE + jy,
            ),
            size: vec2(sz, sz),
            rotation: 0.0,
            flip_x,
            kind: spec.kind,
        });
    }
}

fn build_bridge_stamps(map: &MapGrid, out: &mut Vec<MapStamp>) {
    let w = map.width;
    let h = map.height;
    let mut visited = vec![false; w * h];
    let mut queue = VecDeque::new();

    for sy in 0..h {
        for sx in 0..w {
            let sidx = map.idx(sx, sy);
            if visited[sidx] || map.cells[sidx].overlay != Some(TileOverlay::Bridge) {
                continue;
            }
            visited[sidx] = true;
            queue.push_back((sx, sy));

            let mut cluster: Vec<(usize, usize)> = Vec::new();
            let mut min_x = sx;
            let mut max_x = sx;
            let mut min_y = sy;
            let mut max_y = sy;

            while let Some((x, y)) = queue.pop_front() {
                cluster.push((x, y));
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);

                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if !map.in_bounds(nx, ny) {
                            continue;
                        }
                        let (ux, uy) = (nx as usize, ny as usize);
                        let nidx = map.idx(ux, uy);
                        if !visited[nidx] && map.cells[nidx].overlay == Some(TileOverlay::Bridge) {
                            visited[nidx] = true;
                            queue.push_back((ux, uy));
                        }
                    }
                }
            }

            if cluster.is_empty() {
                continue;
            }

            let count = cluster.len() as f32;
            let cx = cluster.iter().map(|&(x, _)| x as f32 + 0.5).sum::<f32>() / count;
            let cy = cluster.iter().map(|&(_, y)| y as f32 + 0.5).sum::<f32>() / count;

            // Collect nearby unbridged River/Cliff cells to find the barrier spine axis via 2D PCA.
            let mut river_pts: Vec<(f32, f32)> = Vec::new();
            let x0 = min_x.saturating_sub(3);
            let x1 = (max_x + 3).min(w.saturating_sub(1));
            let y0 = min_y.saturating_sub(3);
            let y1 = (max_y + 3).min(h.saturating_sub(1));
            for ry in y0..=y1 {
                for rx in x0..=x1 {
                    let c = map.cell(rx, ry);
                    if matches!(c.terrain, Terrain::River | Terrain::Cliff)
                        && c.overlay != Some(TileOverlay::Bridge)
                    {
                        river_pts.push((rx as f32 + 0.5, ry as f32 + 0.5));
                    }
                }
            }

            let rotation = if river_pts.len() >= 2 {
                let n = river_pts.len() as f32;
                let mx = river_pts.iter().map(|p| p.0).sum::<f32>() / n;
                let my = river_pts.iter().map(|p| p.1).sum::<f32>() / n;
                let (mut cxx, mut cyy, mut cxy) = (0.0f32, 0.0f32, 0.0f32);
                for &(px, py) in &river_pts {
                    let dx = px - mx;
                    let dy = py - my;
                    cxx += dx * dx;
                    cyy += dy * dy;
                    cxy += dx * dy;
                }
                if (cxx - cyy).abs() > 1e-4 || cxy.abs() > 1e-4 {
                    let river_angle = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
                    river_angle + FRAC_PI_2
                } else {
                    0.0
                }
            } else {
                // Fallback: assume elongated bridge cluster axis follows river.
                let span_x = max_x - min_x;
                let span_y = max_y - min_y;
                if span_y >= span_x { 0.0 } else { FRAC_PI_2 }
            };

            out.push(MapStamp {
                stamp: StampId::Bridge,
                pos: vec2(cx * CELL_SIZE, cy * CELL_SIZE),
                size: vec2(44.0, 48.0),
                rotation,
                flip_x: false,
                kind: StampKind::Bridge,
            });
        }
    }
}

fn build_terrain_stamps(map: &MapGrid) -> Vec<MapStamp> {
    let mut stamps = Vec::new();

    // Hills: gentle wide mounds, keeping clear of Strongholds and Roads/Bridges.
    place_spaced_stamps(
        map,
        StampLayerSpec {
            min_dist_cells: 4.2,
            kind: StampKind::Hills,
            variants: [StampId::Hills1, StampId::Hills2, StampId::Hills3],
            base_size: 36.0,
            size_jitter: 8.0,
            salt: 0x4849_4C4C_5301,
        },
        &mut stamps,
        |x, y| {
            let c = map.cell(x, y);
            c.terrain == Terrain::Hills
                && c.overlay.is_none()
                && !near_any_stronghold(map, x, y, 3.2)
        },
    );

    // Forests: tree tufts, preferring interior forest cells when available.
    place_spaced_stamps(
        map,
        StampLayerSpec {
            min_dist_cells: 3.2,
            kind: StampKind::Forest,
            variants: [StampId::Forest1, StampId::Forest2, StampId::Forest3],
            base_size: 30.0,
            size_jitter: 7.0,
            salt: 0x464F_5245_5354,
        },
        &mut stamps,
        |x, y| {
            let c = map.cell(x, y);
            c.terrain == Terrain::Forest
                && c.overlay.is_none()
                && !near_any_stronghold(map, x, y, 3.2)
        },
    );

    // Bridges: one oriented arch/plank stamp per connected bridge crossing.
    build_bridge_stamps(map, &mut stamps);

    // Cliffs: dense overlapping jagged mountain spine along Cliff borders.
    place_spaced_stamps(
        map,
        StampLayerSpec {
            min_dist_cells: 1.9,
            kind: StampKind::Cliff,
            variants: [StampId::Cliff1, StampId::Cliff2, StampId::Cliff3],
            base_size: 36.0,
            size_jitter: 10.0,
            salt: 0x434C_4946_4633,
        },
        &mut stamps,
        |x, y| {
            let c = map.cell(x, y);
            c.terrain == Terrain::Cliff && c.overlay != Some(TileOverlay::Bridge)
        },
    );

    stamps.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.pos.y.total_cmp(&b.pos.y))
    });
    stamps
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

        let before = renderer
            .image
            .get_pixel(center_cell.0 as u32, center_cell.1 as u32);
        map.region_mut(target_id).owner = Some(FactionId(0));
        map.recompute_supply();

        renderer.trigger_capture_flood(&map, target_id, origin, None, FactionId(0));
        assert_eq!(renderer.active_flood_count(), 1);

        // Advance past wave thickness so center pixel flips to new owner/wave color.
        renderer.update(0.1, &map);
        let during = renderer
            .image
            .get_pixel(center_cell.0 as u32, center_cell.1 as u32);
        assert_ne!(
            before, during,
            "capture flood should visibly update CPU image pixels"
        );

        // Advance until flood completes across the entire region.
        for _ in 0..30 {
            renderer.update(0.1, &map);
        }
        assert_eq!(
            renderer.active_flood_count(),
            0,
            "capture flood should complete and prune itself"
        );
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
        let cap_neighbors: Vec<_> = map.navigable_neighbors(cap).collect();
        let (mid, outer) = cap_neighbors
            .iter()
            .copied()
            .find_map(|m| {
                let o = map
                    .navigable_neighbors(m)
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
        let supplied_px = renderer
            .image
            .get_pixel(outer_cell.0 as u32, outer_cell.1 as u32);

        for _ in 0..2 {
            // Cut off mid while triggering a capture flood on mid.
            map.region_mut(mid).owner = Some(FactionId(1));
            map.recompute_supply();
            renderer.trigger_capture_flood(&map, mid, mid_origin, Some(FactionId(0)), FactionId(1));
            renderer.rebuild_non_flooding(&map);
            let cutoff_px = renderer
                .image
                .get_pixel(outer_cell.0 as u32, outer_cell.1 as u32);
            assert!(renderer.active_flood_count() > 0);
            assert_ne!(
                cutoff_px, supplied_px,
                "cut-off outer region should dim immediately"
            );

            // Reconnect mid while triggering a capture flood on mid.
            map.region_mut(mid).owner = Some(FactionId(0));
            map.recompute_supply();
            renderer.trigger_capture_flood(&map, mid, mid_origin, Some(FactionId(1)), FactionId(0));
            renderer.rebuild_non_flooding(&map);
            let reconnected_px = renderer
                .image
                .get_pixel(outer_cell.0 as u32, outer_cell.1 as u32);
            assert!(renderer.active_flood_count() > 0);
            assert_eq!(
                reconnected_px, supplied_px,
                "reconnected outer region should restore full color even during active flood"
            );
        }
    }

    #[test]
    fn test_renderer_builds_terrain_and_bridge_stamps_away_from_strongholds() {
        let map = generate_map(1337);
        let renderer = MapRenderer::new(&map);

        let forest_count = renderer
            .stamps
            .iter()
            .filter(|s| s.kind == StampKind::Forest)
            .count();
        let hills_count = renderer
            .stamps
            .iter()
            .filter(|s| s.kind == StampKind::Hills)
            .count();
        let cliff_count = renderer
            .stamps
            .iter()
            .filter(|s| s.kind == StampKind::Cliff)
            .count();
        let bridge_count = renderer
            .stamps
            .iter()
            .filter(|s| s.kind == StampKind::Bridge)
            .count();

        assert!(forest_count > 0, "expected Forest stamps on generated map");
        assert!(hills_count > 0, "expected Hills stamps on generated map");
        assert!(cliff_count > 0, "expected Cliff stamps on generated map");
        assert!(bridge_count > 0, "expected Bridge stamps on generated map");

        for s in &renderer.stamps {
            if matches!(s.kind, StampKind::Forest | StampKind::Hills) {
                for r in &map.regions {
                    assert!(
                        s.pos.distance(r.center_world) >= CELL_SIZE * 2.5,
                        "natural terrain stamp {:?} at {:?} overlaps stronghold R{} at {:?}",
                        s.kind,
                        s.pos,
                        r.id,
                        r.center_world
                    );
                }
            }
        }
    }

    #[test]
    fn test_cliff_highlight_stands_out_from_region_border() {
        let mut map = MapGrid::new(10, 6);
        for y in 0..6 {
            for x in 0..10 {
                map.cell_mut(x, y).region_id = Some(if x < 5 { 0 } else { 1 });
            }
        }
        // Create two test regions so territory_color resolves cleanly.
        let r0_pos = map.cell_to_world_center(2, 2);
        let r1_pos = map.cell_to_world_center(7, 2);
        map.regions.push(crate::map::grid::Region {
            id: 0,
            center_cell: (2, 2),
            center_world: r0_pos,
            kind: RegionKind::Standard,
            owner: None,
            supplied: true,
            road_supplied: false,
            fort: false,
            has_road: false,
            stronghold_hp: 60.0,
            stronghold_max_hp: 60.0,
            mine_ramp: 0.0,
            cell_count: 30,
            landmass_id: 0,
            is_coastal: false,
            coastal_water_bodies: Vec::new(),
            port: None,
            connections: Vec::new(),
        });
        map.regions.push(crate::map::grid::Region {
            id: 1,
            center_cell: (7, 2),
            center_world: r1_pos,
            kind: RegionKind::Standard,
            owner: None,
            supplied: true,
            road_supplied: false,
            fort: false,
            has_road: false,
            stronghold_hp: 60.0,
            stronghold_max_hp: 60.0,
            mine_ramp: 0.0,
            cell_count: 30,
            landmass_id: 0,
            is_coastal: false,
            coastal_water_bodies: Vec::new(),
            port: None,
            connections: Vec::new(),
        });

        // Row y=1..=2 at x=5..=6 is a Cliff ridge; y=4 at x=4 is a normal darkened border.
        for y in 1..=2 {
            map.cell_mut(5, y).terrain = Terrain::Cliff;
            map.cell_mut(6, y).terrain = Terrain::Cliff;
        }
        let renderer = MapRenderer::new(&map);
        let cliff_nw_px = renderer.image.get_pixel(5, 1);
        let cliff_se_px = renderer.image.get_pixel(6, 2);
        let normal_border_px = renderer.image.get_pixel(4, 4);

        let lum = |c: Color| 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
        assert!(
            lum(cliff_nw_px) - lum(cliff_se_px) > 0.30,
            "expected strong lit-NW vs shaded-SE cliff ridge contrast"
        );
        assert!(
            (lum(cliff_nw_px) - lum(normal_border_px)).abs() > 0.10,
            "expected cliff ridge highlight to stand apart from normal darkened region borders"
        );
    }
}
