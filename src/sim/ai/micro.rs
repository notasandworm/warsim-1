use coffeebean::toolkit::prelude::{Rect, Vec2, vec2};

use crate::balance::{
    BANNER_HOLD_RADIUS, BANNER_SETTLE_RADIUS, BANNER_SETTLE_SPEED_MULT, CHASE_ENGAGE_TIMEOUT,
    CHASE_ORIGIN_LEASH, HOLD_DEFEND_AGGRO_RADIUS, HOLD_DEFEND_LEASH_RADIUS,
    HOLD_MARCH_AGGRO_RADIUS, HOLD_MARCH_DROP_RADIUS, MANIPLE_FACING_TURN_RATE, MAX_CHASE_DISTANCE,
    MELEE_DISENGAGE_RANGE_MULT, SEPARATION_DIAMETER, SEPARATION_PUSH_STRENGTH,
    STARVING_DAMAGE_MULTIPLIER, STARVING_MOVE_SPEED_MULT, TARGET_ACQUIRE_STRIDE_TICKS,
    UNSUPPLIED_DAMAGE_MULTIPLIER,
};
use crate::config::MAX_FACTIONS;
use crate::map::grid::{MapGrid, Terrain};
use crate::map::types_terrain::{
    DISEMBARK_DAMAGE_DEALT_MULT, DISEMBARK_DAMAGE_TAKEN_MULT, DISEMBARK_MOVE_SPEED_MULT,
};
use crate::sim::army::{ArmyOrder, ArmyStance, NationState};
use crate::sim::combat::{CombatWorld, PendingDamage};
use crate::sim::ecs::{
    ArmyLink, CombatState, SOLDIER_AGGRO_RADIUS, SOLDIER_ATTACK_COOLDOWN, SOLDIER_ATTACK_DAMAGE,
    SOLDIER_ATTACK_RANGE, SOLDIER_MOVE_SPEED, UnitPools,
};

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

