use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};

use coffeebean::toolkit::prelude::SimpleRng;

use crate::map::grid::{
    BRIDGE_WIDTH_CELLS, BorderEdge, FACTION_COUNT, FactionId, GRID_HEIGHT, GRID_WIDTH, MINE_COUNT,
    MapGrid, REGION_COUNT, Region, RegionId, RegionKind, RoadSegment, Terrain, TileOverlay,
};

const LLOYD_PASSES: usize = 3;
const BARRIER_RATIO: f32 = 0.35;
const RIVER_PROBABILITY: f32 = 0.70;
const CAPITAL_HP: f32 = 200.0;
const NEUTRAL_HP: f32 = 60.0;
const FOREST_BLOB_COUNT: usize = 20;
const HILLS_BLOB_COUNT: usize = 14;
const STRONGHOLD_CLEAR_PAD: i32 = 5;

#[inline]
fn dist_sq_f32(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = ax - bx;
    let dy = ay - by;
    dx * dx + dy * dy
}

#[inline]
fn nearest_site(x: usize, y: usize, sites: &[(f32, f32)]) -> RegionId {
    let fx = x as f32 + 0.5;
    let fy = y as f32 + 0.5;
    let mut best_id = 0usize;
    let mut best_dist = f32::INFINITY;
    for (i, &(sx, sy)) in sites.iter().enumerate() {
        let d = dist_sq_f32(fx, fy, sx, sy);
        if d < best_dist {
            best_dist = d;
            best_id = i;
        }
    }
    best_id as RegionId
}

fn is_near_any_center(x: usize, y: usize, centers: &[(usize, usize)], pad: i32) -> bool {
    let ix = x as i32;
    let iy = y as i32;
    centers
        .iter()
        .any(|&(cx, cy)| (ix - cx as i32).abs() <= pad && (iy - cy as i32).abs() <= pad)
}

fn compute_reachable_mask(map: &MapGrid) -> Vec<bool> {
    let mut visited = vec![false; map.width * map.height];
    if map.regions.is_empty() {
        return visited;
    }

    let start = map.regions[0].center_cell;
    if !map.cell(start.0, start.1).is_passable() {
        return visited;
    }

    let mut queue = VecDeque::new();
    let start_idx = map.idx(start.0, start.1);
    visited[start_idx] = true;
    queue.push_back(start);

    while let Some((x, y)) = queue.pop_front() {
        for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
            let nx = x as i32 + dx;
            let ny = y as i32 + dy;
            if !map.in_bounds(nx, ny) {
                continue;
            }
            let (ux, uy) = (nx as usize, ny as usize);
            let nidx = map.idx(ux, uy);
            if !visited[nidx] && map.cells[nidx].is_passable() {
                visited[nidx] = true;
                queue.push_back((ux, uy));
            }
        }
    }

    visited
}

fn carve_bridge_at(
    map: &mut MapGrid,
    center: (usize, usize),
    a: RegionId,
    b: RegionId,
    width_cells: usize,
) {
    let radius = width_cells as f32 * 0.5;
    let radius_sq = radius * radius;
    let scan = (radius.ceil() as i32) + 1;
    let (cx, cy) = (center.0 as i32, center.1 as i32);

    for dy in -scan..=scan {
        for dx in -scan..=scan {
            let nx = cx + dx;
            let ny = cy + dy;
            if !map.in_bounds(nx, ny) {
                continue;
            }
            let d2 = (dx * dx + dy * dy) as f32;
            if d2 <= radius_sq {
                let cell = map.cell_mut(nx as usize, ny as usize);
                if (cell.region_id == a || cell.region_id == b) && !cell.is_passable() {
                    cell.overlay = Some(TileOverlay::Bridge);
                }
            }
        }
    }
}

fn carve_corridor_between(map: &mut MapGrid, start: (usize, usize), end: (usize, usize)) {
    let steps = (start.0.abs_diff(end.0)).max(start.1.abs_diff(end.1)).max(1);
    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let x = (start.0 as f32 + (end.0 as f32 - start.0 as f32) * t).round() as i32;
        let y = (start.1 as f32 + (end.1 as f32 - start.1 as f32) * t).round() as i32;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let nx = x + dx;
                let ny = y + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                let cell = map.cell_mut(nx as usize, ny as usize);
                if !cell.is_passable() {
                    cell.overlay = Some(TileOverlay::Bridge);
                }
            }
        }
    }
}

