use std::collections::VecDeque;

use coffeebean::toolkit::prelude::{EntityId, Vec2};

use crate::map::flow_field::FlowField;
use crate::map::grid::{
    FactionId, MapGrid, PORT_BUILD_COST, ROAD_BUILD_COST, RegionId, RegionKind,
};
use crate::sim::ecs::{ArmyLink, CombatState, UnitPools};

pub use crate::balance::{
    MOVE_DISENGAGE_DURATION, RETREAT_HOPS, STARTING_ARMIES, STARTING_GOLD, STRONGHOLD_SNAP_RADIUS,
};
pub const SPLIT_PRESETS: [u8; 5] = [100, 75, 50, 25, 0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmyOrder {
    Region(RegionId),
    Intercept {
        target_faction: FactionId,
        target_army: usize,
    },
}

pub struct Army {
    pub id: usize,
    pub order: ArmyOrder,
    pub banner_region: RegionId,
    pub banner_world: Vec2,
    pub banner_cell: (usize, usize),
    pub current: u16,
    pub supplied: bool,
    pub disengage_timer: f32,
    pub flow_dirty: bool,
    pub flow_field: FlowField,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildOrder {
    Road(RegionId),
    Port(RegionId),
}

impl BuildOrder {
    pub const fn cost(self) -> f32 {
        match self {
            BuildOrder::Road(_) => ROAD_BUILD_COST,
            BuildOrder::Port(_) => PORT_BUILD_COST,
        }
    }

    pub const fn region_id(self) -> RegionId {
        match self {
            BuildOrder::Road(rid) | BuildOrder::Port(rid) => rid,
        }
    }
}

pub struct NationState {
    pub faction: FactionId,
    pub alive: bool,
    pub capital_region: RegionId,
    pub gold: f32,
    pub last_income_per_sec: f32,
    pub pop_cap: usize,
    pub pop_used: usize,
    pub armies: Vec<Army>,
    pub split_a1_pct: u8,
    pub reserve: u16,
    pub train_cooldown: f32,
    pub build_queue: VecDeque<BuildOrder>,
}

impl NationState {
    pub fn is_order_queued(&self, order: BuildOrder) -> bool {
        self.build_queue.contains(&order)
    }

    /// Toggles `order` in the unified FIFO build queue. Returns `true` if queued, `false` if cancelled.
    pub fn toggle_build_order(&mut self, order: BuildOrder) -> bool {
        if let Some(pos) = self.build_queue.iter().position(|&o| o == order) {
            self.build_queue.remove(pos);
            false
        } else {
            self.build_queue.push_back(order);
            true
        }
    }

    pub fn is_road_queued(&self, region_id: RegionId) -> bool {
        self.is_order_queued(BuildOrder::Road(region_id))
    }

    pub fn toggle_road_queue(&mut self, region_id: RegionId) -> bool {
        self.toggle_build_order(BuildOrder::Road(region_id))
    }

    pub fn is_port_queued(&self, region_id: RegionId) -> bool {
        self.is_order_queued(BuildOrder::Port(region_id))
    }

    pub fn toggle_port_queue(&mut self, region_id: RegionId) -> bool {
        self.toggle_build_order(BuildOrder::Port(region_id))
    }
}

/// Initializes `map.nation_count` nations anchored at their starting Capitals, each with 2 Armies.
pub fn init_nations(map: &MapGrid) -> Vec<NationState> {
    let mut nations = Vec::with_capacity(map.nation_count);
    for f in 0..map.nation_count {
        let faction = FactionId(f as u8);
        let cap_region = map
            .regions
            .iter()
            .find(|r| r.kind == RegionKind::Capital && r.owner == Some(faction))
            .map(|r| r.id)
            .unwrap_or(0);
        let cap_world = map.region(cap_region).center_world;
        let cap_cell = map.region(cap_region).center_cell;

        let armies = (0..STARTING_ARMIES)
            .map(|id| Army {
                id,
                order: ArmyOrder::Region(cap_region),
                banner_region: cap_region,
                banner_world: cap_world,
                banner_cell: cap_cell,
                current: 0,
                supplied: true,
                disengage_timer: 0.0,
                flow_dirty: true,
                flow_field: FlowField::empty(map.width, map.height, cap_region),
            })
            .collect();

        nations.push(NationState {
            faction,
            alive: true,
            capital_region: cap_region,
            gold: STARTING_GOLD,
            last_income_per_sec: 0.0,
            pop_cap: 80,
            pop_used: 0,
            armies,
            split_a1_pct: 100,
            reserve: 0,
            train_cooldown: 0.0,
            build_queue: VecDeque::new(),
        });
    }
    nations
}

/// Recomputes each nation's `pop_used`, `reserve`, and per-Army `current` counts from live ECS units.
pub fn recount_rosters(nations: &mut [NationState], pools: &UnitPools) {
    for nation in nations.iter_mut() {
        nation.pop_used = 0;
        nation.reserve = 0;
        for army in &mut nation.armies {
            army.current = 0;
        }
    }

    for (id, unit) in pools.units.iter() {
        let fi = unit.faction.index();
        if fi >= nations.len() {
            continue;
        }
        let nation = &mut nations[fi];
        nation.pop_used += 1;
        match pools
            .army_links
            .get(id)
            .copied()
            .unwrap_or(ArmyLink::Reserve)
        {
            ArmyLink::Reserve => {
                nation.reserve = nation.reserve.saturating_add(1);
            }
            ArmyLink::Army(a_idx) => {
                if let Some(army) = nation.armies.get_mut(a_idx) {
                    army.current = army.current.saturating_add(1);
                } else {
                    nation.reserve = nation.reserve.saturating_add(1);
                }
            }
        }
    }
}

/// Returns true if an Army at `banner_region` is supplied: either in an owned supplied
/// region, or in a neutral/enemy region adjacent to at least one owned supplied region.
pub fn is_army_supplied(map: &MapGrid, faction: FactionId, banner_region: RegionId) -> bool {
    let reg = map.region(banner_region);
    if reg.owner == Some(faction) {
        return reg.supplied;
    }
    map.supply_neighbors(banner_region).any(|n| {
        let nr = map.region(n);
        nr.owner == Some(faction) && nr.supplied
    })
}

/// Refreshes `army.supplied` for every Army belonging to an alive nation.
pub fn recompute_army_supply(map: &MapGrid, nations: &mut [NationState]) {
    for nation in nations.iter_mut() {
        if !nation.alive {
            continue;
        }
        let faction = nation.faction;
        for army in &mut nation.armies {
            army.supplied = is_army_supplied(map, faction, army.banner_region);
        }
    }
}

#[derive(Clone, Copy)]
struct ArmySnap {
    region: RegionId,
    world: Vec2,
    cell: (usize, usize),
    current: u16,
}

struct NationSnap {
    alive: bool,
    armies: [ArmySnap; STARTING_ARMIES],
}

/// Resolves all `ArmyOrder::Intercept` orders against the target enemy Banner's current region.
/// Falls back to holding the current region if the target nation is eliminated or the target Army
/// has no live units left.
pub fn resolve_intercept_orders(_map: &MapGrid, nations: &mut [NationState]) {
    let snapshots: Vec<NationSnap> = nations
        .iter()
        .map(|n| {
            let mut armies = [ArmySnap {
                region: 0,
                world: Vec2::ZERO,
                cell: (0, 0),
                current: 0,
            }; STARTING_ARMIES];
            for (i, a) in n.armies.iter().enumerate().take(STARTING_ARMIES) {
                armies[i] = ArmySnap {
                    region: a.banner_region,
                    world: a.banner_world,
                    cell: a.banner_cell,
                    current: a.current,
                };
            }
            NationSnap {
                alive: n.alive,
                armies,
            }
        })
        .collect();

    for nation in nations.iter_mut() {
        if !nation.alive {
            continue;
        }
        let my_faction = nation.faction;
        for army in &mut nation.armies {
            let ArmyOrder::Intercept {
                target_faction,
                target_army,
            } = army.order
            else {
                continue;
            };
            let tfi = target_faction.index();
            let valid = target_faction != my_faction
                && tfi < snapshots.len()
                && snapshots[tfi].alive
                && target_army < STARTING_ARMIES
                && snapshots[tfi].armies[target_army].current > 0;

            if !valid {
                army.order = ArmyOrder::Region(army.banner_region);
                continue;
            }

            let target = snapshots[tfi].armies[target_army];
            if army.banner_cell != target.cell || army.banner_region != target.region {
                army.banner_region = target.region;
                army.banner_world = target.world;
                army.banner_cell = target.cell;
                army.flow_dirty = true;
            }
        }
    }
}

/// Immediately reassigns excess live Soldiers between Army 1 and Army 2 to match `split_a1_pct`.
/// Never transfers Soldiers into a cut-off (`!supplied`) Army.
pub fn rebalance_armies(nation: &mut NationState, pools: &mut UnitPools) {
    if nation.armies.len() < 2 {
        return;
    }

    recount_rosters(std::slice::from_mut(nation), pools);

    let a0 = nation.armies[0].current;
    let a1 = nation.armies[1].current;
    let total = a0.saturating_add(a1);
    if total == 0 {
        return;
    }

    let target_a0 = ((total as f32) * (nation.split_a1_pct as f32 / 100.0)).round() as u16;
    let (src_idx, dst_idx, move_count) = if a0 > target_a0 {
        (0, 1, (a0 - target_a0) as usize)
    } else if a0 < target_a0 {
        (1, 0, (target_a0 - a0) as usize)
    } else {
        return;
    };

    if !nation.armies[dst_idx].supplied {
        return;
    }

    let candidates: Vec<EntityId> = pools
        .units
        .iter()
        .filter_map(|(id, unit)| {
            if unit.faction == nation.faction
                && pools.army_links.get(id) == Some(&ArmyLink::Army(src_idx))
            {
                Some(id)
            } else {
                None
            }
        })
        .take(move_count)
        .collect();

    for id in candidates {
        pools.army_links.insert(id, ArmyLink::Army(dst_idx));
        pools.combat_states.insert(id, CombatState::Marching);
        nation.armies[src_idx].current = nation.armies[src_idx].current.saturating_sub(1);
        nation.armies[dst_idx].current = nation.armies[dst_idx].current.saturating_add(1);
    }
}

/// Sets the Force Split percentage for Army 1 (0..=100) and immediately rebalances live units.
pub fn set_force_split(nation: &mut NationState, a1_pct: u8, pools: &mut UnitPools) {
    nation.split_a1_pct = a1_pct.min(100);
    rebalance_armies(nation, pools);
}

/// Switches a 100/0 or 0/100 Force Split to 50/50 when the idle second Army is first deployed
/// out of the Capital.
pub fn auto_split_on_deploy(
    nation: &mut NationState,
    army_idx: usize,
    was_at_capital: bool,
    target_region: RegionId,
    pools: &mut UnitPools,
) {
    if !was_at_capital || target_region == nation.capital_region {
        return;
    }
    if (army_idx == 1 && nation.split_a1_pct == 100) || (army_idx == 0 && nation.split_a1_pct == 0)
    {
        set_force_split(nation, 50, pools);
    }
}

/// Steps the Force Split ratio across `SPLIT_PRESETS` (`100, 75, 50, 25, 0`).
/// When `toward_a1` is true, Army 1's share increases; otherwise Army 2's share increases.
pub fn shift_force_split(nation: &mut NationState, toward_a1: bool, pools: &mut UnitPools) {
    let cur_idx = SPLIT_PRESETS
        .iter()
        .enumerate()
        .min_by_key(|(_, p)| (**p as i16 - nation.split_a1_pct as i16).abs())
        .map(|(i, _)| i)
        .unwrap_or(2);
    let next_idx = if toward_a1 {
        cur_idx.saturating_sub(1)
    } else {
        (cur_idx + 1).min(SPLIT_PRESETS.len() - 1)
    };
    set_force_split(nation, SPLIT_PRESETS[next_idx], pools);
}

/// Moves an Army's Banner to `target_region`, sets a `Region` order, and marks its flow field dirty.
pub fn move_banner(
    nation: &mut NationState,
    army_idx: usize,
    target_region: RegionId,
    map: &MapGrid,
) {
    if let Some(army) = nation.armies.get_mut(army_idx) {
        let target_cell = map.region(target_region).center_cell;
        army.order = ArmyOrder::Region(target_region);
        if army.banner_region != target_region || army.banner_cell != target_cell {
            army.banner_region = target_region;
            army.banner_world = map.region(target_region).center_world;
            army.banner_cell = target_cell;
            army.flow_dirty = true;
        }
    }
}

/// Moves an Army's Banner to any walkable world point (snapping to a Stronghold/Mine/Capital
/// center within `STRONGHOLD_SNAP_RADIUS`, or the nearest passable cell if clicking impassable
/// terrain), resets its engaging/fighting units to `Marching`, and sets a disengage grace timer.
pub fn move_banner_to_world(
    nation: &mut NationState,
    army_idx: usize,
    world_pos: Vec2,
    map: &MapGrid,
    pools: &mut UnitPools,
) -> Option<RegionId> {
    if army_idx >= nation.armies.len() {
        return None;
    }

    let snap_reg = map
        .regions
        .iter()
        .filter_map(|r| {
            let d = r.center_world.distance(world_pos);
            if d <= STRONGHOLD_SNAP_RADIUS {
                Some((r, d))
            } else {
                None
            }
        })
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(r, _)| r);

    let (target_region, target_world, target_cell) = if let Some(reg) = snap_reg {
        (reg.id, reg.center_world, reg.center_cell)
    } else {
        let cell = map.nearest_banner_cell(world_pos)?;
        let rid = map.cell(cell.0, cell.1).region_id?;
        let world = if map.world_to_cell(world_pos) == Some(cell) {
            world_pos
        } else {
            map.cell_to_world_center(cell.0, cell.1)
        };
        (rid, world, cell)
    };

    let army = &mut nation.armies[army_idx];
    army.order = ArmyOrder::Region(target_region);
    army.banner_region = target_region;
    army.banner_world = target_world;
    army.banner_cell = target_cell;
    army.flow_dirty = true;
    army.disengage_timer = MOVE_DISENGAGE_DURATION;

    for (id, unit) in pools.units.iter() {
        if unit.faction == nation.faction
            && pools.army_links.get(id) == Some(&ArmyLink::Army(army_idx))
            && matches!(
                pools.combat_states.get(id),
                Some(CombatState::Engaging(_) | CombatState::Fighting(_))
            )
        {
            pools.combat_states.insert(id, CombatState::Marching);
        }
    }

    Some(target_region)
}

/// Orders an Army to dynamically intercept an enemy Army Banner.
pub fn order_intercept(
    nation: &mut NationState,
    army_idx: usize,
    target_faction: FactionId,
    target_army: usize,
    target_region: RegionId,
    map: &MapGrid,
) {
    if let Some(army) = nation.armies.get_mut(army_idx) {
        let target_cell = map.region(target_region).center_cell;
        army.order = ArmyOrder::Intercept {
            target_faction,
            target_army,
        };
        army.disengage_timer = 0.0;
        if army.banner_region != target_region || army.banner_cell != target_cell {
            army.banner_region = target_region;
            army.banner_world = map.region(target_region).center_world;
            army.banner_cell = target_cell;
            army.flow_dirty = true;
        }
    }
}

fn graph_distances_from(map: &MapGrid, start: RegionId) -> Vec<u32> {
    let mut dist = vec![u32::MAX; map.regions.len()];
    let mut queue = VecDeque::new();
    dist[start as usize] = 0;
    queue.push_back(start);

    while let Some(curr) = queue.pop_front() {
        let d = dist[curr as usize];
        for n in map.navigable_neighbors(curr) {
            if dist[n as usize] == u32::MAX {
                dist[n as usize] = d + 1;
                queue.push_back(n);
            }
        }
    }
    dist
}

/// Retreats an Army up to `RETREAT_HOPS` hops along the Region Graph toward the nation's Capital.
/// Each hop stops immediately upon reaching the Capital.
/// Cancels any active Intercept order and sets its units to `Retreating`.
pub fn retreat_army(
    nation: &mut NationState,
    army_idx: usize,
    map: &MapGrid,
    pools: &mut UnitPools,
) -> Option<RegionId> {
    let start_region = nation.armies.get(army_idx)?.banner_region;
    if start_region == nation.capital_region {
        return None;
    }

    let dist_to_cap = graph_distances_from(map, nation.capital_region);

    let mut region_has_enemy = vec![false; map.regions.len()];
    for (id, unit) in pools.units.iter() {
        if unit.faction != nation.faction
            && let Some(&pos) = pools.positions.get(id)
            && let Some(rid) = map.region_at_world(pos)
        {
            region_has_enemy[rid as usize] = true;
        }
    }

    let mut current_region = start_region;
    let mut target_hop = None;
    for _ in 0..RETREAT_HOPS.max(1) {
        if current_region == nation.capital_region {
            break;
        }
        let curr_dist = dist_to_cap[current_region as usize];
        let Some(next_hop) = map
            .navigable_neighbors(current_region)
            .filter(|&n| dist_to_cap[n as usize] < curr_dist)
            .max_by_key(|&n| {
                let owned = map.region(n).owner == Some(nation.faction);
                let safe = !region_has_enemy[n as usize];
                (owned && safe, owned)
            })
        else {
            break;
        };
        current_region = next_hop;
        target_hop = Some(next_hop);
    }

    let best_hop = target_hop?;
    move_banner(nation, army_idx, best_hop, map);

    for (id, unit) in pools.units.iter() {
        if unit.faction == nation.faction
            && pools.army_links.get(id) == Some(&ArmyLink::Army(army_idx))
        {
            pools.combat_states.insert(id, CombatState::Retreating);
        }
    }

    Some(best_hop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use coffeebean::toolkit::prelude::vec2;

    #[test]
    fn test_force_split_rebalances_live_units_and_respects_supply_cutoff() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        for _ in 0..8 {
            pools.spawn_unit(FactionId(0), vec2(50.0, 50.0), ArmyLink::Army(0));
        }
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].armies[0].current, 8);
        assert_eq!(nations[0].armies[1].current, 0);

        // Shift from default 50 -> 75 -> 100 and check rebalance.
        set_force_split(&mut nations[0], 50, &mut pools);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].armies[0].current, 4);
        assert_eq!(nations[0].armies[1].current, 4);

        shift_force_split(&mut nations[0], true, &mut pools);
        assert_eq!(nations[0].split_a1_pct, 75);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].armies[0].current, 6);
        assert_eq!(nations[0].armies[1].current, 2);

        // Cut off Army 1: shifting toward Army 2 must NOT transfer units into it.
        nations[0].armies[1].supplied = false;
        set_force_split(&mut nations[0], 0, &mut pools);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].armies[0].current, 6);
        assert_eq!(nations[0].armies[1].current, 2);
    }

    #[test]
    fn test_intercept_follows_enemy_banner_and_falls_back_when_wiped() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        let enemy_start = nations[1].capital_region;
        let enemy_next = map
            .navigable_neighbors(enemy_start)
            .next()
            .expect("enemy capital has neighbor");
        let enemy_unit = pools.spawn_unit(
            FactionId(1),
            map.region(enemy_start).center_world,
            ArmyLink::Army(0),
        );
        recount_rosters(&mut nations, &pools);

        order_intercept(&mut nations[0], 0, FactionId(1), 0, enemy_start, &map);
        assert_eq!(nations[0].armies[0].banner_region, enemy_start);

        // Enemy Banner moves -> Intercept follows and marks flow_dirty.
        nations[0].armies[0].flow_dirty = false;
        move_banner(&mut nations[1], 0, enemy_next, &map);
        resolve_intercept_orders(&map, &mut nations);
        assert_eq!(nations[0].armies[0].banner_region, enemy_next);
        assert!(nations[0].armies[0].flow_dirty);

        // Enemy Army wiped -> Intercept falls back to holding current region.
        pools.queue_despawn(enemy_unit);
        pools.flush_despawns();
        recount_rosters(&mut nations, &pools);
        resolve_intercept_orders(&map, &mut nations);
        assert_eq!(nations[0].armies[0].order, ArmyOrder::Region(enemy_next));
    }

    #[test]
    fn test_retreat_moves_banner_toward_capital() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        let cap = nations[0].capital_region;
        let dists = graph_distances_from(&map, cap);
        let far_region = map
            .regions
            .iter()
            .find(|r| dists[r.id as usize] >= RETREAT_HOPS as u32)
            .expect("map has a region at least RETREAT_HOPS from capital")
            .id;

        order_intercept(&mut nations[0], 0, FactionId(1), 0, far_region, &map);
        let unit_id = pools.spawn_unit(
            FactionId(0),
            map.region(far_region).center_world,
            ArmyLink::Army(0),
        );

        let hop =
            retreat_army(&mut nations[0], 0, &map, &mut pools).expect("should retreat toward cap");
        assert_eq!(
            dists[hop as usize],
            dists[far_region as usize].saturating_sub(RETREAT_HOPS as u32)
        );
        assert_eq!(nations[0].armies[0].banner_region, hop);
        assert_eq!(nations[0].armies[0].order, ArmyOrder::Region(hop));
        assert_eq!(
            pools.combat_states.get(unit_id),
            Some(&CombatState::Retreating)
        );

        // One hop away stops cleanly at the Capital.
        let one_hop_region = map
            .regions
            .iter()
            .find(|r| dists[r.id as usize] == 1)
            .expect("map has a region 1 hop from capital")
            .id;
        move_banner(&mut nations[0], 0, one_hop_region, &map);
        assert_eq!(
            retreat_army(&mut nations[0], 0, &map, &mut pools),
            Some(cap)
        );

        // Already at Capital returns None.
        move_banner(&mut nations[0], 0, cap, &map);
        assert!(retreat_army(&mut nations[0], 0, &map, &mut pools).is_none());
    }
}
