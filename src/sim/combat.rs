use coffeebean::toolkit::prelude::{EntityId, EventQueue, Rect, SpatialGrid, Vec2};

use crate::balance::{
    DEFAULT_STRONGHOLD_MAX_HP, FORT_RAZED_ON_CAPTURE, FORT_STRONGHOLD_MAX_HP,
    MANIPLE_MERGE_RADIUS, MANIPLE_MERGE_STRIDE_TICKS, PORT_RAZED_ON_CAPTURE, SIEGE_DPS_CAP,
    SIEGE_DPS_PER_UNIT, SIEGE_RADIUS, SOLDIER_MAX_HP, STRONGHOLD_CAPTURE_HP_RATIO,
    STRONGHOLD_REGEN_DURATION, SUPPLY_RESERVE_MAX_SEC, SUPPLY_RESERVE_REFILL_RATE,
    UNSUPPLIED_STRONGHOLD_SIEGE_TAKEN_MULT,
};
use crate::config::MAX_FACTIONS;
use crate::map::flow_field::FlowField;
use crate::map::grid::{FactionId, MapGrid, RegionKind, Terrain};
use crate::map::types_terrain::DISEMBARK_DEBUFF_DURATION;
use crate::sim::ai::{resolve_intercept_orders, resolve_merge_orders, step_micro_ai};
use crate::sim::army::{NationState, cleanup_wiped_armies, recompute_army_supply};
use crate::sim::ecs::{CombatState, UnitPools, alive_soldiers_from_hp};
use crate::sim::effects::{StatusKind, UnitTraits, resolve_unit_modifiers};
use crate::sim::events::GameEvent;

const SEP_GRID_CELL: f32 = 20.0;
const TARGET_GRID_CELL: f32 = 96.0;
const HIT_FLASH_DURATION: f32 = 0.09;

pub(crate) struct PendingDamage {
    pub(crate) target: EntityId,
    pub(crate) amount: f32,
}

pub struct CombatWorld {
    pub(crate) sep_grid: SpatialGrid<EntityId>,
    pub(crate) target_grids: [SpatialGrid<EntityId>; MAX_FACTIONS],
    pub tick: u64,
    pub(crate) query_buf: Vec<EntityId>,
    pub(crate) live_ids: Vec<EntityId>,
    pub(crate) pending_damage: Vec<PendingDamage>,
    pub(crate) next_positions: Vec<(EntityId, Vec2, Vec2)>,
    pub(crate) next_states: Vec<(EntityId, CombatState)>,
    expired_debuffs: Vec<EntityId>,
    enemy_in_region: Vec<bool>,
    besiegers: Vec<[u16; MAX_FACTIONS]>,
    besieger_weight: Vec<[f32; MAX_FACTIONS]>,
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
            besieger_weight: Vec::with_capacity(64),
        }
    }
}

fn is_friendly_built_port_region(map: &MapGrid, pos: Vec2, faction: FactionId) -> bool {
    map.region_at_world(pos).is_some_and(|rid| {
        let reg = map.region(rid);
        reg.owner == Some(faction) && reg.port.is_some_and(|p| p.built)
    })
}

