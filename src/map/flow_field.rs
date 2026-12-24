use std::cmp::Reverse;
use std::collections::BinaryHeap;

use coffeebean::toolkit::prelude::{Vec2, vec2};

use crate::balance::{TERRAIN_EFFECT_SCALE, WALL_ADJACENT_PENALTY};
use crate::map::grid::{MapGrid, RegionId};
use crate::map::types_terrain::effective_props_with_scale;

/// Dijkstra flow field over the `MapGrid` cell grid pointing toward a region's center.
/// Uses per-cell weighted terrain `path_cost` plus a +20 penalty on cells adjacent to
/// impassable rivers/cliffs so units prefer roads and curve cleanly around bridge corners.
#[derive(Clone, Debug)]
pub struct FlowField {
    width: usize,
    height: usize,
    #[allow(dead_code)]
    pub target_region: RegionId,
    dirs: Vec<Vec2>,
    reachable: Vec<bool>,
}

impl FlowField {
    pub fn empty(width: usize, height: usize, target_region: RegionId) -> Self {
        let total = width * height;
        Self {
            width,
            height,
            target_region,
            dirs: vec![Vec2::ZERO; total],
            reachable: vec![false; total],
        }
    }

    #[allow(dead_code)]
    pub fn compute(map: &MapGrid, target_region: RegionId) -> Self {
        Self::compute_to_cell(map, map.region(target_region).center_cell, target_region)
    }

    pub fn compute_to_cell(map: &MapGrid, goal: (usize, usize), target_region: RegionId) -> Self {
        Self::compute_to_cell_with_scale(map, goal, target_region, TERRAIN_EFFECT_SCALE)
    }

    pub fn compute_to_cell_with_scale(
        map: &MapGrid,
        goal: (usize, usize),
        target_region: RegionId,
        terrain_scale: f32,
    ) -> Self {
        let width = map.width;
        let height = map.height;
        let total = width * height;
        let mut dist = vec![u32::MAX; total];
        let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::with_capacity(total / 8);

        let goal_idx = map.idx(goal.0, goal.1);
        if map.cell(goal.0, goal.1).is_passable() {
            dist[goal_idx] = 0;
            heap.push(Reverse((0u32, goal_idx)));
        }

        // Borrow cached wall-adjacency mask when populated; compute locally for synthetic test maps.
        let local_wall_adj;
        let wall_adj: &[bool] = if map.wall_adj.len() == total {
            &map.wall_adj
        } else {
            local_wall_adj = (0..total)
                .map(|idx| {
                    if !map.cells[idx].is_passable() {
                        return false;
                    }
                    let x = idx % width;
                    let y = idx / width;
                    [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)]
                        .iter()
                        .any(|&(dx, dy)| {
                            let nx = x as i32 + dx;
                            let ny = y as i32 + dy;
                            map.in_bounds(nx, ny)
                                && !map.cell(nx as usize, ny as usize).is_passable()
                        })
                })
                .collect::<Vec<bool>>();
            &local_wall_adj
        };

