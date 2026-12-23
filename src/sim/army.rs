use std::collections::VecDeque;

use coffeebean::toolkit::prelude::{EntityId, Vec2};

use crate::config::MAX_FACTIONS;
use crate::map::flow_field::FlowField;
use crate::map::grid::{
    FactionId, MapGrid, PORT_BUILD_COST, ROAD_BUILD_COST, RegionId, RegionKind,
};
use crate::sim::ecs::{ArmyLink, CombatState, SOLDIER_COST, UnitPools};

pub use crate::balance::{
    BUILD_ACTIVE_TRAIN_SPEED_MULT, CONTESTED_REINFORCE_SPEED_MULT, FORT_BUILD_COST,
    FORT_BUILD_TIME_SEC, MOVE_DISENGAGE_DURATION, POP_CAP_BASE, POP_CAP_PER_REGION,
    PORT_BUILD_TIME_SEC, REINFORCE_TIER1_MULT, REINFORCE_TIER2_MULT, REINFORCE_TIER3_MULT,
    ROAD_BUILD_TIME_SEC, SPLIT_PRESETS, STARTING_ARMIES, STARTING_GOLD, STRONGHOLD_SNAP_RADIUS,
    SUPPLY_RESERVE_MAX_SEC,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmyStance {
    Hold,
    Chase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiState {
    Expand,
    Attack,
    Defend,
    Regroup,
}

impl AiState {
    pub const fn short_tag(self) -> &'static str {
        match self {
            AiState::Expand => "EXP",
            AiState::Attack => "ATK",
            AiState::Defend => "DEF",
            AiState::Regroup => "REG",
        }
    }
}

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
    pub stance: ArmyStance,
    pub banner_region: RegionId,
    pub banner_world: Vec2,
    pub banner_cell: (usize, usize),
    pub current: u16,
    pub supplied: bool,
    pub banner_supplied: bool,
    pub reinforce_tier: u8,
    pub reinforce_contested: bool,
    pub starving_soldiers: u16,
    pub unsupplied_soldiers: u16,
    pub supply_reserve_sec: f32,
    pub disengage_timer: f32,
    pub intercept_repath_timer: f32,
    pub flow_dirty: bool,
    pub flow_field: FlowField,
}

impl Army {
    #[inline]
    pub fn can_reinforce(&self) -> bool {
        self.reinforce_tier > 0
    }

    #[inline]
    pub fn is_starving(&self) -> bool {
        if self.current > 0 {
            self.starving_soldiers.saturating_mul(2) >= self.current
        } else {
            !self.banner_supplied && self.supply_reserve_sec <= 0.0
        }
    }
}

/// Returns the reinforcement speed multiplier for `tier` (`0..=3`) and `contested` flag.
#[inline]
pub fn reinforce_speed_mult(tier: u8, contested: bool) -> f32 {
    if tier == 0 {
        return 0.0;
    }
    if contested {
        return CONTESTED_REINFORCE_SPEED_MULT;
    }
    match tier {
        1 => REINFORCE_TIER1_MULT,
        2 => REINFORCE_TIER2_MULT,
        _ => REINFORCE_TIER3_MULT,
    }
}

/// Returns true if `army_idx` of `nation` is actively eligible to receive reinforcement flow
/// (banner in owned supplied land, non-zero split share, open pop cap, Gold for 1 soldier,
/// and training not paused by build queue).
pub fn is_army_actively_reinforcing(nation: &NationState, army_idx: usize) -> bool {
    let Some(army) = nation.armies.get(army_idx) else {
        return false;
    };
    if !nation.alive || !army.can_reinforce() {
        return false;
    }
    let has_share = match army_idx {
        0 => nation.split_a1_pct > 0,
        1 => nation.split_a1_pct < 100,
        _ => true,
    };
    if !has_share || nation.pop_used >= nation.pop_cap || nation.gold < SOLDIER_COST {
        return false;
    }
    let waiting_for_build_gold = nation.active_build.is_none() && !nation.build_queue.is_empty();
    let paused_while_building = nation.active_build.is_some() && BUILD_ACTIVE_TRAIN_SPEED_MULT <= 0.0;
    !waiting_for_build_gold && !paused_while_building
}

