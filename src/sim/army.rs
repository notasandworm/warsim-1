use std::collections::VecDeque;

use coffeebean::toolkit::prelude::{EntityId, Vec2};

use crate::map::flow_field::FlowField;
use crate::map::grid::{FACTION_COUNT, FactionId, MapGrid, RegionId, RegionKind};
use crate::sim::ecs::{ArmyLink, CombatState, UnitKind, UnitPools};

pub const STARTING_GOLD: f32 = 120.0;
pub const STARTING_ARMIES: usize = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnitCounts(pub [u16; 3]);

impl UnitCounts {
    #[inline]
    pub fn get(&self, kind: UnitKind) -> u16 {
        self.0[kind.index()]
    }

    #[inline]
    pub fn get_mut(&mut self, kind: UnitKind) -> &mut u16 {
        &mut self.0[kind.index()]
    }

    #[inline]
    pub fn set(&mut self, kind: UnitKind, value: u16) {
        self.0[kind.index()] = value;
    }

    #[inline]
    pub fn total(&self) -> u16 {
        self.0[0] + self.0[1] + self.0[2]
    }
}

pub struct Army {
    pub id: usize,
    pub banner_region: RegionId,
    pub banner_world: Vec2,
    pub wanted: UnitCounts,
    pub current: UnitCounts,
    pub flow_dirty: bool,
    pub flow_field: FlowField,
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
    pub reserve: UnitCounts,
    pub train_cooldown: f32,
}

/// Initializes 4 nations anchored at their starting Capitals, each with 2 Armies.
pub fn init_nations(map: &MapGrid) -> Vec<NationState> {
    let mut nations = Vec::with_capacity(FACTION_COUNT);
    for f in 0..FACTION_COUNT {
        let faction = FactionId(f as u8);
        let cap_region = map
            .regions
            .iter()
            .find(|r| r.kind == RegionKind::Capital && r.owner == Some(faction))
            .map(|r| r.id)
            .unwrap_or(0);
        let cap_world = map.region(cap_region).center_world;

        let armies = (0..STARTING_ARMIES)
            .map(|id| Army {
                id,
                banner_region: cap_region,
                banner_world: cap_world,
                wanted: UnitCounts::default(),
                current: UnitCounts::default(),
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
            reserve: UnitCounts::default(),
            train_cooldown: 0.0,
        });
    }
    nations
}

/// Recomputes each nation's `pop_used`, `reserve`, and per-Army `current` counts from live ECS units.
pub fn recount_rosters(nations: &mut [NationState], pools: &UnitPools) {
    for nation in nations.iter_mut() {
        nation.pop_used = 0;
        nation.reserve = UnitCounts::default();
        for army in &mut nation.armies {
            army.current = UnitCounts::default();
        }
    }

    for (id, unit) in pools.units.iter() {
        let fi = unit.faction.index();
        if fi >= nations.len() {
            continue;
        }
        let nation = &mut nations[fi];
        nation.pop_used += 1;
        match pools.army_links.get(id).copied().unwrap_or(ArmyLink::Reserve) {
            ArmyLink::Reserve => {
                *nation.reserve.get_mut(unit.kind) += 1;
            }
            ArmyLink::Army(a_idx) => {
                if let Some(army) = nation.armies.get_mut(a_idx) {
                    *army.current.get_mut(unit.kind) += 1;
                } else {
                    *nation.reserve.get_mut(unit.kind) += 1;
                }
            }
        }
    }
}

