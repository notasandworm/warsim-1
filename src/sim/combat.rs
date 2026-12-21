use coffeebean::toolkit::prelude::{EntityId, EventQueue, Rect, SpatialGrid, Vec2, vec2};

use crate::app::{WORLD_HEIGHT, WORLD_WIDTH};
use crate::map::flow_field::FlowField;
use crate::map::grid::{FACTION_COUNT, FactionId, MapGrid, RegionKind};
use crate::sim::army::NationState;
use crate::sim::ecs::{ArmyLink, CombatState, UnitKind, UnitPools};
use crate::sim::events::GameEvent;

const SEP_GRID_CELL: f32 = 12.0;
const TARGET_GRID_CELL: f32 = 96.0;
const SEPARATION_DIAMETER: f32 = 7.0;
const BANNER_HOLD_RADIUS: f32 = 42.0;
const BANNER_LEASH_RADIUS: f32 = 155.0;
const RETREAT_ARRIVE_RADIUS: f32 = 36.0;
const SIEGE_RADIUS: f32 = 44.0;
const SIEGE_DPS_PER_UNIT: f32 = 4.5;
const SIEGE_DPS_CAP: f32 = 36.0;
const STRONGHOLD_REGEN_DURATION: f32 = 20.0;
const STRONGHOLD_CAPTURE_HP_RATIO: f32 = 0.30;
const DEFAULT_STRONGHOLD_MAX_HP: f32 = 100.0;
const CAPITAL_MAX_HP: f32 = 200.0;
const TRACER_TTL: f32 = 0.14;

#[derive(Clone, Copy, Debug)]
pub struct ArrowTracer {
    pub start: Vec2,
    pub end: Vec2,
    pub ttl: f32,
    pub faction: FactionId,
}

pub struct CombatWorld {
    sep_grid: SpatialGrid<EntityId>,
    target_grids: [SpatialGrid<EntityId>; FACTION_COUNT],
    pub tracers: Vec<ArrowTracer>,
    pub tick: u64,
    query_buf: Vec<EntityId>,
}

impl CombatWorld {
    pub fn new() -> Self {
        let bounds = Rect::new(0.0, 0.0, WORLD_WIDTH, WORLD_HEIGHT);
        Self {
            sep_grid: SpatialGrid::new(bounds, SEP_GRID_CELL),
            target_grids: [
                SpatialGrid::new(bounds, TARGET_GRID_CELL),
                SpatialGrid::new(bounds, TARGET_GRID_CELL),
                SpatialGrid::new(bounds, TARGET_GRID_CELL),
                SpatialGrid::new(bounds, TARGET_GRID_CELL),
            ],
            tracers: Vec::new(),
            tick: 0,
            query_buf: Vec::with_capacity(64),
        }
    }
}

impl Default for CombatWorld {
    fn default() -> Self {
        Self::new()
    }
}

