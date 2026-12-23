use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque};

use coffeebean::toolkit::prelude::SimpleRng;

use crate::balance::{
    BARRIER_RATIO, CAPITAL_MAX_HP, FOREST_BLOB_COUNT, HILLS_BLOB_COUNT, NEUTRAL_STRONGHOLD_HP,
    RIVER_PROBABILITY, ROAD_EXTRA_EDGE_SHARE,
};
use crate::config::{MapSize, MatchSettings};
use crate::map::grid::{
    BRIDGE_WIDTH_CELLS, BorderEdge, ConnectionKind, FactionId, Landmass, LandmassId, MapArchetype,
    MapConfig, MapGrid, PortSite, Region, RegionConnection, RegionId, RegionKind, RoadSegment,
    Terrain, TileOverlay, WaterBody, WaterBodyId,
};

const LLOYD_PASSES: usize = 3;
const STRONGHOLD_CLEAR_PAD: i32 = 5;

const DIRS_4: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

#[inline]
fn dist_sq_f32(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = ax - bx;
    let dy = ay - by;
    dx * dx + dy * dy
}

#[inline]
fn hash_u64(x: i32, y: i32, seed: u64) -> u64 {
    let mut h = seed
        .wrapping_add((x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add((y as i64 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 31)
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Deterministic 2D value noise in [-1.0, 1.0].
fn value_noise_2d(x: f32, y: f32, seed: u64) -> f32 {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = smoothstep(x - x0 as f32);
    let fy = smoothstep(y - y0 as f32);

    let corner = |ix: i32, iy: i32| -> f32 {
        let v = (hash_u64(ix, iy, seed) >> 40) as f32 / ((1u64 << 24) as f32);
        v * 2.0 - 1.0
    };

    let n00 = corner(x0, y0);
    let n10 = corner(x0 + 1, y0);
    let n01 = corner(x0, y0 + 1);
    let n11 = corner(x0 + 1, y0 + 1);

    let nx0 = n00 + (n10 - n00) * fx;
    let nx1 = n01 + (n11 - n01) * fx;
    nx0 + (nx1 - nx0) * fy
}

/// Layered deterministic fractal noise in roughly [-1.0, 1.0].
fn fbm_2d(x: f32, y: f32, seed: u64) -> f32 {
    let n1 = value_noise_2d(x, y, seed);
    let n2 = value_noise_2d(x * 2.03 + 11.7, y * 2.03 - 5.3, seed.wrapping_add(101));
    let n3 = value_noise_2d(x * 4.11 - 3.9, y * 4.11 + 8.1, seed.wrapping_add(211));
    n1 * 0.58 + n2 * 0.28 + n3 * 0.14
}

fn is_near_any_center(x: usize, y: usize, centers: &[(usize, usize)], pad: i32) -> bool {
    let ix = x as i32;
    let iy = y as i32;
    centers
        .iter()
        .any(|&(cx, cy)| (ix - cx as i32).abs() <= pad && (iy - cy as i32).abs() <= pad)
}

#[cfg(test)]
fn is_adjacent_to_water(map: &MapGrid, x: usize, y: usize) -> bool {
    DIRS_4.iter().any(|&(dx, dy)| {
        let nx = x as i32 + dx;
        let ny = y as i32 + dy;
        map.in_bounds(nx, ny) && map.cell(nx as usize, ny as usize).region_id.is_none()
    })
}

/// Stage 1: Generate the boolean landmask (`true` = land, `false` = water).
fn generate_landmask(config: &MapConfig, seed: u64) -> Vec<bool> {
    let total = config.width * config.height;
    match config.archetype {
        MapArchetype::Classic => vec![true; total],
        MapArchetype::InlandSea => {
            let mut mask = vec![true; total];
            let w = config.width as f32;
            let h = config.height as f32;
            let sea_offset_x = value_noise_2d(seed as f32 * 0.13, 1.7, seed.wrapping_add(7)) * 0.06;
            let sea_offset_y =
                value_noise_2d(2.3, seed as f32 * 0.17, seed.wrapping_add(19)) * 0.06;

            for y in 0..config.height {
                let ny = (y as f32 / (h - 1.0)) * 2.0 - 1.0;
                for x in 0..config.width {
                    let nx = (x as f32 / (w - 1.0)) * 2.0 - 1.0;
                    let idx = y * config.width + x;

                    let noise = fbm_2d(x as f32 / 34.0, y as f32 / 34.0, seed);
                    let detail = fbm_2d(x as f32 / 14.0, y as f32 / 14.0, seed.wrapping_add(997));

                    // Outer ocean margin using a rounded-box metric so corners stay spacious.
                    let ax = nx.abs();
                    let ay = ny.abs();
                    let box_d = ax.max(ay);
                    let round_d = (ax * ax * 0.55 + ay * ay * 0.55).sqrt();
                    let outer_metric = box_d * 0.78 + round_d * 0.22;
                    let outer_threshold = 0.89 + noise * 0.07 + detail * 0.025;

                    // Keep a guaranteed thin outer ocean frame at the map border.
                    let is_border_ocean =
                        x < 3 || y < 3 || x + 3 >= config.width || y + 3 >= config.height;

                    // Central elliptical inland sea perturbed by noise.
                    let sx = (nx - sea_offset_x) / 0.37;
                    let sy = (ny - sea_offset_y) / 0.42;
                    let sea_metric = (sx * sx + sy * sy).sqrt();
                    let sea_threshold = 0.96 + noise * 0.22 + detail * 0.07;

                    if is_border_ocean
                        || outer_metric > outer_threshold
                        || sea_metric < sea_threshold
                    {
                        mask[idx] = false;
                    }
                }
            }
            mask
        }
        MapArchetype::TwinContinents => {
            let mut mask = vec![true; total];
            let w = config.width as f32;
            let h = config.height as f32;
            let phase = value_noise_2d(seed as f32 * 0.11, 3.1, seed.wrapping_add(31)) * 2.5;

            for y in 0..config.height {
                let ny = (y as f32 / (h - 1.0)) * 2.0 - 1.0;
                for x in 0..config.width {
                    let nx = (x as f32 / (w - 1.0)) * 2.0 - 1.0;
                    let idx = y * config.width + x;

                    let noise = fbm_2d(x as f32 / 36.0, y as f32 / 36.0, seed);
                    let detail = fbm_2d(x as f32 / 15.0, y as f32 / 15.0, seed.wrapping_add(997));

                    // Outer ocean margin using a rounded-box metric so corner Capitals stay roomy.
                    let ax = nx.abs();
                    let ay = ny.abs();
                    let box_d = ax.max(ay);
                    let round_d = (ax * ax * 0.55 + ay * ay * 0.55).sqrt();
                    let outer_metric = box_d * 0.82 + round_d * 0.18;
                    let outer_threshold = 0.91 + noise * 0.055 + detail * 0.02;

                    let is_border_ocean =
                        x < 3 || y < 3 || x + 3 >= config.width || y + 3 >= config.height;

                    // Winding north-south central sea channel separating West and East continents.
                    let channel_center_x = (ny * 2.4 + phase).sin() * 0.07 + noise * 0.08;
                    let channel_half_w = 0.13 + detail * 0.02;
                    let in_channel = (nx - channel_center_x).abs() < channel_half_w;

                    if is_border_ocean || outer_metric > outer_threshold || in_channel {
                        mask[idx] = false;
                    }
                }
            }
            mask
        }
    }
}

/// Stage 2: Label 4-connected landmasses and water bodies, sink tiny specks,
/// keep the expected continent count per archetype, and compute water depth.
fn label_components_and_depth(
    map: &mut MapGrid,
    landmask: &mut [bool],
    config: &MapConfig,
) -> Vec<Option<LandmassId>> {
    let w = map.width;
    let h = map.height;
    let total = w * h;

    // 2a. Find initial land components and sink specks smaller than min_island_cells.
    let mut comp = vec![u32::MAX; total];
    let mut comp_sizes: Vec<usize> = Vec::new();
    let mut queue = VecDeque::new();

    for y in 0..h {
        for x in 0..w {
            let start = y * w + x;
            if !landmask[start] || comp[start] != u32::MAX {
                continue;
            }
            let cid = comp_sizes.len() as u32;
            comp[start] = cid;
            queue.push_back((x, y));
            let mut count = 0usize;
            while let Some((cx, cy)) = queue.pop_front() {
                count += 1;
                for &(dx, dy) in &DIRS_4 {
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if !map.in_bounds(nx, ny) {
                        continue;
                    }
                    let nidx = ny as usize * w + nx as usize;
                    if landmask[nidx] && comp[nidx] == u32::MAX {
                        comp[nidx] = cid;
                        queue.push_back((nx as usize, ny as usize));
                    }
                }
            }
            comp_sizes.push(count);
        }
    }

    // Rank components largest-first so InlandSea keeps 1 and TwinContinents keeps 2.
    let mut ranked: Vec<(u32, usize)> = comp_sizes
        .iter()
        .enumerate()
        .map(|(i, &sz)| (i as u32, sz))
        .collect();
    ranked.sort_by_key(|a| Reverse(a.1));

    let keep_limit = match config.archetype {
        MapArchetype::InlandSea => 1,
        MapArchetype::TwinContinents => 2,
        MapArchetype::Classic => usize::MAX,
    };
    let kept: BTreeSet<u32> = ranked
        .iter()
        .filter(|&&(_, sz)| sz >= config.min_island_cells)
        .take(keep_limit)
        .map(|&(cid, _)| cid)
        .collect();

    for idx in 0..total {
        if !landmask[idx] {
            continue;
        }
        let cid = comp[idx];
        if !kept.contains(&cid) {
            landmask[idx] = false;
        }
    }

    // 2b. Re-label surviving landmasses cleanly from 0..N.
    let mut landmass_map = vec![None; total];
    let mut landmasses: Vec<Landmass> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let start = y * w + x;
            if !landmask[start] || landmass_map[start].is_some() {
                continue;
            }
            let lid = landmasses.len() as LandmassId;
            landmass_map[start] = Some(lid);
            queue.push_back((x, y));
            let mut count = 0usize;
            while let Some((cx, cy)) = queue.pop_front() {
                count += 1;
                for &(dx, dy) in &DIRS_4 {
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if !map.in_bounds(nx, ny) {
                        continue;
                    }
                    let nidx = ny as usize * w + nx as usize;
                    if landmask[nidx] && landmass_map[nidx].is_none() {
                        landmass_map[nidx] = Some(lid);
                        queue.push_back((nx as usize, ny as usize));
                    }
                }
            }
            landmasses.push(Landmass {
                id: lid,
                cell_count: count,
                region_ids: Vec::new(),
            });
        }
    }

    // 2c. Label 4-connected water bodies and track whether each touches the map edge.
    let mut water_body_ids = vec![None; total];
    let mut water_bodies: Vec<WaterBody> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let start = y * w + x;
            if landmask[start] || water_body_ids[start].is_some() {
                continue;
            }
            let wid = water_bodies.len() as WaterBodyId;
            water_body_ids[start] = Some(wid);
            queue.push_back((x, y));
            let mut count = 0usize;
            let mut touches_edge = false;
            while let Some((cx, cy)) = queue.pop_front() {
                count += 1;
                if cx == 0 || cy == 0 || cx + 1 == w || cy + 1 == h {
                    touches_edge = true;
                }
                for &(dx, dy) in &DIRS_4 {
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if !map.in_bounds(nx, ny) {
                        continue;
                    }
                    let nidx = ny as usize * w + nx as usize;
                    if !landmask[nidx] && water_body_ids[nidx].is_none() {
                        water_body_ids[nidx] = Some(wid);
                        queue.push_back((nx as usize, ny as usize));
                    }
                }
            }
            water_bodies.push(WaterBody {
                id: wid,
                cell_count: count,
                touches_map_edge: touches_edge,
            });
        }
    }

    // 2d. Multi-source BFS from all land cells outward into water to compute bathymetry depth.
    let mut depth_u32 = vec![u32::MAX; total];
    queue.clear();
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if landmask[idx] {
                depth_u32[idx] = 0;
                queue.push_back((x, y));
            }
        }
    }

    while let Some((cx, cy)) = queue.pop_front() {
        let cur_d = depth_u32[cy * w + cx];
        for &(dx, dy) in &DIRS_4 {
            let nx = cx as i32 + dx;
            let ny = cy as i32 + dy;
            if !map.in_bounds(nx, ny) {
                continue;
            }
            let nidx = ny as usize * w + nx as usize;
            if depth_u32[nidx] == u32::MAX {
                depth_u32[nidx] = cur_d + 1;
                queue.push_back((nx as usize, ny as usize));
            }
        }
    }

    let mut water_depth = vec![0u8; total];
    for idx in 0..total {
        if landmask[idx] {
            map.cells[idx].terrain = Terrain::Plains;
            map.cells[idx].overlay = None;
            map.cells[idx].road_blueprint = false;
            map.cells[idx].region_id = None;
            water_depth[idx] = 0;
        } else {
            let d = if depth_u32[idx] == u32::MAX {
                u8::MAX
            } else {
                depth_u32[idx].min(u8::MAX as u32) as u8
            };
            water_depth[idx] = d;
            map.cells[idx].terrain = if d <= 2 {
                Terrain::ShallowWater
            } else {
                Terrain::DeepWater
            };
            map.cells[idx].overlay = None;
            map.cells[idx].road_blueprint = false;
            map.cells[idx].region_id = None;
        }
    }

    map.water_body_ids = water_body_ids;
    map.water_depth = water_depth;
    map.water_bodies = water_bodies;
    map.landmasses = landmasses;

    landmass_map
}

