use coffeebean::toolkit::prelude::{EntityId, EventQueue, Rect, SpatialGrid, Vec2, vec2};

pub use crate::balance::UNSUPPLIED_DAMAGE_MULTIPLIER;
use crate::balance::{
    CAPITAL_MAX_HP, DEFAULT_STRONGHOLD_MAX_HP, MAX_CHASE_DISTANCE, RETREAT_ARRIVE_RADIUS,
    SIEGE_DPS_CAP, SIEGE_DPS_PER_UNIT, SIEGE_RADIUS, STRONGHOLD_CAPTURE_HP_RATIO,
    STRONGHOLD_REGEN_DURATION,
};
use crate::config::MAX_FACTIONS;
use crate::map::flow_field::FlowField;
use crate::map::grid::{FactionId, MapGrid, RegionKind, Terrain};
use crate::map::types_terrain::{
    DISEMBARK_DAMAGE_DEALT_MULT, DISEMBARK_DAMAGE_TAKEN_MULT, DISEMBARK_DEBUFF_DURATION,
    DISEMBARK_MOVE_SPEED_MULT,
};
use crate::sim::army::{NationState, recompute_army_supply, resolve_intercept_orders};
use crate::sim::ecs::{
    ArmyLink, CombatState, SOLDIER_AGGRO_RADIUS, SOLDIER_ATTACK_COOLDOWN, SOLDIER_ATTACK_DAMAGE,
    SOLDIER_ATTACK_RANGE, SOLDIER_MOVE_SPEED, UnitPools,
};
use crate::sim::events::GameEvent;

const SEP_GRID_CELL: f32 = 12.0;
const TARGET_GRID_CELL: f32 = 96.0;
const SEPARATION_DIAMETER: f32 = 7.0;
const BANNER_HOLD_RADIUS: f32 = 42.0;
const HIT_FLASH_DURATION: f32 = 0.09;

struct PendingDamage {
    target: EntityId,
    amount: f32,
}

pub struct CombatWorld {
    sep_grid: SpatialGrid<EntityId>,
    target_grids: [SpatialGrid<EntityId>; MAX_FACTIONS],
    pub tick: u64,
    query_buf: Vec<EntityId>,
    live_ids: Vec<EntityId>,
    pending_damage: Vec<PendingDamage>,
    next_positions: Vec<(EntityId, Vec2, Vec2)>,
    next_states: Vec<(EntityId, CombatState)>,
    expired_debuffs: Vec<EntityId>,
    enemy_in_region: Vec<bool>,
    besiegers: Vec<[u16; MAX_FACTIONS]>,
}

impl CombatWorld {
    pub fn new(world_width: f32, world_height: f32) -> Self {
        let bounds = Rect::new(0.0, 0.0, world_width, world_height);
        Self {
            sep_grid: SpatialGrid::new(bounds, SEP_GRID_CELL),
            target_grids: std::array::from_fn(|_| SpatialGrid::new(bounds, TARGET_GRID_CELL)),
            tick: 0,
            query_buf: Vec::with_capacity(64),
            live_ids: Vec::with_capacity(256),
            pending_damage: Vec::with_capacity(64),
            next_positions: Vec::with_capacity(256),
            next_states: Vec::with_capacity(128),
            expired_debuffs: Vec::with_capacity(64),
            enemy_in_region: Vec::with_capacity(64),
            besiegers: Vec::with_capacity(64),
        }
    }
}

impl Default for CombatWorld {
    fn default() -> Self {
        Self::new(crate::app::WORLD_WIDTH, crate::app::WORLD_HEIGHT)
    }
}

fn is_passable_world(map: &MapGrid, pos: Vec2) -> bool {
    match map.world_to_cell(pos) {
        Some((cx, cy)) => map.cell(cx, cy).is_passable(),
        None => false,
    }
}

fn has_clear_path(map: &MapGrid, a: Vec2, b: Vec2) -> bool {
    for t in [0.25f32, 0.50, 0.75] {
        let p = a.lerp(b, t);
        if !is_passable_world(map, p) {
            return false;
        }
    }
    true
}

fn is_friendly_built_port_region(map: &MapGrid, pos: Vec2, faction: FactionId) -> bool {
    map.region_at_world(pos).is_some_and(|rid| {
        let reg = map.region(rid);
        reg.owner == Some(faction) && reg.port.is_some_and(|p| p.built)
    })
}

fn slide_move(map: &MapGrid, pos: Vec2, delta: Vec2) -> Vec2 {
    let mut next = pos;
    let try_x = vec2(next.x + delta.x, next.y);
    if is_passable_world(map, try_x) {
        next.x = try_x.x;
    }
    let try_y = vec2(next.x, next.y + delta.y);
    if is_passable_world(map, try_y) {
        next.y = try_y.y;
    }
    next
}