fn stamp_terrain_blobs(
    map: &mut MapGrid,
    rng: &mut SimpleRng,
    center_cells: &[(usize, usize)],
    terrain: Terrain,
    blob_count: usize,
) {
    for _ in 0..blob_count {
        let base_x = rng.gen_range_f32(10.0, (GRID_WIDTH - 10) as f32);
        let base_y = rng.gen_range_f32(10.0, (GRID_HEIGHT - 10) as f32);
        let lobe_count = 3 + rng.gen_range(0, 3);

        for _ in 0..lobe_count {
            let lx = (base_x + rng.gen_range_f32(-6.0, 6.0)).round() as i32;
            let ly = (base_y + rng.gen_range_f32(-5.0, 5.0)).round() as i32;
            let radius = 4 + rng.gen_range(0, 6);
            let r_sq = radius * radius;

            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx * dx + dy * dy > r_sq {
                        continue;
                    }
                    let nx = lx + dx;
                    let ny = ly + dy;
                    if !map.in_bounds(nx, ny) {
                        continue;
                    }
                    let (ux, uy) = (nx as usize, ny as usize);
                    if is_near_any_center(ux, uy, center_cells, STRONGHOLD_CLEAR_PAD) {
                        continue;
                    }
                    let cell = map.cell_mut(ux, uy);
                    if cell.terrain == Terrain::Plains && cell.overlay.is_none() {
                        cell.terrain = terrain;
                    }
                }
            }
        }
    }
}

#[inline]
fn octile_heuristic(ax: usize, ay: usize, bx: usize, by: usize) -> u32 {
    let dx = ax.abs_diff(bx) as u32;
    let dy = ay.abs_diff(by) as u32;
    10 * (dx + dy) - 6 * dx.min(dy)
}

struct AStarScratch {
    g_score: Vec<u32>,
    parent: Vec<u32>,
    stamp: Vec<u32>,
    generation: u32,
    heap: BinaryHeap<Reverse<(u32, u32, usize)>>,
}

impl AStarScratch {
    fn new(total: usize) -> Self {
        Self {
            g_score: vec![u32::MAX; total],
            parent: vec![u32::MAX; total],
            stamp: vec![0; total],
            generation: 0,
            heap: BinaryHeap::with_capacity(total / 16),
        }
    }

    fn begin_search(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.stamp.fill(0);
            self.generation = 1;
        }
        self.heap.clear();
    }

    #[inline]
    fn get_g(&self, idx: usize) -> u32 {
        if self.stamp[idx] == self.generation {
            self.g_score[idx]
        } else {
            u32::MAX
        }
    }

    #[inline]
    fn set_g(&mut self, idx: usize, g: u32, parent: u32) {
        self.stamp[idx] = self.generation;
        self.g_score[idx] = g;
        self.parent[idx] = parent;
    }
}