/// Runs staggered target acquisition, 3-state stance-aware Micro AI FSM steering,
/// melee damage queueing, and soft separation for all live soldiers.
/// Leaves `combat.next_positions` populated.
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
        let (
            anchor_pos,
            flow_dir,
            flow_reachable,
            army_supplied,
            army_starving,
            army_disengaging,
            effective_stance,
        ) = match link {
            ArmyLink::Army(a_idx) => {
                if let Some(army) = nations.get(fi).and_then(|n| n.armies.get(a_idx)) {
                    let eff_stance = match army.order {
                        ArmyOrder::Intercept { .. } => ArmyStance::Chase,
                        ArmyOrder::Region(_) => army.stance,
                    };
                    (
                        army.banner_world,
                        army.flow_field.sample_world(map, pos),
                        army.flow_field.is_reachable_world(map, pos),
                        army.supplied,
                        army.is_starving(),
                        army.disengage_timer > 0.0,
                        eff_stance,
                    )
                } else {
                    (pos, Vec2::ZERO, false, true, false, false, ArmyStance::Hold)
                }
            }
            ArmyLink::Reserve => {
                let cap_pos = nations
                    .get(fi)
                    .map(|n| map.region(n.capital_region).center_world)
                    .unwrap_or(pos);
                let dir = (cap_pos - pos).normalize_or_zero();
                (cap_pos, dir, true, true, false, false, ArmyStance::Hold)
            }
        };

        // Drop invalid, dead, cliff-blocked, or out-of-stance-leash targets.
        match state {
            CombatState::Engaging(t) | CombatState::Fighting(t) => {
                let base_valid = !army_disengaging
                    && pools.allocator.is_alive(t)
                    && pools
                        .units
                        .get(t)
                        .is_some_and(|u| u.faction != unit.faction);
                let valid = if base_valid
                    && let Some(&tpos) = pools.positions.get(t)
                    && has_clear_path(map, pos, tpos)
                {
                    match effective_stance {
                        ArmyStance::Hold => {
                            let near_banner = pos.distance_squared(anchor_pos)
                                <= HOLD_DEFEND_LEASH_RADIUS * HOLD_DEFEND_LEASH_RADIUS;
                            if near_banner {
                                tpos.distance_squared(anchor_pos)
                                    <= HOLD_DEFEND_LEASH_RADIUS * HOLD_DEFEND_LEASH_RADIUS
                                    && pos.distance_squared(tpos)
                                        <= MAX_CHASE_DISTANCE * MAX_CHASE_DISTANCE
                            } else {
                                pos.distance_squared(tpos)
                                    <= HOLD_MARCH_DROP_RADIUS * HOLD_MARCH_DROP_RADIUS
                            }
                        }
                        ArmyStance::Chase => {
                            let in_range = pos.distance_squared(tpos)
                                <= MAX_CHASE_DISTANCE * MAX_CHASE_DISTANCE;
                            if !in_range {
                                false
                            } else if matches!(state, CombatState::Engaging(_)) {
                                let engage_timer =
                                    pools.engage_timers.get(id).copied().unwrap_or(0.0) + dt;
                                let over_timeout = engage_timer > CHASE_ENGAGE_TIMEOUT;
                                let over_origin = pools.engage_origins.get(id).is_some_and(|&o| {
                                    pos.distance_squared(o)
                                        > CHASE_ORIGIN_LEASH * CHASE_ORIGIN_LEASH
                                });
                                if over_timeout || over_origin {
                                    false
                                } else {
                                    pools.engage_timers.insert(id, engage_timer);
                                    true
                                }
                            } else {
                                true
                            }
                        }
                    }
                } else {
                    false
                };

                if !valid {
                    state = CombatState::Marching;
                    pools.engage_origins.remove(id);
                    pools.engage_timers.remove(id);
                }
            }
            CombatState::Marching => {}
        }

        // Staggered target acquisition (every 10 ticks per entity slot).
        let should_acquire = !army_disengaging
            && state == CombatState::Marching
            && (combat.tick % TARGET_ACQUIRE_STRIDE_TICKS
                == (id.index as u64 % TARGET_ACQUIRE_STRIDE_TICKS));
        if should_acquire {
            let at_banner =
                pos.distance_squared(anchor_pos) <= BANNER_HOLD_RADIUS * BANNER_HOLD_RADIUS;
            let aggro = match effective_stance {
                ArmyStance::Chase => SOLDIER_AGGRO_RADIUS,
                ArmyStance::Hold => {
                    if at_banner {
                        HOLD_DEFEND_AGGRO_RADIUS
                    } else {
                        HOLD_MARCH_AGGRO_RADIUS
                    }
                }
            };
            let enforce_banner_leash = effective_stance == ArmyStance::Hold && at_banner;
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
                    if enforce_banner_leash
                        && cpos.distance_squared(anchor_pos)
                            > HOLD_DEFEND_LEASH_RADIUS * HOLD_DEFEND_LEASH_RADIUS
                    {
                        continue;
                    }
                    let d = pos.distance(cpos);
                    if d <= aggro && d < best_dist && has_clear_path(map, pos, cpos) {
                        best_dist = d;
                        best_target = Some(cand);
                    }
                }
            }

            if let Some(t) = best_target {
                state = CombatState::Engaging(t);
                pools.engage_origins.insert(id, pos);
                pools.engage_timers.insert(id, 0.0);
            }
        }

        // 3-state Micro AI steering and attack logic.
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
        if army_starving {
            speed *= STARVING_MOVE_SPEED_MULT;
        }
        let range = SOLDIER_ATTACK_RANGE;

        match state {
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
                } else if flow_reachable && dist > BANNER_SETTLE_RADIUS {
                    desired_vel = to_anchor.normalize_or_zero() * (speed * BANNER_SETTLE_SPEED_MULT);
                }
            }
            CombatState::Engaging(target) => {
                if let Some(&tpos) = pools.positions.get(target) {
                    let to_target = tpos - pos;
                    let dist = to_target.length();
                    if dist <= range {
                        state = CombatState::Fighting(target);
                        pools.engage_timers.remove(id);
                    } else {
                        desired_vel = to_target.normalize_or_zero() * speed;
                    }
                } else {
                    state = CombatState::Marching;
                    pools.engage_origins.remove(id);
                    pools.engage_timers.remove(id);
                }
            }
            CombatState::Fighting(target) => {
                if let Some(&tpos) = pools.positions.get(target) {
                    let to_target = tpos - pos;
                    let dist = to_target.length();
                    if dist > range * MELEE_DISENGAGE_RANGE_MULT {
                        state = CombatState::Engaging(target);
                        pools.engage_origins.insert(id, pos);
                        pools.engage_timers.insert(id, 0.0);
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
                        let strength = pools.alive_soldiers(id).max(1) as f32;
                        let mut dmg = SOLDIER_ATTACK_DAMAGE
                            * strength
                            * unit_props.damage_dealt_mult
                            * target_props.damage_taken_mult;
                        if unit_disembarking {
                            dmg *= DISEMBARK_DAMAGE_DEALT_MULT;
                        }
                        if target_disembarking {
                            dmg *= DISEMBARK_DAMAGE_TAKEN_MULT;
                        }
                        if army_starving {
                            dmg *= STARVING_DAMAGE_MULTIPLIER;
                        } else if !army_supplied {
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
                    pools.engage_origins.remove(id);
                    pools.engage_timers.remove(id);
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
                sep += (diff / dist) * push * SEPARATION_PUSH_STRENGTH;
            }
        }

        let vel = desired_vel + sep;
        let target_dir = match state {
            CombatState::Engaging(t) | CombatState::Fighting(t) => pools
                .positions
                .get(t)
                .map(|&tpos| (tpos - pos).normalize_or_zero())
                .unwrap_or(Vec2::ZERO),
            CombatState::Marching => {
                if desired_vel.length_squared() > 4.0 {
                    desired_vel.normalize()
                } else if vel.length_squared() > 9.0 {
                    vel.normalize()
                } else {
                    Vec2::ZERO
                }
            }
        };
        if target_dir.length_squared() > 0.01 {
            let cur = pools.facings.get(id).copied().unwrap_or(Vec2::X);
            let blend = (MANIPLE_FACING_TURN_RATE * dt).clamp(0.0, 1.0);
            let next = cur.lerp(target_dir, blend);
            let facing = if next.length_squared() > 0.001 {
                next.normalize()
            } else {
                target_dir
            };
            pools.facings.insert(id, facing);
        }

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::grid::{FactionId, Region, RegionKind};
    use crate::sim::army::{init_nations, move_banner, order_intercept, set_faction_stance};
    use crate::sim::combat::step_combat;
    use coffeebean::toolkit::prelude::EventQueue;

    fn make_flat_micro_map(width: usize, height: usize) -> (MapGrid, Vec<NationState>) {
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
            fort: false,
            has_road: false,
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
        map.regions.push(Region {
            id: 1,
            center_cell: (width - 3, height / 2),
            center_world: map.cell_to_world_center(width - 3, height / 2),
            kind: RegionKind::Capital,
            owner: Some(FactionId(1)),
            supplied: true,
            fort: false,
            has_road: false,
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
        map.nation_count = 2;
        let nations = init_nations(&map);
        (map, nations)
    }

    #[test]
    fn test_hold_marching_ignores_midrange_enemy_and_drops_chase_past_contact() {
        let (mut map, mut nations) = make_flat_micro_map(60, 20);
        set_faction_stance(&mut nations[0], ArmyStance::Hold);
        set_faction_stance(&mut nations[1], ArmyStance::Hold);

        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        // Army 0 banner is far east so soldier is in marching mode (> BANNER_HOLD_RADIUS).
        move_banner(&mut nations[0], 0, 1, &map);
        let banner1 = map.cell_to_world_center(5, 10);
        nations[1].armies[0].banner_world = banner1;
        nations[1].armies[0].banner_cell = (5, 10);

        let friendly = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(15, 10),
            ArmyLink::Army(0),
        );
        // Mid-range enemy 50px south: Hold marching must ignore it.
        let mid_enemy = pools.spawn_unit(
            FactionId(1),
            map.cell_to_world_center(15, 10) + vec2(0.0, 50.0),
            ArmyLink::Army(0),
        );

        for _ in 0..12 {
            // Keep enemy pinned so it doesn't drift closer.
            pools
                .positions
                .insert(mid_enemy, map.cell_to_world_center(15, 10) + vec2(0.0, 50.0));
            step_combat(
                1.0 / 60.0,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }
        assert_eq!(
            pools.combat_states.get(friendly),
            Some(&CombatState::Marching),
            "Hold marching unit should ignore mid-range enemy at 50px"
        );

        // Place a close blocker 18px ahead (< HOLD_MARCH_AGGRO_RADIUS = 26px).
        let fpos = *pools.positions.get(friendly).unwrap();
        let close_pos = fpos + vec2(18.0, 0.0);
        pools.positions.insert(mid_enemy, close_pos);
        for _ in 0..12 {
            let cur_fpos = *pools.positions.get(friendly).unwrap();
            if matches!(
                pools.combat_states.get(friendly),
                Some(CombatState::Engaging(_)) | Some(CombatState::Fighting(_))
            ) {
                break;
            }
            pools.positions.insert(mid_enemy, cur_fpos + vec2(18.0, 0.0));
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
            matches!(
                pools.combat_states.get(friendly),
                Some(CombatState::Engaging(_)) | Some(CombatState::Fighting(_))
            ),
            "Hold marching unit should engage close blocker at 18px"
        );

        // Move the blocker out to 38px (> HOLD_MARCH_DROP_RADIUS = 30px) -> drops immediately.
        let cur_fpos = *pools.positions.get(friendly).unwrap();
        pools
            .positions
            .insert(mid_enemy, cur_fpos + vec2(38.0, 0.0));
        step_combat(
            1.0 / 60.0,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );
        assert_eq!(
            pools.combat_states.get(friendly),
            Some(&CombatState::Marching),
            "Hold marching unit must drop target once enemy moves past contact drop radius"
        );
        pools.audit_no_leaks();
    }

    #[test]
    fn test_hold_defends_banner_perimeter_without_being_kited_away() {
        let (mut map, mut nations) = make_flat_micro_map(50, 20);
        set_faction_stance(&mut nations[0], ArmyStance::Hold);
        set_faction_stance(&mut nations[1], ArmyStance::Hold);

        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let banner_pos = map.region(0).center_world;
        let friendly = pools.spawn_unit(FactionId(0), banner_pos, ArmyLink::Army(0));
        // Enemy within HOLD_DEFEND_AGGRO_RADIUS (48px < 56px).
        let enemy = pools.spawn_unit(FactionId(1), banner_pos + vec2(48.0, 0.0), ArmyLink::Army(0));

        for _ in 0..12 {
            pools
                .positions
                .insert(enemy, banner_pos + vec2(48.0, 0.0));
            step_combat(
                1.0 / 60.0,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
            if matches!(
                pools.combat_states.get(friendly),
                Some(CombatState::Engaging(_))
            ) {
                break;
            }
        }
        assert_eq!(
            pools.combat_states.get(friendly),
            Some(&CombatState::Engaging(enemy)),
            "stationed Hold unit should defend its Banner perimeter at 48px"
        );

        // Move enemy outside HOLD_DEFEND_LEASH_RADIUS (74px > 64px) -> drops chase.
        pools
            .positions
            .insert(enemy, banner_pos + vec2(74.0, 0.0));
        step_combat(
            1.0 / 60.0,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );
        assert_eq!(
            pools.combat_states.get(friendly),
            Some(&CombatState::Marching),
            "stationed Hold unit must drop target when enemy exits Banner defense leash"
        );
        pools.audit_no_leaks();
    }

    #[test]
    fn test_chase_engages_wide_and_drops_after_timeout_without_leaks() {
        let (mut map, mut nations) = make_flat_micro_map(60, 20);
        set_faction_stance(&mut nations[0], ArmyStance::Chase);
        set_faction_stance(&mut nations[1], ArmyStance::Hold);

        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        move_banner(&mut nations[0], 0, 1, &map);
        let start_pos = map.cell_to_world_center(12, 10);
        let friendly = pools.spawn_unit(FactionId(0), start_pos, ArmyLink::Army(0));
        let enemy = pools.spawn_unit(FactionId(1), start_pos + vec2(60.0, 0.0), ArmyLink::Army(0));

        // Let unit acquire the enemy at 60px (< SOLDIER_AGGRO_RADIUS = 76px).
        for _ in 0..12 {
            let fpos = *pools.positions.get(friendly).unwrap();
            pools.positions.insert(enemy, fpos + vec2(60.0, 0.0));
            step_combat(
                1.0 / 60.0,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
            if matches!(
                pools.combat_states.get(friendly),
                Some(CombatState::Engaging(_))
            ) {
                break;
            }
        }
        assert_eq!(
            pools.combat_states.get(friendly),
            Some(&CombatState::Engaging(enemy)),
            "Chase unit should acquire enemy at 60px"
        );

        // Keep enemy perpetually 60px ahead for > CHASE_ENGAGE_TIMEOUT (2.5s) so it never enters melee.
        let dt = 0.05;
        for _ in 0..60 {
            let fpos = *pools.positions.get(friendly).unwrap();
            pools.positions.insert(enemy, fpos + vec2(60.0, 0.0));
            step_combat(
                dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
            if pools.combat_states.get(friendly) == Some(&CombatState::Marching) {
                break;
            }
        }

        assert_eq!(
            pools.combat_states.get(friendly),
            Some(&CombatState::Marching),
            "Chase unit should drop endless pursuit after CHASE_ENGAGE_TIMEOUT"
        );
        assert!(
            pools.engage_origins.get(friendly).is_none()
                && pools.engage_timers.get(friendly).is_none(),
            "chase tracking sparse sets must clear when target drops"
        );
        pools.audit_no_leaks();
    }

    #[test]
    fn test_intercept_temporarily_uses_chase_while_preserving_saved_hold_stance() {
        let (mut map, mut nations) = make_flat_micro_map(60, 20);
        set_faction_stance(&mut nations[0], ArmyStance::Hold);

        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        // Friendly unit starts far from its Intercept target banner so it is marching.
        let friendly = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(10, 10),
            ArmyLink::Army(0),
        );
        let enemy_pos = map.cell_to_world_center(10, 10) + vec2(55.0, 0.0);
        let enemy_in_field = pools.spawn_unit(FactionId(1), enemy_pos, ArmyLink::Army(0));
        recount_rosters_local(&mut nations, &pools);

        order_intercept(&mut nations[0], 0, FactionId(1), 0, enemy_pos, &map);
        assert_eq!(nations[0].armies[0].stance, ArmyStance::Hold);

        for _ in 0..12 {
            let fpos = *pools.positions.get(friendly).unwrap();
            pools
                .positions
                .insert(enemy_in_field, fpos + vec2(55.0, 0.0));
            step_combat(
                1.0 / 60.0,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
            if matches!(
                pools.combat_states.get(friendly),
                Some(CombatState::Engaging(_))
            ) {
                break;
            }
        }
        assert_eq!(
            pools.combat_states.get(friendly),
            Some(&CombatState::Engaging(enemy_in_field)),
            "Intercepting Hold army should use Chase aggro (55px) while active"
        );

        // Returning to a Region order preserves the saved Hold stance.
        move_banner(&mut nations[0], 0, 1, &map);
        assert_eq!(nations[0].armies[0].stance, ArmyStance::Hold);
        pools.audit_no_leaks();
    }

    fn recount_rosters_local(nations: &mut [NationState], pools: &UnitPools) {
        crate::sim::army::recount_rosters(nations, pools);
    }
}