/// Multi-source 4-neighbor BFS constrained to each site's `LandmassId`.
/// Guarantees every region forms a single 4-connected component that never jumps across water.
fn assign_geodesic_voronoi(
    map: &mut MapGrid,
    landmass_map: &[Option<LandmassId>],
    sites: &[(usize, usize)],
    site_landmasses: &[LandmassId],
) {
    let w = map.width;
    let total = w * map.height;
    let mut owner = vec![None::<RegionId>; total];
    let mut queue = VecDeque::with_capacity(total / 2);

    for (rid, &(sx, sy)) in sites.iter().enumerate() {
        let idx = sy * w + sx;
        if owner[idx].is_none() && landmass_map[idx] == Some(site_landmasses[rid]) {
            owner[idx] = Some(rid as RegionId);
            queue.push_back((sx, sy, rid as RegionId, site_landmasses[rid]));
        }
    }

    while let Some((x, y, rid, lid)) = queue.pop_front() {
        for &(dx, dy) in &DIRS_4 {
            let nx = x as i32 + dx;
            let ny = y as i32 + dy;
            if !map.in_bounds(nx, ny) {
                continue;
            }
            let (ux, uy) = (nx as usize, ny as usize);
            let nidx = uy * w + ux;
            if owner[nidx].is_none() && landmass_map[nidx] == Some(lid) {
                owner[nidx] = Some(rid);
                queue.push_back((ux, uy, rid, lid));
            }
        }
    }

    for idx in 0..total {
        map.cells[idx].region_id = owner[idx];
    }
}