/// Adjusts an Army's `wanted` count for `kind` by `delta_squads` squads.
/// When lowered below `current`, excess units auto-transfer to another Army with an open
/// deficit for the same unit type, or fall back to Capital `Reserve`.
pub fn adjust_wanted(
    nation: &mut NationState,
    army_idx: usize,
    kind: UnitKind,
    delta_squads: i32,
    pools: &mut UnitPools,
) {
    if army_idx >= nation.armies.len() || delta_squads == 0 {
        return;
    }

    recount_rosters(std::slice::from_mut(nation), pools);

    let delta_units = delta_squads * kind.squad_size() as i32;
    let current_wanted = nation.armies[army_idx].wanted.get(kind) as i32;
    let new_wanted = (current_wanted + delta_units).max(0) as u16;
    nation.armies[army_idx].wanted.set(kind, new_wanted);

    let current_count = nation.armies[army_idx].current.get(kind);
    if current_count <= new_wanted {
        return;
    }

    let excess = (current_count - new_wanted) as usize;
    let candidates: Vec<EntityId> = pools
        .units
        .iter()
        .filter_map(|(id, unit)| {
            if unit.faction == nation.faction
                && unit.kind == kind
                && pools.army_links.get(id) == Some(&ArmyLink::Army(army_idx))
            {
                Some(id)
            } else {
                None
            }
        })
        .take(excess)
        .collect();

    for id in candidates {
        // Prefer another Army with an open deficit for this unit type.
        let deficit_army = nation.armies.iter().position(|a| {
            a.id != army_idx && a.current.get(kind) < a.wanted.get(kind)
        });

        match deficit_army {
            Some(target_idx) => {
                pools.army_links.insert(id, ArmyLink::Army(target_idx));
                pools.combat_states.insert(id, CombatState::Marching);
                *nation.armies[army_idx].current.get_mut(kind) -= 1;
                *nation.armies[target_idx].current.get_mut(kind) += 1;
            }
            None => {
                pools.army_links.insert(id, ArmyLink::Reserve);
                pools.combat_states.insert(id, CombatState::Marching);
                *nation.armies[army_idx].current.get_mut(kind) -= 1;
                *nation.reserve.get_mut(kind) += 1;
            }
        }
    }
}

/// Immediately assigns all unassigned `Reserve` units of `nation` into `army_idx`,
/// raising `wanted` counts to match if needed.
pub fn assign_all_unassigned(nation: &mut NationState, army_idx: usize, pools: &mut UnitPools) {
    if army_idx >= nation.armies.len() {
        return;
    }

    let reserve_ids: Vec<(EntityId, UnitKind)> = pools
        .units
        .iter()
        .filter_map(|(id, unit)| {
            if unit.faction == nation.faction
                && pools.army_links.get(id) == Some(&ArmyLink::Reserve)
            {
                Some((id, unit.kind))
            } else {
                None
            }
        })
        .collect();

    for (id, _kind) in reserve_ids {
        pools.army_links.insert(id, ArmyLink::Army(army_idx));
        pools.combat_states.insert(id, CombatState::Marching);
    }

    recount_rosters(std::slice::from_mut(nation), pools);

    for kind in UnitKind::ALL {
        let cur = nation.armies[army_idx].current.get(kind);
        let want = nation.armies[army_idx].wanted.get(kind);
        if cur > want {
            nation.armies[army_idx].wanted.set(kind, cur);
        }
    }
}