fn shortest_passable_path(
    map: &MapGrid,
    start: (usize, usize),
    goal: (usize, usize),
    scratch: &mut AStarScratch,
) -> Option<Vec<(usize, usize)>> {
    if start == goal {
        return Some(vec![start]);
    }
    if !map.cell(start.0, start.1).is_passable() || !map.cell(goal.0, goal.1).is_passable() {
        return None;
    }

    scratch.begin_search();
    let start_idx = map.idx(start.0, start.1);
    let goal_idx = map.idx(goal.0, goal.1);
    scratch.set_g(start_idx, 0, start_idx as u32);

    // Heap entries: (f_score, g_score, cell_idx)
    let h0 = octile_heuristic(start.0, start.1, goal.0, goal.1);
    scratch.heap.push(Reverse((h0, 0u32, start_idx)));

    const DIRS_8: [(i32, i32, u32); 8] = [
        (-1, 0, 10),
        (1, 0, 10),
        (0, -1, 10),
        (0, 1, 10),
        (-1, -1, 14),
        (1, -1, 14),
        (-1, 1, 14),
        (1, 1, 14),
    ];

    while let Some(Reverse((_f, g, cur_idx))) = scratch.heap.pop() {
        if g > scratch.get_g(cur_idx) {
            continue;
        }
        if cur_idx == goal_idx {
            let mut path = Vec::new();
            let mut trace = goal_idx;
            loop {
                let px = trace % map.width;
                let py = trace / map.width;
                path.push((px, py));
                if trace == start_idx {
                    break;
                }
                trace = scratch.parent[trace] as usize;
            }
            path.reverse();
            return Some(path);
        }

        let x = cur_idx % map.width;
        let y = cur_idx / map.width;
        for &(dx, dy, step_cost) in &DIRS_8 {
            let nx = x as i32 + dx;
            let ny = y as i32 + dy;
            if !map.in_bounds(nx, ny) {
                continue;
            }
            let (ux, uy) = (nx as usize, ny as usize);
            let nidx = map.idx(ux, uy);
            if !map.cells[nidx].is_passable() {
                continue;
            }
            // Prevent diagonal corner cutting across impassable River/Cliff cells.
            if dx != 0 && dy != 0 {
                let c1 = map.cell(ux, y).is_passable();
                let c2 = map.cell(x, uy).is_passable();
                if !c1 || !c2 {
                    continue;
                }
            }

            let next_g = g.saturating_add(step_cost);
            if next_g < scratch.get_g(nidx) {
                scratch.set_g(nidx, next_g, cur_idx as u32);
                let f = next_g.saturating_add(octile_heuristic(ux, uy, goal.0, goal.1));
                scratch.heap.push(Reverse((f, next_g, nidx)));
            }
        }
    }

    None
}

fn stamp_road_blueprint(map: &mut MapGrid, path: &[(usize, usize)]) {
    for &(px, py) in path {
        if !map.in_bounds(px as i32, py as i32) {
            continue;
        }
        let is_capital =
            map.regions[map.cell(px, py).region_id as usize].kind == RegionKind::Capital;
        let cell = map.cell_mut(px, py);
        if cell.is_passable() && cell.overlay != Some(TileOverlay::Bridge) {
            cell.road_blueprint = true;
            if is_capital && cell.overlay.is_none() {
                cell.overlay = Some(TileOverlay::Road);
            }
        }
    }
}

fn build_road_network(map: &mut MapGrid, rng: &mut SimpleRng) {
    if map.regions.is_empty() {
        return;
    }

    // 1. Spanning tree over the passable Region Graph via BFS from region 0.
    let mut visited = vec![false; map.regions.len()];
    let mut selected: BTreeSet<(RegionId, RegionId)> = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited[0] = true;
    queue.push_back(0u16);

    while let Some(curr) = queue.pop_front() {
        let neighbors = map.regions[curr as usize].neighbors.clone();
        for n in neighbors {
            if !visited[n as usize] {
                visited[n as usize] = true;
                let edge = if curr < n { (curr, n) } else { (n, curr) };
                selected.insert(edge);
                queue.push_back(n);
            }
        }
    }

    // 2. Collect candidate extra edges (~25%), preferring bridges and Capital/Mine connections.
    let mut candidates: Vec<(i32, (RegionId, RegionId))> = Vec::new();
    for r in &map.regions {
        for &n in &r.neighbors {
            if r.id >= n {
                continue;
            }
            let key = (r.id, n);
            if selected.contains(&key) {
                continue;
            }
            let mut priority = rng.gen_range(0, 10);
            let nr = &map.regions[n as usize];
            if r.kind != RegionKind::Standard || nr.kind != RegionKind::Standard {
                priority += 20;
            }
            if map
                .edges
                .iter()
                .any(|e| ((e.a == r.id && e.b == n) || (e.a == n && e.b == r.id)) && e.has_bridge)
            {
                priority += 15;
            }
            candidates.push((priority, key));
        }
    }
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
    let extra_count = (candidates.len() as f32 * 0.25).round() as usize;
    for &(_, key) in candidates.iter().take(extra_count) {
        selected.insert(key);
    }

    // 3. Stamp 1-cell road blueprints along 8-neighbor A* paths.
    //    Starter roads connected to Capitals begin built; others stay blueprints until paved.
    let mut astar_scratch = AStarScratch::new(map.width * map.height);
    for (a, b) in selected {
        let a_center = map.regions[a as usize].center_cell;
        let b_center = map.regions[b as usize].center_cell;
        let bridge_mid = map
            .edges
            .iter()
            .find(|e| ((e.a == a && e.b == b) || (e.a == b && e.b == a)) && e.has_bridge)
            .and_then(|e| e.bridge_center)
            .filter(|&(bx, by)| map.cell(bx, by).is_passable());

        let path_opt = if let Some(mid) = bridge_mid {
            match (
                shortest_passable_path(map, a_center, mid, &mut astar_scratch),
                shortest_passable_path(map, mid, b_center, &mut astar_scratch),
            ) {
                (Some(mut p1), Some(p2)) => {
                    if let Some((_, rest)) = p2.split_first() {
                        p1.extend_from_slice(rest);
                    }
                    Some(p1)
                }
                _ => None,
            }
        } else {
            shortest_passable_path(map, a_center, b_center, &mut astar_scratch)
        };

        if let Some(path) = path_opt {
            stamp_road_blueprint(map, &path);
            let all_built = path.iter().all(|&(x, y)| {
                let cell = map.cell(x, y);
                !cell.road_blueprint || cell.overlay.is_some()
            });
            map.road_segments.push(RoadSegment {
                a,
                b,
                cells: path,
                built: all_built,
            });
        }
    }
}