/// Runs one fixed simulation step of intercept resolution, supply refresh, flow-field updates,
/// spatial grid rebuilds, staggered target acquisition, 3-state micro AI, and Stronghold siege.
pub fn step_combat(
    dt: f32,
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    combat: &mut CombatWorld,
    events: &mut EventQueue<GameEvent>,
) {
    combat.tick = combat.tick.wrapping_add(1);

    // 1. Update dynamic Intercept targets, refresh per-Maniple supply, tick per-Maniple supply
    // reserves, update Army summaries, and rebuild dirty flow fields.
    resolve_intercept_orders(dt, map, nations, pools);
    resolve_merge_orders(map, nations, pools);
    recompute_army_supply(map, nations, pools);

    combat.live_ids.clear();
    combat.live_ids.extend(pools.units.iter().map(|(id, _)| id));
    for &id in &combat.live_ids {
        let cell = pools
            .positions
            .get(id)
            .and_then(|&pos| map.world_to_cell(pos))
            .map(|(cx, cy)| map.cell(cx, cy));
        let on_water = cell.is_some_and(|c| c.terrain.is_water());
        let (terrain, overlay) = cell
            .map(|c| (c.terrain, c.overlay))
            .unwrap_or((Terrain::Plains, None));
        pools.set_condition_status(id, StatusKind::Embarked, on_water);
        if on_water {
            pools.set_timed_status(id, StatusKind::Disembarking, DISEMBARK_DEBUFF_DURATION);
        }
        let drain_mult = resolve_unit_modifiers(
            terrain,
            overlay,
            UnitTraits::default(),
            pools.statuses.get(id),
        )
        .supply_drain_mult;

        let supplied = pools.is_unit_supplied(id);
        let cur = pools.unit_supply_reserve(id);
        let next = if supplied {
            (cur + dt * SUPPLY_RESERVE_REFILL_RATE).min(SUPPLY_RESERVE_MAX_SEC)
        } else {
            (cur - dt * drain_mult).max(0.0)
        };
        pools.supply_reserves.insert(id, next);
        pools.set_condition_status(id, StatusKind::CutOff, !supplied && next > 0.0);
        pools.set_condition_status(id, StatusKind::Starving, !supplied && next <= 0.0);
    }

    for nation in nations.iter_mut() {
        if !nation.alive {
            continue;
        }
        for army in &mut nation.armies {
            if army.current == 0 && !army.banner_supplied {
                army.supply_reserve_sec = (army.supply_reserve_sec - dt).max(0.0);
            }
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
    recompute_army_supply(map, nations, pools);

    // 2. Rebuild separation and faction-bucketed target grids.
    combat.sep_grid.clear();
    for g in &mut combat.target_grids {
        g.clear();
    }

    for &id in &combat.live_ids {
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let Some(&unit) = pools.units.get(id) else {
            continue;
        };
        let aabb = Rect::new(pos.x - 6.0, pos.y - 6.0, 12.0, 12.0);
        combat.sep_grid.insert(id, aabb);
        let fi = unit.faction.index();
        if fi < MAX_FACTIONS {
            combat.target_grids[fi].insert(id, aabb);
        }
    }

    // 3. Staggered target acquisition + 3-state Micro AI FSM + soft separation.
    step_micro_ai(dt, map, nations, pools, combat);

    // 3b. Sparse-set status lifecycle: tick timed statuses (O(active)),
    // refresh Embarked/Disembarking on water, and clear Disembarking in friendly built-Port regions.
    combat.expired_debuffs.clear();
    for (id, st) in pools.statuses.iter_mut() {
        st.tick_timed(dt);
        if st.is_empty() {
            combat.expired_debuffs.push(id);
        }
    }
    for &id in &combat.expired_debuffs {
        pools.statuses.remove(id);
    }
    for &(id, pos, _) in &combat.next_positions {
        let on_water = map
            .world_to_cell(pos)
            .is_some_and(|(cx, cy)| map.cell(cx, cy).terrain.is_water());
        if on_water {
            pools.set_condition_status(id, StatusKind::Embarked, true);
            pools.set_timed_status(id, StatusKind::Disembarking, DISEMBARK_DEBUFF_DURATION);
        } else {
            pools.set_condition_status(id, StatusKind::Embarked, false);
            if pools.has_status(id, StatusKind::Disembarking)
                && let Some(unit) = pools.units.get(id)
                && is_friendly_built_port_region(map, pos, unit.faction)
            {
                pools.clear_status(id, StatusKind::Disembarking);
            }
        }
    }

    // 4. Apply combat damage, trigger hit flash, apply status HP regen/attrition, and despawn dead units.
    for dmg in combat.pending_damage.drain(..) {
        if let Some(hp) = pools.health.get_mut(dmg.target) {
            hp.hp -= dmg.amount;
            pools.hit_flashes.insert(dmg.target, HIT_FLASH_DURATION);
            if hp.hp <= 0.0 {
                pools.queue_despawn(dmg.target);
            }
        }
    }
    for &id in &combat.live_ids {
        let (terrain, overlay) = pools
            .positions
            .get(id)
            .and_then(|&pos| map.world_to_cell(pos))
            .map(|(cx, cy)| {
                let c = map.cell(cx, cy);
                (c.terrain, c.overlay)
            })
            .unwrap_or((Terrain::Plains, None));
        let hp_per_sec = resolve_unit_modifiers(
            terrain,
            overlay,
            UnitTraits::default(),
            pools.statuses.get(id),
        )
        .hp_per_sec;
        if hp_per_sec != 0.0
            && let Some(hp) = pools.health.get_mut(id)
        {
            let alive = alive_soldiers_from_hp(hp.hp).max(1) as f32;
            hp.hp = (hp.hp + hp_per_sec * alive * dt).min(hp.max_hp);
            if hp.hp <= 0.0 {
                pools.queue_despawn(id);
            }
        }
    }
    pools.flush_despawns();

    // 4b. Periodically merge battered nearby Maniples of the same Army to cap straggler bloat,
    // and dissolve wiped secondary Armies (or relocate a wiped sole Army to Capital).
    if combat.tick.is_multiple_of(MANIPLE_MERGE_STRIDE_TICKS) {
        merge_wounded_maniples(pools, combat);
    }
    cleanup_wiped_armies(map, nations, pools);

    // 5. Stronghold siege, capture (30% HP reset), and 20s regen when supplied and clear.
    let region_count = map.regions.len();
    combat.enemy_in_region.clear();
    combat.enemy_in_region.resize(region_count, false);
    combat.besiegers.clear();
    combat.besiegers.resize(region_count, [0; MAX_FACTIONS]);
    combat.besieger_weight.clear();
    combat.besieger_weight.resize(region_count, [0.0; MAX_FACTIONS]);

    for (id, unit) in pools.units.iter() {
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let soldiers = pools.alive_soldiers(id);
        if soldiers == 0 {
            continue;
        }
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
            if pos.distance_squared(reg.center_world) <= SIEGE_RADIUS * SIEGE_RADIUS
                && !matches!(state, CombatState::Fighting(_))
            {
                let fi = unit.faction.index();
                if fi < MAX_FACTIONS {
                    let (terrain, overlay) = map
                        .world_to_cell(pos)
                        .map(|(cx, cy)| {
                            let c = map.cell(cx, cy);
                            (c.terrain, c.overlay)
                        })
                        .unwrap_or((Terrain::Plains, None));
                    let siege_mult = resolve_unit_modifiers(
                        terrain,
                        overlay,
                        UnitTraits::default(),
                        pools.statuses.get(id),
                    )
                    .siege_dps_mult;
                    combat.besiegers[rid as usize][fi] =
                        combat.besiegers[rid as usize][fi].saturating_add(soldiers);
                    combat.besieger_weight[rid as usize][fi] += soldiers as f32 * siege_mult;
                }
            }
        }
    }

    let mut supply_dirty = false;
    for rid in 0..region_count {
        let counts = combat.besiegers[rid];
        let weights = combat.besieger_weight[rid];
        let mut attacker: Option<(FactionId, u16, f32)> = None;
        for fi in 0..MAX_FACTIONS {
            let c = counts[fi];
            let w = weights[fi];
            if c > 0 && w > 0.0 && attacker.is_none_or(|(_, _, best_w)| w > best_w) {
                attacker = Some((FactionId(fi as u8), c, w));
            }
        }

        if let Some((new_owner, count, eff_weight)) = attacker {
            let reg = &mut map.regions[rid];
            let avg_mult = eff_weight / count as f32;
            let mut dmg = (count as f32 * SIEGE_DPS_PER_UNIT).min(SIEGE_DPS_CAP) * avg_mult * dt;
            if reg.owner.is_some() && !reg.supplied {
                dmg *= UNSUPPLIED_STRONGHOLD_SIEGE_TAKEN_MULT;
            }
            reg.stronghold_hp -= dmg;
            if reg.stronghold_hp <= 0.0 {
                let old_owner = reg.owner;
                if reg.kind == RegionKind::Capital {
                    reg.kind = RegionKind::Standard;
                }
                if FORT_RAZED_ON_CAPTURE {
                    reg.fort = false;
                }
                if PORT_RAZED_ON_CAPTURE
                    && let Some(ref mut port) = reg.port
                {
                    port.built = false;
                }
                let max_hp = if reg.fort {
                    FORT_STRONGHOLD_MAX_HP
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
                && reg.supplied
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
        recompute_army_supply(map, nations, pools);
        events.send(GameEvent::SupplyUpdated);
    }
}

pub(crate) fn merge_wounded_maniples(pools: &mut UnitPools, combat: &mut CombatWorld) {
    let radius_sq = MANIPLE_MERGE_RADIUS * MANIPLE_MERGE_RADIUS;
    for i in 0..combat.live_ids.len() {
        let a = combat.live_ids[i];
        if !pools.allocator.is_alive(a) {
            continue;
        }
        let Some(hp_a) = pools.health.get(a).copied() else {
            continue;
        };
        if hp_a.max_hp <= SOLDIER_MAX_HP + 1.0
            || hp_a.hp <= 0.0
            || hp_a.hp >= hp_a.max_hp - 0.5
        {
            continue;
        }
        if pools.combat_states.get(a) != Some(&CombatState::Marching) {
            continue;
        }
        let Some(unit_a) = pools.units.get(a).copied() else {
            continue;
        };
        let fi = unit_a.faction.index();
        if fi >= MAX_FACTIONS {
            continue;
        }
        let Some(link_a) = pools.army_links.get(a).copied() else {
            continue;
        };
        let Some(pos_a) = pools.positions.get(a).copied() else {
            continue;
        };

        combat.query_buf.clear();
        let search = Rect::new(
            pos_a.x - MANIPLE_MERGE_RADIUS,
            pos_a.y - MANIPLE_MERGE_RADIUS,
            MANIPLE_MERGE_RADIUS * 2.0,
            MANIPLE_MERGE_RADIUS * 2.0,
        );
        combat.target_grids[fi].query_aabb(search, &mut combat.query_buf);

        let mut merged_hp = hp_a.hp;
        for &b in &combat.query_buf {
            if b == a || !pools.allocator.is_alive(b) {
                continue;
            }
            if pools.army_links.get(b) != Some(&link_a)
                || pools.combat_states.get(b) != Some(&CombatState::Marching)
            {
                continue;
            }
            let Some(hp_b) = pools.health.get(b).copied() else {
                continue;
            };
            if hp_b.max_hp <= SOLDIER_MAX_HP + 1.0
                || hp_b.hp <= 0.0
                || hp_b.hp >= hp_b.max_hp - 0.5
            {
                continue;
            }
            if merged_hp + hp_b.hp > hp_a.max_hp + 0.01 {
                continue;
            }
            let Some(pos_b) = pools.positions.get(b).copied() else {
                continue;
            };
            if pos_a.distance_squared(pos_b) > radius_sq {
                continue;
            }

            merged_hp = (merged_hp + hp_b.hp).min(hp_a.max_hp);
            if let Some(hp_mut) = pools.health.get_mut(b) {
                hp_mut.hp = 0.0;
            }
            pools.merge_statuses_into(a, b);
            let res_a = pools.unit_supply_reserve(a);
            let res_b = pools.unit_supply_reserve(b);
            pools.supply_reserves.insert(a, res_a.min(res_b));
            pools.queue_despawn(b);
            if merged_hp >= hp_a.max_hp - 0.5 {
                break;
            }
        }

        if merged_hp > hp_a.hp
            && let Some(hp_mut) = pools.health.get_mut(a)
        {
            hp_mut.hp = merged_hp;
        }
    }
    pools.flush_despawns();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::balance::{
        DISEMBARK_DAMAGE_DEALT_MULT, DISEMBARK_DAMAGE_TAKEN_MULT, DISEMBARK_DEBUFF_DURATION,
        UNSUPPLIED_DAMAGE_MULTIPLIER,
    };
    use crate::map::r#gen::generate_map;
    use crate::sim::ai::micro::is_passable_world;
    use crate::sim::army::{init_nations, move_banner};
    use crate::sim::ecs::{ArmyLink, SOLDIER_ATTACK_DAMAGE};
    use coffeebean::toolkit::prelude::vec2;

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

        let sup = pools.spawn_unit(FactionId(0), arena, ArmyLink::army_card(0, 0));
        let unsup = pools.spawn_unit(FactionId(1), arena + vec2(8.0, 0.0), ArmyLink::army_card(0, 0));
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
        let dmg_to_sup = SOLDIER_MAX_HP - sup_hp;
        let dmg_to_unsup = SOLDIER_MAX_HP - unsup_hp;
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

    #[test]
    fn test_stronghold_capture_30_percent_reset_and_20s_regen() {
        let mut map = generate_map(19);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        // Pick a neutral neighbor of Faction 0's Capital so it becomes supplied on capture.
        let cap0 = nations[0].capital_region;
        let target = map
            .navigable_neighbors(cap0)
            .find(|&n| map.region(n).owner.is_none())
            .expect("capital has a neutral neighbor");
        let center = map.region(target).center_world;
        move_banner(&mut nations[0], 0, target, &map);

        // Spawn 6 besiegers right on the neutral Stronghold.
        for i in 0..6 {
            let offset = vec2((i as f32 - 2.5) * 4.0, 0.0);
            pools.spawn_unit(FactionId(0), center + offset, ArmyLink::army_card(0, 0));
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
        assert!(reg.supplied, "captured neighbor of capital must be supplied");
        assert!(
            (reg.stronghold_hp - reg.stronghold_max_hp * 0.30).abs() < 2.0,
            "captured stronghold should reset to ~30% HP"
        );

        events.flip();
        assert!(events.iter().any(|e| matches!(
            e,
            GameEvent::RegionCaptured { region_id, new_owner: FactionId(0), .. } if *region_id == target
        )));

        // Cut-off owned strongholds must NOT regenerate HP.
        map.region_mut(target).supplied = false;
        let hp_while_cut = map.region(target).stronghold_hp;
        step_combat(
            1.0,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );
        assert!(
            (map.region(target).stronghold_hp - hp_while_cut).abs() < 1e-3,
            "unsupplied stronghold must not regenerate HP"
        );

        // Reconnect supply: region is owned, supplied, and clear of enemies, so regen over 20s.
        map.region_mut(target).supplied = true;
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
            "supplied stronghold should regenerate to 100% HP after ~20s with no enemies"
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
            pools.spawn_unit(FactionId(0), arena + vec2(-18.0, y), ArmyLink::army_card(0, 0));
            pools.spawn_unit(FactionId(1), arena + vec2(18.0, y), ArmyLink::army_card(0, 0));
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
        let friendly = pools.spawn_unit(FactionId(0), safe_start, ArmyLink::army_card(0, 0));
        let enemy = pools.spawn_unit(
            FactionId(1),
            safe_start + vec2(10.0, 0.0),
            ArmyLink::army_card(0, 0),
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
            road_supplied: false,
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
            ArmyLink::army_card(0, 0),
        );
        let u_plains = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 5),
            ArmyLink::army_card(0, 0),
        );
        let u_forest = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 8),
            ArmyLink::army_card(0, 0),
        );

        // Force straight-east flow direction via Marching on a single step.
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
                ArmyLink::army_card(0, 0),
            );
            let b = pools.spawn_unit(
                FactionId(1),
                map.cell_to_world_center(7, y) - vec2(3.0, 0.0),
                ArmyLink::army_card(0, 0),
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
            road_supplied: false,
            fort: false,
            has_road: false,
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
            road_supplied: false,
            fort: false,
            has_road: false,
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
        let soldier = pools.spawn_unit(FactionId(0), start_pos, ArmyLink::army_card(0, 0));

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
        use crate::balance::{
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
            ArmyLink::army_card(0, 0),
        );
        let u_shallow = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 7),
            ArmyLink::army_card(0, 0),
        );
        let u_deep = pools.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(4, 11),
            ArmyLink::army_card(0, 0),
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
        // Water units should have Embarked + Disembarking statuses populated; land unit should not.
        assert!(pools.statuses.get(u_plains).is_none());
        assert!(pools.has_status(u_shallow, StatusKind::Embarked));
        assert!(pools.has_status(u_shallow, StatusKind::Disembarking));
        assert!(pools.has_status(u_deep, StatusKind::Embarked));
        assert!(pools.has_status(u_deep, StatusKind::Disembarking));

        // Compare combat damage: Plains vs Plains, Water vs Water, Disembarking vs Plains.
        let mut pools2 = UnitPools::new();
        let mut combat2 = CombatWorld::new(map.world_width(), map.world_height());
        let a_p = pools2.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(10, 3),
            ArmyLink::army_card(0, 0),
        );
        let d_p = pools2.spawn_unit(
            FactionId(1),
            map.cell_to_world_center(10, 3) + vec2(4.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        let a_w = pools2.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(10, 11),
            ArmyLink::army_card(0, 0),
        );
        let d_w = pools2.spawn_unit(
            FactionId(1),
            map.cell_to_world_center(10, 11) + vec2(4.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        let a_d = pools2.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(16, 3),
            ArmyLink::army_card(0, 0),
        );
        let d_d = pools2.spawn_unit(
            FactionId(1),
            map.cell_to_world_center(16, 3) + vec2(4.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        let a_ds = pools2.spawn_unit(
            FactionId(0),
            map.cell_to_world_center(22, 3),
            ArmyLink::army_card(0, 0),
        );
        let d_ds = pools2.spawn_unit(
            FactionId(1),
            map.cell_to_world_center(22, 3) + vec2(4.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        pools2.set_timed_status(d_d, StatusKind::Disembarking, DISEMBARK_DEBUFF_DURATION);
        pools2.set_timed_status(a_ds, StatusKind::Disembarking, DISEMBARK_DEBUFF_DURATION);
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
            "disembarking defender should take {DISEMBARK_DAMAGE_TAKEN_MULT}x damage (got {dmg_vs_disembark}, plains={dmg_plains})"
        );
        assert!(
            (dmg_from_disembark - dmg_plains * DISEMBARK_DAMAGE_DEALT_MULT).abs() < 0.03,
            "disembarking attacker should deal {DISEMBARK_DAMAGE_DEALT_MULT}x damage (got {dmg_from_disembark}, plains={dmg_plains})"
        );

        // Expire disembark debuff over DISEMBARK_DEBUFF_DURATION+.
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
            !pools2.has_status(d_d, StatusKind::Disembarking),
            "disembark debuff should expire and be removed from SparseSet"
        );

        // Landing in a friendly built-Port region clears disembark_debuff immediately.
        map.regions.push(Region {
            id: 1,
            center_cell: (2, 1),
            center_world: map.cell_to_world_center(2, 1),
            kind: RegionKind::Standard,
            owner: Some(FactionId(0)),
            supplied: true,
            road_supplied: false,
            fort: false,
            has_road: false,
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
            ArmyLink::army_card(0, 0),
        );
        pools2.set_timed_status(u_port, StatusKind::Disembarking, DISEMBARK_DEBUFF_DURATION);
        step_combat(
            0.05,
            &mut map,
            &mut nations,
            &mut pools2,
            &mut combat2,
            &mut events,
        );
        assert!(
            !pools2.has_status(u_port, StatusKind::Disembarking),
            "friendly built-Port region should clear Disembarking immediately"
        );

        // Despawning a debuffed unit keeps SparseSet leak-free.
        pools2.queue_despawn(u_deep);
        pools2.flush_despawns();
        pools2.audit_no_leaks();
    }

    #[test]
    fn test_embarked_unit_pauses_supply_drain_across_open_water() {
        use crate::balance::{EMBARKED_SUPPLY_DRAIN_MULT, SUPPLY_RESERVE_MAX_SEC};
        use crate::map::grid::Region;

        let (mut map, mut nations) = make_flat_combat_map(24, 10);
        // R0 owned by Faction 1 (unsupplied for Faction 0) on far east; sea in x=0..18.
        for y in 0..10 {
            for x in 0..18 {
                map.cell_mut(x, y).terrain = Terrain::DeepWater;
                map.cell_mut(x, y).region_id = None;
            }
            for x in 18..24 {
                map.cell_mut(x, y).terrain = Terrain::Plains;
                map.cell_mut(x, y).region_id = Some(1);
            }
        }
        map.regions.push(Region {
            id: 1,
            center_cell: (21, 5),
            center_world: map.cell_to_world_center(21, 5),
            kind: RegionKind::Standard,
            owner: Some(FactionId(1)),
            supplied: false,
            road_supplied: false,
            fort: false,
            has_road: false,
            stronghold_hp: 150.0,
            stronghold_max_hp: 150.0,
            mine_ramp: 0.0,
            cell_count: 60,
            landmass_id: 1,
            is_coastal: true,
            coastal_water_bodies: vec![0],
            port: None,
            connections: Vec::new(),
        });
        move_banner(&mut nations[0], 0, 1, &map);

        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let sailor = pools.spawn_maniple(
            FactionId(0),
            map.cell_to_world_center(2, 5),
            ArmyLink::army_card(0, 0),
            4,
        );

        let dt = 0.25;
        for _ in 0..20 {
            step_combat(
                dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }

        let expected_at_sea = (SUPPLY_RESERVE_MAX_SEC - (dt * 20.0) * EMBARKED_SUPPLY_DRAIN_MULT).max(0.0);
        assert!(
            (pools.unit_supply_reserve(sailor) - expected_at_sea).abs() < 1e-3,
            "embarked unit reserve should obey EMBARKED_SUPPLY_DRAIN_MULT (got {}, expected {expected_at_sea})",
            pools.unit_supply_reserve(sailor)
        );
        assert!(
            (pools.health.get(sailor).unwrap().hp - 4.0 * SOLDIER_MAX_HP).abs() < 1e-3,
            "embarked unit should stay at full HP while crossing open water"
        );

        // Once stepping onto unsupplied hostile land, reserve drains at full 1.0x land rate.
        pools.positions.insert(sailor, map.cell_to_world_center(19, 5));
        step_combat(
            1.0,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );
        assert!(
            (pools.unit_supply_reserve(sailor) - (expected_at_sea - 1.0)).abs() < 1e-3,
            "landed unit on unsupplied land must drain reserve at full rate"
        );
        assert!(pools.has_status(sailor, StatusKind::CutOff));
        pools.audit_no_leaks();
    }

    #[test]
    fn test_encirclement_reserve_drains_into_lethal_starvation_and_penalties() {
        use crate::balance::{
            STARVING_ATTRITION_HP_PER_SEC, STARVING_DAMAGE_MULTIPLIER, STARVING_MOVE_SPEED_MULT,
            STARVING_SIEGE_MULTIPLIER, SUPPLY_RESERVE_MAX_SEC, UNSUPPLIED_SIEGE_MULTIPLIER,
            UNSUPPLIED_STRONGHOLD_SIEGE_TAKEN_MULT,
        };
        use crate::sim::ecs::{SOLDIER_ATTACK_DAMAGE, SOLDIER_MAX_HP, SOLDIER_MOVE_SPEED};

        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        // Pick an enemy region unreachable from Faction 0's supply (so Faction 0 army is Cut Off).
        let cap0 = nations[0].capital_region;
        let cap0_neighbors: Vec<_> = map.navigable_neighbors(cap0).collect();
        let pocket_reg = map
            .regions
            .iter()
            .find(|r| {
                r.id != cap0
                    && !cap0_neighbors.contains(&r.id)
                    && r.owner.is_none()
                    && map.cell(r.center_cell.0, r.center_cell.1).terrain == Terrain::Plains
            })
            .expect("map has a plains neutral region out of faction 0 supply")
            .id;

        // Assign pocket_reg to Faction 1 as an unsupplied owned stronghold so we also verify 1.5x siege taken.
        map.region_mut(pocket_reg).owner = Some(FactionId(1));
        map.region_mut(pocket_reg).supplied = false;
        map.region_mut(pocket_reg).stronghold_max_hp = 500.0;
        map.region_mut(pocket_reg).stronghold_hp = 500.0;

        let pocket_pos = map.region(pocket_reg).center_world;
        move_banner(&mut nations[0], 0, pocket_reg, &map);

        let u0 = pools.spawn_unit(FactionId(0), pocket_pos, ArmyLink::army_card(0, 0));
        let u1 = pools.spawn_unit(FactionId(0), pocket_pos + vec2(6.0, 0.0), ArmyLink::army_card(0, 0));
        let dt = 0.05;

        // Stage 1 (Cut Off, reserve > 0): no HP attrition, siege is scaled by UNSUPPLIED_SIEGE_MULTIPLIER * 1.5x taken.
        let hp_before_stage1 = map.region(pocket_reg).stronghold_hp;
        step_combat(
            dt,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );
        assert!(!nations[0].armies[0].supplied);
        assert!(!nations[0].armies[0].is_starving());
        assert!((pools.health.get(u0).unwrap().hp - SOLDIER_MAX_HP).abs() < 1e-4);
        let stage1_siege_dmg = hp_before_stage1 - map.region(pocket_reg).stronghold_hp;
        let expected_stage1_siege =
            2.0 * SIEGE_DPS_PER_UNIT * UNSUPPLIED_SIEGE_MULTIPLIER * UNSUPPLIED_STRONGHOLD_SIEGE_TAKEN_MULT * dt;
        assert!(
            (stage1_siege_dmg - expected_stage1_siege).abs() < 1e-3,
            "stage 1 siege dmg={stage1_siege_dmg}, expected={expected_stage1_siege}"
        );

        // Drain the rest of Supply Reserve -> enters Stage 2 (Starving).
        let drain_steps = ((SUPPLY_RESERVE_MAX_SEC) / dt).ceil() as usize;
        for _ in 0..drain_steps {
            step_combat(
                dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }
        assert!(nations[0].armies[0].is_starving());

        // Starving siege drops to STARVING_SIEGE_MULTIPLIER * 1.5x taken, and HP drains by STARVING_ATTRITION_HP_PER_SEC.
        let hp_before_starve = map.region(pocket_reg).stronghold_hp;
        let unit_hp_before = pools.health.get(u0).unwrap().hp;
        step_combat(
            dt,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );
        let starve_siege_dmg = hp_before_starve - map.region(pocket_reg).stronghold_hp;
        let expected_starve_siege =
            2.0 * SIEGE_DPS_PER_UNIT * STARVING_SIEGE_MULTIPLIER * UNSUPPLIED_STRONGHOLD_SIEGE_TAKEN_MULT * dt;
        assert!(
            (starve_siege_dmg - expected_starve_siege).abs() < 1e-3,
            "starving siege dmg={starve_siege_dmg}, expected={expected_starve_siege}"
        );
        let unit_hp_lost = unit_hp_before - pools.health.get(u0).unwrap().hp;
        assert!(
            (unit_hp_lost - STARVING_ATTRITION_HP_PER_SEC * dt).abs() < 1e-3,
            "expected starvation attrition"
        );

        // Starving combat damage = STARVING_DAMAGE_MULTIPLIER, starving move speed = STARVING_MOVE_SPEED_MULT.
        let target_enemy = pools.spawn_unit(
            FactionId(2),
            pocket_pos + vec2(8.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        pools.combat_states.insert(u1, CombatState::Fighting(target_enemy));
        pools.attack_timers.insert(u1, 0.0);
        let far_banner = map
            .regions
            .iter()
            .find(|r| r.id != pocket_reg && r.id != cap0)
            .unwrap()
            .id;
        move_banner(&mut nations[0], 0, far_banner, &map);
        let (mut flat_map, _) = make_flat_combat_map(24, 12);
        flat_map.nation_count = 2;
        let mut flat_nations = init_nations(&flat_map);
        flat_nations[0].armies[0].supplied = false;
        flat_nations[0].armies[0].supply_reserve_sec = 0.0;
        let mut flat_pools = UnitPools::new();
        let mut flat_combat = CombatWorld::new(flat_map.world_width(), flat_map.world_height());
        let runner = flat_pools.spawn_unit(
            FactionId(0),
            flat_map.cell_to_world_center(4, 6),
            ArmyLink::army_card(0, 0),
        );
        flat_pools.supply_reserves.insert(runner, 0.0);
        let far_goal = flat_map.cell_to_world_center(20, 6);
        flat_nations[0].armies[0].banner_world = far_goal;
        flat_nations[0].armies[0].banner_cell = (20, 6);
        flat_nations[0].armies[0].flow_dirty = true;
        // Pick an isolated region id so recompute_army_supply keeps flat_nations[0] unsupplied.
        flat_map.region_mut(0).owner = Some(FactionId(1));
        flat_map.region_mut(0).supplied = false;
        step_combat(
            dt,
            &mut flat_map,
            &mut flat_nations,
            &mut flat_pools,
            &mut flat_combat,
            &mut events,
        );
        let spd = flat_pools.velocities.get(runner).unwrap().length();
        assert!(
            (spd - SOLDIER_MOVE_SPEED * STARVING_MOVE_SPEED_MULT).abs() < 1.0,
            "starving move speed={spd}, expected={}",
            SOLDIER_MOVE_SPEED * STARVING_MOVE_SPEED_MULT
        );

        let fighter = flat_pools.spawn_unit(
            FactionId(0),
            flat_map.cell_to_world_center(10, 6),
            ArmyLink::army_card(0, 0),
        );
        flat_pools.supply_reserves.insert(fighter, 0.0);
        let foe = flat_pools.spawn_unit(
            FactionId(1),
            flat_map.cell_to_world_center(10, 6) + vec2(6.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        flat_pools
            .combat_states
            .insert(fighter, CombatState::Fighting(foe));
        step_combat(
            dt,
            &mut flat_map,
            &mut flat_nations,
            &mut flat_pools,
            &mut flat_combat,
            &mut events,
        );
        let foe_dmg = SOLDIER_MAX_HP - flat_pools.health.get(foe).unwrap().hp;
        assert!(
            (foe_dmg - SOLDIER_ATTACK_DAMAGE * STARVING_DAMAGE_MULTIPLIER).abs() < 0.05,
            "starving combat dmg={foe_dmg}, expected={}",
            SOLDIER_ATTACK_DAMAGE * STARVING_DAMAGE_MULTIPLIER
        );

        // Lethal attrition eventually despawns all trapped starving units cleanly.
        let kill_steps = ((SOLDIER_MAX_HP / STARVING_ATTRITION_HP_PER_SEC) / dt).ceil() as usize + 5;
        for _ in 0..kill_steps {
            step_combat(
                dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }
        assert!(!pools.allocator.is_alive(u0));
        assert!(!pools.allocator.is_alive(u1));
        pools.audit_no_leaks();
        flat_pools.audit_no_leaks();
    }

    #[test]
    fn test_maniple_combat_dps_scales_with_alive_soldiers_and_starvation_drains_per_soldier() {
        let (mut map, mut nations) = make_flat_combat_map(20, 12);
        // Add an adjacent Faction 1 Capital region connected to R0 so Faction 1 is 1-hop supplied in R0.
        map.regions.push(crate::map::grid::Region {
            id: 1,
            center_cell: (18, 6),
            center_world: map.cell_to_world_center(18, 6),
            kind: RegionKind::Capital,
            owner: Some(FactionId(1)),
            supplied: true,
            road_supplied: false,
            fort: false,
            has_road: false,
            stronghold_hp: 200.0,
            stronghold_max_hp: 200.0,
            mine_ramp: 0.0,
            cell_count: 1,
            landmass_id: 0,
            is_coastal: false,
            coastal_water_bodies: Vec::new(),
            port: None,
            connections: vec![crate::map::grid::RegionConnection {
                neighbor: 0,
                kind: crate::map::grid::ConnectionKind::Land,
            }],
        });
        map.regions[0]
            .connections
            .push(crate::map::grid::RegionConnection {
                neighbor: 1,
                kind: crate::map::grid::ConnectionKind::Land,
            });
        map.nation_count = 2;
        nations.push(NationState {
            faction: FactionId(1),
            alive: nations[0].alive,
            capital_region: 1,
            gold: 0.0,
            last_gross_income_per_sec: 0.0,
            last_upkeep_per_sec: 0.0,
            last_income_per_sec: 0.0,
            pop_cap: 40,
            pop_used: 0,
            armies: vec![crate::sim::army::Army {
                id: 0,
                order: crate::sim::army::ArmyOrder::Region(0),
                stance: crate::sim::army::ArmyStance::Hold,
                banner_region: 0,
                banner_world: nations[0].armies[0].banner_world,
                banner_cell: nations[0].armies[0].banner_cell,
                physical_region: 0,
                embarked_soldiers: 0,
                disembarking_soldiers: 0,
                current: 0,
                cards: vec![crate::sim::army::UnitCard {
                    id: 0,
                    kind: crate::sim::army::UnitKind::RegularInfantry,
                    current: 0,
                    cap: 40,
                }],
                has_had_units: false,
                supplied: true,
                banner_supplied: true,
                reinforce_tier: 3,
                reinforce_contested: false,
                starving_soldiers: 0,
                unsupplied_soldiers: 0,
                supply_reserve_sec: crate::balance::SUPPLY_RESERVE_MAX_SEC,
                disengage_timer: 0.0,
                intercept_repath_timer: 0.0,
                ai_reinforcing: false,
                flow_dirty: false,
                flow_field: crate::map::flow_field::FlowField::empty(map.width, map.height, 0),
            }],
            train_cooldown: 0.0,
            active_build: None,
            build_queue: std::collections::VecDeque::new(),
            ai_state: None,
        });

        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let center = map.cell_to_world_center(10, 6);
        let m4 = pools.spawn_maniple(FactionId(0), center - vec2(4.0, 0.0), ArmyLink::army_card(0, 0), 4);
        let m2 = pools.spawn_maniple(FactionId(1), center + vec2(4.0, 0.0), ArmyLink::army_card(0, 0), 2);
        pools.combat_states.insert(m4, CombatState::Fighting(m2));
        pools.combat_states.insert(m2, CombatState::Fighting(m4));

        step_combat(
            0.05,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );

        let m4_lost = 4.0 * SOLDIER_MAX_HP - pools.health.get(m4).unwrap().hp;
        let m2_lost = 2.0 * SOLDIER_MAX_HP - pools.health.get(m2).unwrap().hp;
        let atk = crate::sim::ecs::SOLDIER_ATTACK_DAMAGE;
        assert!(
            (m2_lost - 4.0 * atk).abs() < 0.05,
            "4-soldier maniple should deal 4x attack damage (got {m2_lost})"
        );
        assert!(
            (m4_lost - 2.0 * atk).abs() < 0.05,
            "2-soldier maniple should deal 2x attack damage (got {m4_lost})"
        );

        // Starving 3-soldier maniple drains 3x per-soldier attrition per second.
        let mut starve_pools = UnitPools::new();
        let mut starve_combat = CombatWorld::new(map.world_width(), map.world_height());
        map.region_mut(0).owner = Some(FactionId(1));
        map.region_mut(0).supplied = false;
        nations[0].armies[0].supplied = false;
        nations[0].armies[0].supply_reserve_sec = 0.0;
        let m3 = starve_pools.spawn_maniple(FactionId(0), center, ArmyLink::army_card(0, 0), 3);
        starve_pools.supply_reserves.insert(m3, 0.0);
        let dt = 0.1;
        step_combat(
            dt,
            &mut map,
            &mut nations,
            &mut starve_pools,
            &mut starve_combat,
            &mut events,
        );
        let expected_drain = 3.0 * crate::balance::STARVING_ATTRITION_HP_PER_SEC * dt;
        let actual_drain = 3.0 * SOLDIER_MAX_HP - starve_pools.health.get(m3).unwrap().hp;
        assert!(
            (actual_drain - expected_drain).abs() < 0.05,
            "3-soldier starving maniple drain={actual_drain}, expected={expected_drain}"
        );
        starve_pools.audit_no_leaks();
    }

    #[test]
    fn test_wounded_maniples_merge_locally_preserving_hp_and_respecting_capacity() {
        let (mut map, mut nations) = make_flat_combat_map(24, 16);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let anchor = map.cell_to_world_center(12, 8);
        nations[0].armies[0].banner_world = anchor;
        nations[0].armies[0].banner_cell = (12, 8);

        // Two half-capacity (4/8) maniples of Army 0 within merge radius -> merge into one 8/8 maniple.
        let half_cap = crate::balance::MANIPLE_CAPACITY / 2;
        let near_full = crate::balance::MANIPLE_CAPACITY.saturating_sub(2);
        let a = pools.spawn_maniple(FactionId(0), anchor + vec2(-6.0, 0.0), ArmyLink::army_card(0, 0), half_cap);
        let b = pools.spawn_maniple(FactionId(0), anchor + vec2(6.0, 0.0), ArmyLink::army_card(0, 0), half_cap);
        // Third 6/8 maniple of Army 0 cannot fit cleanly into 8/8, and Army 1 stays separate.
        let c = pools.spawn_maniple(FactionId(0), anchor + vec2(0.0, 8.0), ArmyLink::army_card(0, 0), near_full);
        let other_army =
            pools.spawn_maniple(FactionId(0), anchor + vec2(0.0, -8.0), ArmyLink::army_card(1, 0), half_cap);

        let expected_pop = half_cap * 3 + near_full;
        let before_pop: u16 = pools
            .units
            .iter()
            .map(|(id, _)| pools.alive_soldiers(id))
            .sum();
        assert_eq!(before_pop, expected_pop);
        assert_eq!(pools.units.len(), 4);

        for _ in 0..crate::balance::MANIPLE_MERGE_STRIDE_TICKS {
            step_combat(
                1.0 / 60.0,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }

        let after_pop: u16 = pools
            .units
            .iter()
            .map(|(id, _)| pools.alive_soldiers(id))
            .sum();
        assert_eq!(after_pop, expected_pop, "merging must conserve total live soldiers");
        assert_eq!(
            pools.units.len(),
            3,
            "the two half-capacity Army 0 maniples must merge while leaving the near-full and Army 1 intact"
        );
        assert!(pools.allocator.is_alive(c));
        assert!(pools.allocator.is_alive(other_army));
        assert!(pools.allocator.is_alive(a) ^ pools.allocator.is_alive(b));
        pools.audit_no_leaks();
    }

    #[test]
    fn test_capturing_fort_razes_it_and_resets_stronghold_hp() {
        let mut map = generate_map(19);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let cap0 = nations[0].capital_region;
        let target = map
            .navigable_neighbors(cap0)
            .find(|&n| map.region(n).owner.is_none() && map.region(n).kind != RegionKind::Capital)
            .expect("capital has a non-capital neighbor");
        map.region_mut(target).owner = Some(FactionId(1));
        assert_eq!(map.build_fort_for_region(target), 1);
        assert!(map.region(target).fort);
        assert_eq!(
            map.region(target).stronghold_max_hp,
            crate::balance::FORT_STRONGHOLD_MAX_HP
        );

        let center = map.region(target).center_world;
        move_banner(&mut nations[0], 0, target, &map);
        pools.spawn_maniple(FactionId(0), center + vec2(-6.0, 0.0), ArmyLink::army_card(0, 0), 4);
        pools.spawn_maniple(FactionId(0), center + vec2(6.0, 0.0), ArmyLink::army_card(0, 0), 4);

        for _ in 0..800 {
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
        assert_eq!(reg.owner, Some(FactionId(0)));
        assert!(!reg.fort, "frontier fort must be razed when captured");
        assert_eq!(reg.stronghold_max_hp, DEFAULT_STRONGHOLD_MAX_HP);
        assert!(
            (reg.stronghold_hp - DEFAULT_STRONGHOLD_MAX_HP * STRONGHOLD_CAPTURE_HP_RATIO).abs()
                < 2.0
        );
        pools.audit_no_leaks();
    }

    #[test]
    fn test_capturing_capital_downgrades_to_standard_allows_fort_and_removes_supply_root() {
        use crate::sim::rules::check_eliminations;

        let mut map = generate_map(19);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let cap0 = nations[0].capital_region;
        let cap1 = nations[1].capital_region;
        // Connect cap0 -> bridge_reg -> cap1 (>= 2 hops) so we can verify both cut-off and supplied Fort rules.
        let (mid_reg, direct_neighbors) = if map.has_neighbor(cap0, cap1) {
            (None, true)
        } else {
            let shared = map
                .regions
                .iter()
                .find(|r| {
                    r.id != cap0
                        && r.id != cap1
                        && r.kind != RegionKind::Capital
                        && map.has_neighbor(cap0, r.id)
                })
                .map(|r| r.id);
            (shared, false)
        };
        let _ = (mid_reg, direct_neighbors);

        // Give cap1 1 HP so a brief siege captures it cleanly.
        assert_eq!(map.region(cap1).kind, RegionKind::Capital);
        assert!(map.region(cap1).has_road);
        map.region_mut(cap1).stronghold_hp = 5.0;

        let center = map.region(cap1).center_world;
        move_banner(&mut nations[0], 0, cap1, &map);
        pools.spawn_maniple(FactionId(0), center + vec2(-6.0, 0.0), ArmyLink::army_card(0, 0), 4);
        pools.spawn_maniple(FactionId(0), center + vec2(6.0, 0.0), ArmyLink::army_card(0, 0), 4);

        for _ in 0..120 {
            if map.region(cap1).owner == Some(FactionId(0)) {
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

        let captured = map.region(cap1);
        assert_eq!(captured.owner, Some(FactionId(0)));
        assert_eq!(
            captured.kind,
            RegionKind::Standard,
            "captured capital must downgrade to Standard"
        );
        assert!(
            captured.has_road,
            "captured former capital should keep its paved Road"
        );
        assert_eq!(captured.stronghold_max_hp, DEFAULT_STRONGHOLD_MAX_HP);
        assert!(
            (captured.stronghold_hp - DEFAULT_STRONGHOLD_MAX_HP * STRONGHOLD_CAPTURE_HP_RATIO)
                .abs()
                < 2.0
        );

        // Elimination still triggers because Faction 1's capital_region owner != Faction 1.
        check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);
        assert!(!nations[1].alive);

        // Ensure cap1 is isolated from cap0: downgraded capital must NOT supply itself.
        for r in &mut map.regions {
            if r.id != cap0 && r.id != cap1 && r.owner == Some(FactionId(0)) {
                r.owner = None;
            }
        }
        map.recompute_supply();
        if !map.has_neighbor(cap0, cap1) {
            assert!(
                !map.region(cap1).supplied,
                "downgraded former capital must not act as a second supply root"
            );
        }

        // Now mark cap1 supplied via Faction 0's own network (and >= 2 hops from cap0) -> Fort is buildable!
        map.region_mut(cap1).supplied = true;
        if !map.has_neighbor(cap0, cap1) {
            assert!(
                map.is_fort_buildable(cap1, FactionId(0)),
                "supplied former capital >= 2 hops away must allow building a Frontier Fort"
            );
        } else {
            // Synthesize >= 2-hop separation by clearing neighbor link on cap1 to verify kind != Capital gate.
            map.region_mut(cap1).connections.clear();
            assert!(map.is_fort_buildable(cap1, FactionId(0)));
        }
        pools.audit_no_leaks();
    }

    #[test]
    fn test_capturing_port_razes_it_and_keeps_rebuildable_site() {
        let mut map = generate_map(19);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();

        let target = map
            .regions
            .iter()
            .find(|r| r.kind != RegionKind::Capital && r.port.is_some())
            .expect("map has a coastal non-capital port region")
            .id;
        map.region_mut(target).owner = Some(FactionId(1));
        assert_eq!(map.build_port_for_region(target), 1);
        assert!(map.region(target).port.unwrap().built);

        let center = map.region(target).center_world;
        move_banner(&mut nations[0], 0, target, &map);
        pools.spawn_maniple(FactionId(0), center + vec2(-6.0, 0.0), ArmyLink::army_card(0, 0), 4);
        pools.spawn_maniple(FactionId(0), center + vec2(6.0, 0.0), ArmyLink::army_card(0, 0), 4);

        for _ in 0..800 {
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
        assert_eq!(reg.owner, Some(FactionId(0)));
        let port = reg.port.expect("coastal PortSite must still exist");
        assert_eq!(
            port.built,
            !PORT_RAZED_ON_CAPTURE,
            "captured built port must honor PORT_RAZED_ON_CAPTURE"
        );
        if PORT_RAZED_ON_CAPTURE {
            assert!(
                map.is_port_buildable(target, FactionId(0)),
                "razed captured port site must be rebuildable by the conqueror"
            );
        }
        pools.audit_no_leaks();
    }

    #[test]
    fn test_split_army_isolated_stragglers_starve_while_home_units_stay_supplied() {
        use crate::balance::SOLDIER_MAX_HP;
        use crate::sim::economy::update_economy;
        use coffeebean::toolkit::prelude::SimpleRng;

        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();
        let mut rng = SimpleRng::new(9);

        let cap = nations[0].capital_region;
        let cap_neighbors: Vec<_> = map.navigable_neighbors(cap).collect();
        let cutoff_reg = map
            .regions
            .iter()
            .find(|r| r.id != cap && !cap_neighbors.contains(&r.id) && r.owner.is_none())
            .expect("map has a distant neutral region")
            .id;
        map.recompute_supply();

        // Pull Banner home to Capital while leaving 1 trapped Maniple out of supply with 0 reserve.
        move_banner(&mut nations[0], 0, cap, &map);
        let home_cap = crate::balance::MANIPLE_CAPACITY;
        let home_m = pools.spawn_maniple(
            FactionId(0),
            map.region(cap).center_world,
            ArmyLink::army_card(0, 0),
            home_cap,
        );
        let trapped_m = pools.spawn_maniple(
            FactionId(0),
            map.region(cutoff_reg).center_world,
            ArmyLink::army_card(0, 0),
            4,
        );
        pools.supply_reserves.insert(trapped_m, 0.0);

        let dt = 0.05;
        step_combat(
            dt,
            &mut map,
            &mut nations,
            &mut pools,
            &mut combat,
            &mut events,
        );

        let home_hp = pools.health.get(home_m).unwrap().hp;
        let trapped_hp = pools.health.get(trapped_m).unwrap().hp;
        assert!(
            (home_hp - home_cap as f32 * SOLDIER_MAX_HP).abs() < 1e-4,
            "home maniple inside Capital must stay at full HP (got {home_hp})"
        );
        assert!(
            trapped_hp < 4.0 * SOLDIER_MAX_HP - 0.1,
            "trapped out-of-supply maniple must take starvation attrition (got {trapped_hp})"
        );

        // Even while trapped_m starves, Banner at Capital reinforces normally.
        nations[0].gold = 100.0;
        nations[0].train_cooldown = 0.0;
        let f0_before = pools
            .units
            .iter()
            .filter(|(_, u)| u.faction == FactionId(0))
            .count();
        update_economy(dt, &mut map, &mut nations, &mut pools, &mut rng);
        let f0_after = pools
            .units
            .iter()
            .filter(|(_, u)| u.faction == FactionId(0))
            .count();
        assert_eq!(f0_after, f0_before + 1);
        pools.audit_no_leaks();
    }
}