/// Runs one fixed simulation step of intercept resolution, supply refresh, flow-field updates,
/// spatial grid rebuilds, staggered target acquisition, 4-state micro AI, and Stronghold siege.
pub fn step_combat(
    dt: f32,
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    combat: &mut CombatWorld,
    events: &mut EventQueue<GameEvent>,
) {
    combat.tick = combat.tick.wrapping_add(1);

    // 1. Update dynamic Intercept targets, Army supply status, and dirty flow fields.
    resolve_intercept_orders(map, nations);
    recompute_army_supply(map, nations);

    for nation in nations.iter_mut() {
        for army in &mut nation.armies {
            if army.disengage_timer > 0.0 {
                army.disengage_timer = (army.disengage_timer - dt).max(0.0);
            }
            if army.flow_dirty {
                army.flow_field =
                    FlowField::compute_to_cell(map, army.banner_cell, army.banner_region);
                army.flow_dirty = false;
            }
        }
    }

    // 2. Rebuild separation and faction-bucketed target grids.
    combat.sep_grid.clear();
    for g in &mut combat.target_grids {
        g.clear();
    }

    combat.live_ids.clear();
    combat.live_ids.extend(pools.units.iter().map(|(id, _)| id));
    for &id in &combat.live_ids {
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let Some(&unit) = pools.units.get(id) else {
            continue;
        };
        let aabb = Rect::new(pos.x - 4.0, pos.y - 4.0, 8.0, 8.0);
        combat.sep_grid.insert(id, aabb);
        let fi = unit.faction.index();
        if fi < MAX_FACTIONS {
            combat.target_grids[fi].insert(id, aabb);
        }
    }

    // 3. Staggered target acquisition + 4-state Micro AI FSM + soft separation.
    combat.pending_damage.clear();
    combat.next_positions.clear();
    combat.next_states.clear();

    for i in 0..combat.live_ids.len() {
        let id = combat.live_ids[i];
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let Some(&unit) = pools.units.get(id) else {
            continue;
        };
        let mut state = pools
            .combat_states
            .get(id)
            .copied()
            .unwrap_or(CombatState::Marching);
        let link = pools
            .army_links
            .get(id)
            .copied()
            .unwrap_or(ArmyLink::Reserve);
        let mut atk_timer = pools.attack_timers.get(id).copied().unwrap_or(0.0);
        if atk_timer > 0.0 {
            atk_timer = (atk_timer - dt).max(0.0);
        }
        if let Some(flash) = pools.hit_flashes.get_mut(id)
            && *flash > 0.0
        {
            *flash = (*flash - dt).max(0.0);
        }

        let fi = unit.faction.index();
        let (anchor_pos, flow_dir, flow_reachable, army_supplied, army_disengaging) = match link {
            ArmyLink::Army(a_idx) => {
                if let Some(army) = nations.get(fi).and_then(|n| n.armies.get(a_idx)) {
                    (
                        army.banner_world,
                        army.flow_field.sample_world(map, pos),
                        army.flow_field.is_reachable_world(map, pos),
                        army.supplied,
                        army.disengage_timer > 0.0,
                    )
                } else {
                    (pos, Vec2::ZERO, false, true, false)
                }
            }
            ArmyLink::Reserve => {
                let cap_pos = nations
                    .get(fi)
                    .map(|n| map.region(n.capital_region).center_world)
                    .unwrap_or(pos);
                let dir = (cap_pos - pos).normalize_or_zero();
                (cap_pos, dir, true, true, false)
            }
        };

        // Drop invalid, dead, out-of-chase-range, or cliff-blocked targets.
        match state {
            CombatState::Engaging(t) | CombatState::Fighting(t) => {
                let valid = pools.allocator.is_alive(t)
                    && pools
                        .units
                        .get(t)
                        .is_some_and(|u| u.faction != unit.faction)
                    && pools.positions.get(t).is_some_and(|&tpos| {
                        pos.distance_squared(tpos) <= MAX_CHASE_DISTANCE * MAX_CHASE_DISTANCE
                            && has_clear_path(map, pos, tpos)
                    });
                if !valid {
                    state = CombatState::Marching;
                }
            }
            CombatState::Marching | CombatState::Retreating => {}
        }

        // Staggered target acquisition (every 10 ticks per entity slot).
        let should_acquire = !army_disengaging
            && state == CombatState::Marching
            && (combat.tick % 10 == (id.index as u64 % 10));
        if should_acquire {
            let aggro = SOLDIER_AGGRO_RADIUS;
            let search = Rect::new(pos.x - aggro, pos.y - aggro, aggro * 2.0, aggro * 2.0);
            let mut best_target = None;
            let mut best_dist = f32::INFINITY;

            let active_factions = nations.len().min(MAX_FACTIONS);
            for enemy_fi in 0..active_factions {
                if enemy_fi == fi {
                    continue;
                }
                combat.query_buf.clear();
                combat.target_grids[enemy_fi].query_aabb(search, &mut combat.query_buf);
                for &cand in &combat.query_buf {
                    if !pools.allocator.is_alive(cand) {
                        continue;
                    }
                    let Some(&cpos) = pools.positions.get(cand) else {
                        continue;
                    };
                    let d = pos.distance(cpos);
                    if d <= aggro && d < best_dist && has_clear_path(map, pos, cpos) {
                        best_dist = d;
                        best_target = Some(cand);
                    }
                }
            }

            if let Some(t) = best_target {
                state = CombatState::Engaging(t);
            }
        }

        // 4-state Micro AI steering and attack logic.
        let (unit_terrain, unit_props) = map
            .world_to_cell(pos)
            .map(|(cx, cy)| {
                let c = map.cell(cx, cy);
                (c.terrain, c.props())
            })
            .unwrap_or_else(|| (Terrain::Plains, Terrain::Plains.props()));
        let unit_on_water = unit_terrain.is_water();
        let unit_disembarking = !unit_on_water && pools.disembark_debuff.get(id).is_some();
        let mut desired_vel = Vec2::ZERO;
        let mut speed = SOLDIER_MOVE_SPEED * unit_props.move_speed_mult;
        if unit_disembarking {
            speed *= DISEMBARK_MOVE_SPEED_MULT;
        }
        let range = SOLDIER_ATTACK_RANGE;

        match state {
            CombatState::Retreating => {
                let to_anchor = anchor_pos - pos;
                if to_anchor.length() <= RETREAT_ARRIVE_RADIUS {
                    state = CombatState::Marching;
                } else {
                    let dir = if flow_dir.length_squared() > 0.01 {
                        flow_dir
                    } else if flow_reachable {
                        to_anchor.normalize_or_zero()
                    } else {
                        Vec2::ZERO
                    };
                    desired_vel = dir * (speed * 1.25);
                }
            }
            CombatState::Marching => {
                let to_anchor = anchor_pos - pos;
                let dist = to_anchor.length();
                if dist > BANNER_HOLD_RADIUS {
                    let dir = if flow_dir.length_squared() > 0.01 {
                        flow_dir
                    } else if flow_reachable {
                        to_anchor.normalize_or_zero()
                    } else {
                        Vec2::ZERO
                    };
                    desired_vel = dir * speed;
                } else if flow_reachable && dist > 12.0 {
                    desired_vel = to_anchor.normalize_or_zero() * (speed * 0.35);
                }
            }
            CombatState::Engaging(target) => {
                if let Some(&tpos) = pools.positions.get(target) {
                    let to_target = tpos - pos;
                    let dist = to_target.length();
                    if dist <= range {
                        state = CombatState::Fighting(target);
                    } else {
                        desired_vel = to_target.normalize_or_zero() * speed;
                    }
                } else {
                    state = CombatState::Marching;
                }
            }
            CombatState::Fighting(target) => {
                if let Some(&tpos) = pools.positions.get(target) {
                    let to_target = tpos - pos;
                    let dist = to_target.length();
                    if dist > range * 1.25 {
                        state = CombatState::Engaging(target);
                    } else if atk_timer <= 0.0 {
                        let (target_terrain, target_props) = map
                            .world_to_cell(tpos)
                            .map(|(cx, cy)| {
                                let c = map.cell(cx, cy);
                                (c.terrain, c.props())
                            })
                            .unwrap_or_else(|| (Terrain::Plains, Terrain::Plains.props()));
                        let target_disembarking = !target_terrain.is_water()
                            && pools.disembark_debuff.get(target).is_some();
                        let mut dmg = SOLDIER_ATTACK_DAMAGE
                            * unit_props.damage_dealt_mult
                            * target_props.damage_taken_mult;
                        if unit_disembarking {
                            dmg *= DISEMBARK_DAMAGE_DEALT_MULT;
                        }
                        if target_disembarking {
                            dmg *= DISEMBARK_DAMAGE_TAKEN_MULT;
                        }
                        if !army_supplied {
                            dmg *= UNSUPPLIED_DAMAGE_MULTIPLIER;
                        }
                        combat.pending_damage.push(PendingDamage {
                            target,
                            amount: dmg,
                        });
                        atk_timer = SOLDIER_ATTACK_COOLDOWN;
                    }
                } else {
                    state = CombatState::Marching;
                }
            }
        }

        // Soft local separation via 12x12 SpatialGrid.
        let mut sep = Vec2::ZERO;
        combat.query_buf.clear();
        let sep_rect = Rect::new(
            pos.x - SEPARATION_DIAMETER,
            pos.y - SEPARATION_DIAMETER,
            SEPARATION_DIAMETER * 2.0,
            SEPARATION_DIAMETER * 2.0,
        );
        combat.sep_grid.query_aabb(sep_rect, &mut combat.query_buf);
        for &other in &combat.query_buf {
            if other == id {
                continue;
            }
            let Some(&opos) = pools.positions.get(other) else {
                continue;
            };
            let diff = pos - opos;
            let dist_sq = diff.length_squared();
            if dist_sq > 0.001 && dist_sq < SEPARATION_DIAMETER * SEPARATION_DIAMETER {
                let dist = dist_sq.sqrt();
                let push = (SEPARATION_DIAMETER - dist) / SEPARATION_DIAMETER;
                sep += (diff / dist) * push * 42.0;
            }
        }

        let vel = desired_vel + sep;
        let new_pos = slide_move(map, pos, vel * dt);
        combat.next_positions.push((id, new_pos, vel));
        combat.next_states.push((id, state));
        pools.attack_timers.insert(id, atk_timer);
    }

    for &(id, pos, vel) in &combat.next_positions {
        pools.positions.insert(id, pos);
        pools.velocities.insert(id, vel);
    }
    for &(id, state) in &combat.next_states {
        pools.combat_states.insert(id, state);
    }

    // 3b. Sparse-set disembark debuff lifecycle: tick existing entries only (O(active)),
    // refresh for units currently on water, and clear immediately in friendly built-Port regions.
    combat.expired_debuffs.clear();
    for (id, timer) in pools.disembark_debuff.iter_mut() {
        *timer -= dt;
        if *timer <= 0.0 {
            combat.expired_debuffs.push(id);
        }
    }
    for &id in &combat.expired_debuffs {
        pools.disembark_debuff.remove(id);
    }
    for &(id, pos, _) in &combat.next_positions {
        let on_water = map
            .world_to_cell(pos)
            .is_some_and(|(cx, cy)| map.cell(cx, cy).terrain.is_water());
        if on_water {
            pools.disembark_debuff.insert(id, DISEMBARK_DEBUFF_DURATION);
        } else if pools.disembark_debuff.get(id).is_some()
            && let Some(unit) = pools.units.get(id)
            && is_friendly_built_port_region(map, pos, unit.faction)
        {
            pools.disembark_debuff.remove(id);
        }
    }

    // 4. Apply combat damage, trigger hit flash, and despawn dead units.
    for dmg in combat.pending_damage.drain(..) {
        if let Some(hp) = pools.health.get_mut(dmg.target) {
            hp.hp -= dmg.amount;
            pools.hit_flashes.insert(dmg.target, HIT_FLASH_DURATION);
            if hp.hp <= 0.0 {
                pools.queue_despawn(dmg.target);
            }
        }
    }
    pools.flush_despawns();

    // 5. Stronghold siege, capture (30% HP reset), and 20s regen when region is clear.
    let region_count = map.regions.len();
    combat.enemy_in_region.clear();
    combat.enemy_in_region.resize(region_count, false);
    combat.besiegers.clear();
    combat.besiegers.resize(region_count, [0; MAX_FACTIONS]);

    for (id, unit) in pools.units.iter() {
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let Some(rid) = map.region_at_world(pos) else {
            continue;
        };
        let reg = map.region(rid);
        if reg.owner != Some(unit.faction) {
            combat.enemy_in_region[rid as usize] = true;
            let state = pools
                .combat_states
                .get(id)
                .copied()
                .unwrap_or(CombatState::Marching);
            if state != CombatState::Retreating
                && pos.distance_squared(reg.center_world) <= SIEGE_RADIUS * SIEGE_RADIUS
                && !matches!(state, CombatState::Fighting(_))
            {
                let fi = unit.faction.index();
                if fi < MAX_FACTIONS {
                    combat.besiegers[rid as usize][fi] =
                        combat.besiegers[rid as usize][fi].saturating_add(1);
                }
            }
        }
    }

    let mut supply_dirty = false;
    for rid in 0..region_count {
        let counts = combat.besiegers[rid];
        let mut attacker: Option<(FactionId, u16)> = None;
        for (fi, &c) in counts.iter().enumerate() {
            if c > 0 && attacker.is_none_or(|(_, best)| c > best) {
                attacker = Some((FactionId(fi as u8), c));
            }
        }

        if let Some((new_owner, count)) = attacker {
            let reg = &mut map.regions[rid];
            let dmg = (count as f32 * SIEGE_DPS_PER_UNIT).min(SIEGE_DPS_CAP) * dt;
            reg.stronghold_hp -= dmg;
            if reg.stronghold_hp <= 0.0 {
                let old_owner = reg.owner;
                let max_hp = if reg.kind == RegionKind::Capital {
                    CAPITAL_MAX_HP
                } else {
                    DEFAULT_STRONGHOLD_MAX_HP
                };
                reg.owner = Some(new_owner);
                reg.stronghold_max_hp = max_hp;
                reg.stronghold_hp = max_hp * STRONGHOLD_CAPTURE_HP_RATIO;
                reg.mine_ramp = 0.0;
                let origin_world = reg.center_world;
                supply_dirty = true;
                events.send(GameEvent::RegionCaptured {
                    region_id: rid as u16,
                    old_owner,
                    new_owner,
                    origin_world,
                });
            }
        } else {
            let reg = &mut map.regions[rid];
            if reg.owner.is_some()
                && !combat.enemy_in_region[rid]
                && reg.stronghold_hp < reg.stronghold_max_hp
            {
                let regen = (reg.stronghold_max_hp * (1.0 - STRONGHOLD_CAPTURE_HP_RATIO)
                    / STRONGHOLD_REGEN_DURATION)
                    * dt;
                reg.stronghold_hp = (reg.stronghold_hp + regen).min(reg.stronghold_max_hp);
            }
        }
    }

    if supply_dirty {
        map.recompute_supply();
        recompute_army_supply(map, nations);
        events.send(GameEvent::SupplyUpdated);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::{init_nations, move_banner};

    #[test]
    fn test_unsupplied_army_deals_reduced_combat_damage() {
        let mut map = generate_map(10);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        // Arena is a neutral region adjacent to Faction 0's Capital (so Faction 0 is supplied)
        // and not adjacent to Faction 1's Capital (so Faction 1 is unsupplied), keeping both
        // soldiers within their Banner leash radius.
        let cap0 = nations[0].capital_region;
        let cap1 = nations[1].capital_region;
        let cap1_neighbors: Vec<_> = map.navigable_neighbors(cap1).collect();
        let arena_region = map
            .navigable_neighbors(cap0)
            .find(|&n| {
                let nr = map.region(n);
                nr.owner.is_none() && n != cap1 && !cap1_neighbors.contains(&n)
            })
            .expect("map has a neutral region adjacent to faction 0 capital only");
        let arena = map.region(arena_region).center_world;
        move_banner(&mut nations[0], 0, arena_region, &map);
        move_banner(&mut nations[1], 0, arena_region, &map);

        let sup = pools.spawn_unit(FactionId(0), arena, ArmyLink::Army(0));
        let unsup = pools.spawn_unit(FactionId(1), arena + vec2(8.0, 0.0), ArmyLink::Army(0));
        pools
            .combat_states
            .insert(sup, CombatState::Fighting(unsup));
        pools
            .combat_states
            .insert(unsup, CombatState::Fighting(sup));

        // First tick should deal exact supplied vs unsupplied damage.
        step_combat(
            1.0 / 60.0,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );
        let sup_hp = pools.health.get(sup).unwrap().hp;
        let unsup_hp = pools.health.get(unsup).unwrap().hp;
        let dmg_to_sup = SOLDIER_MAX_HP_REF - sup_hp;
        let dmg_to_unsup = SOLDIER_MAX_HP_REF - unsup_hp;
        assert!(
            (dmg_to_unsup - SOLDIER_ATTACK_DAMAGE).abs() < 1e-3,
            "supplied soldier should deal full damage"
        );
        assert!(
            (dmg_to_sup - SOLDIER_ATTACK_DAMAGE * UNSUPPLIED_DAMAGE_MULTIPLIER).abs() < 1e-3,
            "unsupplied soldier should deal 75% damage"
        );

        for _ in 0..400 {
            if !pools.allocator.is_alive(sup) || !pools.allocator.is_alive(unsup) {
                break;
            }
            step_combat(
                1.0 / 60.0,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }

        assert!(
            pools.allocator.is_alive(sup),
            "supplied soldier should win 1v1"
        );
        assert!(
            !pools.allocator.is_alive(unsup),
            "unsupplied soldier should lose 1v1"
        );
        pools.audit_no_leaks();
    }

    const SOLDIER_MAX_HP_REF: f32 = crate::sim::ecs::SOLDIER_MAX_HP;

    #[test]
    fn test_stronghold_capture_30_percent_reset_and_20s_regen() {
        let mut map = generate_map(19);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let target = map.regions.iter().find(|r| r.owner.is_none()).unwrap().id;
        let center = map.region(target).center_world;
        move_banner(&mut nations[0], 0, target, &map);

        // Spawn 6 besiegers right on the neutral Stronghold.
        for i in 0..6 {
            let offset = vec2((i as f32 - 2.5) * 4.0, 0.0);
            pools.spawn_unit(FactionId(0), center + offset, ArmyLink::Army(0));
        }

        for _ in 0..300 {
            if map.region(target).owner == Some(FactionId(0)) {
                break;
            }
            step_combat(
                1.0 / 60.0,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }

        let reg = map.region(target);
        assert_eq!(
            reg.owner,
            Some(FactionId(0)),
            "stronghold should be captured"
        );
        assert!(
            (reg.stronghold_hp - reg.stronghold_max_hp * 0.30).abs() < 2.0,
            "captured stronghold should reset to ~30% HP"
        );

        events.flip();
        assert!(events.iter().any(|e| matches!(
            e,
            GameEvent::RegionCaptured { region_id, new_owner: FactionId(0), .. } if *region_id == target
        )));

        // Region is now owned and clear of enemies, so regen 20s.
        let dt = 0.5;
        for _ in 0..42 {
            step_combat(
                dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }
        let reg_after = map.region(target);
        assert!(
            (reg_after.stronghold_hp - reg_after.stronghold_max_hp).abs() < 0.01,
            "stronghold should regenerate to 100% HP after ~20s with no enemies"
        );
    }

    #[test]
    fn test_marching_armies_clash_mid_map_far_from_banners() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        // Pick a meeting region that is far (> 300px) from both Armies' Banners.
        let banner0 = nations[0].capital_region;
        let banner1 = nations[1].capital_region;
        let arena_reg = map
            .regions
            .iter()
            .find(|r| {
                r.center_world.distance(map.region(banner0).center_world) > 300.0
                    && r.center_world.distance(map.region(banner1).center_world) > 300.0
            })
            .expect("map has a region far from both starting capitals")
            .id;
        let arena = map.region(arena_reg).center_world;
        move_banner(&mut nations[0], 0, banner0, &map);
        move_banner(&mut nations[1], 0, banner1, &map);

        for i in 0..4 {
            let y = (i as f32 - 1.5) * 8.0;
            pools.spawn_unit(FactionId(0), arena + vec2(-18.0, y), ArmyLink::Army(0));
            pools.spawn_unit(FactionId(1), arena + vec2(18.0, y), ArmyLink::Army(0));
        }

        let initial_units = pools.units.len();
        for _ in 0..360 {
            step_combat(
                1.0 / 60.0,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }

        assert!(
            pools.units.len() < initial_units,
            "marching armies meeting far from their banners should clash and suffer casualties"
        );
        pools.audit_no_leaks();
    }

    #[test]
    fn test_move_banner_to_world_disengages_chasing_units_and_snaps_strongholds() {
        use crate::sim::army::{STRONGHOLD_SNAP_RADIUS, move_banner_to_world};

        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;

        // 1. Clicking within STRONGHOLD_SNAP_RADIUS snaps cleanly to region center.
        let near_cap = cap_pos + vec2(STRONGHOLD_SNAP_RADIUS * 0.5, 0.0);
        move_banner_to_world(&mut nations[0], 0, near_cap, &map, &mut pools);
        assert_eq!(nations[0].armies[0].banner_world, cap_pos);

        // 2. Clicking free walkable land away from center keeps exact world position
        // and disengages chasing/fighting units for the grace window.
        let free_target = map
            .regions
            .iter()
            .find(|r| r.id != cap)
            .map(|r| r.center_world + vec2(72.0, 0.0))
            .filter(|&p| is_passable_world(&map, p))
            .expect("map has a passable point outside Stronghold snap radius");

        let start_pos = free_target + vec2(-120.0, 0.0);
        let safe_start = map
            .nearest_passable_cell(start_pos)
            .map(|(x, y)| map.cell_to_world_center(x, y))
            .unwrap();
        let friendly = pools.spawn_unit(FactionId(0), safe_start, ArmyLink::Army(0));
        let enemy = pools.spawn_unit(
            FactionId(1),
            safe_start + vec2(10.0, 0.0),
            ArmyLink::Army(0),
        );
        pools
            .combat_states
            .insert(friendly, CombatState::Fighting(enemy));

        move_banner_to_world(&mut nations[0], 0, free_target, &map, &mut pools);
        assert_eq!(nations[0].armies[0].banner_world, free_target);
        assert!(nations[0].armies[0].disengage_timer > 0.0);
        assert_eq!(
            pools.combat_states.get(friendly),
            Some(&CombatState::Marching)
        );

        let initial_dist = pools.positions.get(friendly).unwrap().distance(free_target);
        for _ in 0..60 {
            step_combat(
                1.0 / 60.0,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }
        let after_dist = pools.positions.get(friendly).unwrap().distance(free_target);
        assert!(
            after_dist < initial_dist - 15.0,
            "disengaged unit should march toward the new free Banner without re-locking (before={initial_dist}, after={after_dist})"
        );
    }

    fn make_flat_combat_map(width: usize, height: usize) -> (MapGrid, Vec<NationState>) {
        use crate::map::grid::Region;

        let mut map = MapGrid::new(width, height);
        for y in 0..height {
            for x in 0..width {
                map.cell_mut(x, y).region_id = Some(0);
            }
        }
        let center_cell = (width / 2, height / 2);
        let center_world = map.cell_to_world_center(center_cell.0, center_cell.1);
        map.regions.push(Region {
            id: 0,
            center_cell,
            center_world,
            kind: RegionKind::Capital,
            owner: Some(FactionId(0)),
            supplied: true,
            stronghold_hp: 200.0,
            stronghold_max_hp: 200.0,
            mine_ramp: 0.0,
            cell_count: width * height,
            landmass_id: 0,
            is_coastal: false,
            coastal_water_bodies: Vec::new(),
            port: None,
            connections: Vec::new(),
        });
        map.nation_count = 1;
        let nations = init_nations(&map);
        (map, nations)
    }

    #[test]
    fn test_move_speed_modifiers_road_plains_forest() {
        use crate::map::types_terrain::{
            FOREST_MOVE_SPEED_MULT, PLAINS_MOVE_SPEED_MULT, ROAD_MOVE_SPEED_MULT, TileOverlay,
        };
        use crate::sim::army::move_banner_to_world;

        let (mut map, mut nations) = make_flat_combat_map(40, 12);
        for x in 0..40 {
            map.cell_mut(x, 2).terrain = Terrain::Plains;
            map.cell_mut(x, 2).overlay = Some(TileOverlay::Road);
            map.cell_mut(x, 5).terrain = Terrain::Plains;
            map.cell_mut(x, 8).terrain = Terrain::Forest;
        }

        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        // Point Army 0 Banner far to the east so flow field marches east on each lane.
        let target_world = map.cell_to_world_center(36, 5);
        move_banner_to_world(&mut nations[0], 0, target_world, &map, &mut pools);

        let u_road = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 2),
            ArmyLink::Army(0),
        );
        let u_plains = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 5),
            ArmyLink::Army(0),
        );
        let u_forest = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 8),
            ArmyLink::Army(0),
        );

        // Force straight-east flow direction via Retreat/Marching on a single step.
        step_combat(
            0.05,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );

        let spd_road = pools.velocities.get(u_road).unwrap().length();
        let spd_plains = pools.velocities.get(u_plains).unwrap().length();
        let spd_forest = pools.velocities.get(u_forest).unwrap().length();

        assert!(
            spd_road > spd_plains && spd_plains > spd_forest,
            "expected road > plains > forest speed, got road={spd_road}, plains={spd_plains}, forest={spd_forest}"
        );
        let ratio_road = spd_road / spd_plains;
        let ratio_forest = spd_forest / spd_plains;
        assert!(
            (ratio_road - ROAD_MOVE_SPEED_MULT / PLAINS_MOVE_SPEED_MULT).abs() < 0.05,
            "unexpected road speed ratio: {ratio_road}"
        );
        assert!(
            (ratio_forest - FOREST_MOVE_SPEED_MULT / PLAINS_MOVE_SPEED_MULT).abs() < 0.05,
            "unexpected forest speed ratio: {ratio_forest}"
        );
    }

    #[test]
    fn test_combat_damage_hills_bonus_and_forest_road_cover() {
        use crate::map::types_terrain::{
            FOREST_DAMAGE_TAKEN_MULT, HILLS_DAMAGE_DEALT_MULT, TileOverlay,
        };

        let (mut map, mut nations) = make_flat_combat_map(16, 12);
        // Lane A (y=2): Plains vs Plains baseline
        // Lane B (y=5): Hills attacker vs Plains defender
        map.cell_mut(6, 5).terrain = Terrain::Hills;
        // Lane C (y=8): Plains attacker vs Forest+Road defender
        map.cell_mut(7, 8).terrain = Terrain::Forest;
        map.cell_mut(7, 8).overlay = Some(TileOverlay::Road);

        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let make_duel = |pools: &mut UnitPools, y: usize| {
            let a = pools.spawn_unit(
                FactionId(0),
                map.cell_to_world_center(6, y) + vec2(3.0, 0.0),
                ArmyLink::Army(0),
            );
            let b = pools.spawn_unit(
                FactionId(1),
                map.cell_to_world_center(7, y) - vec2(3.0, 0.0),
                ArmyLink::Army(0),
            );
            pools.combat_states.insert(a, CombatState::Fighting(b));
            pools.combat_states.insert(b, CombatState::Fighting(a));
            (a, b)
        };

        let (_, def_base) = make_duel(&mut pools, 2);
        let (_, def_vs_hills) = make_duel(&mut pools, 5);
        let (_, def_forest_road) = make_duel(&mut pools, 8);

        let start_hp_base = pools.health.get(def_base).unwrap().hp;
        step_combat(
            0.05,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );

        let dmg_base = start_hp_base - pools.health.get(def_base).unwrap().hp;
        let dmg_vs_hills = start_hp_base - pools.health.get(def_vs_hills).unwrap().hp;
        let dmg_forest_road = start_hp_base - pools.health.get(def_forest_road).unwrap().hp;

        assert!(
            (dmg_vs_hills - dmg_base * HILLS_DAMAGE_DEALT_MULT).abs() < 0.01,
            "hills attacker should deal boosted damage (base={dmg_base}, hills={dmg_vs_hills})"
        );
        assert!(
            (dmg_forest_road - dmg_base * FOREST_DAMAGE_TAKEN_MULT).abs() < 0.01,
            "forest+road defender should keep forest cover (base={dmg_base}, forest_road={dmg_forest_road})"
        );
    }

    #[test]
    fn test_unreachable_island_holds_position_instead_of_ramming_shore() {
        use crate::map::grid::Region;

        let mut map = MapGrid::new(24, 10);
        // Island A: x in 1..=7, y in 2..=7; Island B: x in 16..=22, y in 2..=7; impassable Cliff wall in between.
        for y in 0..10 {
            for x in 0..24 {
                if (1..=7).contains(&x) && (2..=7).contains(&y) {
                    map.cell_mut(x, y).terrain = Terrain::Plains;
                    map.cell_mut(x, y).region_id = Some(0);
                } else if (16..=22).contains(&x) && (2..=7).contains(&y) {
                    map.cell_mut(x, y).terrain = Terrain::Plains;
                    map.cell_mut(x, y).region_id = Some(1);
                } else {
                    map.cell_mut(x, y).terrain = Terrain::Cliff;
                    map.cell_mut(x, y).region_id = None;
                }
            }
        }
        map.regions.push(Region {
            id: 0,
            center_cell: (4, 5),
            center_world: map.cell_to_world_center(4, 5),
            kind: RegionKind::Capital,
            owner: Some(FactionId(0)),
            supplied: true,
            stronghold_hp: 200.0,
            stronghold_max_hp: 200.0,
            mine_ramp: 0.0,
            cell_count: 42,
            landmass_id: 0,
            is_coastal: false,
            coastal_water_bodies: Vec::new(),
            port: None,
            connections: Vec::new(),
        });
        map.regions.push(Region {
            id: 1,
            center_cell: (19, 5),
            center_world: map.cell_to_world_center(19, 5),
            kind: RegionKind::Standard,
            owner: None,
            supplied: false,
            stronghold_hp: 60.0,
            stronghold_max_hp: 60.0,
            mine_ramp: 0.0,
            cell_count: 42,
            landmass_id: 1,
            is_coastal: false,
            coastal_water_bodies: Vec::new(),
            port: None,
            connections: Vec::new(),
        });

        map.nation_count = 1;
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        // Point Army 0 banner onto disconnected Island B.
        move_banner(&mut nations[0], 0, 1, &map);
        let start_pos = map.cell_to_world_center(7, 5);
        let soldier = pools.spawn_unit(FactionId(0), start_pos, ArmyLink::Army(0));

        // Step combat multiple times to rebuild the flow field and run steering.
        for _ in 0..10 {
            step_combat(
                0.05,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }

        assert!(
            !nations[0].armies[0]
                .flow_field
                .is_reachable_world(&map, start_pos),
            "soldier on disconnected Island A must see Island B target as unreachable"
        );
        let end_pos = *pools.positions.get(soldier).unwrap();
        assert!(
            end_pos.distance(start_pos) < 1.0,
            "unreachable soldier should hold position instead of ramming barrier (moved from {start_pos:?} to {end_pos:?})"
        );
    }

    #[test]
    fn test_water_crossing_modifiers_and_disembark_debuff_lifecycle() {
        use crate::map::grid::{PortSite, Region};
        use crate::map::types_terrain::{
            DEEP_WATER_MOVE_SPEED_MULT, SHALLOW_WATER_MOVE_SPEED_MULT, WATER_DAMAGE_DEALT_MULT,
            WATER_DAMAGE_TAKEN_MULT,
        };
        use crate::sim::army::move_banner_to_world;

        let (mut map, mut nations) = make_flat_combat_map(40, 16);
        // Lane y=3: Plains baseline
        // Lane y=7: ShallowWater
        // Lane y=11: DeepWater
        for x in 0..40 {
            map.cell_mut(x, 3).terrain = Terrain::Plains;
            map.cell_mut(x, 7).terrain = Terrain::ShallowWater;
            map.cell_mut(x, 11).terrain = Terrain::DeepWater;
        }

        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let target_world = map.cell_to_world_center(36, 3);
        move_banner_to_world(&mut nations[0], 0, target_world, &map, &mut pools);

        let u_plains = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 3),
            ArmyLink::Army(0),
        );
        let u_shallow = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 7),
            ArmyLink::Army(0),
        );
        let u_deep = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 11),
            ArmyLink::Army(0),
        );

        step_combat(
            0.05,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );

        let spd_plains = pools.velocities.get(u_plains).unwrap().length();
        let spd_shallow = pools.velocities.get(u_shallow).unwrap().length();
        let spd_deep = pools.velocities.get(u_deep).unwrap().length();
        assert!(
            (spd_shallow / spd_plains - SHALLOW_WATER_MOVE_SPEED_MULT).abs() < 0.05,
            "unexpected shallow water speed ratio: {}",
            spd_shallow / spd_plains
        );
        assert!(
            (spd_deep / spd_plains - DEEP_WATER_MOVE_SPEED_MULT).abs() < 0.05,
            "unexpected deep water speed ratio: {}",
            spd_deep / spd_plains
        );
        // Water units should have sparse-set disembark_debuff populated; land unit should not.
        assert!(pools.disembark_debuff.get(u_plains).is_none());
        assert!(pools.disembark_debuff.get(u_shallow).is_some());
        assert!(pools.disembark_debuff.get(u_deep).is_some());

        // Compare combat damage: Plains vs Plains, Water vs Water, Disembarking vs Plains.
        let mut pools2 = UnitPools::new();
        let mut combat2 = CombatWorld::new(map.world_width(), map.world_height());
        let a_p = pools2.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(10, 3),
            ArmyLink::Army(0),
        );
        let d_p = pools2.spawn_unit(
            FactionId(1),
            map.cell_to_world_center(10, 3) + vec2(4.0, 0.0),
            ArmyLink::Army(0),
        );
        let a_w = pools2.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(10, 11),
            ArmyLink::Army(0),
        );
        let d_w = pools2.spawn_unit(
            FactionId(1),
            map.cell_to_world_center(10, 11) + vec2(4.0, 0.0),
            ArmyLink::Army(0),
        );
        let a_d = pools2.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(16, 3),
            ArmyLink::Army(0),
        );
        let d_d = pools2.spawn_unit(
            FactionId(1),
            map.cell_to_world_center(16, 3) + vec2(4.0, 0.0),
            ArmyLink::Army(0),
        );
        let a_ds = pools2.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(22, 3),
            ArmyLink::Army(0),
        );
        let d_ds = pools2.spawn_unit(
            FactionId(1),
            map.cell_to_world_center(22, 3) + vec2(4.0, 0.0),
            ArmyLink::Army(0),
        );
        pools2
            .disembark_debuff
            .insert(d_d, DISEMBARK_DEBUFF_DURATION);
        pools2
            .disembark_debuff
            .insert(a_ds, DISEMBARK_DEBUFF_DURATION);
        pools2.combat_states.insert(a_p, CombatState::Fighting(d_p));
        pools2.combat_states.insert(d_p, CombatState::Fighting(a_p));
        pools2.combat_states.insert(a_w, CombatState::Fighting(d_w));
        pools2.combat_states.insert(d_w, CombatState::Fighting(a_w));
        pools2.combat_states.insert(a_d, CombatState::Fighting(d_d));
        pools2.combat_states.insert(d_d, CombatState::Fighting(a_d));
        pools2
            .combat_states
            .insert(a_ds, CombatState::Fighting(d_ds));
        pools2
            .combat_states
            .insert(d_ds, CombatState::Fighting(a_ds));

        let start_hp = pools2.health.get(d_p).unwrap().hp;
        step_combat(
            0.05,
            &mut map,
            &mut nations,
            &mut pools2,
            &mut combat2,
            &mut events,
        );

        let dmg_plains = start_hp - pools2.health.get(d_p).unwrap().hp;
        let dmg_water = start_hp - pools2.health.get(d_w).unwrap().hp;
        let dmg_vs_disembark = start_hp - pools2.health.get(d_d).unwrap().hp;
        let dmg_from_disembark = start_hp - pools2.health.get(d_ds).unwrap().hp;
        assert!(
            (dmg_water - dmg_plains * WATER_DAMAGE_DEALT_MULT * WATER_DAMAGE_TAKEN_MULT).abs()
                < 0.03,
            "unexpected water vs water damage (water={dmg_water}, plains={dmg_plains})"
        );
        assert!(
            (dmg_vs_disembark - dmg_plains * DISEMBARK_DAMAGE_TAKEN_MULT).abs() < 0.03,
            "disembarking defender should take 1.35x damage (got {dmg_vs_disembark}, plains={dmg_plains})"
        );
        assert!(
            (dmg_from_disembark - dmg_plains * DISEMBARK_DAMAGE_DEALT_MULT).abs() < 0.03,
            "disembarking attacker should deal 0.75x damage (got {dmg_from_disembark}, plains={dmg_plains})"
        );

        // Expire disembark debuff over 3.5s+.
        for _ in 0..80 {
            step_combat(
                0.05,
                &mut map,
                &mut nations,
                &mut pools2,
                &mut combat2,
                &mut events,
            );
        }
        assert!(
            pools2.disembark_debuff.get(d_d).is_none(),
            "disembark_debuff should expire and be removed from SparseSet"
        );

        // Landing in a friendly built-Port region clears disembark_debuff immediately.
        map.regions.push(Region {
            id: 1,
            center_cell: (2, 1),
            center_world: map.cell_to_world_center(2, 1),
            kind: RegionKind::Standard,
            owner: Some(FactionId(0)),
            supplied: true,
            stronghold_hp: 100.0,
            stronghold_max_hp: 100.0,
            mine_ramp: 0.0,
            cell_count: 1,
            landmass_id: 0,
            is_coastal: true,
            coastal_water_bodies: vec![0],
            port: Some(PortSite {
                cell: (2, 1),
                world: map.cell_to_world_center(2, 1),
                water_body_id: 0,
                built: true,
            }),
            connections: Vec::new(),
        });
        map.cell_mut(2, 1).terrain = Terrain::Plains;
        map.cell_mut(2, 1).region_id = Some(1);
        let u_port = pools2.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(2, 1),
            ArmyLink::Army(0),
        );
        pools2
            .disembark_debuff
            .insert(u_port, DISEMBARK_DEBUFF_DURATION);
        step_combat(
            0.05,
            &mut map,
            &mut nations,
            &mut pools2,
            &mut combat2,
            &mut events,
        );
        assert!(
            pools2.disembark_debuff.get(u_port).is_none(),
            "friendly built-Port region should clear disembark_debuff immediately"
        );

        // Despawning a debuffed unit keeps SparseSet leak-free.
        pools2.queue_despawn(u_deep);
        pools2.flush_despawns();
        pools2.audit_no_leaks();
    }
}