fn is_passable_world(map: &MapGrid, pos: Vec2) -> bool {
    match map.world_to_cell(pos) {
        Some((cx, cy)) => map.cell(cx, cy).terrain.is_passable(),
        None => false,
    }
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

struct PendingDamage {
    target: EntityId,
    amount: f32,
}

/// Runs one fixed simulation step of flow-field updates, spatial grid rebuilds,
/// staggered target acquisition, 4-state unit micro AI, and Stronghold siege/regen.
pub fn step_combat(
    dt: f32,
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    combat: &mut CombatWorld,
    events: &mut EventQueue<GameEvent>,
) {
    combat.tick = combat.tick.wrapping_add(1);

    // Decay visual arrow tracers.
    for tracer in &mut combat.tracers {
        tracer.ttl -= dt;
    }
    combat.tracers.retain(|t| t.ttl > 0.0);

    // 1. Recompute dirty Army flow fields (only when Banner moved).
    for nation in nations.iter_mut() {
        for army in &mut nation.armies {
            if army.flow_dirty {
                army.flow_field = FlowField::compute(map, army.banner_region);
                army.flow_dirty = false;
            }
        }
    }

    // 2. Rebuild separation and faction-bucketed target grids.
    combat.sep_grid.clear();
    for g in &mut combat.target_grids {
        g.clear();
    }

    let live_ids: Vec<EntityId> = pools.units.iter().map(|(id, _)| id).collect();
    for &id in &live_ids {
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let Some(&unit) = pools.units.get(id) else {
            continue;
        };
        let aabb = Rect::new(pos.x - 4.0, pos.y - 4.0, 8.0, 8.0);
        combat.sep_grid.insert(id, aabb);
        let fi = unit.faction.index();
        if fi < FACTION_COUNT {
            combat.target_grids[fi].insert(id, aabb);
        }
    }

    // 3. Staggered target acquisition + 4-state Micro AI FSM + soft separation.
    let mut pending_damage: Vec<PendingDamage> = Vec::new();
    let mut next_positions: Vec<(EntityId, Vec2, Vec2)> = Vec::with_capacity(live_ids.len());
    let mut next_states: Vec<(EntityId, CombatState)> = Vec::new();

    for &id in &live_ids {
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

        let fi = unit.faction.index();
        let (anchor_pos, flow_dir) = match link {
            ArmyLink::Army(a_idx) => {
                if let Some(army) = nations.get(fi).and_then(|n| n.armies.get(a_idx)) {
                    (army.banner_world, army.flow_field.sample_world(map, pos))
                } else {
                    (pos, Vec2::ZERO)
                }
            }
            ArmyLink::Reserve => {
                let cap_pos = nations
                    .get(fi)
                    .map(|n| map.region(n.capital_region).center_world)
                    .unwrap_or(pos);
                let dir = (cap_pos - pos).normalize_or_zero();
                (cap_pos, dir)
            }
        };

        // Drop invalid/dead targets.
        match state {
            CombatState::Engaging(t) | CombatState::Fighting(t) => {
                let valid = pools.allocator.is_alive(t)
                    && pools.units.get(t).is_some_and(|u| u.faction != unit.faction);
                if !valid {
                    state = CombatState::Marching;
                }
            }
            CombatState::Marching | CombatState::Retreating => {}
        }

        // Banner leash: drop chase if pulled far away from Banner.
        if matches!(link, ArmyLink::Army(_))
            && matches!(state, CombatState::Engaging(_) | CombatState::Fighting(_))
            && pos.distance_squared(anchor_pos) > BANNER_LEASH_RADIUS * BANNER_LEASH_RADIUS
        {
            state = CombatState::Marching;
        }

        // Staggered target acquisition (every 10 ticks per entity slot).
        let should_acquire = state == CombatState::Marching
            && (combat.tick % 10 == (id.index as u64 % 10));
        if should_acquire {
            let aggro = unit.kind.aggro_radius();
            let search = Rect::new(pos.x - aggro, pos.y - aggro, aggro * 2.0, aggro * 2.0);
            let mut best_target = None;
            let mut best_score = f32::INFINITY;

            for enemy_fi in 0..FACTION_COUNT {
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
                    let Some(&cunit) = pools.units.get(cand) else {
                        continue;
                    };
                    let d = pos.distance(cpos);
                    if d > aggro {
                        continue;
                    }
                    // Swordsmen naturally bias toward flanking Archers.
                    let bias = if unit.kind == UnitKind::Swordsman && cunit.kind == UnitKind::Archer
                    {
                        0.75
                    } else {
                        1.0
                    };
                    let score = d * bias;
                    if score < best_score {
                        best_score = score;
                        best_target = Some(cand);
                    }
                }
            }

            if let Some(t) = best_target {
                state = CombatState::Engaging(t);
            }
        }

        // 4-state Micro AI steering and attack logic.
        let mut desired_vel = Vec2::ZERO;
        let speed = unit.kind.move_speed();
        let range = unit.kind.attack_range();

        match state {
            CombatState::Retreating => {
                let to_anchor = anchor_pos - pos;
                if to_anchor.length() <= RETREAT_ARRIVE_RADIUS {
                    state = CombatState::Marching;
                } else {
                    let dir = if flow_dir.length_squared() > 0.01 {
                        flow_dir
                    } else {
                        to_anchor.normalize_or_zero()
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
                    } else {
                        to_anchor.normalize_or_zero()
                    };
                    desired_vel = dir * speed;
                } else if dist > 12.0 {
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
                if let (Some(&tpos), Some(&tunit)) =
                    (pools.positions.get(target), pools.units.get(target))
                {
                    let to_target = tpos - pos;
                    let dist = to_target.length();
                    if dist > range * 1.25 {
                        state = CombatState::Engaging(target);
                    } else {
                        if atk_timer <= 0.0 {
                            let dmg = unit.kind.attack_damage()
                                * unit.kind.counter_multiplier(tunit.kind);
                            pending_damage.push(PendingDamage {
                                target,
                                amount: dmg,
                            });
                            atk_timer = unit.kind.attack_cooldown();
                            if unit.kind == UnitKind::Archer {
                                combat.tracers.push(ArrowTracer {
                                    start: pos,
                                    end: tpos,
                                    ttl: TRACER_TTL,
                                    faction: unit.faction,
                                });
                            }
                        } else if unit.kind == UnitKind::Archer && dist < range * 0.65 {
                            // Archers kite back while on cooldown when enemies close in.
                            desired_vel = -to_target.normalize_or_zero() * (speed * 0.6);
                        }
                    }
                } else {
                    state = CombatState::Marching;
                }
            }
        }

        // Soft local separation via 12x12 SpatialGrid.
        let mut sep = Vec2::ZERO;
        let my_weight = unit.kind.separation_weight();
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
                let other_weight = pools
                    .units
                    .get(other)
                    .map(|u| u.kind.separation_weight())
                    .unwrap_or(1.0);
                let push = (SEPARATION_DIAMETER - dist) / SEPARATION_DIAMETER;
                sep += (diff / dist) * push * 42.0 * (other_weight / my_weight);
            }
        }

        let vel = desired_vel + sep;
        let new_pos = slide_move(map, pos, vel * dt);
        next_positions.push((id, new_pos, vel));
        next_states.push((id, state));
        pools.attack_timers.insert(id, atk_timer);
    }

    for (id, pos, vel) in next_positions {
        pools.positions.insert(id, pos);
        pools.velocities.insert(id, vel);
    }
    for (id, state) in next_states {
        pools.combat_states.insert(id, state);
    }

    // 4. Apply combat damage and despawn dead units.
    for dmg in pending_damage {
        if let Some(hp) = pools.health.get_mut(dmg.target) {
            hp.hp -= dmg.amount;
            if hp.hp <= 0.0 {
                pools.queue_despawn(dmg.target);
            }
        }
    }
    pools.flush_despawns();

    // 5. Stronghold siege, capture (30% HP reset), and 20s regen when region is clear.
    let region_count = map.regions.len();
    let mut enemy_in_region = vec![false; region_count];
    let mut besiegers: Vec<[u16; FACTION_COUNT]> = vec![[0; FACTION_COUNT]; region_count];

    for (id, unit) in pools.units.iter() {
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let Some(rid) = map.region_at_world(pos) else {
            continue;
        };
        let reg = map.region(rid);
        if reg.owner != Some(unit.faction) {
            enemy_in_region[rid as usize] = true;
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
                if fi < FACTION_COUNT {
                    besiegers[rid as usize][fi] = besiegers[rid as usize][fi].saturating_add(1);
                }
            }
        }
    }

    let mut supply_dirty = false;
    for rid in 0..region_count {
        let counts = besiegers[rid];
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
                && !enemy_in_region[rid]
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
        events.send(GameEvent::SupplyUpdated);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::{init_nations, move_banner};

    #[test]
    fn test_rock_paper_scissors_counter_bonus_outcomes() {
        assert!((UnitKind::Spearman.counter_multiplier(UnitKind::Swordsman) - 1.4).abs() < 1e-4);
        assert!((UnitKind::Swordsman.counter_multiplier(UnitKind::Archer) - 1.4).abs() < 1e-4);
        assert!((UnitKind::Archer.counter_multiplier(UnitKind::Spearman) - 1.4).abs() < 1e-4);
        assert!((UnitKind::Swordsman.counter_multiplier(UnitKind::Spearman) - 1.0).abs() < 1e-4);

        // Duel verification: Spearman beats Swordsman with HP remaining.
        let mut map = generate_map(10);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new();
        let mut events = EventQueue::new();

        let cap_region = nations[0].capital_region;
        let arena = map.region(cap_region).center_world;
        move_banner(&mut nations[0], 0, cap_region, &map);
        move_banner(&mut nations[1], 0, cap_region, &map);

        let sp = pools.spawn_unit(FactionId(0), UnitKind::Spearman, arena, ArmyLink::Army(0));
        let sw = pools.spawn_unit(FactionId(1), UnitKind::Swordsman, arena + vec2(8.0, 0.0), ArmyLink::Army(0));
        pools.combat_states.insert(sp, CombatState::Fighting(sw));
        pools.combat_states.insert(sw, CombatState::Fighting(sp));

        for _ in 0..400 {
            if !pools.allocator.is_alive(sp) || !pools.allocator.is_alive(sw) {
                break;
            }
            step_combat(1.0 / 60.0, &mut map, &mut nations, &mut pools, &mut combat, &mut events);
        }

        assert!(pools.allocator.is_alive(sp), "spearman should defeat swordsman");
        assert!(!pools.allocator.is_alive(sw), "swordsman should be defeated");
        pools.audit_no_leaks();
    }

    #[test]
    fn test_stronghold_capture_30_percent_reset_and_20s_regen() {
        let mut map = generate_map(19);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new();
        let mut events = EventQueue::new();

        let target = map.regions.iter().find(|r| r.owner.is_none()).unwrap().id;
        let center = map.region(target).center_world;
        move_banner(&mut nations[0], 0, target, &map);

        // Spawn 6 besiegers right on the neutral Stronghold.
        for i in 0..6 {
            let offset = vec2((i as f32 - 2.5) * 4.0, 0.0);
            pools.spawn_unit(FactionId(0), UnitKind::Swordsman, center + offset, ArmyLink::Army(0));
        }

        for _ in 0..300 {
            if map.region(target).owner == Some(FactionId(0)) {
                break;
            }
            step_combat(1.0 / 60.0, &mut map, &mut nations, &mut pools, &mut combat, &mut events);
        }

        let reg = map.region(target);
        assert_eq!(reg.owner, Some(FactionId(0)), "stronghold should be captured");
        assert!(
            (reg.stronghold_hp - reg.stronghold_max_hp * 0.30).abs() < 2.0,
            "captured stronghold should reset to ~30% HP"
        );

        events.flip();
        assert!(events.iter().any(|e| matches!(
            e,
            GameEvent::RegionCaptured { region_id, new_owner: FactionId(0), .. } if *region_id == target
        )));

        // Move besiegers out (wait - they now own it so it is clear of enemies!) and regen 20s.
        let dt = 0.5;
        for _ in 0..42 {
            step_combat(dt, &mut map, &mut nations, &mut pools, &mut combat, &mut events);
        }
        let reg_after = map.region(target);
        assert!(
            (reg_after.stronghold_hp - reg_after.stronghold_max_hp).abs() < 0.01,
            "stronghold should regenerate to 100% HP after ~20s with no enemies"
        );
    }
}