/// Stage 3: Allocate Voronoi sites proportionally per landmass, run landmass-constrained
/// Lloyd relaxation, and perform final geodesic BFS region assignment.
fn allocate_sites_and_geodesic_voronoi(
    map: &mut MapGrid,
    landmass_map: &[Option<LandmassId>],
    config: &MapConfig,
    rng: &mut SimpleRng,
) {
    let total_land: usize = map.landmasses.iter().map(|lm| lm.cell_count).sum();
    if total_land == 0 || map.landmasses.is_empty() {
        return;
    }

    // Proportional allocation with minimum 1 site per surviving landmass.
    let mut quota = vec![1usize; map.landmasses.len()];
    let target = config.target_regions.max(map.landmasses.len());
    let mut remaining = target.saturating_sub(map.landmasses.len());
    if remaining > 0 {
        let mut fracs: Vec<(usize, f64)> = Vec::with_capacity(map.landmasses.len());
        let mut added = 0usize;
        for (i, lm) in map.landmasses.iter().enumerate() {
            let exact = (lm.cell_count as f64 / total_land as f64) * remaining as f64;
            let whole = exact.floor() as usize;
            quota[i] += whole;
            added += whole;
            fracs.push((i, exact - whole as f64));
        }
        remaining = remaining.saturating_sub(added);
        fracs.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        for &(i, _) in fracs.iter().take(remaining) {
            quota[i] += 1;
        }
    }

    // Collect land cells grouped by landmass for fast blue-noise seeding.
    let mut lm_cells: Vec<Vec<(usize, usize)>> = vec![Vec::new(); map.landmasses.len()];
    for y in 0..map.height {
        for x in 0..map.width {
            if let Some(lid) = landmass_map[map.idx(x, y)] {
                lm_cells[lid as usize].push((x, y));
            }
        }
    }

    let mut sites: Vec<(usize, usize)> = Vec::with_capacity(target);
    let mut site_landmasses: Vec<LandmassId> = Vec::with_capacity(target);

    for (lid_usize, cells) in lm_cells.iter().enumerate() {
        let count = quota[lid_usize].min(cells.len());
        if count == 0 {
            continue;
        }
        let lid = lid_usize as LandmassId;
        let mut chosen: Vec<(usize, usize)> = Vec::with_capacity(count);
        let first = cells[rng.gen_range(0, cells.len() as i32 - 1) as usize];
        chosen.push(first);

        for _ in 1..count {
            let mut best_cell = cells[0];
            let mut best_score = -1.0f32;
            let candidates = 90.min(cells.len());
            for _ in 0..candidates {
                let cand = cells[rng.gen_range(0, cells.len() as i32 - 1) as usize];
                let min_d2 = chosen
                    .iter()
                    .map(|&(ox, oy)| {
                        dist_sq_f32(cand.0 as f32, cand.1 as f32, ox as f32, oy as f32)
                    })
                    .fold(f32::INFINITY, f32::min);
                if min_d2 > best_score {
                    best_score = min_d2;
                    best_cell = cand;
                }
            }
            chosen.push(best_cell);
        }

        for c in chosen {
            sites.push(c);
            site_landmasses.push(lid);
        }
    }

    let region_count = sites.len();

    // Landmass-constrained Lloyd relaxation passes.
    for _ in 0..LLOYD_PASSES {
        assign_geodesic_voronoi(map, landmass_map, &sites, &site_landmasses);

        let mut sum_x = vec![0.0f64; region_count];
        let mut sum_y = vec![0.0f64; region_count];
        let mut counts = vec![0usize; region_count];
        for y in 0..map.height {
            for x in 0..map.width {
                if let Some(rid) = map.cell(x, y).region_id {
                    let i = rid as usize;
                    sum_x[i] += x as f64 + 0.5;
                    sum_y[i] += y as f64 + 0.5;
                    counts[i] += 1;
                }
            }
        }

        let mut best_site = sites.clone();
        let mut best_d2 = vec![f32::INFINITY; region_count];
        for y in 0..map.height {
            for x in 0..map.width {
                let idx = map.idx(x, y);
                let Some(rid) = map.cells[idx].region_id else {
                    continue;
                };
                let i = rid as usize;
                if counts[i] == 0 || landmass_map[idx] != Some(site_landmasses[i]) {
                    continue;
                }
                let cx = (sum_x[i] / counts[i] as f64) as f32;
                let cy = (sum_y[i] / counts[i] as f64) as f32;
                let d2 = dist_sq_f32(x as f32 + 0.5, y as f32 + 0.5, cx, cy);
                if d2 < best_d2[i] {
                    best_d2[i] = d2;
                    best_site[i] = (x, y);
                }
            }
        }
        sites = best_site;
    }

    // Final geodesic assignment.
    assign_geodesic_voronoi(map, landmass_map, &sites, &site_landmasses);

    let mut counts = vec![0usize; region_count];
    for c in &map.cells {
        if let Some(rid) = c.region_id {
            counts[rid as usize] += 1;
        }
    }

    map.regions = (0..region_count)
        .map(|i| {
            let center_cell = sites[i];
            let lid = site_landmasses[i];
            map.landmasses[lid as usize].region_ids.push(i as RegionId);
            Region {
                id: i as RegionId,
                center_cell,
                center_world: map.cell_to_world_center(center_cell.0, center_cell.1),
                kind: RegionKind::Standard,
                owner: None,
                supplied: false,
                fort: false,
                stronghold_hp: NEUTRAL_STRONGHOLD_HP,
                stronghold_max_hp: NEUTRAL_STRONGHOLD_HP,
                mine_ramp: 0.0,
                cell_count: counts[i],
                landmass_id: lid,
                is_coastal: false,
                coastal_water_bodies: Vec::new(),
                port: None,
                connections: Vec::new(),
            }
        })
        .collect();
}

/// Stage 4: Compute approximate pole of inaccessibility inside each region
/// using an inward BFS from water cells, map edges, and inter-region borders.
fn compute_inland_centers(map: &mut MapGrid) {
    let region_count = map.regions.len();
    let mut region_cells: Vec<Vec<(usize, usize)>> = vec![Vec::new(); region_count];
    let mut sum_x = vec![0.0f64; region_count];
    let mut sum_y = vec![0.0f64; region_count];

    for y in 0..map.height {
        for x in 0..map.width {
            if let Some(rid) = map.cell(x, y).region_id {
                let i = rid as usize;
                region_cells[i].push((x, y));
                sum_x[i] += x as f64 + 0.5;
                sum_y[i] += y as f64 + 0.5;
            }
        }
    }

    let w = map.width;
    let total = w * map.height;
    let mut inward_dist = vec![u32::MAX; total];
    let mut queue = VecDeque::new();

    for (rid_usize, cells) in region_cells.iter().enumerate() {
        if cells.is_empty() {
            continue;
        }
        let rid = rid_usize as RegionId;
        let cx = (sum_x[rid_usize] / cells.len() as f64) as f32;
        let cy = (sum_y[rid_usize] / cells.len() as f64) as f32;

        // Seed boundary cells strictly inside this region.
        queue.clear();
        for &(x, y) in cells {
            let on_boundary = DIRS_4.iter().any(|&(dx, dy)| {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    return true;
                }
                map.cell(nx as usize, ny as usize).region_id != Some(rid)
            });
            if on_boundary {
                let idx = y * w + x;
                inward_dist[idx] = 0;
                queue.push_back((x, y));
            }
        }

        while let Some((x, y)) = queue.pop_front() {
            let d = inward_dist[y * w + x];
            for &(dx, dy) in &DIRS_4 {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                let (ux, uy) = (nx as usize, ny as usize);
                let nidx = uy * w + ux;
                if map.cells[nidx].region_id == Some(rid) && inward_dist[nidx] == u32::MAX {
                    inward_dist[nidx] = d + 1;
                    queue.push_back((ux, uy));
                }
            }
        }

        // Choose the cell with highest inward distance; tie-break closer to centroid.
        let mut best_cell = cells[0];
        let mut best_depth = 0u32;
        let mut best_c_dist = f32::INFINITY;
        for &(x, y) in cells {
            let idx = y * w + x;
            let d = inward_dist[idx];
            let depth = if d == u32::MAX { 0 } else { d };
            let cd = dist_sq_f32(x as f32 + 0.5, y as f32 + 0.5, cx, cy);
            if depth > best_depth || (depth == best_depth && cd < best_c_dist) {
                best_depth = depth;
                best_c_dist = cd;
                best_cell = (x, y);
            }
            // Clear for cleanliness.
            inward_dist[idx] = u32::MAX;
        }

        let center_world = map.cell_to_world_center(best_cell.0, best_cell.1);
        let reg = &mut map.regions[rid_usize];
        reg.center_cell = best_cell;
        reg.center_world = center_world;
    }
}

type BorderEdgeMap = BTreeMap<(RegionId, RegionId), Vec<(usize, usize)>>;
type CollectedBorders = (BorderEdgeMap, Vec<(RegionId, RegionId)>, Vec<Vec<RegionId>>);

fn collect_border_edges(map: &MapGrid) -> CollectedBorders {
    let mut edge_cells: BTreeMap<(RegionId, RegionId), Vec<(usize, usize)>> = BTreeMap::new();
    for y in 0..map.height {
        for x in 0..map.width {
            let Some(a) = map.cell(x, y).region_id else {
                continue;
            };
            for (dx, dy) in [(1i32, 0i32), (0, 1)] {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                let Some(b) = map.cell(nx as usize, ny as usize).region_id else {
                    continue;
                };
                if a != b {
                    let key = if a < b { (a, b) } else { (b, a) };
                    let list = edge_cells.entry(key).or_default();
                    list.push((x, y));
                    list.push((nx as usize, ny as usize));
                }
            }
        }
    }

    for list in edge_cells.values_mut() {
        list.sort_unstable();
        list.dedup();
    }

    let edge_keys: Vec<(RegionId, RegionId)> = edge_cells.keys().copied().collect();
    let mut geom_neighbors = vec![Vec::<RegionId>::new(); map.regions.len()];
    for &(a, b) in &edge_keys {
        geom_neighbors[a as usize].push(b);
        geom_neighbors[b as usize].push(a);
    }

    (edge_cells, edge_keys, geom_neighbors)
}