/// Returns true if any live unit belonging to a different faction is inside `region_id`.
pub fn is_region_contested(
    map: &MapGrid,
    pools: &UnitPools,
    faction: FactionId,
    region_id: RegionId,
) -> bool {
    for (id, unit) in pools.units.iter() {
        if unit.faction == faction || pools.alive_soldiers(id) == 0 {
            continue;
        }
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        if map.region_at_world(pos) == Some(region_id) {
            return true;
        }
    }
    false
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildOrder {
    Road(RegionId),
    Port(RegionId),
    Fort(RegionId),
}

impl BuildOrder {
    pub const fn cost(self) -> f32 {
        match self {
            BuildOrder::Road(_) => ROAD_BUILD_COST,
            BuildOrder::Port(_) => PORT_BUILD_COST,
            BuildOrder::Fort(_) => FORT_BUILD_COST,
        }
    }

    pub const fn build_time(self) -> f32 {
        match self {
            BuildOrder::Road(_) => ROAD_BUILD_TIME_SEC,
            BuildOrder::Port(_) => PORT_BUILD_TIME_SEC,
            BuildOrder::Fort(_) => FORT_BUILD_TIME_SEC,
        }
    }

    pub const fn region_id(self) -> RegionId {
        match self {
            BuildOrder::Road(rid) | BuildOrder::Port(rid) | BuildOrder::Fort(rid) => rid,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveBuild {
    pub order: BuildOrder,
    pub remaining_sec: f32,
    pub total_sec: f32,
}

pub struct NationState {
    pub faction: FactionId,
    pub alive: bool,
    pub capital_region: RegionId,
    pub gold: f32,
    pub last_gross_income_per_sec: f32,
    pub last_upkeep_per_sec: f32,
    pub last_income_per_sec: f32,
    pub pop_cap: usize,
    pub pop_used: usize,
    pub armies: Vec<Army>,
    pub split_a1_pct: u8,
    pub train_cooldown: f32,
    pub active_build: Option<ActiveBuild>,
    pub build_queue: VecDeque<BuildOrder>,
    pub ai_state: Option<AiState>,
}

impl NationState {
    pub fn has_pending_builds(&self) -> bool {
        self.active_build.is_some() || !self.build_queue.is_empty()
    }

    pub fn is_order_queued(&self, order: BuildOrder) -> bool {
        self.active_build.is_some_and(|ab| ab.order == order) || self.build_queue.contains(&order)
    }

    /// Toggles `order` in the unified FIFO build queue. Cancelling an active build
    /// refunds 100% of its Gold cost. Returns `true` if queued, `false` if cancelled.
    pub fn toggle_build_order(&mut self, order: BuildOrder) -> bool {
        if self.active_build.is_some_and(|ab| ab.order == order) {
            self.active_build = None;
            self.gold += order.cost();
            return false;
        }
        if let Some(pos) = self.build_queue.iter().position(|&o| o == order) {
            self.build_queue.remove(pos);
            false
        } else {
            self.build_queue.push_back(order);
            true
        }
    }

    /// Cancels the active build (refunding 100% Gold) or drops the front queued order.
    pub fn cancel_front_build_order(&mut self) -> bool {
        if let Some(ab) = self.active_build.take() {
            self.gold += ab.order.cost();
            true
        } else {
            self.build_queue.pop_front().is_some()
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

    pub fn is_fort_queued(&self, region_id: RegionId) -> bool {
        self.is_order_queued(BuildOrder::Fort(region_id))
    }

    pub fn toggle_fort_queue(&mut self, region_id: RegionId) -> bool {
        self.toggle_build_order(BuildOrder::Fort(region_id))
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

        let cap_tier = map.region_reinforce_tier(cap_region, faction, false).max(1);
        let armies = (0..STARTING_ARMIES)
            .map(|id| Army {
                id,
                order: ArmyOrder::Region(cap_region),
                stance: ArmyStance::Chase,
                banner_region: cap_region,
                banner_world: cap_world,
                banner_cell: cap_cell,
                current: 0,
                supplied: true,
                banner_supplied: true,
                reinforce_tier: cap_tier,
                reinforce_contested: false,
                starving_soldiers: 0,
                unsupplied_soldiers: 0,
                supply_reserve_sec: SUPPLY_RESERVE_MAX_SEC,
                disengage_timer: 0.0,
                intercept_repath_timer: 0.0,
                flow_dirty: true,
                flow_field: FlowField::empty(map.width, map.height, cap_region),
            })
            .collect();

        nations.push(NationState {
            faction,
            alive: true,
            capital_region: cap_region,
            gold: STARTING_GOLD,
            last_gross_income_per_sec: 0.0,
            last_upkeep_per_sec: 0.0,
            last_income_per_sec: 0.0,
            pop_cap: POP_CAP_BASE + POP_CAP_PER_REGION,
            pop_used: 0,
            armies,
            split_a1_pct: 100,
            train_cooldown: 0.0,
            active_build: None,
            build_queue: VecDeque::new(),
            ai_state: None,
        });
    }
    nations
}

/// Recomputes each nation's `pop_used` and per-Army `current` counts from live ECS units.
pub fn recount_rosters(nations: &mut [NationState], pools: &UnitPools) {
    for nation in nations.iter_mut() {
        nation.pop_used = 0;
        for army in &mut nation.armies {
            army.current = 0;
        }
    }

    for (id, unit) in pools.units.iter() {
        let fi = unit.faction.index();
        if fi >= nations.len() {
            continue;
        }
        let soldiers = pools.alive_soldiers(id);
        if soldiers == 0 {
            continue;
        }
        let nation = &mut nations[fi];
        nation.pop_used += soldiers as usize;
        if let Some(ArmyLink::Army(a_idx)) = pools.army_links.get(id).copied()
            && let Some(army) = nation.armies.get_mut(a_idx)
        {
            army.current = army.current.saturating_add(soldiers);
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

/// Refreshes per-Maniple `unit_supplied` and each alive Army's Banner reinforcement tier
/// and aggregate supply/starvation summaries.
pub fn recompute_army_supply(map: &MapGrid, nations: &mut [NationState], pools: &mut UnitPools) {
    let region_count = map.regions.len();
    let max_armies = nations.iter().map(|n| n.armies.len()).max().unwrap_or(0);
    let mut region_factions = vec![[0u16; MAX_FACTIONS]; region_count];

    let mut faction_to_slice = [None; MAX_FACTIONS];
    for (slice_idx, nation) in nations.iter().enumerate() {
        let fi = nation.faction.index();
        if fi < MAX_FACTIONS && nation.alive {
            faction_to_slice[fi] = Some(slice_idx);
        }
    }

    // Pass 1: count live soldiers per `(region, faction)` for O(1) contested checks.
    for (id, unit) in pools.units.iter() {
        let fi = unit.faction.index();
        if fi >= MAX_FACTIONS {
            continue;
        }
        let soldiers = pools.alive_soldiers(id);
        if soldiers == 0 {
            continue;
        }
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        if let Some(rid) = map.region_at_world(pos) {
            region_factions[rid as usize][fi] =
                region_factions[rid as usize][fi].saturating_add(soldiers);
        }
    }

    #[derive(Clone, Copy)]
    struct ArmySupplyAccum {
        live_total: u16,
        unsupplied_soldiers: u16,
        starving_soldiers: u16,
        min_unsupplied_reserve: f32,
    }
    let mut accums = vec![
        ArmySupplyAccum {
            live_total: 0,
            unsupplied_soldiers: 0,
            starving_soldiers: 0,
            min_unsupplied_reserve: SUPPLY_RESERVE_MAX_SEC,
        };
        nations.len() * max_armies
    ];

    // Pass 2: evaluate per-Maniple `unit_supplied` and accumulate per-Army summaries.
    let ids: Vec<EntityId> = pools.units.iter().map(|(id, _)| id).collect();
    for id in ids {
        let Some(&unit) = pools.units.get(id) else {
            continue;
        };
        let fi = unit.faction.index();
        let Some(slice_idx) = (fi < MAX_FACTIONS).then(|| faction_to_slice[fi]).flatten() else {
            continue;
        };
        let soldiers = pools.alive_soldiers(id);
        if soldiers == 0 {
            continue;
        }
        let Some(ArmyLink::Army(a_idx)) = pools.army_links.get(id).copied() else {
            continue;
        };
        if a_idx >= nations[slice_idx].armies.len() {
            continue;
        }
        let banner_region = nations[slice_idx].armies[a_idx].banner_region;
        let check_region = pools
            .positions
            .get(id)
            .and_then(|&pos| map.region_at_world(pos))
            .unwrap_or(banner_region);
        let unit_ok = is_army_supplied(map, unit.faction, check_region);
        pools.unit_supplied.insert(id, unit_ok);

        let reserve = if let Some(&r) = pools.supply_reserves.get(id) {
            r
        } else {
            pools.supply_reserves.insert(id, SUPPLY_RESERVE_MAX_SEC);
            SUPPLY_RESERVE_MAX_SEC
        };

        let acc = &mut accums[slice_idx * max_armies + a_idx];
        acc.live_total = acc.live_total.saturating_add(soldiers);
        if !unit_ok {
            acc.unsupplied_soldiers = acc.unsupplied_soldiers.saturating_add(soldiers);
            acc.min_unsupplied_reserve = acc.min_unsupplied_reserve.min(reserve);
            if reserve <= 0.0 {
                acc.starving_soldiers = acc.starving_soldiers.saturating_add(soldiers);
            }
        }
    }

    // Pass 3: update Army Banner reinforcement fields and aggregate supply summaries.
    for (slice_idx, nation) in nations.iter_mut().enumerate() {
        if !nation.alive {
            continue;
        }
        let faction = nation.faction;
        let fi = faction.index();
        for (a_idx, army) in nation.armies.iter_mut().enumerate() {
            let banner_ok = is_army_supplied(map, faction, army.banner_region);
            let contested = (army.banner_region as usize) < region_count
                && region_factions[army.banner_region as usize]
                    .iter()
                    .enumerate()
                    .any(|(f, &count)| f != fi && count > 0);
            let reg = map.region(army.banner_region);
            army.banner_supplied = banner_ok;
            army.reinforce_contested =
                contested && reg.owner == Some(faction) && reg.supplied && reg.kind != RegionKind::Capital;
            army.reinforce_tier = map.region_reinforce_tier(army.banner_region, faction, contested);

            let acc = if !accums.is_empty() {
                accums[slice_idx * max_armies + a_idx]
            } else {
                ArmySupplyAccum {
                    live_total: 0,
                    unsupplied_soldiers: 0,
                    starving_soldiers: 0,
                    min_unsupplied_reserve: SUPPLY_RESERVE_MAX_SEC,
                }
            };
            army.unsupplied_soldiers = acc.unsupplied_soldiers;
            army.starving_soldiers = acc.starving_soldiers;

            if acc.live_total > 0 {
                army.supplied = acc.unsupplied_soldiers.saturating_mul(2) < acc.live_total;
                army.supply_reserve_sec = if acc.unsupplied_soldiers > 0 {
                    acc.min_unsupplied_reserve
                } else {
                    SUPPLY_RESERVE_MAX_SEC
                };
            } else {
                army.supplied = banner_ok;
                if banner_ok {
                    army.supply_reserve_sec = SUPPLY_RESERVE_MAX_SEC;
                }
            }
        }
    }
}

/// Immediately reassigns excess live Soldiers between Army 1 and Army 2 to match `split_a1_pct`.
/// Never transfers Soldiers into a cut-off (`!banner_supplied`) Army.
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

    if !nation.armies[dst_idx].banner_supplied {
        return;
    }

    let dst_pos = nation.armies[dst_idx].banner_world;
    let mut candidates: Vec<(EntityId, bool, f32, u16)> = pools
        .units
        .iter()
        .filter_map(|(id, unit)| {
            if unit.faction == nation.faction
                && pools.army_links.get(id) == Some(&ArmyLink::Army(src_idx))
            {
                let soldiers = pools.alive_soldiers(id);
                if soldiers == 0 {
                    return None;
                }
                let is_fighting =
                    matches!(pools.combat_states.get(id), Some(CombatState::Fighting(_)));
                let dist_sq = pools
                    .positions
                    .get(id)
                    .map_or(f32::INFINITY, |p| p.distance_squared(dst_pos));
                Some((id, is_fighting, dist_sq, soldiers))
            } else {
                None
            }
        })
        .collect();
    candidates.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)));

    let mut moved = 0usize;
    for (id, _, _, soldiers) in candidates {
        if moved >= move_count {
            break;
        }
        let s = soldiers as usize;
        if ((moved + s) as isize - move_count as isize).abs()
            >= (move_count as isize - moved as isize).abs()
        {
            continue;
        }
        pools.army_links.insert(id, ArmyLink::Army(dst_idx));
        pools.combat_states.insert(id, CombatState::Marching);
        pools.engage_origins.remove(id);
        pools.engage_timers.remove(id);
        nation.armies[src_idx].current = nation.armies[src_idx].current.saturating_sub(soldiers);
        nation.armies[dst_idx].current = nation.armies[dst_idx].current.saturating_add(soldiers);
        moved += s;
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

/// Sets the saved `ArmyStance` on all Armies belonging to `nation`.
pub fn set_faction_stance(nation: &mut NationState, stance: ArmyStance) {
    for army in &mut nation.armies {
        army.stance = stance;
    }
}

/// Toggles an Army's saved stance between `Hold` and `Chase`.
pub fn toggle_army_stance(nation: &mut NationState, army_idx: usize) {
    if let Some(army) = nation.armies.get_mut(army_idx) {
        army.stance = match army.stance {
            ArmyStance::Hold => ArmyStance::Chase,
            ArmyStance::Chase => ArmyStance::Hold,
        };
    }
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
        army.intercept_repath_timer = 0.0;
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
    army.intercept_repath_timer = 0.0;

    for (id, unit) in pools.units.iter() {
        if unit.faction == nation.faction
            && pools.army_links.get(id) == Some(&ArmyLink::Army(army_idx))
            && matches!(
                pools.combat_states.get(id),
                Some(CombatState::Engaging(_) | CombatState::Fighting(_))
            )
        {
            pools.combat_states.insert(id, CombatState::Marching);
            pools.engage_origins.remove(id);
            pools.engage_timers.remove(id);
        }
    }

    Some(target_region)
}

/// Resolves a world position to a passable `(region_id, world_pos, cell)` for Intercept tracking.
/// Prefers land cells with a region ID, falling back to passable water cells for naval intercepts.
pub(crate) fn resolve_intercept_spot(
    map: &MapGrid,
    world_pos: Vec2,
    fallback_region: RegionId,
) -> Option<(RegionId, Vec2, (usize, usize))> {
    if let Some(cell) = map.nearest_banner_cell(world_pos)
        && let Some(rid) = map.cell(cell.0, cell.1).region_id
    {
        let world = if map.world_to_cell(world_pos) == Some(cell) {
            world_pos
        } else {
            map.cell_to_world_center(cell.0, cell.1)
        };
        return Some((rid, world, cell));
    }

    let cell = map.nearest_passable_cell(world_pos)?;
    let cell_world = map.cell_to_world_center(cell.0, cell.1);
    let rid = map.cell(cell.0, cell.1).region_id.unwrap_or_else(|| {
        map.regions
            .iter()
            .min_by(|a, b| {
                a.center_world
                    .distance_squared(cell_world)
                    .partial_cmp(&b.center_world.distance_squared(cell_world))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|r| r.id)
            .unwrap_or(fallback_region)
    });
    Some((rid, cell_world, cell))
}

/// Orders an Army to dynamically intercept an enemy Army's live unit cluster anchored at `initial_world`.
pub fn order_intercept(
    nation: &mut NationState,
    army_idx: usize,
    target_faction: FactionId,
    target_army: usize,
    initial_world: Vec2,
    map: &MapGrid,
) -> Option<RegionId> {
    let army = nation.armies.get_mut(army_idx)?;
    let (target_region, target_world, target_cell) =
        resolve_intercept_spot(map, initial_world, army.banner_region)?;

    army.order = ArmyOrder::Intercept {
        target_faction,
        target_army,
    };
    army.disengage_timer = 0.0;
    army.intercept_repath_timer = 0.0;
    army.banner_region = target_region;
    army.banner_world = target_world;
    army.banner_cell = target_cell;
    army.flow_dirty = true;
    Some(target_region)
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

        // Cut off Army 1 Banner: shifting toward Army 2 must NOT transfer units into it.
        nations[0].armies[1].banner_supplied = false;
        nations[0].armies[1].supplied = false;
        set_force_split(&mut nations[0], 0, &mut pools);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].armies[0].current, 6);
        assert_eq!(nations[0].armies[1].current, 2);

        // Hostile 1-hop Banner (banner_supplied = true, can_reinforce = false) STILL allows rebalance.
        nations[0].armies[1].banner_supplied = true;
        nations[0].armies[1].reinforce_tier = 0;
        set_force_split(&mut nations[0], 0, &mut pools);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].armies[0].current, 0);
        assert_eq!(nations[0].armies[1].current, 8);
    }

    #[test]
    fn test_rebalance_prefers_non_fighting_closest_to_receiving_banner_and_clears_chase() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        nations[0].armies[0].banner_world = vec2(100.0, 100.0);
        nations[0].armies[1].banner_world = vec2(500.0, 100.0);
        nations[0].armies[1].supplied = true;

        let enemy = pools.spawn_unit(FactionId(1), vec2(490.0, 100.0), ArmyLink::Army(0));

        // 1) Fighting unit right next to Army 2's banner.
        let fighting_near = pools.spawn_unit(FactionId(0), vec2(485.0, 100.0), ArmyLink::Army(0));
        pools
            .combat_states
            .insert(fighting_near, CombatState::Fighting(enemy));

        // 2) Non-fighting unit far from Army 2's banner.
        let marching_far = pools.spawn_unit(FactionId(0), vec2(110.0, 100.0), ArmyLink::Army(0));
        pools.engage_origins.insert(marching_far, vec2(110.0, 100.0));
        pools.engage_timers.insert(marching_far, 1.2);

        // 3) Non-fighting units near Army 2's banner (one Engaging with chase state).
        let engaging_near = pools.spawn_unit(FactionId(0), vec2(430.0, 100.0), ArmyLink::Army(0));
        pools
            .combat_states
            .insert(engaging_near, CombatState::Engaging(enemy));
        pools.engage_origins.insert(engaging_near, vec2(420.0, 100.0));
        pools.engage_timers.insert(engaging_near, 0.8);
        let marching_near = pools.spawn_unit(FactionId(0), vec2(460.0, 100.0), ArmyLink::Army(0));

        // 4 units in Army 0 -> split 50/50 moves 2 units to Army 1.
        // Should pick marching_near (40px away, non-fighting) and engaging_near (70px away, non-fighting),
        // leaving fighting_near in melee and marching_far behind.
        set_force_split(&mut nations[0], 50, &mut pools);

        assert_eq!(pools.army_links.get(marching_near), Some(&ArmyLink::Army(1)));
        assert_eq!(pools.army_links.get(engaging_near), Some(&ArmyLink::Army(1)));
        assert_eq!(pools.army_links.get(fighting_near), Some(&ArmyLink::Army(0)));
        assert_eq!(pools.army_links.get(marching_far), Some(&ArmyLink::Army(0)));

        // Reassigned engaging unit must be reset to Marching with chase tracking cleared.
        assert_eq!(
            pools.combat_states.get(engaging_near),
            Some(&CombatState::Marching)
        );
        assert!(pools.engage_origins.get(engaging_near).is_none());
        assert!(pools.engage_timers.get(engaging_near).is_none());
    }

    #[test]
    fn test_decoupled_per_maniple_supply_and_banner_reinforcement() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        let cap = nations[0].capital_region;
        let cap_neighbors: Vec<_> = map.navigable_neighbors(cap).collect();
        let hostile_adj = cap_neighbors[0];
        let cutoff_reg = map
            .regions
            .iter()
            .find(|r| r.id != cap && !cap_neighbors.contains(&r.id) && r.owner.is_none())
            .expect("map has a region beyond 1-hop supply from capital")
            .id;
        map.recompute_supply();

        // Scenario 1: Banner pulled back into Capital (supplied, tier 3) while 2 Maniples are cut off
        // and starving in cutoff_reg, and 1 Maniple stands safely in Capital.
        move_banner(&mut nations[0], 0, cap, &map);
        let cap_pos = map.region(cap).center_world;
        let cut_pos = map.region(cutoff_reg).center_world;
        let home_m = pools.spawn_unit(FactionId(0), cap_pos, ArmyLink::Army(0));
        let cut_m1 = pools.spawn_unit(FactionId(0), cut_pos, ArmyLink::Army(0));
        let cut_m2 = pools.spawn_unit(FactionId(0), cut_pos + vec2(4.0, 0.0), ArmyLink::Army(0));
        pools.supply_reserves.insert(cut_m1, 0.0);
        pools.supply_reserves.insert(cut_m2, 0.0);

        recompute_army_supply(&map, &mut nations, &mut pools);
        recount_rosters(&mut nations, &pools);
        assert!(pools.is_unit_supplied(home_m));
        assert!(!pools.is_unit_supplied(cut_m1));
        assert!(pools.is_unit_starving(cut_m1));
        assert!(nations[0].armies[0].banner_supplied);
        assert!(nations[0].armies[0].can_reinforce());
        assert_eq!(nations[0].armies[0].reinforce_tier, 3);
        assert_eq!(nations[0].armies[0].unsupplied_soldiers, 2);
        assert_eq!(nations[0].armies[0].starving_soldiers, 2);
        assert!(nations[0].armies[0].is_starving());

        // Scenario 2: Banner on 1-hop adjacent non-owned tile -> 1-hop banner_supplied, but cannot reinforce!
        move_banner(&mut nations[0], 0, hostile_adj, &map);
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(nations[0].armies[0].banner_supplied);
        assert!(!nations[0].armies[0].can_reinforce());
        assert_eq!(nations[0].armies[0].reinforce_tier, 0);

        // Scenario 3: Once cutoff_reg becomes owned supplied, trapped units recover supply cleanly.
        map.region_mut(cutoff_reg).owner = Some(FactionId(0));
        map.region_mut(cutoff_reg).supplied = true;
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(pools.is_unit_supplied(cut_m1));
        assert_eq!(nations[0].armies[0].unsupplied_soldiers, 0);
        assert_eq!(nations[0].armies[0].starving_soldiers, 0);
    }

    #[test]
    fn test_maniple_roster_recount_and_force_split_moves_whole_maniples() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        nations[0].armies[0].banner_world = vec2(100.0, 100.0);
        nations[0].armies[1].banner_world = vec2(500.0, 100.0);
        nations[0].armies[1].supplied = true;

        // Three 4-soldier Maniples + one 2-soldier Maniple = 14 total soldiers in Army 0.
        let m_far = pools.spawn_maniple(FactionId(0), vec2(110.0, 100.0), ArmyLink::Army(0), 4);
        let m_mid = pools.spawn_maniple(FactionId(0), vec2(250.0, 100.0), ArmyLink::Army(0), 4);
        let m_near_4 =
            pools.spawn_maniple(FactionId(0), vec2(440.0, 100.0), ArmyLink::Army(0), 4);
        let m_near_2 =
            pools.spawn_maniple(FactionId(0), vec2(470.0, 100.0), ArmyLink::Army(0), 2);

        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].pop_used, 14);
        assert_eq!(nations[0].armies[0].current, 14);

        // 50/50 of 14 = 7 target per Army -> moves closest maniples (2 + 4 = 6, since adding
        // m_mid(+4) -> 10 would overshoot 7 further than 6).
        set_force_split(&mut nations[0], 50, &mut pools);
        recount_rosters(&mut nations, &pools);

        assert_eq!(pools.army_links.get(m_near_2), Some(&ArmyLink::Army(1)));
        assert_eq!(pools.army_links.get(m_near_4), Some(&ArmyLink::Army(1)));
        assert_eq!(pools.army_links.get(m_mid), Some(&ArmyLink::Army(0)));
        assert_eq!(pools.army_links.get(m_far), Some(&ArmyLink::Army(0)));
        assert_eq!(nations[0].armies[0].current, 8);
        assert_eq!(nations[0].armies[1].current, 6);
        assert_eq!(nations[0].pop_used, 14);
    }

    #[test]
    fn test_physical_army_supply_stays_supplied_while_units_are_on_home_land_even_with_distant_banner() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        let cap = nations[0].capital_region;
        let cap_neighbors: Vec<_> = map.navigable_neighbors(cap).collect();
        let distant_reg = map
            .regions
            .iter()
            .find(|r| r.id != cap && !cap_neighbors.contains(&r.id) && r.owner.is_none())
            .expect("map has a region beyond 1-hop supply from capital")
            .id;
        map.recompute_supply();

        // Army 0 orders its Banner to a distant unsupplied target while its live Maniples
        // still stand in Capital -> Maniple stays supplied until units cross out of supply,
        // while Banner in hostile territory blocks reinforcement.
        move_banner(&mut nations[0], 0, distant_reg, &map);
        let m = pools.spawn_maniple(
            FactionId(0),
            map.region(cap).center_world,
            ArmyLink::Army(0),
            4,
        );
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(pools.is_unit_supplied(m));
        assert!(
            nations[0].armies[0].supplied,
            "army whose live units remain inside home supply stays supplied despite distant banner"
        );
        assert!(!nations[0].armies[0].can_reinforce());

        // Once the Maniple physically moves into distant_reg outside 1-hop supply, it becomes Cut Off.
        pools
            .positions
            .insert(m, map.region(distant_reg).center_world);
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(!pools.is_unit_supplied(m));
        assert!(
            !nations[0].armies[0].supplied,
            "army whose live units cross beyond 1-hop supply must be marked Cut Off"
        );
    }
}
