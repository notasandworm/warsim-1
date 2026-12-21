use std::collections::VecDeque;

use coffeebean::toolkit::prelude::{Color, Vec2, vec2};

pub use crate::map::types_terrain::{
    PORT_BUILD_COST, ROAD_BUILD_COST, Terrain, TerrainProps, TileOverlay, effective_props,
    format_tile_label,
};

pub const CELL_SIZE: f32 = 12.0;
pub const GRID_WIDTH: usize = 400;
pub const GRID_HEIGHT: usize = 225;
pub const REGION_COUNT: usize = 48;
pub const FACTION_COUNT: usize = 4;
pub const MINE_COUNT: usize = 20;
pub const BRIDGE_WIDTH_CELLS: usize = 5;

pub type RegionId = u16;
pub type LandmassId = u16;
pub type WaterBodyId = u16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapArchetype {
    Classic,
    InlandSea,
    TwinContinents,
}

impl MapArchetype {
    pub const fn name(self) -> &'static str {
        match self {
            MapArchetype::Classic => "Classic",
            MapArchetype::InlandSea => "Inland Sea",
            MapArchetype::TwinContinents => "Twin Continents",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            MapArchetype::InlandSea => MapArchetype::TwinContinents,
            MapArchetype::TwinContinents => MapArchetype::Classic,
            MapArchetype::Classic => MapArchetype::InlandSea,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MapConfig {
    pub width: usize,
    pub height: usize,
    pub target_regions: usize,
    pub mine_count: usize,
    pub archetype: MapArchetype,
    pub min_island_cells: usize,
}

impl MapConfig {
    pub const fn for_archetype(archetype: MapArchetype) -> Self {
        match archetype {
            MapArchetype::Classic => Self {
                width: 320,
                height: 180,
                target_regions: REGION_COUNT,
                mine_count: MINE_COUNT,
                archetype: MapArchetype::Classic,
                min_island_cells: 500,
            },
            MapArchetype::InlandSea => Self {
                width: GRID_WIDTH,
                height: GRID_HEIGHT,
                target_regions: REGION_COUNT,
                mine_count: MINE_COUNT,
                archetype: MapArchetype::InlandSea,
                min_island_cells: 500,
            },
            MapArchetype::TwinContinents => Self {
                width: GRID_WIDTH,
                height: GRID_HEIGHT,
                target_regions: REGION_COUNT,
                mine_count: MINE_COUNT,
                archetype: MapArchetype::TwinContinents,
                min_island_cells: 500,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landmass {
    pub id: LandmassId,
    pub cell_count: usize,
    pub region_ids: Vec<RegionId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaterBody {
    pub id: WaterBodyId,
    pub cell_count: usize,
    pub touches_map_edge: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortSite {
    #[allow(dead_code)]
    pub cell: (usize, usize),
    pub world: Vec2,
    pub water_body_id: WaterBodyId,
    pub built: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionKind {
    Land,
    Bridge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionConnection {
    pub neighbor: RegionId,
    pub kind: ConnectionKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FactionId(pub u8);

impl FactionId {
    #[allow(dead_code)]
    #[inline]
    pub fn index(self) -> usize {
        self.0 as usize
    }

    pub fn name(self) -> &'static str {
        match self.0 {
            0 => "Azure",
            1 => "Crimson",
            2 => "Emerald",
            3 => "Amber",
            _ => "Unknown",
        }
    }
}

/// Muted war-room territory color. Slightly dimmed when owned but cut off from Capital supply.
pub fn territory_color(owner: Option<FactionId>, supplied: bool) -> Color {
    let base = match owner {
        None => Color::from_rgba(148, 142, 128, 255),
        Some(FactionId(0)) => Color::from_rgba(86, 118, 148, 255),
        Some(FactionId(1)) => Color::from_rgba(150, 88, 86, 255),
        Some(FactionId(2)) => Color::from_rgba(88, 134, 96, 255),
        Some(FactionId(3)) => Color::from_rgba(156, 130, 80, 255),
        Some(_) => Color::from_rgba(120, 120, 120, 255),
    };

    if owner.is_some() && !supplied {
        Color::new(base.r * 0.68, base.g * 0.68, base.b * 0.68, 1.0)
    } else {
        base
    }
}

/// High-saturation color used for units, banners, and structure accents.
pub fn accent_color(owner: Option<FactionId>) -> Color {
    match owner {
        None => Color::from_rgba(218, 212, 196, 255),
        Some(FactionId(0)) => Color::from_rgba(78, 174, 255, 255),
        Some(FactionId(1)) => Color::from_rgba(242, 76, 72, 255),
        Some(FactionId(2)) => Color::from_rgba(76, 218, 112, 255),
        Some(FactionId(3)) => Color::from_rgba(246, 192, 62, 255),
        Some(_) => Color::from_rgba(210, 210, 210, 255),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    Standard,
    Capital,
    Mine,
}

impl RegionKind {
    pub fn name(self) -> &'static str {
        match self {
            RegionKind::Standard => "Standard",
            RegionKind::Capital => "Capital",
            RegionKind::Mine => "Mine",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub terrain: Terrain,
    pub overlay: Option<TileOverlay>,
    pub road_blueprint: bool,
    pub region_id: Option<RegionId>,
}

impl Cell {
    #[inline]
    pub const fn props(&self) -> TerrainProps {
        effective_props(self.terrain, self.overlay)
    }

    #[inline]
    pub const fn is_passable(&self) -> bool {
        self.props().passable
    }
}

#[derive(Clone, Debug)]
pub struct Region {
    pub id: RegionId,
    pub center_cell: (usize, usize),
    pub center_world: Vec2,
    pub kind: RegionKind,
    pub owner: Option<FactionId>,
    pub supplied: bool,
    pub stronghold_hp: f32,
    pub stronghold_max_hp: f32,
    pub mine_ramp: f32,
    #[allow(dead_code)]
    pub cell_count: usize,
    pub landmass_id: LandmassId,
    pub is_coastal: bool,
    pub coastal_water_bodies: Vec<WaterBodyId>,
    pub port: Option<PortSite>,
    pub connections: Vec<RegionConnection>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BorderEdge {
    pub a: RegionId,
    pub b: RegionId,
    pub is_barrier: bool,
    pub has_bridge: bool,
    pub bridge_center: Option<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadSegment {
    pub a: RegionId,
    pub b: RegionId,
    pub cells: Vec<(usize, usize)>,
    pub built: bool,
}

pub struct MapGrid {
    pub width: usize,
    pub height: usize,
    pub archetype: MapArchetype,
    pub cells: Vec<Cell>,
    pub water_body_ids: Vec<Option<WaterBodyId>>,
    pub water_depth: Vec<u8>,
    pub water_bodies: Vec<WaterBody>,
    pub landmasses: Vec<Landmass>,
    pub wall_adj: Vec<bool>,
    pub regions: Vec<Region>,
    pub edges: Vec<BorderEdge>,
    pub road_segments: Vec<RoadSegment>,
}

impl MapGrid {
    pub fn new(width: usize, height: usize) -> Self {
        let total = width * height;
        Self {
            width,
            height,
            archetype: MapArchetype::Classic,
            cells: vec![
                Cell {
                    terrain: Terrain::Plains,
                    overlay: None,
                    road_blueprint: false,
                    region_id: None,
                };
                total
            ],
            water_body_ids: vec![None; total],
            water_depth: vec![0; total],
            water_bodies: Vec::new(),
            landmasses: Vec::new(),
            wall_adj: Vec::new(),
            regions: Vec::new(),
            edges: Vec::new(),
            road_segments: Vec::new(),
        }
    }

    #[inline]
    pub fn world_width(&self) -> f32 {
        self.width as f32 * CELL_SIZE
    }

    #[inline]
    pub fn world_height(&self) -> f32 {
        self.height as f32 * CELL_SIZE
    }

    /// Regions connected by land or bridge borders.
    #[inline]
    pub fn land_neighbors(&self, rid: RegionId) -> impl Iterator<Item = RegionId> + '_ {
        self.region(rid).connections.iter().filter_map(|c| match c.kind {
            ConnectionKind::Land | ConnectionKind::Bridge => Some(c.neighbor),
        })
    }

    /// Regions reachable directly over land/bridge borders.
    /// Overseas amphibious targets are discovered via shared `coastal_water_bodies`.
    #[inline]
    pub fn navigable_neighbors(&self, rid: RegionId) -> impl Iterator<Item = RegionId> + '_ {
        self.land_neighbors(rid)
    }

    /// Land/bridge neighbors across which supply can flow directly.
    /// Cross-water Port-to-Port supply is resolved inside `recompute_supply`.
    #[inline]
    pub fn supply_neighbors(&self, rid: RegionId) -> impl Iterator<Item = RegionId> + '_ {
        self.land_neighbors(rid)
    }

    /// Returns true if `region_id` is owned by `faction` and has an unbuilt Port site.
    /// Allowed even when `!region.supplied` so players can build home and beachhead Ports in either order.
    pub fn is_port_buildable(&self, region_id: RegionId, faction: FactionId) -> bool {
        let reg = self.region(region_id);
        reg.owner == Some(faction) && reg.port.is_some_and(|p| !p.built)
    }

    /// Builds the Port in `region_id` and refreshes Port-to-Port overseas supply.
    /// Returns `0` if the region has no Port site or it is already built.
    pub fn build_port_for_region(&mut self, region_id: RegionId) -> usize {
        let Some(ref mut port) = self.regions[region_id as usize].port else {
            return 0;
        };
        if port.built {
            return 0;
        }
        port.built = true;
        self.recompute_supply();
        1
    }

    /// Verifies that every region within each `Landmass` is reachable on foot via passable cells.
    #[allow(dead_code)]
    pub fn is_each_landmass_internally_reachable(&self) -> bool {
        for lm in &self.landmasses {
            if lm.region_ids.len() <= 1 {
                continue;
            }
            let start = self.regions[lm.region_ids[0] as usize].center_cell;
            if !self.cell(start.0, start.1).is_passable() {
                return false;
            }
            let mut visited = vec![false; self.width * self.height];
            let mut queue = VecDeque::new();
            visited[self.idx(start.0, start.1)] = true;
            queue.push_back(start);

            while let Some((x, y)) = queue.pop_front() {
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if !self.in_bounds(nx, ny) {
                        continue;
                    }
                    let (ux, uy) = (nx as usize, ny as usize);
                    let nidx = self.idx(ux, uy);
                    if !visited[nidx]
                        && self.cells[nidx].is_passable()
                        && self.cells[nidx].region_id.is_some()
                    {
                        visited[nidx] = true;
                        queue.push_back((ux, uy));
                    }
                }
            }

            if !lm.region_ids.iter().all(|&rid| {
                let c = self.regions[rid as usize].center_cell;
                visited[self.idx(c.0, c.1)]
            }) {
                return false;
            }
        }
        true
    }

    #[inline]
    #[allow(dead_code)]
    pub fn has_neighbor(&self, a: RegionId, b: RegionId) -> bool {
        self.navigable_neighbors(a).any(|n| n == b)
    }

    /// Precomputes whether each passable cell is 4-adjacent to an impassable cell.
    pub fn recompute_wall_adj(&mut self) {
        let total = self.width * self.height;
        self.wall_adj.clear();
        self.wall_adj.resize(total, false);
        for y in 0..self.height {
            for x in 0..self.width {
                let idx = self.idx(x, y);
                if !self.cells[idx].is_passable() {
                    continue;
                }
                let near_wall = [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .any(|&(dx, dy)| {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        self.in_bounds(nx, ny)
                            && !self.cell(nx as usize, ny as usize).is_passable()
                    });
                self.wall_adj[idx] = near_wall;
            }
        }
    }

    #[inline]
    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height
    }

    #[inline]
    pub fn idx(&self, x: usize, y: usize) -> usize {
        y * self.width + x
    }

    #[inline]
    pub fn cell(&self, x: usize, y: usize) -> &Cell {
        &self.cells[self.idx(x, y)]
    }

    #[inline]
    pub fn cell_mut(&mut self, x: usize, y: usize) -> &mut Cell {
        let i = self.idx(x, y);
        &mut self.cells[i]
    }

    #[inline]
    pub fn world_to_cell(&self, world_pos: Vec2) -> Option<(usize, usize)> {
        if !world_pos.x.is_finite() || !world_pos.y.is_finite() {
            return None;
        }
        let cx = (world_pos.x / CELL_SIZE).floor() as i32;
        let cy = (world_pos.y / CELL_SIZE).floor() as i32;
        if self.in_bounds(cx, cy) {
            Some((cx as usize, cy as usize))
        } else {
            None
        }
    }

    #[inline]
    pub fn cell_to_world_center(&self, x: usize, y: usize) -> Vec2 {
        vec2((x as f32 + 0.5) * CELL_SIZE, (y as f32 + 0.5) * CELL_SIZE)
    }

    #[inline]
    pub fn region_at_world(&self, world_pos: Vec2) -> Option<RegionId> {
        let (cx, cy) = self.world_to_cell(world_pos)?;
        self.cell(cx, cy).region_id
    }

    /// Returns the passable land-region cell at `world_pos`, or the nearest one within 8 cells.
    /// Ensures army banners never anchor on water cells or unassigned terrain.
    pub fn nearest_banner_cell(&self, world_pos: Vec2) -> Option<(usize, usize)> {
        let (cx, cy) = self.world_to_cell(world_pos)?;
        let c0 = self.cell(cx, cy);
        if c0.is_passable() && c0.region_id.is_some() {
            return Some((cx, cy));
        }

        for radius in 1..=8i32 {
            let mut best: Option<((usize, usize), i32)> = None;
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs() != radius && dy.abs() != radius {
                        continue;
                    }
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if !self.in_bounds(nx, ny) {
                        continue;
                    }
                    let (ux, uy) = (nx as usize, ny as usize);
                    let cell = self.cell(ux, uy);
                    if !cell.is_passable() || cell.region_id.is_none() {
                        continue;
                    }
                    let d2 = dx * dx + dy * dy;
                    if best.is_none_or(|(_, bd)| d2 < bd) {
                        best = Some(((ux, uy), d2));
                    }
                }
            }
            if let Some((cell, _)) = best {
                return Some(cell);
            }
        }
        None
    }

    /// Returns the passable cell at `world_pos`, or the nearest passable cell within 8 cells.
    #[allow(dead_code)]
    pub fn nearest_passable_cell(&self, world_pos: Vec2) -> Option<(usize, usize)> {
        let (cx, cy) = self.world_to_cell(world_pos)?;
        if self.cell(cx, cy).is_passable() {
            return Some((cx, cy));
        }

        for radius in 1..=8i32 {
            let mut best: Option<((usize, usize), i32)> = None;
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs() != radius && dy.abs() != radius {
                        continue;
                    }
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if !self.in_bounds(nx, ny) {
                        continue;
                    }
                    let (ux, uy) = (nx as usize, ny as usize);
                    if !self.cell(ux, uy).is_passable() {
                        continue;
                    }
                    let d2 = dx * dx + dy * dy;
                    if best.is_none_or(|(_, bd)| d2 < bd) {
                        best = Some(((ux, uy), d2));
                    }
                }
            }
            if let Some((cell, _)) = best {
                return Some(cell);
            }
        }
        None
    }

    #[inline]
    pub fn region(&self, id: RegionId) -> &Region {
        &self.regions[id as usize]
    }

    #[allow(dead_code)]
    #[inline]
    pub fn region_mut(&mut self, id: RegionId) -> &mut Region {
        &mut self.regions[id as usize]
    }

    /// Runs a 4-neighbor BFS over passable cells from region 0's center to confirm
    /// every region's center cell is reachable.
    #[allow(dead_code)]
    pub fn is_all_regions_reachable(&self) -> bool {
        if self.regions.is_empty() {
            return true;
        }

        let start = self.regions[0].center_cell;
        if !self.cell(start.0, start.1).is_passable() {
            return false;
        }

        let mut visited = vec![false; self.width * self.height];
        let mut queue = VecDeque::new();
        let start_idx = self.idx(start.0, start.1);
        visited[start_idx] = true;
        queue.push_back(start);

        while let Some((x, y)) = queue.pop_front() {
            let dirs = [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)];
            for (dx, dy) in dirs {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !self.in_bounds(nx, ny) {
                    continue;
                }
                let (ux, uy) = (nx as usize, ny as usize);
                let nidx = self.idx(ux, uy);
                if !visited[nidx] && self.cells[nidx].is_passable() {
                    visited[nidx] = true;
                    queue.push_back((ux, uy));
                }
            }
        }

        self.regions
            .iter()
            .all(|r| visited[self.idx(r.center_cell.0, r.center_cell.1)])
    }

    /// Returns true if `region_id` is owned by `faction`, supplied, and has unbuilt road blueprints.
    pub fn is_road_buildable(&self, region_id: RegionId, faction: FactionId) -> bool {
        let reg = self.region(region_id);
        reg.owner == Some(faction) && reg.supplied && self.has_unbuilt_road(region_id)
    }

    /// Returns true if `region_id` contains any passable road blueprint cell that is not yet paved.
    pub fn has_unbuilt_road(&self, region_id: RegionId) -> bool {
        self.road_segments
            .iter()
            .filter(|seg| seg.a == region_id || seg.b == region_id)
            .flat_map(|seg| seg.cells.iter())
            .any(|&(x, y)| {
                if !self.in_bounds(x as i32, y as i32) {
                    return false;
                }
                let cell = self.cell(x, y);
                cell.region_id == Some(region_id)
                    && cell.road_blueprint
                    && cell.is_passable()
                    && cell.overlay.is_none()
            })
    }

    /// Stamps `TileOverlay::Road` on unbuilt road blueprint cells strictly inside `region_id`
    /// (without overwriting bridges or spilling into neighboring regions).
    /// Marks any `RoadSegment` as `built` once all of its passable blueprint cells are paved.
    /// Returns the number of newly paved cells.
    pub fn build_roads_for_region(&mut self, region_id: RegionId) -> usize {
        let mut to_stamp = Vec::new();
        for seg in &self.road_segments {
            if seg.a == region_id || seg.b == region_id {
                to_stamp.extend_from_slice(&seg.cells);
            }
        }
        let mut paved_cells = 0usize;
        for (x, y) in to_stamp {
            if self.in_bounds(x as i32, y as i32) {
                let cell = self.cell_mut(x, y);
                if cell.region_id == Some(region_id)
                    && cell.road_blueprint
                    && cell.is_passable()
                    && cell.overlay.is_none()
                {
                    cell.overlay = Some(TileOverlay::Road);
                    paved_cells += 1;
                }
            }
        }

        // Update each touching segment's `built` flag based on actual cell state.
        let mut updates = Vec::new();
        for (idx, seg) in self.road_segments.iter().enumerate() {
            if seg.a == region_id || seg.b == region_id {
                let all_built = seg.cells.iter().all(|&(x, y)| {
                    if !self.in_bounds(x as i32, y as i32) {
                        return true;
                    }
                    let cell = self.cell(x, y);
                    !cell.road_blueprint || cell.overlay.is_some()
                });
                updates.push((idx, all_built));
            }
        }
        for (idx, all_built) in updates {
            self.road_segments[idx].built = all_built;
        }

        paved_cells
    }

    /// Recomputes `supplied` flags on all regions using BFS rooted at each surviving Capital.
    pub fn recompute_supply(&mut self) {
        for r in &mut self.regions {
            r.supplied = false;
        }

        let capitals: Vec<(RegionId, FactionId)> = self
            .regions
            .iter()
            .filter_map(|r| {
                if r.kind == RegionKind::Capital {
                    r.owner.map(|owner| (r.id, owner))
                } else {
                    None
                }
            })
            .collect();

        let mut queue = VecDeque::new();
        for (cap_id, faction) in capitals {
            let cap = &mut self.regions[cap_id as usize];
            if cap.supplied {
                continue;
            }
            cap.supplied = true;
            queue.push_back(cap_id);

            while let Some(curr) = queue.pop_front() {
                let neighbors: Vec<RegionId> = self.supply_neighbors(curr).collect();
                for n_id in neighbors {
                    let n_reg = &mut self.regions[n_id as usize];
                    if !n_reg.supplied && n_reg.owner == Some(faction) {
                        n_reg.supplied = true;
                        queue.push_back(n_id);
                    }
                }

                // Port-to-Port overseas supply: owned built Ports link across shared WaterBodyIds.
                if let Some(port) = self.regions[curr as usize].port
                    && port.built
                {
                    let wb_id = port.water_body_id;
                    for r in &mut self.regions {
                        if !r.supplied
                            && r.owner == Some(faction)
                            && r.port
                                .is_some_and(|p| p.built && p.water_body_id == wb_id)
                        {
                            r.supplied = true;
                            queue.push_back(r.id);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_chain_map() -> MapGrid {
        let mut map = MapGrid::new(6, 2);
        for id in 0..3u16 {
            map.regions.push(Region {
                id,
                center_cell: (id as usize * 2, 0),
                center_world: map.cell_to_world_center(id as usize * 2, 0),
                kind: match id {
                    0 => RegionKind::Capital,
                    2 => RegionKind::Mine,
                    _ => RegionKind::Standard,
                },
                owner: Some(FactionId(0)),
                supplied: false,
                stronghold_hp: 100.0,
                stronghold_max_hp: 100.0,
                mine_ramp: 1.0,
                cell_count: 4,
                landmass_id: 0,
                is_coastal: false,
                coastal_water_bodies: Vec::new(),
                port: None,
                connections: match id {
                    0 => vec![RegionConnection {
                        neighbor: 1,
                        kind: ConnectionKind::Land,
                    }],
                    1 => vec![
                        RegionConnection {
                            neighbor: 0,
                            kind: ConnectionKind::Land,
                        },
                        RegionConnection {
                            neighbor: 2,
                            kind: ConnectionKind::Land,
                        },
                    ],
                    _ => vec![RegionConnection {
                        neighbor: 1,
                        kind: ConnectionKind::Land,
                    }],
                },
            });
        }
        map
    }

    #[test]
    fn test_supply_bfs_cutoff_and_reconnection() {
        let mut map = make_chain_map();
        map.recompute_supply();
        assert!(map.region(0).supplied);
        assert!(map.region(1).supplied);
        assert!(map.region(2).supplied);

        // Cut the middle region off by flipping ownership to another faction.
        map.region_mut(1).owner = Some(FactionId(1));
        map.recompute_supply();
        assert!(map.region(0).supplied);
        assert!(!map.region(1).supplied);
        assert!(!map.region(2).supplied, "outer mine should lose supply when link is cut");

        // Reconnect the middle region.
        map.region_mut(1).owner = Some(FactionId(0));
        map.recompute_supply();
        assert!(map.region(2).supplied, "outer mine should regain supply when reconnected");
    }

    #[test]
    fn test_build_roads_for_region_stamps_blueprint_and_preserves_bridge() {
        let mut map = make_chain_map();
        // Assign cells (0,0) and (1,0) to region 0, and (2,0) and (3,0) to region 1.
        map.cell_mut(0, 0).region_id = Some(0);
        map.cell_mut(1, 0).region_id = Some(0);
        map.cell_mut(2, 0).region_id = Some(1);
        map.cell_mut(3, 0).region_id = Some(1);

        map.cell_mut(0, 0).road_blueprint = true;
        map.cell_mut(1, 0).terrain = Terrain::River;
        map.cell_mut(1, 0).overlay = Some(TileOverlay::Bridge);
        map.cell_mut(2, 0).road_blueprint = true;
        map.cell_mut(3, 0).road_blueprint = true;
        map.road_segments.push(RoadSegment {
            a: 0,
            b: 1,
            cells: vec![(0, 0), (1, 0), (2, 0), (3, 0)],
            built: false,
        });

        // Paving region 1 only paves cells inside region 1 (does not spill into region 0).
        assert!(map.has_unbuilt_road(0));
        assert!(map.has_unbuilt_road(1));
        assert_eq!(map.build_roads_for_region(1), 2);
        assert!(!map.has_unbuilt_road(1));
        assert!(map.has_unbuilt_road(0), "region 0 blueprint should remain unbuilt");
        assert_eq!(map.cell(0, 0).overlay, None, "paving region 1 must not spill into region 0");
        assert_eq!(map.cell(1, 0).overlay, Some(TileOverlay::Bridge));
        assert_eq!(map.cell(2, 0).overlay, Some(TileOverlay::Road));
        assert_eq!(map.cell(3, 0).overlay, Some(TileOverlay::Road));
        assert!(!map.road_segments[0].built);

        // Now paving region 0 completes the shared segment.
        assert_eq!(map.build_roads_for_region(0), 1);
        assert!(!map.has_unbuilt_road(0));
        assert_eq!(map.cell(0, 0).overlay, Some(TileOverlay::Road));
        assert_eq!(map.cell(1, 0).overlay, Some(TileOverlay::Bridge));
        assert!(map.road_segments[0].built);
        assert_eq!(map.build_roads_for_region(1), 0);
    }

    #[test]
    fn test_nearest_banner_cell_rejects_water_and_snaps_shoreline() {
        let mut map = MapGrid::new(24, 6);
        for x in 0..24 {
            for y in 0..6 {
                if x < 4 {
                    map.cell_mut(x, y).terrain = Terrain::Plains;
                    map.cell_mut(x, y).region_id = Some(0);
                } else {
                    map.cell_mut(x, y).terrain = Terrain::DeepWater;
                    map.cell_mut(x, y).region_id = None;
                }
            }
        }

        // Shallow near-shore water snaps back onto passable land region.
        let near_shore = map.cell_to_world_center(6, 2);
        let snapped = map.nearest_banner_cell(near_shore).expect("near shore should snap to land");
        assert_eq!(snapped.0, 3);
        assert!(map.cell(snapped.0, snapped.1).region_id.is_some());

        // Deep water beyond snap radius returns None.
        let far_water = map.cell_to_world_center(18, 2);
        assert_eq!(map.nearest_banner_cell(far_water), None);
    }

    #[test]
    fn test_overseas_supply_cutoff_and_reconnection_via_port() {
        use crate::map::r#gen::generate_map_with;

        let mut map = generate_map_with(1337, MapArchetype::TwinContinents);
        let lm_a = 0;
        let lm_b = 1;

        let port_a = map
            .regions
            .iter()
            .find(|r| r.landmass_id == lm_a && r.port.is_some())
            .expect("continent A has a coastal port site")
            .id;
        let wid = map.region(port_a).port.unwrap().water_body_id;
        let port_b = map
            .regions
            .iter()
            .find(|r| {
                r.landmass_id == lm_b && r.port.is_some_and(|p| p.water_body_id == wid)
            })
            .expect("continent B has a coastal port site on same water body")
            .id;

        // Assign all of Continent A to faction 0 (contains its Capital), and Port B + one
        // inland neighbor on Continent B to faction 0.
        for r in &mut map.regions {
            if r.landmass_id == lm_a {
                r.owner = Some(FactionId(0));
            } else {
                r.owner = Some(FactionId(1));
                r.kind = RegionKind::Standard;
            }
        }
        let overseas_inland = map
            .land_neighbors(port_b)
            .next()
            .expect("overseas port has land neighbor");
        map.region_mut(port_b).owner = Some(FactionId(0));
        map.region_mut(overseas_inland).owner = Some(FactionId(0));

        // Raw amphibious beachhead starts Cut Off (unsupplied).
        map.recompute_supply();
        assert!(!map.region(port_b).supplied);
        assert!(!map.region(overseas_inland).supplied);

        // Building Port B first is allowed even while unsupplied, but Supply still requires Port A.
        assert!(map.is_port_buildable(port_b, FactionId(0)));
        assert_eq!(map.build_port_for_region(port_b), 1);
        assert!(
            !map.region(port_b).supplied,
            "single beachhead port without a home port should remain cut off"
        );

        // Building home Port A completes the Port-to-Port link and supplies the beachhead.
        assert!(map.is_port_buildable(port_a, FactionId(0)));
        assert_eq!(map.build_port_for_region(port_a), 1);
        assert!(map.region(port_b).supplied);
        assert!(map.region(overseas_inland).supplied);

        // Losing either Port immediately cuts off overseas supply.
        map.region_mut(port_a).owner = Some(FactionId(2));
        map.recompute_supply();
        assert!(!map.region(port_b).supplied);
        assert!(!map.region(overseas_inland).supplied);

        // Recapturing Port A restores overseas supply.
        map.region_mut(port_a).owner = Some(FactionId(0));
        map.recompute_supply();
        assert!(map.region(port_b).supplied);
        assert!(map.region(overseas_inland).supplied);

        // Losing beachhead Port B cuts off the inland overseas region.
        map.region_mut(port_b).owner = Some(FactionId(2));
        map.recompute_supply();
        assert!(!map.region(overseas_inland).supplied);
    }
}