/// Moves an Army's Banner to `target_region` and marks its flow field dirty.
pub fn move_banner(nation: &mut NationState, army_idx: usize, target_region: RegionId, map: &MapGrid) {
    if let Some(army) = nation.armies.get_mut(army_idx) {
        if army.banner_region != target_region {
            army.banner_region = target_region;
            army.banner_world = map.region(target_region).center_world;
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
        for &n in &map.region(curr).neighbors {
            if dist[n as usize] == u32::MAX {
                dist[n as usize] = d + 1;
                queue.push_back(n);
            }
        }
    }
    dist
}

/// Retreats an Army one hop along the Region Graph toward the nation's Capital.
/// Prefers owned regions with no enemy units, then owned regions, then any closer neighbor.
pub fn retreat_army(
    nation: &mut NationState,
    army_idx: usize,
    map: &MapGrid,
    pools: &mut UnitPools,
) -> Option<RegionId> {
    let current_region = nation.armies.get(army_idx)?.banner_region;
    if current_region == nation.capital_region {
        return None;
    }

    let dist_to_cap = graph_distances_from(map, nation.capital_region);
    let curr_dist = dist_to_cap[current_region as usize];

    let mut region_has_enemy = vec![false; map.regions.len()];
    for (id, unit) in pools.units.iter() {
        if unit.faction != nation.faction {
            if let Some(&pos) = pools.positions.get(id) {
                if let Some(rid) = map.region_at_world(pos) {
                    region_has_enemy[rid as usize] = true;
                }
            }
        }
    }

    let best_hop = map
        .region(current_region)
        .neighbors
        .iter()
        .copied()
        .filter(|&n| dist_to_cap[n as usize] < curr_dist)
        .max_by_key(|&n| {
            let owned = map.region(n).owner == Some(nation.faction);
            let safe = !region_has_enemy[n as usize];
            (owned && safe, owned)
        })?;

    move_banner(nation, army_idx, best_hop, map);

    for (id, unit) in pools.units.iter() {
        if unit.faction == nation.faction && pools.army_links.get(id) == Some(&ArmyLink::Army(army_idx))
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
    fn test_excess_unit_auto_transfer_and_reserve_fallback() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        // Army 0 wants 8 Swordsmen and has 8; Army 1 wants 4 Swordsmen and has 0.
        nations[0].armies[0].wanted.set(UnitKind::Swordsman, 8);
        nations[0].armies[1].wanted.set(UnitKind::Swordsman, 4);
        for _ in 0..8 {
            pools.spawn_unit(FactionId(0), UnitKind::Swordsman, vec2(50.0, 50.0), ArmyLink::Army(0));
        }

        // Lower Army 0 by 1 squad (4 units) -> should transfer all 4 to Army 1.
        adjust_wanted(&mut nations[0], 0, UnitKind::Swordsman, -1, &mut pools);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].armies[0].current.get(UnitKind::Swordsman), 4);
        assert_eq!(nations[0].armies[1].current.get(UnitKind::Swordsman), 4);
        assert_eq!(nations[0].reserve.get(UnitKind::Swordsman), 0);

        // Lower Army 0 by another squad (4 units) -> Army 1 is full, so they go to Reserve.
        adjust_wanted(&mut nations[0], 0, UnitKind::Swordsman, -1, &mut pools);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].armies[0].current.get(UnitKind::Swordsman), 0);
        assert_eq!(nations[0].armies[1].current.get(UnitKind::Swordsman), 4);
        assert_eq!(nations[0].reserve.get(UnitKind::Swordsman), 4);

        // Assign all unassigned pulls Reserve into Army 0 and raises its wanted count.
        assign_all_unassigned(&mut nations[0], 0, &mut pools);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].reserve.get(UnitKind::Swordsman), 0);
        assert_eq!(nations[0].armies[0].current.get(UnitKind::Swordsman), 4);
        assert_eq!(nations[0].armies[0].wanted.get(UnitKind::Swordsman), 4);
    }

    #[test]
    fn test_retreat_moves_banner_one_hop_toward_capital() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        let cap = nations[0].capital_region;
        let dists = graph_distances_from(&map, cap);
        let far_region = map
            .regions
            .iter()
            .find(|r| dists[r.id as usize] >= 2)
            .expect("map has a region at least 2 hops from capital")
            .id;

        move_banner(&mut nations[0], 0, far_region, &map);
        let unit_id = pools.spawn_unit(
            FactionId(0),
            UnitKind::Spearman,
            map.region(far_region).center_world,
            ArmyLink::Army(0),
        );

        let hop = retreat_army(&mut nations[0], 0, &map, &mut pools).expect("should retreat one hop");
        assert_eq!(dists[hop as usize], dists[far_region as usize] - 1);
        assert_eq!(nations[0].armies[0].banner_region, hop);
        assert_eq!(pools.combat_states.get(unit_id), Some(&CombatState::Retreating));

        // Already at Capital returns None.
        move_banner(&mut nations[0], 0, cap, &map);
        assert!(retreat_army(&mut nations[0], 0, &map, &mut pools).is_none());
    }
}
