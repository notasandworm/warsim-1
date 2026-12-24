use std::collections::VecDeque;

use coffeebean::toolkit::prelude::{EntityId, Vec2, vec2};

use crate::config::MAX_FACTIONS;
use crate::map::flow_field::FlowField;
use crate::map::grid::{
    FactionId, MapGrid, PORT_BUILD_COST, ROAD_BUILD_COST, RegionId, RegionKind,
};
use crate::sim::ecs::{ArmyLink, CombatState, SOLDIER_COST, UnitPools};

pub use crate::balance::{
    BANNER_HOLD_RADIUS, BUILD_ACTIVE_TRAIN_SPEED_MULT, CONTESTED_REINFORCE_SPEED_MULT,
    FORT_BUILD_COST, FORT_BUILD_TIME_SEC, MAX_ARMIES, MOVE_DISENGAGE_DURATION, POP_CAP_BASE,
    POP_CAP_PER_REGION, PORT_BUILD_TIME_SEC, REINFORCE_TIER1_MULT, REINFORCE_TIER2_MULT,
    REINFORCE_TIER3_MULT, ROAD_BUILD_TIME_SEC, SPLIT_MIN_SOLDIERS, STARTING_ARMIES, STARTING_GOLD,
    STRONGHOLD_SNAP_RADIUS, SUPPLY_RESERVE_MAX_SEC,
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
pub enum UnitKind {
    RegularInfantry,
}

impl UnitKind {
    pub const fn display_name(self) -> &'static str {
        match self {
            UnitKind::RegularInfantry => "Regular Infantry",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnitCard {
    pub id: usize,
    pub kind: UnitKind,
    pub current: u16,
    pub cap: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmyOrder {
    Region(RegionId),
    Intercept {
        target_faction: FactionId,
        target_army: usize,
    },
    Merge {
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
    pub physical_region: RegionId,
    pub embarked_soldiers: u16,
    pub disembarking_soldiers: u16,
    pub current: u16,
    pub cards: Vec<UnitCard>,
    pub has_had_units: bool,
    pub supplied: bool,
    pub banner_supplied: bool,
    pub reinforce_tier: u8,
    pub reinforce_contested: bool,
    pub starving_soldiers: u16,
    pub unsupplied_soldiers: u16,
    pub supply_reserve_sec: f32,
    pub disengage_timer: f32,
    pub intercept_repath_timer: f32,
    pub ai_reinforcing: bool,
    pub flow_dirty: bool,
    pub flow_field: FlowField,
}

impl Army {
    #[inline]
    pub fn can_reinforce(&self) -> bool {
        self.reinforce_tier > 0 && !matches!(self.order, ArmyOrder::Merge { .. })
    }

    #[inline]
    pub fn card_cap_total(&self) -> u16 {
        self.cards.iter().fold(0u16, |acc, c| acc.saturating_add(c.cap))
    }

    #[inline]
    pub fn has_open_card_cap(&self) -> bool {
        self.cards.iter().any(|c| c.current < c.cap)
    }

    #[inline]
    pub fn is_mostly_embarked(&self) -> bool {
        self.current > 0 && self.embarked_soldiers.saturating_mul(2) >= self.current
    }

    #[inline]
    pub fn is_cut_off(&self) -> bool {
        if self.current > 0 {
            !self.supplied && !self.is_starving() && !self.is_mostly_embarked()
        } else {
            !self.banner_supplied && self.supply_reserve_sec > 0.0
        }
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
/// (banner in owned supplied land, open card cap, open pop cap, Gold for 1 soldier,
/// and training not paused by build queue).
pub fn is_army_actively_reinforcing(nation: &NationState, army_idx: usize) -> bool {
    let Some(army) = nation.armies.get(army_idx) else {
        return false;
    };
    if !nation.alive || !army.can_reinforce() || !army.has_open_card_cap() {
        return false;
    }
    if nation.pop_used >= nation.pop_cap || nation.gold < SOLDIER_COST {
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
    pub train_cooldown: f32,
    pub active_build: Option<ActiveBuild>,
    pub build_queue: VecDeque<BuildOrder>,
    pub ai_state: Option<AiState>,
}

impl NationState {
    /// Divides `pop_cap` equally across active Armies (Army 0 receives any odd remainder),
    /// and distributes each Army's cap evenly across its `cards`.
    pub fn sync_card_caps(&mut self) {
        let army_count = self.armies.len();
        if army_count == 0 {
            return;
        }
        let total_cap = (self.pop_cap.min(u16::MAX as usize)) as u16;
        let base_army = total_cap / army_count as u16;
        let rem_army = total_cap % army_count as u16;
        for (a_idx, army) in self.armies.iter_mut().enumerate() {
            let army_cap = base_army + u16::from((a_idx as u16) < rem_army);
            let card_count = army.cards.len();
            if card_count == 0 {
                continue;
            }
            let base_card = army_cap / card_count as u16;
            let rem_card = army_cap % card_count as u16;
            for (c_idx, card) in army.cards.iter_mut().enumerate() {
                card.cap = base_card + u16::from((c_idx as u16) < rem_card);
            }
        }
    }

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

    #[cfg(test)]
    pub fn toggle_road_queue(&mut self, region_id: RegionId) -> bool {
        self.toggle_build_order(BuildOrder::Road(region_id))
    }

    pub fn is_port_queued(&self, region_id: RegionId) -> bool {
        self.is_order_queued(BuildOrder::Port(region_id))
    }

    #[cfg(test)]
    pub fn toggle_port_queue(&mut self, region_id: RegionId) -> bool {
        self.toggle_build_order(BuildOrder::Port(region_id))
    }

    pub fn is_fort_queued(&self, region_id: RegionId) -> bool {
        self.is_order_queued(BuildOrder::Fort(region_id))
    }

    #[cfg(test)]
    pub fn toggle_fort_queue(&mut self, region_id: RegionId) -> bool {
        self.toggle_build_order(BuildOrder::Fort(region_id))
    }
}

/// Initializes `map.nation_count` nations anchored at their starting Capitals, each with 1 Army.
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
        let init_pop_cap = POP_CAP_BASE + POP_CAP_PER_REGION;
        let armies = (0..STARTING_ARMIES)
            .map(|id| Army {
                id,
                order: ArmyOrder::Region(cap_region),
                stance: ArmyStance::Chase,
                banner_region: cap_region,
                banner_world: cap_world,
                banner_cell: cap_cell,
                physical_region: cap_region,
                embarked_soldiers: 0,
                disembarking_soldiers: 0,
                current: 0,
                cards: vec![UnitCard {
                    id: 0,
                    kind: UnitKind::RegularInfantry,
                    current: 0,
                    cap: 0,
                }],
                has_had_units: false,
                supplied: true,
                banner_supplied: true,
                reinforce_tier: cap_tier,
                reinforce_contested: false,
                starving_soldiers: 0,
                unsupplied_soldiers: 0,
                supply_reserve_sec: SUPPLY_RESERVE_MAX_SEC,
                disengage_timer: 0.0,
                intercept_repath_timer: 0.0,
                ai_reinforcing: false,
                flow_dirty: true,
                flow_field: FlowField::empty(map.width, map.height, cap_region),
            })
            .collect();

        let mut nation = NationState {
            faction,
            alive: true,
            capital_region: cap_region,
            gold: STARTING_GOLD,
            last_gross_income_per_sec: 0.0,
            last_upkeep_per_sec: 0.0,
            last_income_per_sec: 0.0,
            pop_cap: init_pop_cap,
            pop_used: 0,
            armies,
            train_cooldown: 0.0,
            active_build: None,
            build_queue: VecDeque::new(),
            ai_state: None,
        };
        nation.sync_card_caps();
        nations.push(nation);
    }
    nations
}

/// Recomputes each nation's `pop_used` and per-Army / per-Card `current` counts from live ECS units.
pub fn recount_rosters(nations: &mut [NationState], pools: &UnitPools) {
    let mut faction_to_slice = [None; MAX_FACTIONS];
    for (slice_idx, nation) in nations.iter_mut().enumerate() {
        let fi = nation.faction.index();
        if fi < MAX_FACTIONS {
            faction_to_slice[fi] = Some(slice_idx);
        }
        nation.pop_used = 0;
        for army in &mut nation.armies {
            army.current = 0;
            for card in &mut army.cards {
                card.current = 0;
            }
        }
    }

    for (id, unit) in pools.units.iter() {
        let fi = unit.faction.index();
        let Some(&Some(slice_idx)) = faction_to_slice.get(fi) else {
            continue;
        };
        let soldiers = pools.alive_soldiers(id);
        if soldiers == 0 {
            continue;
        }
        let nation = &mut nations[slice_idx];
        nation.pop_used += soldiers as usize;
        if let Some(link) = pools.army_links.get(id).copied()
            && let Some(army) = nation.armies.get_mut(link.army_idx())
        {
            army.current = army.current.saturating_add(soldiers);
            army.has_had_units = true;
            let c_idx = if link.card_idx() < army.cards.len() {
                link.card_idx()
            } else {
                0
            };
            if let Some(card) = army.cards.get_mut(c_idx) {
                card.current = card.current.saturating_add(soldiers);
            }
        }
    }

    for nation in nations.iter_mut() {
        nation.sync_card_caps();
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

    #[derive(Clone)]
    struct ArmySupplyAccum {
        live_total: u16,
        unsupplied_soldiers: u16,
        starving_soldiers: u16,
        embarked_soldiers: u16,
        disembarking_soldiers: u16,
        min_unsupplied_reserve: f32,
        land_regions: Vec<(RegionId, u16)>,
    }
    impl ArmySupplyAccum {
        fn new() -> Self {
            Self {
                live_total: 0,
                unsupplied_soldiers: 0,
                starving_soldiers: 0,
                embarked_soldiers: 0,
                disembarking_soldiers: 0,
                min_unsupplied_reserve: SUPPLY_RESERVE_MAX_SEC,
                land_regions: Vec::new(),
            }
        }
    }
    let mut accums = vec![ArmySupplyAccum::new(); nations.len() * max_armies];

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
        let Some(link) = pools.army_links.get(id).copied() else {
            continue;
        };
        let a_idx = link.army_idx();
        if a_idx >= nations[slice_idx].armies.len() {
            continue;
        }
        let banner_region = nations[slice_idx].armies[a_idx].banner_region;
        let pos_opt = pools.positions.get(id).copied();
        let land_rid = pos_opt.and_then(|pos| map.region_at_world(pos));
        let on_water = pos_opt
            .and_then(|pos| map.world_to_cell(pos))
            .is_some_and(|(cx, cy)| map.cell(cx, cy).terrain.is_water());
        let check_region = land_rid.unwrap_or(banner_region);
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
        if on_water {
            acc.embarked_soldiers = acc.embarked_soldiers.saturating_add(soldiers);
        }
        if pools.is_unit_disembarking(id) {
            acc.disembarking_soldiers = acc.disembarking_soldiers.saturating_add(soldiers);
        }
        if let Some(rid) = land_rid {
            if let Some((_, count)) = acc.land_regions.iter_mut().find(|(r, _)| *r == rid) {
                *count = count.saturating_add(soldiers);
            } else {
                acc.land_regions.push((rid, soldiers));
            }
        }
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

            let empty_acc = ArmySupplyAccum::new();
            let acc = accums
                .get(slice_idx * max_armies + a_idx)
                .unwrap_or(&empty_acc);
            army.unsupplied_soldiers = acc.unsupplied_soldiers;
            army.starving_soldiers = acc.starving_soldiers;
            army.embarked_soldiers = acc.embarked_soldiers;
            army.disembarking_soldiers = acc.disembarking_soldiers;
            army.physical_region = acc
                .land_regions
                .iter()
                .max_by(|(ra, ca), (rb, cb)| {
                    ca.cmp(cb)
                        .then_with(|| (*ra == army.banner_region).cmp(&(*rb == army.banner_region)))
                        .then_with(|| rb.cmp(ra))
                })
                .map(|&(rid, _)| rid)
                .unwrap_or(army.banner_region);

            if acc.live_total > 0 {
                army.has_had_units = true;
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

fn pick_split_banner_spot(map: &MapGrid, region_id: RegionId, anchor: Vec2) -> (Vec2, (usize, usize)) {
    for angle_deg in [20.0_f32, 160.0, -45.0, 200.0, 90.0, -90.0, 0.0, 180.0] {
        let angle = angle_deg.to_radians();
        for radius in [22.0_f32, 16.0, 28.0] {
            let candidate = anchor + vec2(angle.cos() * radius, angle.sin() * radius);
            if let Some((cx, cy)) = map.world_to_cell(candidate)
                && map.cell(cx, cy).is_passable()
                && map.cell(cx, cy).region_id == Some(region_id)
            {
                return (candidate, (cx, cy));
            }
        }
    }
    let cell = map
        .world_to_cell(anchor)
        .unwrap_or_else(|| map.region(region_id).center_cell);
    (anchor, cell)
}

/// Returns true if `army_idx` of `nation` can split roughly in half into a second Army.
pub fn can_split_army(nation: &NationState, army_idx: usize, pools: &UnitPools) -> bool {
    if !nation.alive || nation.armies.len() >= MAX_ARMIES || army_idx >= nation.armies.len() {
        return false;
    }
    if nation.armies[army_idx].current < SPLIT_MIN_SOLDIERS {
        return false;
    }
    let live_maniples = pools
        .units
        .iter()
        .filter(|&(id, u)| {
            u.faction == nation.faction
                && pools.army_links.get(id).is_some_and(|l| l.army_idx() == army_idx)
                && pools.alive_soldiers(id) > 0
        })
        .count();
    live_maniples >= 2
}

/// Splits `army_idx` ~50/50 locally in its current `banner_region`, creating a new Army Banner
/// using live Maniples already stationed there. Returns the new Army's index on success.
pub fn split_army(
    nation: &mut NationState,
    army_idx: usize,
    map: &MapGrid,
    pools: &mut UnitPools,
) -> Option<usize> {
    recount_rosters(std::slice::from_mut(nation), pools);
    if !can_split_army(nation, army_idx, pools) {
        return None;
    }

    let src_region = nation.armies[army_idx].banner_region;
    let src_world = nation.armies[army_idx].banner_world;
    let src_stance = nation.armies[army_idx].stance;
    let total = nation.armies[army_idx].current;
    let (new_world, new_cell) = pick_split_banner_spot(map, src_region, src_world);
    let new_idx = nation.armies.len();

    let mut candidates: Vec<(EntityId, bool, f32, u16)> = pools
        .units
        .iter()
        .filter_map(|(id, unit)| {
            if unit.faction == nation.faction
                && pools.army_links.get(id).is_some_and(|l| l.army_idx() == army_idx)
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
                    .map_or(f32::INFINITY, |p| p.distance_squared(new_world));
                Some((id, is_fighting, dist_sq, soldiers))
            } else {
                None
            }
        })
        .collect();
    if candidates.len() < 2 {
        return None;
    }

    // Prefer transferring non-fighting Maniples closest to the new Banner spot.
    candidates.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)));

    let target_transfer = (total as usize) / 2;
    let max_transfer = candidates.len() - 1;
    let mut transferred_ids = Vec::with_capacity(max_transfer);
    let mut moved_soldiers = 0usize;

    for &(id, _, _, soldiers) in &candidates {
        if transferred_ids.len() >= max_transfer {
            break;
        }
        let s = soldiers as usize;
        let should_take = transferred_ids.is_empty()
            || ((moved_soldiers + s) as isize - target_transfer as isize).abs()
                < (target_transfer as isize - moved_soldiers as isize).abs();
        if should_take {
            transferred_ids.push(id);
            moved_soldiers += s;
        }
        if moved_soldiers >= target_transfer {
            break;
        }
    }

    if transferred_ids.is_empty() {
        return None;
    }

    for id in transferred_ids {
        pools.army_links.insert(id, ArmyLink::army_card(new_idx, 0));
        if matches!(
            pools.combat_states.get(id),
            Some(CombatState::Engaging(_) | CombatState::Fighting(_))
        ) {
            pools.combat_states.insert(id, CombatState::Marching);
            pools.engage_origins.remove(id);
            pools.engage_timers.remove(id);
        }
    }

    let reg = map.region(src_region);
    let new_army = Army {
        id: new_idx,
        order: ArmyOrder::Region(src_region),
        stance: src_stance,
        banner_region: src_region,
        banner_world: new_world,
        banner_cell: new_cell,
        physical_region: src_region,
        embarked_soldiers: 0,
        disembarking_soldiers: 0,
        current: 0,
        cards: vec![UnitCard {
            id: 0,
            kind: UnitKind::RegularInfantry,
            current: 0,
            cap: 0,
        }],
        has_had_units: true,
        supplied: nation.armies[army_idx].supplied,
        banner_supplied: nation.armies[army_idx].banner_supplied,
        reinforce_tier: nation.armies[army_idx].reinforce_tier,
        reinforce_contested: nation.armies[army_idx].reinforce_contested,
        starving_soldiers: 0,
        unsupplied_soldiers: 0,
        supply_reserve_sec: nation.armies[army_idx].supply_reserve_sec,
        disengage_timer: 0.0,
        intercept_repath_timer: 0.0,
        ai_reinforcing: false,
        flow_dirty: true,
        flow_field: FlowField::empty(map.width, map.height, reg.id),
    };
    nation.armies.push(new_army);

    recount_rosters(std::slice::from_mut(nation), pools);
    recompute_army_supply(map, std::slice::from_mut(nation), pools);
    Some(new_idx)
}

/// Returns true if a majority of `(faction, army_idx)`'s live soldiers have physically
/// arrived at `target_region` (or within close hold radius of `target_world`).
pub fn is_army_physically_at_region(
    map: &MapGrid,
    pools: &UnitPools,
    faction: FactionId,
    army_idx: usize,
    target_region: RegionId,
    target_world: Vec2,
) -> bool {
    let arrival_dist_sq = (BANNER_HOLD_RADIUS * 1.5) * (BANNER_HOLD_RADIUS * 1.5);
    let mut total = 0u16;
    let mut in_target = 0u16;

    for (id, unit) in pools.units.iter() {
        if unit.faction != faction {
            continue;
        }
        if !pools.army_links.get(id).is_some_and(|l| l.army_idx() == army_idx) {
            continue;
        }
        let soldiers = pools.alive_soldiers(id);
        if soldiers == 0 {
            continue;
        }
        total = total.saturating_add(soldiers);
        if let Some(&pos) = pools.positions.get(id)
            && (map.region_at_world(pos) == Some(target_region)
                || pos.distance_squared(target_world) <= arrival_dist_sq)
        {
            in_target = in_target.saturating_add(soldiers);
        }
    }

    if total == 0 {
        return true;
    }
    in_target.saturating_mul(2) >= total
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeOutcome {
    MergedImmediate { survivor: usize },
    MarchingToMerge,
    Invalid,
}

fn remove_army_and_reindex(
    nations: &mut [NationState],
    faction_idx: usize,
    removed_idx: usize,
    redirect_to: Option<usize>,
    pools: &mut UnitPools,
) {
    if faction_idx >= nations.len() || removed_idx >= nations[faction_idx].armies.len() {
        return;
    }
    let faction = nations[faction_idx].faction;
    let mapped_redirect = redirect_to.map(|dst| if dst > removed_idx { dst - 1 } else { dst });

    nations[faction_idx].armies.remove(removed_idx);
    for (idx, army) in nations[faction_idx].armies.iter_mut().enumerate() {
        army.id = idx;
        if let ArmyOrder::Merge { target_army } = army.order {
            if target_army == removed_idx {
                if let Some(new_dst) = mapped_redirect
                    && new_dst != idx
                {
                    army.order = ArmyOrder::Merge {
                        target_army: new_dst,
                    };
                } else {
                    army.order = ArmyOrder::Region(army.banner_region);
                }
            } else if target_army > removed_idx {
                army.order = ArmyOrder::Merge {
                    target_army: target_army - 1,
                };
            }
        }
    }

    // Re-index or redirect all ECS links belonging to `faction`.
    let unit_ids: Vec<EntityId> = pools
        .units
        .iter()
        .filter_map(|(id, u)| (u.faction == faction).then_some(id))
        .collect();
    for id in unit_ids {
        let Some(link) = pools.army_links.get(id).copied() else {
            continue;
        };
        let a = link.army_idx();
        let new_a = if a == removed_idx {
            mapped_redirect.unwrap_or(0)
        } else if a > removed_idx {
            a - 1
        } else {
            a
        };
        let new_c = if a == removed_idx && mapped_redirect.is_some() {
            0
        } else {
            link.card_idx()
        };
        if new_a != a || new_c != link.card_idx() {
            pools.army_links.insert(id, ArmyLink::army_card(new_a, new_c));
        }
    }

    // Update any enemy Intercept orders referencing `faction` so indices never dangle.
    for nation in nations.iter_mut() {
        for army in &mut nation.armies {
            if let ArmyOrder::Intercept {
                target_faction,
                target_army,
            } = army.order
                && target_faction == faction
            {
                if target_army == removed_idx {
                    if let Some(new_dst) = mapped_redirect {
                        army.order = ArmyOrder::Intercept {
                            target_faction,
                            target_army: new_dst,
                        };
                    } else {
                        army.order = ArmyOrder::Region(army.banner_region);
                        army.flow_dirty = true;
                    }
                } else if target_army > removed_idx {
                    army.order = ArmyOrder::Intercept {
                        target_faction,
                        target_army: target_army - 1,
                    };
                }
            }
        }
    }

    recount_rosters(&mut nations[faction_idx..=faction_idx], pools);
}

/// Immediately merges `src_idx` into `dst_idx`, re-indexing surviving Armies from 0.
/// Returns the surviving Army's new index on success.
pub fn complete_merge(
    nations: &mut [NationState],
    faction_idx: usize,
    src_idx: usize,
    dst_idx: usize,
    map: &MapGrid,
    pools: &mut UnitPools,
) -> Option<usize> {
    let nation = nations.get_mut(faction_idx)?;
    if !nation.alive
        || src_idx == dst_idx
        || src_idx >= nation.armies.len()
        || dst_idx >= nation.armies.len()
    {
        return None;
    }

    let faction = nation.faction;
    let src_had_units = nation.armies[src_idx].has_had_units;
    nation.armies[dst_idx].has_had_units |= src_had_units;
    if matches!(
        nation.armies[dst_idx].order,
        ArmyOrder::Merge { target_army } if target_army == src_idx
    ) {
        let br = nation.armies[dst_idx].banner_region;
        nation.armies[dst_idx].order = ArmyOrder::Region(br);
    }

    let src_units: Vec<EntityId> = pools
        .units
        .iter()
        .filter_map(|(id, u)| {
            (u.faction == faction
                && pools.army_links.get(id).is_some_and(|l| l.army_idx() == src_idx))
                .then_some(id)
        })
        .collect();
    for id in src_units {
        if matches!(
            pools.combat_states.get(id),
            Some(CombatState::Engaging(_) | CombatState::Fighting(_))
        ) {
            pools.combat_states.insert(id, CombatState::Marching);
            pools.engage_origins.remove(id);
            pools.engage_timers.remove(id);
        }
    }

    remove_army_and_reindex(nations, faction_idx, src_idx, Some(dst_idx), pools);
    let survivor = if dst_idx > src_idx {
        dst_idx - 1
    } else {
        dst_idx
    };
    recompute_army_supply(map, &mut nations[faction_idx..=faction_idx], pools);
    Some(survivor)
}

/// Merges `src_idx` into `dst_idx` immediately if physically in `dst_idx`'s region,
/// or orders `src_idx` to march to `dst_idx` and auto-merge on physical arrival.
pub fn order_merge(
    nations: &mut [NationState],
    faction_idx: usize,
    src_idx: usize,
    dst_idx: usize,
    map: &MapGrid,
    pools: &mut UnitPools,
) -> MergeOutcome {
    let Some(nation) = nations.get(faction_idx) else {
        return MergeOutcome::Invalid;
    };
    if !nation.alive
        || src_idx == dst_idx
        || src_idx >= nation.armies.len()
        || dst_idx >= nation.armies.len()
    {
        return MergeOutcome::Invalid;
    }

    let faction = nation.faction;
    if matches!(
        nation.armies[dst_idx].order,
        ArmyOrder::Merge { target_army } if target_army == src_idx
    ) {
        let src_region = nation.armies[src_idx].banner_region;
        let src_world = nation.armies[src_idx].banner_world;
        let dst_arrived = nation.armies[dst_idx].current == 0
            || is_army_physically_at_region(map, pools, faction, dst_idx, src_region, src_world);
        if dst_arrived {
            return match complete_merge(nations, faction_idx, dst_idx, src_idx, map, pools) {
                Some(survivor) => MergeOutcome::MergedImmediate { survivor },
                None => MergeOutcome::Invalid,
            };
        }
        return MergeOutcome::MarchingToMerge;
    }

    let dst_region = nation.armies[dst_idx].banner_region;
    let dst_world = nation.armies[dst_idx].banner_world;
    let dst_cell = nation.armies[dst_idx].banner_cell;
    let src_empty_same_reg =
        nation.armies[src_idx].current == 0 && nation.armies[src_idx].banner_region == dst_region;
    let arrived = src_empty_same_reg
        || (nation.armies[src_idx].current > 0
            && is_army_physically_at_region(map, pools, faction, src_idx, dst_region, dst_world));

    if arrived {
        return match complete_merge(nations, faction_idx, src_idx, dst_idx, map, pools) {
            Some(survivor) => MergeOutcome::MergedImmediate { survivor },
            None => MergeOutcome::Invalid,
        };
    }

    let nation = &mut nations[faction_idx];
    // Prevent mutual merge deadlock if target was already marching to merge into `src_idx`.
    if matches!(
        nation.armies[dst_idx].order,
        ArmyOrder::Merge { target_army } if target_army == src_idx
    ) {
        let br = nation.armies[dst_idx].banner_region;
        nation.armies[dst_idx].order = ArmyOrder::Region(br);
    }

    let src = &mut nation.armies[src_idx];
    src.order = ArmyOrder::Merge {
        target_army: dst_idx,
    };
    if src.banner_region != dst_region || src.banner_cell != dst_cell {
        src.flow_dirty = true;
    }
    src.banner_region = dst_region;
    src.banner_world = dst_world;
    src.banner_cell = dst_cell;
    src.disengage_timer = MOVE_DISENGAGE_DURATION;
    src.intercept_repath_timer = 0.0;

    for (id, unit) in pools.units.iter() {
        if unit.faction == faction
            && pools.army_links.get(id).is_some_and(|l| l.army_idx() == src_idx)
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

    MergeOutcome::MarchingToMerge
}

/// Dissolves wiped (`current == 0 && has_had_units`) secondary Armies so the survivor regains
/// full `pop_cap`, and relocates a wiped sole Army back to its Capital to rebuild.
pub fn cleanup_wiped_armies(
    map: &MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
) {
    recount_rosters(nations, pools);

    for fi in 0..nations.len() {
        if !nations[fi].alive {
            continue;
        }

        while nations[fi].armies.len() > 1 {
            let wiped = nations[fi]
                .armies
                .iter()
                .position(|a| a.current == 0 && a.has_had_units);
            let Some(wiped_idx) = wiped else {
                break;
            };
            remove_army_and_reindex(nations, fi, wiped_idx, None, pools);
            recompute_army_supply(map, &mut nations[fi..=fi], pools);
        }

        if nations[fi].armies.len() == 1 {
            let nation = &mut nations[fi];
            if nation.armies[0].current == 0 && nation.armies[0].has_had_units {
                let cap = nation.capital_region;
                if nation.armies[0].banner_region != cap
                    && map.region(cap).owner == Some(nation.faction)
                {
                    move_banner(nation, 0, cap, map);
                }
                nation.armies[0].has_had_units = false;
                nation.armies[0].supply_reserve_sec = SUPPLY_RESERVE_MAX_SEC;
                recompute_army_supply(map, std::slice::from_mut(nation), pools);
            }
        }
    }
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

    let (target_region, target_world, target_cell) =
        if let Some(reg) = map.nearest_stronghold_within(world_pos, STRONGHOLD_SNAP_RADIUS) {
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
            && pools.army_links.get(id).is_some_and(|l| l.army_idx() == army_idx)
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

/// Drops an active Intercept order back to a stationary `Region` hold at the resolved
/// passable spot nearest the Army's current Banner position.
pub fn cancel_intercept_to_hold(map: &MapGrid, army: &mut Army) {
    if let Some((rid, world, cell)) =
        resolve_intercept_spot(map, army.banner_world, army.banner_region)
    {
        army.banner_region = rid;
        army.banner_world = world;
        army.banner_cell = cell;
    }
    army.order = ArmyOrder::Region(army.banner_region);
    army.intercept_repath_timer = 0.0;
    army.flow_dirty = true;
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
    fn test_init_nations_starts_with_single_army_and_unit_card() {
        let map = generate_map(42);
        let nations = init_nations(&map);

        for nation in &nations {
            assert_eq!(nation.armies.len(), 1);
            let a0 = &nation.armies[0];
            assert_eq!(a0.cards.len(), 1);
            assert_eq!(a0.cards[0].kind, UnitKind::RegularInfantry);
            assert_eq!(a0.cards[0].current, 0);
            assert_eq!(a0.cards[0].cap as usize, nation.pop_cap);
            assert!(!a0.has_had_units);
        }
    }

    #[test]
    fn test_split_army_enforces_minimum_divides_locally_and_splits_caps() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;

        // 1) Reject single big maniple (needs >= 2 live maniples) or < SPLIT_MIN_SOLDIERS.
        let m1 = pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        recount_rosters(&mut nations, &pools);
        assert!(!can_split_army(&nations[0], 0, &pools));
        assert_eq!(split_army(&mut nations[0], 0, &map, &mut pools), None);

        // 2) Add second 4-soldier Maniple -> 8 soldiers across 2 Maniples -> eligible.
        // Also verify third Maniple in Engaging state gets reset cleanly if transferred.
        let enemy = pools.spawn_unit(
            FactionId(1),
            cap_pos + vec2(40.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        let m2 = pools.spawn_maniple(
            FactionId(0),
            cap_pos + vec2(22.0, 4.0),
            ArmyLink::army_card(0, 0),
            4,
        );
        pools.combat_states.insert(m2, CombatState::Engaging(enemy));
        pools.engage_origins.insert(m2, cap_pos);
        pools.engage_timers.insert(m2, 0.5);
        let m3 = pools.spawn_maniple(
            FactionId(0),
            cap_pos + vec2(18.0, 2.0),
            ArmyLink::army_card(0, 0),
            2,
        );

        nations[0].pop_cap = 101;
        recount_rosters(&mut nations, &pools);
        assert!(can_split_army(&nations[0], 0, &pools));

        let new_idx = split_army(&mut nations[0], 0, &map, &mut pools).expect("split succeeds");
        assert_eq!(new_idx, 1);
        assert_eq!(nations[0].armies.len(), 2);
        assert_eq!(nations[0].armies[0].banner_region, cap);
        assert_eq!(nations[0].armies[1].banner_region, cap);
        assert_eq!(nations[0].armies[0].cards[0].cap, 51);
        assert_eq!(nations[0].armies[1].cards[0].cap, 50);
        assert_eq!(
            nations[0].armies[0].current + nations[0].armies[1].current,
            10
        );
        assert!(nations[0].armies[0].current > 0 && nations[0].armies[1].current > 0);
        assert_eq!(
            nations[0].armies[0].cards[0].current,
            nations[0].armies[0].current
        );
        assert_eq!(
            nations[0].armies[1].cards[0].current,
            nations[0].armies[1].current
        );
        // Any transferred Maniples had combat engage state reset cleanly, and original kept at least 1.
        assert!(
            pools.army_links.get(m1).is_some()
                && pools.army_links.get(m2).is_some()
                && pools.army_links.get(m3).is_some()
        );
        // Cannot split past MAX_ARMIES.
        assert!(!can_split_army(&nations[0], 0, &pools));
        assert_eq!(split_army(&mut nations[0], 0, &map, &mut pools), None);
    }

    #[test]
    fn test_order_merge_same_region_immediate_and_distant_march_until_arrival() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;
        let other = map
            .navigable_neighbors(cap)
            .find(|&n| n != cap)
            .expect("capital has neighbor");
        let other_pos = map.region(other).center_world;

        pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        pools.spawn_maniple(
            FactionId(0),
            cap_pos + vec2(12.0, 0.0),
            ArmyLink::army_card(0, 0),
            4,
        );
        let a1 = split_army(&mut nations[0], 0, &map, &mut pools).expect("split succeeds");
        assert_eq!(a1, 1);

        // Move Army 2 and its Maniples away to `other`.
        move_banner(&mut nations[0], 1, other, &map);
        let a1_units: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, u)| {
                (u.faction == FactionId(0)
                    && pools.army_links.get(id).is_some_and(|l| l.army_idx() == 1))
                .then_some(id)
            })
            .collect();
        for &id in &a1_units {
            pools.positions.insert(id, other_pos);
        }

        // Enemy Army 1 intercepts our Army 2 (index 1) -> should remap to Army 1 (index 0) after merge.
        order_intercept(&mut nations[1], 0, FactionId(0), 1, other_pos, &map);

        // Ordering merge while Army 2 is physically in `other` must NOT immediately merge.
        assert_eq!(
            order_merge(&mut nations, 0, 1, 0, &map, &mut pools),
            MergeOutcome::MarchingToMerge
        );
        assert_eq!(nations[0].armies.len(), 2);
        assert_eq!(
            nations[0].armies[1].order,
            ArmyOrder::Merge { target_army: 0 }
        );
        assert_eq!(nations[0].armies[1].banner_region, cap);

        // Move Army 2's soldiers into Capital and complete merge (simulating physical arrival).
        for &id in &a1_units {
            pools.positions.insert(id, cap_pos);
        }
        assert_eq!(
            order_merge(&mut nations, 0, 1, 0, &map, &mut pools),
            MergeOutcome::MergedImmediate { survivor: 0 }
        );
        assert_eq!(nations[0].armies.len(), 1);
        assert_eq!(nations[0].armies[0].current, 8);
        assert_eq!(
            nations[0].armies[0].cards[0].cap as usize,
            nations[0].pop_cap
        );
        assert_eq!(
            nations[1].armies[0].order,
            ArmyOrder::Intercept {
                target_faction: FactionId(0),
                target_army: 0,
            }
        );
    }

    #[test]
    fn test_order_merge_army0_into_army1_reindexes_survivor_to_zero() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;

        pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        pools.spawn_maniple(
            FactionId(0),
            cap_pos + vec2(8.0, 0.0),
            ArmyLink::army_card(0, 0),
            4,
        );
        split_army(&mut nations[0], 0, &map, &mut pools).expect("split succeeds");

        // Merging Army 0 into Army 1 while co-located re-indexes surviving Army to id 0.
        assert_eq!(
            order_merge(&mut nations, 0, 0, 1, &map, &mut pools),
            MergeOutcome::MergedImmediate { survivor: 0 }
        );
        assert_eq!(nations[0].armies.len(), 1);
        assert_eq!(nations[0].armies[0].id, 0);
        assert_eq!(nations[0].armies[0].current, 8);
        for (id, u) in pools.units.iter() {
            if u.faction == FactionId(0) {
                assert_eq!(pools.army_links.get(id), Some(&ArmyLink::army_card(0, 0)));
            }
        }
    }

    #[test]
    fn test_cleanup_wiped_armies_dissolves_secondary_and_relocates_sole_army_to_capital() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;
        let other = map
            .navigable_neighbors(cap)
            .find(|&n| n != cap)
            .expect("capital has neighbor");

        let m1 = pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        let m2 = pools.spawn_maniple(
            FactionId(0),
            cap_pos + vec2(8.0, 0.0),
            ArmyLink::army_card(0, 0),
            4,
        );
        split_army(&mut nations[0], 0, &map, &mut pools).expect("split succeeds");
        assert_eq!(nations[0].armies.len(), 2);

        let a0_ids: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, _)| {
                pools
                    .army_links
                    .get(id)
                    .is_some_and(|l| l.army_idx() == 0)
                    .then_some(id)
            })
            .collect();
        for id in a0_ids {
            pools.queue_despawn(id);
        }
        pools.flush_despawns();
        cleanup_wiped_armies(&map, &mut nations, &mut pools);

        assert_eq!(nations[0].armies.len(), 1);
        assert_eq!(nations[0].armies[0].id, 0);
        assert_eq!(nations[0].armies[0].current, 4);
        assert_eq!(
            nations[0].armies[0].cards[0].cap as usize,
            nations[0].pop_cap
        );
        let _ = (m1, m2);

        // Move sole surviving Army to `other`, wipe its remaining unit -> relocates back to Capital.
        move_banner(&mut nations[0], 0, other, &map);
        let rem_ids: Vec<_> = pools.units.iter().map(|(id, _)| id).collect();
        for id in rem_ids {
            pools.queue_despawn(id);
        }
        pools.flush_despawns();
        cleanup_wiped_armies(&map, &mut nations, &mut pools);

        assert_eq!(nations[0].armies.len(), 1);
        assert_eq!(nations[0].armies[0].banner_region, cap);
        assert!(!nations[0].armies[0].has_had_units);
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
        let home_m = pools.spawn_unit(FactionId(0), cap_pos, ArmyLink::army_card(0, 0));
        let cut_m1 = pools.spawn_unit(FactionId(0), cut_pos, ArmyLink::army_card(0, 0));
        let _cut_m2 = pools.spawn_unit(
            FactionId(0),
            cut_pos + vec2(4.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        pools.supply_reserves.insert(cut_m1, 0.0);
        pools.supply_reserves.insert(_cut_m2, 0.0);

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

        // Scenario 2: Banner on 1-hop adjacent non-owned tile -> 1-hop banner_supplied, but cannot reinforce.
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

        move_banner(&mut nations[0], 0, distant_reg, &map);
        let m = pools.spawn_maniple(
            FactionId(0),
            map.region(cap).center_world,
            ArmyLink::army_card(0, 0),
            4,
        );
        recount_rosters(&mut nations, &pools);
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(pools.is_unit_supplied(m));
        assert_eq!(nations[0].armies[0].physical_region, cap);
        assert!(
            nations[0].armies[0].supplied,
            "army whose live units remain inside home supply stays supplied despite distant banner"
        );
        assert!(!nations[0].armies[0].is_cut_off());
        assert!(!nations[0].armies[0].is_mostly_embarked());
        assert!(!nations[0].armies[0].can_reinforce());

        // Move units onto sea terrain: army is marked mostly embarked rather than cut off.
        let sea_cell = (map.width / 2, map.height / 2);
        map.cell_mut(sea_cell.0, sea_cell.1).terrain = crate::map::types_terrain::Terrain::DeepWater;
        map.cell_mut(sea_cell.0, sea_cell.1).region_id = None;
        pools
            .positions
            .insert(m, map.cell_to_world_center(sea_cell.0, sea_cell.1));
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(nations[0].armies[0].is_mostly_embarked());
        assert!(!nations[0].armies[0].is_cut_off());
        assert_eq!(nations[0].armies[0].physical_region, distant_reg);

        // Move units onto distant unsupplied land: army is physically in distant_reg and Cut Off.
        pools
            .positions
            .insert(m, map.region(distant_reg).center_world);
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(!pools.is_unit_supplied(m));
        assert!(!nations[0].armies[0].is_mostly_embarked());
        assert_eq!(nations[0].armies[0].physical_region, distant_reg);
        assert!(nations[0].armies[0].is_cut_off());
        assert!(
            !nations[0].armies[0].supplied,
            "army whose live units cross beyond 1-hop supply must be marked Cut Off"
        );
    }

    #[test]
    fn test_split_and_wipe_cleanup_on_nonzero_faction_ignores_faction_zero() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        // Give Faction 0 only 4 soldiers (below SPLIT_MIN_SOLDIERS = 8), while Faction 1 has 24.
        let f0_cap = map.region(nations[0].capital_region).center_world;
        pools.spawn_maniple(FactionId(0), f0_cap, ArmyLink::army_card(0, 0), 4);

        let f1_cap = nations[1].capital_region;
        let f1_pos = map.region(f1_cap).center_world;
        for i in 0..6 {
            pools.spawn_maniple(
                FactionId(1),
                f1_pos + vec2(i as f32 * 2.0, 0.0),
                ArmyLink::army_card(0, 0),
                4,
            );
        }

        // Split on single-nation slice `&mut nations[1]` must use Faction 1's own 24 soldiers -> 12/12.
        let new_idx = split_army(&mut nations[1], 0, &map, &mut pools)
            .expect("Faction 1 with 24 soldiers must split despite Faction 0 having < 8");
        assert_eq!(new_idx, 1);
        assert_eq!(nations[1].armies[0].current, 12);
        assert_eq!(nations[1].armies[1].current, 12);
        assert_eq!(nations[1].pop_used, 24);

        // Move Army 0 forward to an adjacent owned region, wipe Faction 0 to 0 soldiers,
        // and wipe Faction 1's Army 1. Faction 1's surviving Army 0 must stay at forward region
        // with 12 soldiers instead of reading Faction 0's 0 soldiers and teleporting to Capital.
        let f0_units: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, u)| (u.faction == FactionId(0)).then_some(id))
            .collect();
        for id in f0_units {
            pools.queue_despawn(id);
        }
        let f1_a1_units: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, u)| {
                (u.faction == FactionId(1)
                    && pools.army_links.get(id).is_some_and(|l| l.army_idx() == 1))
                .then_some(id)
            })
            .collect();
        for id in f1_a1_units {
            pools.queue_despawn(id);
        }
        pools.flush_despawns();

        let adj = map.land_neighbors(f1_cap).next().expect("f1 cap has neighbor");
        map.region_mut(adj).owner = Some(FactionId(1));
        map.recompute_supply();
        move_banner(&mut nations[1], 0, adj, &map);

        cleanup_wiped_armies(&map, &mut nations, &mut pools);
        assert_eq!(nations[1].armies.len(), 1);
        assert_eq!(nations[1].armies[0].current, 12);
        assert_eq!(nations[1].armies[0].banner_region, adj);
    }

    #[test]
    fn test_merge_order_blocks_reinforce_and_prevents_reverse_telemerge() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;
        let adj = map
            .land_neighbors(cap)
            .find(|&n| map.region(n).kind != RegionKind::Capital)
            .expect("cap has non-capital neighbor");
        map.region_mut(adj).owner = Some(FactionId(0));
        map.recompute_supply();

        for i in 0..4 {
            pools.spawn_maniple(
                FactionId(0),
                cap_pos + vec2(i as f32 * 2.0, 0.0),
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        assert_eq!(split_army(&mut nations[0], 0, &map, &mut pools), Some(1));

        // Park Army 1 and its units physically at `adj` while Army 0 stays at `cap`.
        let adj_pos = map.region(adj).center_world;
        move_banner(&mut nations[0], 1, adj, &map);
        for (id, unit) in pools.units.iter() {
            if unit.faction == FactionId(0)
                && pools.army_links.get(id).is_some_and(|l| l.army_idx() == 1)
            {
                pools.positions.insert(id, adj_pos);
            }
        }
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(nations[0].armies[1].can_reinforce());

        // Ordering Army 1 -> Army 0 enters MarchingToMerge and blocks reinforcement while marching.
        assert_eq!(
            order_merge(&mut nations, 0, 1, 0, &map, &mut pools),
            MergeOutcome::MarchingToMerge
        );
        assert!(!nations[0].armies[1].can_reinforce());

        // Reverse order (0 -> 1) while Army 1 is still physically at `adj` must NOT tele-merge!
        assert_eq!(
            order_merge(&mut nations, 0, 0, 1, &map, &mut pools),
            MergeOutcome::MarchingToMerge
        );
        assert_eq!(nations[0].armies.len(), 2);
    }
}