/// Generates a deterministic 320x180 strategic map with 48 Voronoi regions,
/// 4 corner Capitals, 20 Mines, river/cliff borders, and 5-cell bridges.
pub fn generate_map(seed: u64) -> MapGrid {
    let mut rng = SimpleRng::new(seed);
    let mut map = MapGrid::new(GRID_WIDTH, GRID_HEIGHT);

    // 1. Place initial Voronoi sites with minimum spacing.
    let mut sites: Vec<(f32, f32)> = Vec::with_capacity(REGION_COUNT);
    let min_dist_sq = 24.0 * 24.0;
    for _ in 0..REGION_COUNT {
        let mut chosen = None;
        for _ in 0..120 {
            let sx = rng.gen_range_f32(8.0, (GRID_WIDTH - 8) as f32);
            let sy = rng.gen_range_f32(8.0, (GRID_HEIGHT - 8) as f32);
            if sites.iter().all(|&(ox, oy)| dist_sq_f32(sx, sy, ox, oy) >= min_dist_sq) {
                chosen = Some((sx, sy));
                break;
            }
        }
        sites.push(chosen.unwrap_or_else(|| {
            (
                rng.gen_range_f32(8.0, (GRID_WIDTH - 8) as f32),
                rng.gen_range_f32(8.0, (GRID_HEIGHT - 8) as f32),
            )
        }));
    }

    // 2. Lloyd's relaxation passes to prevent skinny slivers.
    for _ in 0..LLOYD_PASSES {
        let mut sum_x = vec![0.0f64; REGION_COUNT];
        let mut sum_y = vec![0.0f64; REGION_COUNT];
        let mut counts = vec![0usize; REGION_COUNT];

        for y in 0..GRID_HEIGHT {
            for x in 0..GRID_WIDTH {
                let id = nearest_site(x, y, &sites) as usize;
                sum_x[id] += x as f64 + 0.5;
                sum_y[id] += y as f64 + 0.5;
                counts[id] += 1;
            }
        }

        for i in 0..REGION_COUNT {
            if counts[i] > 0 {
                let cx = (sum_x[i] / counts[i] as f64) as f32;
                let cy = (sum_y[i] / counts[i] as f64) as f32;
                sites[i] = (
                    cx.clamp(4.0, (GRID_WIDTH - 5) as f32),
                    cy.clamp(4.0, (GRID_HEIGHT - 5) as f32),
                );
            }
        }
    }

    // 3. Final Voronoi assignment and per-region centroids.
    let mut sum_x = vec![0.0f64; REGION_COUNT];
    let mut sum_y = vec![0.0f64; REGION_COUNT];
    let mut counts = vec![0usize; REGION_COUNT];

    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            let id = nearest_site(x, y, &sites);
            let cell = map.cell_mut(x, y);
            cell.region_id = id;
            cell.terrain = Terrain::Plains;
            cell.overlay = None;
            cell.road_blueprint = false;
            let idx = id as usize;
            sum_x[idx] += x as f64 + 0.5;
            sum_y[idx] += y as f64 + 0.5;
            counts[idx] += 1;
        }
    }

    let mut best_center = vec![(0usize, 0usize); REGION_COUNT];
    let mut best_center_dist = [f32::INFINITY; REGION_COUNT];
    let centroids: Vec<(f32, f32)> = (0..REGION_COUNT)
        .map(|i| {
            if counts[i] > 0 {
                (
                    (sum_x[i] / counts[i] as f64) as f32,
                    (sum_y[i] / counts[i] as f64) as f32,
                )
            } else {
                sites[i]
            }
        })
        .collect();

    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            let id = map.cell(x, y).region_id as usize;
            let (cx, cy) = centroids[id];
            let d = dist_sq_f32(x as f32 + 0.5, y as f32 + 0.5, cx, cy);
            if d < best_center_dist[id] {
                best_center_dist[id] = d;
                best_center[id] = (x, y);
            }
        }
    }

    map.regions = (0..REGION_COUNT)
        .map(|i| {
            let center_cell = best_center[i];
            Region {
                id: i as RegionId,
                center_cell,
                center_world: map.cell_to_world_center(center_cell.0, center_cell.1),
                kind: RegionKind::Standard,
                owner: None,
                supplied: false,
                stronghold_hp: NEUTRAL_HP,
                stronghold_max_hp: NEUTRAL_HP,
                mine_ramp: 0.0,
                cell_count: counts[i],
                neighbors: Vec::new(),
            }
        })
        .collect();

    // 4. Discover shared border edges and collect border cells per pair.
    let mut edge_cells: BTreeMap<(RegionId, RegionId), Vec<(usize, usize)>> = BTreeMap::new();
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            let a = map.cell(x, y).region_id;
            for (dx, dy) in [(1i32, 0i32), (0, 1)] {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                let b = map.cell(nx as usize, ny as usize).region_id;
                if a != b {
                    let key = if a < b { (a, b) } else { (b, a) };
                    let list = edge_cells.entry(key).or_default();
                    list.push((x, y));
                    list.push((nx as usize, ny as usize));
                }
            }
        }
    }

    // Deduplicate border cell lists for clean midpoint selection.
    for list in edge_cells.values_mut() {
        list.sort_unstable();
        list.dedup();
    }

    let edge_keys: Vec<(RegionId, RegionId)> = edge_cells.keys().copied().collect();

    // Build initial geometric adjacency for fair Capital/Mine selection.
    let mut geom_neighbors = vec![Vec::<RegionId>::new(); REGION_COUNT];
    for &(a, b) in &edge_keys {
        geom_neighbors[a as usize].push(b);
        geom_neighbors[b as usize].push(a);
    }

    // 5. Assign 4 balanced corner Capitals.
    let mx = GRID_WIDTH as f32 * 0.10;
    let my = GRID_HEIGHT as f32 * 0.13;
    let corner_targets = [
        (mx, my),
        (GRID_WIDTH as f32 - mx, my),
        (mx, GRID_HEIGHT as f32 - my),
        (GRID_WIDTH as f32 - mx, GRID_HEIGHT as f32 - my),
    ];
    let mut used = [false; REGION_COUNT];
    let mut capital_ids = Vec::with_capacity(FACTION_COUNT);

    for (faction_idx, &(tx, ty)) in corner_targets.iter().enumerate() {
        let mut best = None;
        let mut best_dist = f32::INFINITY;
        for (i, region) in map.regions.iter().enumerate() {
            if used[i] {
                continue;
            }
            let d = dist_sq_f32(
                region.center_cell.0 as f32,
                region.center_cell.1 as f32,
                tx,
                ty,
            );
            if d < best_dist {
                best_dist = d;
                best = Some(i);
            }
        }
        if let Some(cap_id) = best {
            used[cap_id] = true;
            capital_ids.push(cap_id as RegionId);
            let reg = &mut map.regions[cap_id];
            reg.kind = RegionKind::Capital;
            reg.owner = Some(FactionId(faction_idx as u8));
            reg.supplied = true;
            reg.stronghold_hp = CAPITAL_HP;
            reg.stronghold_max_hp = CAPITAL_HP;
        }
    }

    // 6. Assign Gold Mines: 1 nearest unassigned region per Capital, then remaining spread Mines.
    let mut mines_placed = 0usize;
    let mut mine_positions: Vec<(f32, f32)> = Vec::with_capacity(MINE_COUNT);

    for &cap_id in &capital_ids {
        if mines_placed >= MINE_COUNT {
            break;
        }
        let cap_pos = map.regions[cap_id as usize].center_cell;
        let mut best = None;
        let mut best_dist = f32::INFINITY;

        // Prefer direct geometric neighbors of the Capital.
        for &n_id in &geom_neighbors[cap_id as usize] {
            let ni = n_id as usize;
            if used[ni] {
                continue;
            }
            let np = map.regions[ni].center_cell;
            let d = dist_sq_f32(cap_pos.0 as f32, cap_pos.1 as f32, np.0 as f32, np.1 as f32);
            if d < best_dist {
                best_dist = d;
                best = Some(ni);
            }
        }

        // Fallback to any unassigned region.
        if best.is_none() {
            for (i, r) in map.regions.iter().enumerate() {
                if used[i] {
                    continue;
                }
                let d = dist_sq_f32(
                    cap_pos.0 as f32,
                    cap_pos.1 as f32,
                    r.center_cell.0 as f32,
                    r.center_cell.1 as f32,
                );
                if d < best_dist {
                    best_dist = d;
                    best = Some(i);
                }
            }
        }

        if let Some(mid) = best {
            used[mid] = true;
            let reg = &mut map.regions[mid];
            reg.kind = RegionKind::Mine;
            reg.mine_ramp = 0.0;
            mine_positions.push((reg.center_cell.0 as f32, reg.center_cell.1 as f32));
            mines_placed += 1;
        }
    }

    while mines_placed < MINE_COUNT {
        let mut best = None;
        let mut best_score = -1.0f32;
        for (i, r) in map.regions.iter().enumerate() {
            if used[i] {
                continue;
            }
            let rx = r.center_cell.0 as f32;
            let ry = r.center_cell.1 as f32;
            let min_mine_dist = mine_positions
                .iter()
                .map(|&(mx, my)| dist_sq_f32(rx, ry, mx, my))
                .fold(f32::INFINITY, f32::min);
            // Slight random jitter breaks symmetry across seeds.
            let score = min_mine_dist + rng.gen_range_f32(0.0, 120.0);
            if score > best_score {
                best_score = score;
                best = Some(i);
            }
        }

        match best {
            Some(mid) => {
                used[mid] = true;
                let reg = &mut map.regions[mid];
                reg.kind = RegionKind::Mine;
                reg.mine_ramp = 0.0;
                mine_positions.push((reg.center_cell.0 as f32, reg.center_cell.1 as f32));
                mines_placed += 1;
            }
            None => break,
        }
    }

    // 7. Carve river/cliff barriers on ~35% of shared border edges and add 5-cell bridges.
    let mut shuffled_keys = edge_keys.clone();
    rng.shuffle(&mut shuffled_keys);
    let target_barriers = ((shuffled_keys.len() as f32) * BARRIER_RATIO).round().max(1.0) as usize;
    let center_cells: Vec<(usize, usize)> = map.regions.iter().map(|r| r.center_cell).collect();

    let mut edges: Vec<BorderEdge> = Vec::with_capacity(edge_keys.len());
    let mut edge_index: BTreeMap<(RegionId, RegionId), usize> = BTreeMap::new();
    for &(a, b) in &edge_keys {
        edge_index.insert((a, b), edges.len());
        edges.push(BorderEdge {
            a,
            b,
            is_barrier: false,
            has_bridge: false,
            bridge_center: None,
        });
    }

    for (k_idx, &(a, b)) in shuffled_keys.iter().enumerate() {
        if k_idx >= target_barriers {
            break;
        }
        let border = &edge_cells[&(a, b)];
        if border.len() < 6 {
            continue;
        }

        let is_river = rng.gen_bool(RIVER_PROBABILITY);
        let barrier_terrain = if is_river {
            Terrain::River
        } else {
            Terrain::Cliff
        };

        for &(bx, by) in border {
            if !is_near_any_center(bx, by, &center_cells, 2) {
                map.cell_mut(bx, by).terrain = barrier_terrain;
            }
        }

        let ei = edge_index[&(a, b)];
        edges[ei].is_barrier = true;

        // Pick midpoint cell closest to average border coordinate.
        let (sx, sy) = border
            .iter()
            .fold((0f32, 0f32), |(ax, ay), &(x, y)| (ax + x as f32, ay + y as f32));
        let avg_x = sx / border.len() as f32;
        let avg_y = sy / border.len() as f32;
        let midpoint = *border
            .iter()
            .min_by(|&&(x1, y1), &&(x2, y2)| {
                let d1 = dist_sq_f32(x1 as f32, y1 as f32, avg_x, avg_y);
                let d2 = dist_sq_f32(x2 as f32, y2 as f32, avg_x, avg_y);
                d1.partial_cmp(&d2).unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();

        edges[ei].bridge_center = Some(midpoint);

        // Give river borders a 5-cell-wide bridge right away.
        if is_river {
            carve_bridge_at(&mut map, midpoint, a, b, BRIDGE_WIDTH_CELLS);
            edges[ei].has_bridge = true;
        }
    }

    // Ensure 100% reachability by carving bridges/passes on disconnected barrier edges.
    for _ in 0..REGION_COUNT * 2 {
        let visited = compute_reachable_mask(&map);
        let all_ok = map
            .regions
            .iter()
            .all(|r| visited[map.idx(r.center_cell.0, r.center_cell.1)]);
        if all_ok {
            break;
        }

        let mut carved = false;
        for edge in &mut edges {
            if !edge.is_barrier {
                continue;
            }
            let a_c = map.regions[edge.a as usize].center_cell;
            let b_c = map.regions[edge.b as usize].center_cell;
            let a_ok = visited[map.idx(a_c.0, a_c.1)];
            let b_ok = visited[map.idx(b_c.0, b_c.1)];
            if a_ok != b_ok {
                let mid = edge.bridge_center.unwrap_or_else(|| {
                    let list = &edge_cells[&(edge.a, edge.b)];
                    list[list.len() / 2]
                });
                carve_bridge_at(&mut map, mid, edge.a, edge.b, BRIDGE_WIDTH_CELLS);
                edge.has_bridge = true;
                edge.bridge_center = Some(mid);
                carved = true;
                break;
            }
        }

        if !carved {
            // Ultimate safety fallback if a diagonal pinch occurs between unreachable regions.
            let unreached = map
                .regions
                .iter()
                .find(|r| !visited[map.idx(r.center_cell.0, r.center_cell.1)])
                .map(|r| r.center_cell);
            let reached = map
                .regions
                .iter()
                .find(|r| visited[map.idx(r.center_cell.0, r.center_cell.1)])
                .map(|r| r.center_cell);
            if let (Some(u), Some(r)) = (unreached, reached) {
                carve_corridor_between(&mut map, r, u);
            } else {
                break;
            }
        }
    }

    // 8. Build passable Region Graph adjacency strictly from passable border cell pairs.
    let mut adj = vec![Vec::<RegionId>::new(); REGION_COUNT];
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            let ca = map.cell(x, y);
            if !ca.is_passable() {
                continue;
            }
            for (dx, dy) in [(1i32, 0i32), (0, 1)] {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                let cb = map.cell(nx as usize, ny as usize);
                if cb.is_passable() && ca.region_id != cb.region_id {
                    adj[ca.region_id as usize].push(cb.region_id);
                    adj[cb.region_id as usize].push(ca.region_id);
                }
            }
        }
    }

    for (i, mut list) in adj.into_iter().enumerate() {
        list.sort_unstable();
        list.dedup();
        map.regions[i].neighbors = list;
    }

    map.edges = edges;

    // 9. Stamp seeded Forest and Hills blobs (keeping Stronghold centers clear),
    //    then build the passable Road network connecting Capitals, Mines, and Bridges.
    stamp_terrain_blobs(&mut map, &mut rng, &center_cells, Terrain::Forest, FOREST_BLOB_COUNT);
    stamp_terrain_blobs(&mut map, &mut rng, &center_cells, Terrain::Hills, HILLS_BLOB_COUNT);
    build_road_network(&mut map, &mut rng);

    // 10. Compute initial supply flags from each Capital and cache wall-adjacency mask.
    map.recompute_supply();
    map.recompute_wall_adj();

    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generated_maps_invariants_across_many_seeds() {
        for seed in 1..=12u64 {
            let map = generate_map(seed * 97 + 13);

            assert_eq!(map.regions.len(), REGION_COUNT, "seed {seed}: wrong region count");

            let capitals: Vec<_> = map
                .regions
                .iter()
                .filter(|r| r.kind == RegionKind::Capital)
                .collect();
            assert_eq!(capitals.len(), FACTION_COUNT, "seed {seed}: wrong capital count");

            let mut owners: Vec<u8> = capitals
                .iter()
                .map(|r| r.owner.expect("capital must have owner").0)
                .collect();
            owners.sort_unstable();
            assert_eq!(owners, vec![0, 1, 2, 3], "seed {seed}: capitals must belong to distinct factions");

            let mines = map
                .regions
                .iter()
                .filter(|r| r.kind == RegionKind::Mine)
                .count();
            assert_eq!(mines, MINE_COUNT, "seed {seed}: wrong mine count");

            for r in &map.regions {
                let c = map.cell(r.center_cell.0, r.center_cell.1);
                assert_eq!(c.region_id, r.id, "seed {seed}: center cell outside own region");
                assert!(c.is_passable(), "seed {seed}: center cell impassable");
                assert!(r.cell_count > 0, "seed {seed}: empty region {}", r.id);
                assert!(!r.neighbors.is_empty(), "seed {seed}: isolated region {}", r.id);

                // Adjacency must be symmetric.
                for &n_id in &r.neighbors {
                    assert!(
                        map.region(n_id).neighbors.contains(&r.id),
                        "seed {seed}: asymmetric neighbor {} <-> {}",
                        r.id,
                        n_id
                    );
                }
            }

            assert!(
                map.edges.iter().any(|e| e.is_barrier),
                "seed {seed}: expected barrier edges"
            );
            assert!(
                map.edges.iter().any(|e| e.has_bridge),
                "seed {seed}: expected bridge edges"
            );
            assert!(
                map.is_all_regions_reachable(),
                "seed {seed}: not all regions reachable via passable cells"
            );
        }
    }

    #[test]
    fn test_generation_is_deterministic() {
        let a = generate_map(1337);
        let b = generate_map(1337);
        let c = generate_map(2025);

        assert_eq!(a.cells, b.cells, "same seed must produce identical cell grids");
        assert_eq!(a.edges, b.edges, "same seed must produce identical edges");
        assert_eq!(
            a.road_segments, b.road_segments,
            "same seed must produce identical road segments"
        );
        assert_ne!(a.cells, c.cells, "different seeds should produce different maps");
    }

    #[test]
    fn test_generated_map_contains_all_prototype_terrain_and_overlays() {
        let map = generate_map(1337);
        let has_plains = map.cells.iter().any(|c| c.terrain == Terrain::Plains);
        let has_forest = map.cells.iter().any(|c| c.terrain == Terrain::Forest);
        let has_hills = map.cells.iter().any(|c| c.terrain == Terrain::Hills);
        let has_road = map
            .cells
            .iter()
            .any(|c| c.overlay == Some(TileOverlay::Road));
        let has_bridge = map
            .cells
            .iter()
            .any(|c| c.overlay == Some(TileOverlay::Bridge));

        assert!(has_plains, "expected Plains cells");
        assert!(has_forest, "expected Forest cells");
        assert!(has_hills, "expected Hills cells");
        assert!(has_road, "expected Road overlay cells");
        assert!(has_bridge, "expected Bridge overlay cells");
        assert!(
            map.cells
                .iter()
                .filter(|c| c.overlay == Some(TileOverlay::Road))
                .all(|c| map.region(c.region_id).kind == RegionKind::Capital),
            "starter roads should only be paved inside Capital regions"
        );
        assert!(
            map.road_segments.iter().any(|s| !s.built),
            "expected unbuilt road blueprint segments for player paving"
        );
        assert!(
            map.cells
                .iter()
                .filter(|c| c.overlay == Some(TileOverlay::Road))
                .all(|c| c.is_passable()),
            "road overlays should only sit on passable terrain"
        );
    }
}