/// Stage 5: Assign N balanced Capitals by spreading them across eligible landmasses
/// and maximizing separation, then spread Mines across the map.
fn assign_capitals_and_mines(
    map: &mut MapGrid,
    geom_neighbors: &[Vec<RegionId>],
    config: &MapConfig,
    rng: &mut SimpleRng,
) {
    let region_count = map.regions.len();
    let target_capitals = config.nation_count.min(region_count).max(1);

    let max_landmass_cells = map
        .landmasses
        .iter()
        .map(|lm| lm.cell_count)
        .max()
        .unwrap_or(1) as f32;
    let eligible_threshold = (max_landmass_cells * 0.25).floor() as usize;

    let mut eligible_lms: Vec<usize> = map
        .landmasses
        .iter()
        .enumerate()
        .filter(|(_, lm)| lm.cell_count >= eligible_threshold && !lm.region_ids.is_empty())
        .map(|(i, _)| i)
        .collect();
    if eligible_lms.is_empty() {
        eligible_lms = (0..map.landmasses.len())
            .filter(|&i| !map.landmasses[i].region_ids.is_empty())
            .collect();
    }

    // Split capitals proportionally across eligible landmasses (largest remainder,
    // each capped by its region count).
    let mut lm_quota = vec![0usize; map.landmasses.len()];
    let eligible_total_cells: usize = eligible_lms
        .iter()
        .map(|&i| map.landmasses[i].cell_count)
        .sum();
    if eligible_total_cells > 0 {
        let mut fracs: Vec<(usize, f64)> = Vec::with_capacity(eligible_lms.len());
        let mut assigned = 0usize;
        for &lm_idx in &eligible_lms {
            let lm = &map.landmasses[lm_idx];
            let exact =
                (lm.cell_count as f64 / eligible_total_cells as f64) * target_capitals as f64;
            let whole = (exact.floor() as usize).min(lm.region_ids.len());
            lm_quota[lm_idx] = whole;
            assigned += whole;
            fracs.push((lm_idx, exact - whole as f64));
        }
        let mut remaining = target_capitals.saturating_sub(assigned);
        fracs.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        while remaining > 0 {
            let mut progressed = false;
            for &(lm_idx, _) in &fracs {
                if remaining == 0 {
                    break;
                }
                if lm_quota[lm_idx] < map.landmasses[lm_idx].region_ids.len() {
                    lm_quota[lm_idx] += 1;
                    remaining -= 1;
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
    }

    // Precompute 2-hop land neighbor counts for every region.
    let two_hop_counts: Vec<usize> = (0..region_count)
        .map(|i| {
            let mut two_hop = BTreeSet::new();
            for &n1 in &geom_neighbors[i] {
                two_hop.insert(n1);
                for &n2 in &geom_neighbors[n1 as usize] {
                    if n2 as usize != i {
                        two_hop.insert(n2);
                    }
                }
            }
            two_hop.len()
        })
        .collect();

    let mut used = vec![false; region_count];
    let mut capital_ids: Vec<RegionId> = Vec::with_capacity(target_capitals);
    let mut chosen_set = vec![false; region_count];
    let mut adjacent_to_chosen = vec![false; region_count];

    let mx = map.width as f32 * 0.14;
    let my = map.height as f32 * 0.16;
    let first_lm = eligible_lms.iter().copied().find(|&i| lm_quota[i] > 0);

    // First capital: closest to top-left corner within the first eligible landmass with quota.
    if let Some(lm_idx) = first_lm {
        let mut best: Option<(usize, f32)> = None;
        for (i, region) in map.regions.iter().enumerate() {
            if region.landmass_id as usize != lm_idx {
                continue;
            }
            let d = dist_sq_f32(
                region.center_cell.0 as f32,
                region.center_cell.1 as f32,
                mx,
                my,
            );
            let lm_ratio = map.landmasses[lm_idx].cell_count as f32 / max_landmass_cells;
            let score = d - (two_hop_counts[i] as f32 * 65.0) - (lm_ratio * 200.0);
            let is_better = match best {
                None => true,
                Some((bi, bs)) => score < bs || (score == bs && i < bi),
            };
            if is_better {
                best = Some((i, score));
            }
        }

        if let Some((cap_id, _)) = best {
            used[cap_id] = true;
            chosen_set[cap_id] = true;
            for &n in &geom_neighbors[cap_id] {
                adjacent_to_chosen[n as usize] = true;
            }
            lm_quota[lm_idx] -= 1;
            capital_ids.push(cap_id as RegionId);
        }
    }

    // Subsequent capitals: maximize distance to chosen capitals, preferring edge proximity
    // and 2-hop fan-out, and avoiding geometric neighbors of existing capitals when possible.
    while capital_ids.len() < target_capitals {
        let pick_best = |skip_adjacent: bool| -> Option<usize> {
            let mut best: Option<(usize, f32)> = None;
            for (i, region) in map.regions.iter().enumerate() {
                if used[i] || lm_quota[region.landmass_id as usize] == 0 {
                    continue;
                }
                if skip_adjacent && adjacent_to_chosen[i] {
                    continue;
                }
                let rx = region.center_cell.0 as f32;
                let ry = region.center_cell.1 as f32;
                let min_dist = capital_ids
                    .iter()
                    .map(|&cid| {
                        let c = map.regions[cid as usize].center_cell;
                        dist_sq_f32(rx, ry, c.0 as f32, c.1 as f32).sqrt()
                    })
                    .fold(f32::INFINITY, f32::min);
                let dist_border = rx
                    .min(map.width as f32 - rx)
                    .min(ry)
                    .min(map.height as f32 - ry);
                let score = min_dist - 0.35 * dist_border + 2.0 * two_hop_counts[i] as f32;
                let is_better = match best {
                    None => true,
                    Some((bi, bs)) => score > bs || (score == bs && i < bi),
                };
                if is_better {
                    best = Some((i, score));
                }
            }
            best.map(|(i, _)| i)
        };

        let Some(cap_id) = pick_best(true).or_else(|| pick_best(false)) else {
            break;
        };
        let lm_idx = map.regions[cap_id].landmass_id as usize;
        used[cap_id] = true;
        chosen_set[cap_id] = true;
        for &n in &geom_neighbors[cap_id] {
            adjacent_to_chosen[n as usize] = true;
        }
        lm_quota[lm_idx] -= 1;
        capital_ids.push(cap_id as RegionId);
    }

    for (faction_idx, &cap_id) in capital_ids.iter().enumerate() {
        let reg = &mut map.regions[cap_id as usize];
        reg.kind = RegionKind::Capital;
        reg.owner = Some(FactionId(faction_idx as u8));
        reg.supplied = true;
        reg.stronghold_hp = CAPITAL_MAX_HP;
        reg.stronghold_max_hp = CAPITAL_MAX_HP;
    }
    map.nation_count = capital_ids.len();

    let mine_target = config
        .mine_count
        .min(region_count.saturating_sub(capital_ids.len()));
    let mut mines_placed = 0usize;
    let mut mine_positions: Vec<(f32, f32)> = Vec::with_capacity(mine_target);

    for &cap_id in &capital_ids {
        if mines_placed >= mine_target {
            break;
        }
        let cap_pos = map.regions[cap_id as usize].center_cell;
        let mut best = None;
        let mut best_dist = f32::INFINITY;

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

    while mines_placed < mine_target {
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
}

fn compute_reachable_mask_from(map: &MapGrid, start: (usize, usize)) -> Vec<bool> {
    let mut visited = vec![false; map.width * map.height];
    if !map.cell(start.0, start.1).is_passable() {
        return visited;
    }

    let mut queue = VecDeque::new();
    let start_idx = map.idx(start.0, start.1);
    visited[start_idx] = true;
    queue.push_back(start);

    while let Some((x, y)) = queue.pop_front() {
        for &(dx, dy) in &DIRS_4 {
            let nx = x as i32 + dx;
            let ny = y as i32 + dy;
            if !map.in_bounds(nx, ny) {
                continue;
            }
            let (ux, uy) = (nx as usize, ny as usize);
            let nidx = map.idx(ux, uy);
            if !visited[nidx]
                && map.cells[nidx].is_passable()
                && map.cells[nidx].region_id.is_some()
            {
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
                if (cell.region_id == Some(a) || cell.region_id == Some(b))
                    && matches!(cell.terrain, Terrain::River | Terrain::Cliff)
                {
                    cell.overlay = Some(TileOverlay::Bridge);
                }
            }
        }
    }
}

fn carve_corridor_between(map: &mut MapGrid, start: (usize, usize), end: (usize, usize)) {
    let steps = (start.0.abs_diff(end.0))
        .max(start.1.abs_diff(end.1))
        .max(1);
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
                if cell.region_id.is_some()
                    && matches!(cell.terrain, Terrain::River | Terrain::Cliff)
                {
                    cell.overlay = Some(TileOverlay::Bridge);
                }
            }
        }
    }
}

/// Stage 6: Carve Voronoi border River/Cliff barriers along land-to-land borders,
/// extending all the way to the shoreline (skipping only cells near Strongholds),
/// carve 5-cell bridges, and guarantee connectivity within every landmass.
fn carve_land_barriers_and_bridges(
    map: &mut MapGrid,
    edge_cells: &BTreeMap<(RegionId, RegionId), Vec<(usize, usize)>>,
    edge_keys: &[(RegionId, RegionId)],
    center_cells: &[(usize, usize)],
    rng: &mut SimpleRng,
) {
    let mut shuffled_keys = edge_keys.to_vec();
    rng.shuffle(&mut shuffled_keys);
    let target_barriers = ((shuffled_keys.len() as f32) * BARRIER_RATIO)
        .round()
        .max(1.0) as usize;

    let mut edges: Vec<BorderEdge> = Vec::with_capacity(edge_keys.len());
    let mut edge_index: BTreeMap<(RegionId, RegionId), usize> = BTreeMap::new();
    for &(a, b) in edge_keys {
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

        // Filter out cells near Stronghold footprints; barriers extend all the way to the shoreline.
        let eligible: Vec<(usize, usize)> = border
            .iter()
            .copied()
            .filter(|&(bx, by)| !is_near_any_center(bx, by, center_cells, 2))
            .collect();
        if eligible.len() < 4 {
            continue;
        }

        let is_river = rng.gen_bool(RIVER_PROBABILITY);
        let barrier_terrain = if is_river {
            Terrain::River
        } else {
            Terrain::Cliff
        };

        for &(bx, by) in &eligible {
            map.cell_mut(bx, by).terrain = barrier_terrain;
        }

        let ei = edge_index[&(a, b)];
        edges[ei].is_barrier = true;

        let (sx, sy) = eligible.iter().fold((0f32, 0f32), |(ax, ay), &(x, y)| {
            (ax + x as f32, ay + y as f32)
        });
        let avg_x = sx / eligible.len() as f32;
        let avg_y = sy / eligible.len() as f32;
        let midpoint = *eligible
            .iter()
            .min_by(|&&(x1, y1), &&(x2, y2)| {
                let d1 = dist_sq_f32(x1 as f32, y1 as f32, avg_x, avg_y);
                let d2 = dist_sq_f32(x2 as f32, y2 as f32, avg_x, avg_y);
                d1.partial_cmp(&d2).unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();

        edges[ei].bridge_center = Some(midpoint);

        if is_river {
            carve_bridge_at(map, midpoint, a, b, BRIDGE_WIDTH_CELLS);
            edges[ei].has_bridge = true;
        }
    }

    // Verify 100% reachability within each landmass.
    let landmass_region_lists: Vec<Vec<RegionId>> = map
        .landmasses
        .iter()
        .map(|lm| lm.region_ids.clone())
        .collect();
    for lm_regions in landmass_region_lists {
        if lm_regions.len() <= 1 {
            continue;
        }
        let start_center = map.regions[lm_regions[0] as usize].center_cell;
        for _ in 0..lm_regions.len() * 2 {
            let visited = compute_reachable_mask_from(map, start_center);
            let all_ok = lm_regions.iter().all(|&rid| {
                let c = map.regions[rid as usize].center_cell;
                visited[map.idx(c.0, c.1)]
            });
            if all_ok {
                break;
            }

            let mut carved = false;
            for edge in &mut edges {
                if !edge.is_barrier {
                    continue;
                }
                if !lm_regions.contains(&edge.a) || !lm_regions.contains(&edge.b) {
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
                    carve_bridge_at(map, mid, edge.a, edge.b, BRIDGE_WIDTH_CELLS);
                    edge.has_bridge = true;
                    edge.bridge_center = Some(mid);
                    carved = true;
                    break;
                }
            }

            if !carved {
                let unreached = lm_regions
                    .iter()
                    .find(|&&rid| {
                        let c = map.regions[rid as usize].center_cell;
                        !visited[map.idx(c.0, c.1)]
                    })
                    .map(|&rid| map.regions[rid as usize].center_cell);
                let reached = lm_regions
                    .iter()
                    .find(|&&rid| {
                        let c = map.regions[rid as usize].center_cell;
                        visited[map.idx(c.0, c.1)]
                    })
                    .map(|&rid| map.regions[rid as usize].center_cell);
                if let (Some(u), Some(r)) = (unreached, reached) {
                    carve_corridor_between(map, r, u);
                } else {
                    break;
                }
            }
        }
    }

    map.edges = edges;
}

/// Stage 7: Build typed `RegionConnection` edges (`Land` / `Bridge`) and coastal metadata.
fn build_typed_connections(map: &mut MapGrid) {
    let region_count = map.regions.len();
    let mut adj: Vec<Vec<RegionId>> = vec![Vec::new(); region_count];
    let mut coastal_sets: Vec<BTreeSet<WaterBodyId>> = vec![BTreeSet::new(); region_count];

    for y in 0..map.height {
        for x in 0..map.width {
            let ca = map.cell(x, y);
            let Some(a_rid) = ca.region_id else {
                continue;
            };

            // Track coastal adjacency to water bodies across all 4 directions.
            for &(dx, dy) in &DIRS_4 {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                let nidx = map.idx(nx as usize, ny as usize);
                if let Some(wid) = map.water_body_ids[nidx] {
                    coastal_sets[a_rid as usize].insert(wid);
                }
            }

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
                if cb.is_passable()
                    && let Some(b_rid) = cb.region_id
                    && a_rid != b_rid
                {
                    adj[a_rid as usize].push(b_rid);
                    adj[b_rid as usize].push(a_rid);
                }
            }
        }
    }

    let bridged_pairs: BTreeSet<(RegionId, RegionId)> = map
        .edges
        .iter()
        .filter(|e| e.has_bridge)
        .map(|e| if e.a < e.b { (e.a, e.b) } else { (e.b, e.a) })
        .collect();

    for (i, mut list) in adj.into_iter().enumerate() {
        list.sort_unstable();
        list.dedup();
        let rid = i as RegionId;
        map.regions[i].connections = list
            .into_iter()
            .map(|n| {
                let key = if rid < n { (rid, n) } else { (n, rid) };
                let kind = if bridged_pairs.contains(&key) {
                    ConnectionKind::Bridge
                } else {
                    ConnectionKind::Land
                };
                RegionConnection { neighbor: n, kind }
            })
            .collect();

        let coastal: Vec<WaterBodyId> = coastal_sets[i].iter().copied().collect();
        map.regions[i].is_coastal = !coastal.is_empty();
        map.regions[i].coastal_water_bodies = coastal;
    }
}

fn stamp_terrain_blobs(
    map: &mut MapGrid,
    rng: &mut SimpleRng,
    center_cells: &[(usize, usize)],
    terrain: Terrain,
    blob_count: usize,
) {
    let w = map.width;
    let h = map.height;
    for _ in 0..blob_count {
        let base_x = rng.gen_range_f32(10.0, (w - 10) as f32);
        let base_y = rng.gen_range_f32(10.0, (h - 10) as f32);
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
                    if cell.region_id.is_some()
                        && cell.terrain == Terrain::Plains
                        && cell.overlay.is_none()
                    {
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
            if !map.cells[nidx].is_passable() || map.cells[nidx].region_id.is_none() {
                continue;
            }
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
        let Some(rid) = map.cell(px, py).region_id else {
            continue;
        };
        let is_capital = map.regions[rid as usize].kind == RegionKind::Capital;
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

    // 1. Spanning tree over land neighbors per landmass.
    let mut visited = vec![false; map.regions.len()];
    let mut selected: BTreeSet<(RegionId, RegionId)> = BTreeSet::new();
    let mut queue = VecDeque::new();

    for start_rid in 0..map.regions.len() {
        if visited[start_rid] {
            continue;
        }
        visited[start_rid] = true;
        queue.push_back(start_rid as RegionId);
        while let Some(curr) = queue.pop_front() {
            let neighbors: Vec<RegionId> = map.land_neighbors(curr).collect();
            for n in neighbors {
                if !visited[n as usize] {
                    visited[n as usize] = true;
                    let edge = if curr < n { (curr, n) } else { (n, curr) };
                    selected.insert(edge);
                    queue.push_back(n);
                }
            }
        }
    }

    // 2. Collect candidate extra land edges (~25%), preferring bridges and Capital/Mine links.
    let mut candidates: Vec<(i32, (RegionId, RegionId))> = Vec::new();
    for r in &map.regions {
        for n in map.land_neighbors(r.id) {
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
    let extra_count = (candidates.len() as f32 * ROAD_EXTRA_EDGE_SHARE).round() as usize;
    for &(_, key) in candidates.iter().take(extra_count) {
        selected.insert(key);
    }

    // 3. Stamp 1-cell road blueprints along 8-neighbor A* land paths.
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

type PortCandidate = ((usize, usize), (usize, usize), f32);

/// Finds a passable land cell in `rid` that is 4-adjacent to water in `wid`,
/// preferring shoreline cells that are not 8-adjacent to River/Cliff barriers
/// (falling back to any non-barrier shoreline cell if needed), and closest to `target_cell`.
fn find_coastal_port_cell(
    map: &MapGrid,
    rid: RegionId,
    wid: WaterBodyId,
    target_cell: (usize, usize),
) -> Option<((usize, usize), (usize, usize))> {
    let mut best_clear: Option<PortCandidate> = None;
    let mut best_any: Option<PortCandidate> = None;

    for y in 0..map.height {
        for x in 0..map.width {
            let cell = map.cell(x, y);
            if cell.region_id != Some(rid)
                || matches!(cell.terrain, Terrain::River | Terrain::Cliff)
            {
                continue;
            }
            let mut near_barrier = false;
            'scan: for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if map.in_bounds(nx, ny)
                        && matches!(
                            map.cell(nx as usize, ny as usize).terrain,
                            Terrain::River | Terrain::Cliff
                        )
                    {
                        near_barrier = true;
                        break 'scan;
                    }
                }
            }
            for &(dx, dy) in &DIRS_4 {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                let (ux, uy) = (nx as usize, ny as usize);
                let nidx = map.idx(ux, uy);
                if map.cells[nidx].region_id.is_none() && map.water_body_ids[nidx] == Some(wid) {
                    let d2 = dist_sq_f32(
                        x as f32,
                        y as f32,
                        target_cell.0 as f32,
                        target_cell.1 as f32,
                    );
                    if !near_barrier && best_clear.is_none_or(|(_, _, bd)| d2 < bd) {
                        best_clear = Some(((x, y), (ux, uy), d2));
                    }
                    if best_any.is_none_or(|(_, _, bd)| d2 < bd) {
                        best_any = Some(((x, y), (ux, uy), d2));
                    }
                }
            }
        }
    }

    let (land_cell, water_cell, _) = best_clear.or(best_any)?;
    Some((land_cell, water_cell))
}

/// Stage 8: Assign a shoreline `PortSite` to every coastal region so players can turn any
/// owned coastal beachhead into a Port-to-Port supply hub.
fn assign_coastal_port_sites(map: &mut MapGrid) {
    if map.water_bodies.is_empty() {
        return;
    }

    for rid in 0..map.regions.len() {
        let (is_coastal, center_cell, wbs) = {
            let r = &map.regions[rid];
            (r.is_coastal, r.center_cell, r.coastal_water_bodies.clone())
        };
        if !is_coastal || wbs.is_empty() {
            continue;
        }
        // Prefer the largest bordering water body for each coastal region.
        let primary_wid = wbs
            .iter()
            .copied()
            .max_by_key(|&wid| {
                map.water_bodies
                    .iter()
                    .find(|wb| wb.id == wid)
                    .map_or(0, |wb| wb.cell_count)
            })
            .unwrap_or(wbs[0]);

        let Some((land_cell, _water_cell)) =
            find_coastal_port_cell(map, rid as RegionId, primary_wid, center_cell)
        else {
            continue;
        };
        let world = map.cell_to_world_center(land_cell.0, land_cell.1);
        map.regions[rid].port = Some(PortSite {
            cell: land_cell,
            world,
            water_body_id: primary_wid,
            built: false,
        });
    }
}

/// Generates a deterministic strategic map for the given `MatchSettings`.
pub fn generate_map_from(settings: &MatchSettings) -> MapGrid {
    let config = MapConfig::from_settings(settings);
    let mut rng = SimpleRng::new(settings.seed);
    let mut map = MapGrid::new(config.width, config.height);
    map.archetype = settings.archetype;
    map.map_size = settings.map_size;

    let mut landmask = generate_landmask(&config, settings.seed);
    let landmass_map = label_components_and_depth(&mut map, &mut landmask, &config);
    allocate_sites_and_geodesic_voronoi(&mut map, &landmass_map, &config, &mut rng);
    compute_inland_centers(&mut map);

    let (edge_cells, edge_keys, geom_neighbors) = collect_border_edges(&map);
    assign_capitals_and_mines(&mut map, &geom_neighbors, &config, &mut rng);

    let center_cells: Vec<(usize, usize)> = map.regions.iter().map(|r| r.center_cell).collect();
    carve_land_barriers_and_bridges(&mut map, &edge_cells, &edge_keys, &center_cells, &mut rng);
    build_typed_connections(&mut map);
    assign_coastal_port_sites(&mut map);

    stamp_terrain_blobs(
        &mut map,
        &mut rng,
        &center_cells,
        Terrain::Forest,
        FOREST_BLOB_COUNT,
    );
    stamp_terrain_blobs(
        &mut map,
        &mut rng,
        &center_cells,
        Terrain::Hills,
        HILLS_BLOB_COUNT,
    );
    build_road_network(&mut map, &mut rng);

    map.recompute_supply();
    map.recompute_wall_adj();

    map
}

/// Generates a deterministic strategic map for the given `seed` and `archetype`
/// using the Medium preset and 4 nations.
pub fn generate_map_with(seed: u64, archetype: MapArchetype) -> MapGrid {
    generate_map_from(&MatchSettings {
        map_size: MapSize::Medium,
        nation_count: 4,
        archetype,
        seed,
    })
}

/// Generates a deterministic map using the default archetype (`InlandSea`).
#[allow(dead_code)]
pub fn generate_map(seed: u64) -> MapGrid {
    generate_map_with(seed, MapArchetype::InlandSea)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::balance::MINE_RATIO;

    fn is_region_contiguous(map: &MapGrid, rid: RegionId) -> bool {
        let mut cells = Vec::new();
        for y in 0..map.height {
            for x in 0..map.width {
                if map.cell(x, y).region_id == Some(rid) {
                    cells.push((x, y));
                }
            }
        }
        if cells.is_empty() {
            return false;
        }
        let mut visited = vec![false; map.width * map.height];
        let mut queue = VecDeque::new();
        let start = cells[0];
        visited[map.idx(start.0, start.1)] = true;
        queue.push_back(start);
        let mut seen = 0usize;
        while let Some((x, y)) = queue.pop_front() {
            seen += 1;
            for &(dx, dy) in &DIRS_4 {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                let (ux, uy) = (nx as usize, ny as usize);
                let nidx = map.idx(ux, uy);
                if !visited[nidx] && map.cells[nidx].region_id == Some(rid) {
                    visited[nidx] = true;
                    queue.push_back((ux, uy));
                }
            }
        }
        seen == cells.len()
    }

    #[test]
    fn test_generated_maps_invariants_across_many_seeds() {
        for map_size in [MapSize::Small, MapSize::Medium, MapSize::Large] {
            let expected_regions = map_size.region_count();
            let expected_nations = map_size.ideal_nations();
            let expected_mines = (MINE_RATIO * expected_regions as f32).round() as usize;

            for archetype in [
                MapArchetype::Classic,
                MapArchetype::InlandSea,
                MapArchetype::TwinContinents,
            ] {
                for seed in 1..=3u64 {
                    let settings = MatchSettings {
                        map_size,
                        nation_count: expected_nations,
                        archetype,
                        seed: seed * 97 + 13,
                    };
                    let map = generate_map_from(&settings);

                    assert_eq!(
                        map.regions.len(),
                        expected_regions,
                        "{map_size:?} {archetype:?} seed {seed}: wrong region count"
                    );
                    assert_eq!(
                        map.nation_count, expected_nations,
                        "{map_size:?} {archetype:?} seed {seed}: wrong nation_count field"
                    );

                    let capitals: Vec<_> = map
                        .regions
                        .iter()
                        .filter(|r| r.kind == RegionKind::Capital)
                        .collect();
                    assert_eq!(
                        capitals.len(),
                        expected_nations,
                        "{map_size:?} {archetype:?} seed {seed}: wrong capital count"
                    );

                    let mut owners: Vec<u8> = capitals
                        .iter()
                        .map(|r| r.owner.expect("capital must have owner").0)
                        .collect();
                    owners.sort_unstable();
                    let expected_owners: Vec<u8> = (0..expected_nations as u8).collect();
                    assert_eq!(
                        owners, expected_owners,
                        "{map_size:?} {archetype:?} seed {seed}: capitals must belong to distinct factions"
                    );

                    // No two capitals are land neighbors.
                    for cap in &capitals {
                        for n in map.land_neighbors(cap.id) {
                            assert_ne!(
                                map.region(n).kind,
                                RegionKind::Capital,
                                "{map_size:?} {archetype:?} seed {seed}: capitals {} and {} are adjacent",
                                cap.id,
                                n
                            );
                        }
                    }

                    // Minimum capital spacing bound.
                    let land_cells: usize = map.landmasses.iter().map(|lm| lm.cell_count).sum();
                    let min_spacing = 0.35 * (land_cells as f32 / expected_nations as f32).sqrt();
                    for i in 0..capitals.len() {
                        for j in (i + 1)..capitals.len() {
                            let a = capitals[i].center_cell;
                            let b = capitals[j].center_cell;
                            let d =
                                dist_sq_f32(a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32).sqrt();
                            assert!(
                                d >= min_spacing,
                                "{map_size:?} {archetype:?} seed {seed}: capitals {} and {} too close ({d:.1} < {min_spacing:.1})",
                                capitals[i].id,
                                capitals[j].id
                            );
                        }
                    }

                    let mines = map
                        .regions
                        .iter()
                        .filter(|r| r.kind == RegionKind::Mine)
                        .count();
                    assert_eq!(
                        mines, expected_mines,
                        "{map_size:?} {archetype:?} seed {seed}: wrong mine count"
                    );

                    for r in &map.regions {
                        let c = map.cell(r.center_cell.0, r.center_cell.1);
                        assert_eq!(
                            c.region_id,
                            Some(r.id),
                            "{map_size:?} {archetype:?} seed {seed}: center cell outside own region"
                        );
                        assert!(
                            c.is_passable(),
                            "{map_size:?} {archetype:?} seed {seed}: center cell impassable"
                        );
                        assert!(
                            !is_adjacent_to_water(&map, r.center_cell.0, r.center_cell.1),
                            "{map_size:?} {archetype:?} seed {seed}: stronghold center of R{} adjacent to water",
                            r.id
                        );
                        assert!(
                            r.cell_count > 0,
                            "{map_size:?} {archetype:?} seed {seed}: empty region {}",
                            r.id
                        );
                        assert!(
                            is_region_contiguous(&map, r.id),
                            "{map_size:?} {archetype:?} seed {seed}: region {} is not 4-connected",
                            r.id
                        );

                        let neighbors: Vec<RegionId> = map.land_neighbors(r.id).collect();
                        assert!(
                            !neighbors.is_empty(),
                            "{map_size:?} {archetype:?} seed {seed}: isolated region {}",
                            r.id
                        );
                        for n_id in neighbors {
                            assert!(
                                map.land_neighbors(n_id).any(|x| x == r.id),
                                "{map_size:?} {archetype:?} seed {seed}: asymmetric neighbor {} <-> {}",
                                r.id,
                                n_id
                            );
                        }
                    }

                    assert!(
                        map.is_each_landmass_internally_reachable(),
                        "{map_size:?} {archetype:?} seed {seed}: landmass not internally reachable"
                    );
                    if archetype != MapArchetype::TwinContinents {
                        assert!(
                            map.is_all_regions_reachable(),
                            "{map_size:?} {archetype:?} seed {seed}: not all regions reachable via passable cells"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn test_twin_continents_ports_and_free_cross_water_reachability() {
        for seed in [1337u64, 42, 2025, 777] {
            let map = generate_map_with(seed, MapArchetype::TwinContinents);
            assert_eq!(
                map.landmasses.len(),
                2,
                "seed {seed}: expected 2 continents"
            );
            assert!(
                map.is_all_regions_reachable(),
                "seed {seed}: free amphibious water should allow reaching both continents without ports"
            );

            // Each continent should host 2 Capitals.
            let caps_lm0 = map
                .regions
                .iter()
                .filter(|r| r.kind == RegionKind::Capital && r.landmass_id == 0)
                .count();
            let caps_lm1 = map
                .regions
                .iter()
                .filter(|r| r.kind == RegionKind::Capital && r.landmass_id == 1)
                .count();
            assert_eq!(
                caps_lm0, 2,
                "seed {seed}: expected 2 capitals on continent 0"
            );
            assert_eq!(
                caps_lm1, 2,
                "seed {seed}: expected 2 capitals on continent 1"
            );

            let map7 = generate_map_from(&MatchSettings {
                map_size: MapSize::Medium,
                nation_count: 7,
                archetype: MapArchetype::TwinContinents,
                seed,
            });
            let c0 = map7
                .regions
                .iter()
                .filter(|r| r.kind == RegionKind::Capital && r.landmass_id == 0)
                .count();
            let c1 = map7
                .regions
                .iter()
                .filter(|r| r.kind == RegionKind::Capital && r.landmass_id == 1)
                .count();
            assert_eq!(c0 + c1, 7, "seed {seed}: expected 7 capitals total");
            assert!(
                c0.abs_diff(c1) <= 1,
                "seed {seed}: uneven continent split {c0} vs {c1}"
            );

            // Every coastal region should receive an unbuilt shoreline PortSite.
            for r in &map.regions {
                if r.is_coastal {
                    let port = r.port.expect("coastal region must have a PortSite");
                    assert!(!port.built);
                    assert_eq!(
                        map.cell(port.cell.0, port.cell.1).region_id,
                        Some(r.id),
                        "port cell must sit inside its own region"
                    );
                    assert!(
                        map.cell(port.cell.0, port.cell.1).is_passable(),
                        "port cell must be passable"
                    );
                } else {
                    assert!(r.port.is_none(), "inland region should not have a PortSite");
                }
            }
        }
    }

    #[test]
    fn test_inland_sea_partition_and_water_depth_invariants() {
        for seed in [1337u64, 42, 2025, 777] {
            let map = generate_map_with(seed, MapArchetype::InlandSea);
            let total = map.width * map.height;
            let mut water_cells = 0usize;

            for idx in 0..total {
                let c = &map.cells[idx];
                match c.terrain {
                    Terrain::ShallowWater => {
                        water_cells += 1;
                        assert_eq!(c.region_id, None, "seed {seed}: water cell has region_id");
                        assert!(
                            map.water_body_ids[idx].is_some(),
                            "seed {seed}: water cell missing water_body_id"
                        );
                        let d = map.water_depth[idx];
                        assert!((1..=2).contains(&d), "seed {seed}: shallow water depth {d}");
                    }
                    Terrain::DeepWater => {
                        water_cells += 1;
                        assert_eq!(c.region_id, None, "seed {seed}: water cell has region_id");
                        assert!(
                            map.water_body_ids[idx].is_some(),
                            "seed {seed}: water cell missing water_body_id"
                        );
                        let d = map.water_depth[idx];
                        assert!(d >= 3, "seed {seed}: deep water depth {d}");
                    }
                    _ => {
                        assert!(
                            c.region_id.is_some(),
                            "seed {seed}: land cell missing region_id"
                        );
                        assert_eq!(
                            map.water_body_ids[idx], None,
                            "seed {seed}: land cell has water_body_id"
                        );
                        assert_eq!(
                            map.water_depth[idx], 0,
                            "seed {seed}: land cell water_depth"
                        );
                    }
                }
            }

            let water_ratio = water_cells as f32 / total as f32;
            assert!(
                (0.20..=0.45).contains(&water_ratio),
                "seed {seed}: unexpected water ratio {water_ratio:.3}"
            );
            assert!(
                map.water_bodies.iter().any(|wb| wb.touches_map_edge),
                "seed {seed}: expected outer ocean touching map edge"
            );
            assert!(
                map.water_bodies.iter().any(|wb| !wb.touches_map_edge),
                "seed {seed}: expected enclosed inland sea water body"
            );
            assert_eq!(
                map.landmasses.len(),
                1,
                "seed {seed}: InlandSea should keep one connected landmass"
            );
        }
    }

    #[test]
    fn test_generation_is_deterministic_across_archetypes() {
        for archetype in [MapArchetype::Classic, MapArchetype::InlandSea] {
            let a = generate_map_with(1337, archetype);
            let b = generate_map_with(1337, archetype);
            let c = generate_map_with(2025, archetype);

            assert_eq!(
                a.cells, b.cells,
                "{archetype:?}: same seed must match cells"
            );
            assert_eq!(
                a.edges, b.edges,
                "{archetype:?}: same seed must match edges"
            );
            assert_eq!(
                a.water_bodies, b.water_bodies,
                "{archetype:?}: same seed must match water bodies"
            );
            assert_eq!(
                a.landmasses, b.landmasses,
                "{archetype:?}: same seed must match landmasses"
            );
            assert_eq!(
                a.road_segments, b.road_segments,
                "{archetype:?}: same seed must match road segments"
            );
            assert_ne!(
                a.cells, c.cells,
                "{archetype:?}: different seeds should differ"
            );
        }
    }

    #[test]
    fn test_large_generation_is_deterministic() {
        let settings = MatchSettings {
            map_size: MapSize::Large,
            nation_count: MapSize::Large.ideal_nations(),
            archetype: MapArchetype::InlandSea,
            seed: 1337,
        };
        let a = generate_map_from(&settings);
        let b = generate_map_from(&settings);
        assert_eq!(a.width, 566);
        assert_eq!(a.height, 318);
        assert_eq!(a.nation_count, 12);
        assert_eq!(a.cells, b.cells, "Large: same settings must match cells");
        assert_eq!(a.edges, b.edges, "Large: same settings must match edges");
        let a_caps: Vec<_> = a
            .regions
            .iter()
            .filter(|r| r.kind == RegionKind::Capital)
            .map(|r| (r.id, r.owner))
            .collect();
        let b_caps: Vec<_> = b
            .regions
            .iter()
            .filter(|r| r.kind == RegionKind::Capital)
            .map(|r| (r.id, r.owner))
            .collect();
        assert_eq!(a_caps, b_caps, "Large: same settings must match capitals");
    }

    #[test]
    fn test_generated_map_contains_all_prototype_terrain_and_overlays() {
        let map = generate_map(1337);
        let has_plains = map.cells.iter().any(|c| c.terrain == Terrain::Plains);
        let has_forest = map.cells.iter().any(|c| c.terrain == Terrain::Forest);
        let has_hills = map.cells.iter().any(|c| c.terrain == Terrain::Hills);
        let has_shallow = map.cells.iter().any(|c| c.terrain == Terrain::ShallowWater);
        let has_deep = map.cells.iter().any(|c| c.terrain == Terrain::DeepWater);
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
        assert!(has_shallow, "expected ShallowWater cells");
        assert!(has_deep, "expected DeepWater cells");
        assert!(has_road, "expected Road overlay cells");
        assert!(has_bridge, "expected Bridge overlay cells");
        assert!(
            map.cells
                .iter()
                .filter(|c| c.overlay == Some(TileOverlay::Road))
                .all(|c| {
                    c.region_id
                        .is_some_and(|rid| map.region(rid).kind == RegionKind::Capital)
                }),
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

    #[test]
    fn test_coastal_barriers_extend_to_shoreline() {
        use crate::map::flow_field::FlowField;
        use crate::map::grid::CELL_SIZE;

        // 1. Generated maps should place barrier terrain directly on shoreline-adjacent
        //    region-border cells instead of leaving a 1-cell dry gap.
        let mut saw_coastal_barrier_cell = false;
        for archetype in [MapArchetype::InlandSea, MapArchetype::TwinContinents] {
            let map = generate_map_with(1337, archetype);
            let barrier_pairs: BTreeSet<(RegionId, RegionId)> = map
                .edges
                .iter()
                .filter(|e| e.is_barrier)
                .map(|e| if e.a < e.b { (e.a, e.b) } else { (e.b, e.a) })
                .collect();

            for y in 0..map.height {
                for x in 0..map.width {
                    let c = map.cell(x, y);
                    let Some(rid) = c.region_id else {
                        continue;
                    };
                    if !is_adjacent_to_water(&map, x, y) {
                        continue;
                    }
                    let on_barrier_edge = DIRS_4.iter().any(|&(dx, dy)| {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if !map.in_bounds(nx, ny) {
                            return false;
                        }
                        if let Some(nrid) = map.cell(nx as usize, ny as usize).region_id
                            && nrid != rid
                        {
                            let key = if rid < nrid { (rid, nrid) } else { (nrid, rid) };
                            barrier_pairs.contains(&key)
                        } else {
                            false
                        }
                    });
                    if on_barrier_edge && matches!(c.terrain, Terrain::River | Terrain::Cliff) {
                        saw_coastal_barrier_cell = true;
                    }
                }
            }

            // Every coastal region must still retain a passable PortSite inside its bounds.
            for r in &map.regions {
                if r.is_coastal {
                    let port = r.port.expect("coastal region must keep a PortSite");
                    let pc = map.cell(port.cell.0, port.cell.1);
                    assert_eq!(pc.region_id, Some(r.id));
                    assert!(pc.is_passable());
                }
            }
        }
        assert!(
            saw_coastal_barrier_cell,
            "expected River/Cliff barrier cells directly adjacent to water on coastal barrier edges"
        );

        // 2. Synthetic coastal cliff reaching ShallowWater: a FlowField routing around the
        //    cliff tip must step into ShallowWater (no dry land sneak path).
        let mut map = MapGrid::new(12, 8);
        for y in 0..8 {
            for x in 0..12 {
                let idx = map.idx(x, y);
                if y >= 6 {
                    map.cells[idx].terrain = Terrain::ShallowWater;
                    map.cells[idx].region_id = None;
                    map.water_body_ids[idx] = Some(0);
                    map.water_depth[idx] = 1;
                } else {
                    map.cells[idx].terrain = Terrain::Plains;
                    map.cells[idx].region_id = Some(if x < 6 { 0 } else { 1 });
                }
            }
        }
        // Extend Cliff all the way down to y = 5 (touching ShallowWater at y = 6).
        for y in 0..=5 {
            map.cell_mut(6, y).terrain = Terrain::Cliff;
        }
        let ff = FlowField::compute_to_cell(&map, (9, 4), 1);
        let mut pos = coffeebean::toolkit::prelude::Vec2::new((3.5) * CELL_SIZE, (4.5) * CELL_SIZE);
        let mut entered_water = false;
        for _ in 0..240 {
            let cx = (pos.x / CELL_SIZE).floor() as usize;
            let cy = (pos.y / CELL_SIZE).floor() as usize;
            if map.cell(cx, cy).terrain == Terrain::ShallowWater {
                entered_water = true;
                break;
            }
            if (cx, cy) == (9, 4) {
                break;
            }
            let dir = ff.sample_world(&map, pos);
            if dir.length_squared() < 1e-4 {
                break;
            }
            pos += dir * (CELL_SIZE * 0.25);
        }
        assert!(
            entered_water,
            "pathing around a coastal cliff extending to water must step into ShallowWater"
        );
    }
}