        while let Some(Reverse((cost, idx))) = heap.pop() {
            if cost > dist[idx] {
                continue;
            }
            let x = idx % width;
            let y = idx / width;

            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if !map.in_bounds(nx, ny) {
                    continue;
                }
                let nidx = map.idx(nx as usize, ny as usize);
                if !map.cells[nidx].is_passable() {
                    continue;
                }

                let cell = &map.cells[nidx];
                let step_cost = effective_props_with_scale(cell.terrain, cell.overlay, terrain_scale)
                    .path_cost
                    + if wall_adj[nidx] {
                        WALL_ADJACENT_PENALTY
                    } else {
                        0
                    };
                let next_cost = cost.saturating_add(step_cost);
                if next_cost < dist[nidx] {
                    dist[nidx] = next_cost;
                    heap.push(Reverse((next_cost, nidx)));
                }
            }
        }

        // Derive normalized flow direction vectors from 8-neighbor gradient descent.
        let mut dirs = vec![Vec2::ZERO; total];
        const DIRS_8: [(i32, i32); 8] = [
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ];

        for y in 0..height {
            for x in 0..width {
                let idx = map.idx(x, y);
                let my_dist = dist[idx];
                if my_dist == u32::MAX || my_dist == 0 {
                    continue;
                }

                let mut best_dist = my_dist;
                let mut best_dir = Vec2::ZERO;

                for &(dx, dy) in &DIRS_8 {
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
                    // Prevent diagonal corner cutting across rivers/cliffs.
                    if dx != 0 && dy != 0 {
                        let c1 = map.cell((x as i32 + dx) as usize, y).is_passable();
                        let c2 = map.cell(x, (y as i32 + dy) as usize).is_passable();
                        if !c1 || !c2 {
                            continue;
                        }
                    }

                    let nd = dist[nidx];
                    if nd < best_dist {
                        best_dist = nd;
                        best_dir = vec2(dx as f32, dy as f32).normalize();
                    }
                }

                dirs[idx] = best_dir;
            }
        }

        let reachable: Vec<bool> = dist.iter().map(|&d| d != u32::MAX).collect();

        Self {
            width,
            height,
            target_region,
            dirs,
            reachable,
        }
    }

    #[inline]
    pub fn is_reachable_world(&self, map: &MapGrid, pos: Vec2) -> bool {
        let Some((cx, cy)) = map.world_to_cell(pos) else {
            return false;
        };
        if cx >= self.width || cy >= self.height {
            return false;
        }
        self.reachable[cy * self.width + cx]
    }

    #[inline]
    pub fn sample_world(&self, map: &MapGrid, pos: Vec2) -> Vec2 {
        let Some((cx, cy)) = map.world_to_cell(pos) else {
            return Vec2::ZERO;
        };
        if cx >= self.width || cy >= self.height {
            return Vec2::ZERO;
        }
        self.dirs[cy * self.width + cx]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::map::grid::CELL_SIZE;

    #[test]
    fn test_flow_field_routes_across_bridge_with_wall_penalty() {
        let map = generate_map(1337);
        let start_region = map
            .regions
            .iter()
            .find(|r| r.owner == Some(crate::map::grid::FactionId(0)))
            .unwrap()
            .id;
        let goal_region = map
            .regions
            .iter()
            .find(|r| r.owner == Some(crate::map::grid::FactionId(1)))
            .unwrap()
            .id;

        let ff = FlowField::compute(&map, goal_region);
        let mut pos = map.region(start_region).center_world;
        let goal_pos = map.region(goal_region).center_world;

        let mut reached = false;
        for _ in 0..1600 {
            if pos.distance(goal_pos) <= CELL_SIZE * 1.5 {
                reached = true;
                break;
            }
            let dir = ff.sample_world(&map, pos);
            assert!(
                dir.length_squared() > 0.1,
                "flow field produced zero vector before reaching target at {:?}",
                pos
            );
            pos += dir * (CELL_SIZE * 0.45);
            let (cx, cy) = map
                .world_to_cell(pos)
                .expect("unit stayed inside map bounds");
            assert!(
                map.cell(cx, cy).is_passable(),
                "flow field steered unit into impassable terrain at ({cx}, {cy})"
            );
        }

        assert!(
            reached,
            "expected unit following flow field to reach goal region"
        );
    }

    #[test]
    fn test_flow_field_prefers_road_detour_over_forest() {
        use crate::map::types_terrain::{Terrain, TileOverlay};

        let mut map = MapGrid::new(12, 9);
        for y in 0..9 {
            for x in 0..12 {
                map.cell_mut(x, y).terrain = Terrain::Forest;
            }
        }
        // Carve a slightly longer Road detour along y=1 from x=1..=10.
        for x in 1..=10 {
            map.cell_mut(x, 1).terrain = Terrain::Plains;
            map.cell_mut(x, 1).overlay = Some(TileOverlay::Road);
        }
        for y in 1..=4 {
            map.cell_mut(1, y).terrain = Terrain::Plains;
            map.cell_mut(1, y).overlay = Some(TileOverlay::Road);
            map.cell_mut(10, y).terrain = Terrain::Plains;
            map.cell_mut(10, y).overlay = Some(TileOverlay::Road);
        }

        let ff = FlowField::compute_to_cell(&map, (10, 4), 0);
        let dir = ff.sample_world(&map, map.cell_to_world_center(1, 4));
        assert!(
            dir.y < -0.5,
            "expected unit at (1,4) to turn north onto the Road corridor, got {:?}",
            dir
        );
    }

    #[test]
    fn test_flow_field_prefers_land_detour_around_small_bay_over_water() {
        use crate::map::types_terrain::Terrain;

        let mut map = MapGrid::new(14, 9);
        // Fill a small bay at y=3..=6, x=4..=9 with ShallowWater (cost 26 vs Plains cost 10).
        for y in 3..=6 {
            for x in 4..=9 {
                map.cell_mut(x, y).terrain = Terrain::ShallowWater;
            }
        }
        // Start at (2, 4), goal at (11, 4). Going straight east across 6 water cells costs 156;
        // detouring slightly north along y=2 costs ~120, so the flow field should turn north.
        let ff = FlowField::compute_to_cell(&map, (11, 4), 0);
        let dir = ff.sample_world(&map, map.cell_to_world_center(2, 4));
        assert!(
            dir.y < -0.4,
            "expected unit to route around the small bay by land, got {:?}",
            dir
        );
    }

    #[test]
    fn test_flow_field_respects_terrain_scale_for_forest_detours() {
        use crate::map::types_terrain::Terrain;

        let mut map = MapGrid::new(15, 7);
        // Place a 9-cell Forest band (y=3..=5, x=3..=11 -> +36 cost at scale 1.0) right next
        // to an open Plains row at y=2 (2 vertical steps = +20 cost).
        for y in 3..=5 {
            for x in 3..=11 {
                map.cell_mut(x, y).terrain = Terrain::Forest;
            }
        }

        let ff_scaled = FlowField::compute_to_cell_with_scale(&map, (12, 3), 0, 1.0);
        let dir_scaled = ff_scaled.sample_world(&map, map.cell_to_world_center(2, 3));
        assert!(
            dir_scaled.y < -0.3,
            "at scale 1.0, expected detour onto cheaper Plains row y=2, got {:?}",
            dir_scaled
        );

        let ff_flat = FlowField::compute_to_cell_with_scale(&map, (12, 3), 0, 0.0);
        let dir_flat = ff_flat.sample_world(&map, map.cell_to_world_center(2, 3));
        assert!(
            dir_flat.x > 0.7 && dir_flat.y.abs() < 0.2,
            "at scale 0.0, expected straight path through neutral Forest, got {:?}",
            dir_flat
        );
    }
}
