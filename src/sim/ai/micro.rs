use coffeebean::toolkit::prelude::{Rect, Vec2, vec2};

use crate::balance::{MAX_CHASE_DISTANCE, RETREAT_ARRIVE_RADIUS, UNSUPPLIED_DAMAGE_MULTIPLIER};
use crate::config::MAX_FACTIONS;
use crate::map::grid::{MapGrid, Terrain};
use crate::map::types_terrain::{
    DISEMBARK_DAMAGE_DEALT_MULT, DISEMBARK_DAMAGE_TAKEN_MULT, DISEMBARK_MOVE_SPEED_MULT,
};
use crate::sim::army::NationState;
use crate::sim::combat::{CombatWorld, PendingDamage};
use crate::sim::ecs::{
    ArmyLink, CombatState, SOLDIER_AGGRO_RADIUS, SOLDIER_ATTACK_COOLDOWN, SOLDIER_ATTACK_DAMAGE,
    SOLDIER_ATTACK_RANGE, SOLDIER_MOVE_SPEED, UnitPools,
};

const SEPARATION_DIAMETER: f32 = 7.0;
const BANNER_HOLD_RADIUS: f32 = 42.0;

pub(crate) fn is_passable_world(map: &MapGrid, pos: Vec2) -> bool {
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

/// Runs staggered target acquisition, 4-state Micro AI FSM steering, melee damage queueing,
/// and soft separation for all live soldiers. Leaves `combat.next_positions` populated.
pub fn step_micro_ai(
    dt: f32,
    map: &MapGrid,
    nations: &[NationState],
    pools: &mut UnitPools,
    combat: &mut CombatWorld,
) {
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
}
