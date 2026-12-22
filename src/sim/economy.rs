use coffeebean::toolkit::prelude::{EntityId, SimpleRng, Vec2, vec2};

use crate::map::grid::{CELL_SIZE, MapGrid, RegionKind};
use crate::sim::army::{BuildOrder, NationState, recompute_army_supply, recount_rosters};
use crate::sim::ecs::{ArmyLink, CombatState, SOLDIER_COST, SQUAD_SIZE, UnitPools};

pub use crate::balance::{
    BASE_CAPITAL_GOLD_PER_SEC, MINE_MAX_GOLD_PER_SEC, MINE_RAMP_DURATION_SEC, POP_CAP_BASE,
    POP_CAP_PER_REGION, POP_CAP_SOFT_MAX, TRAIN_INTERVAL_SEC,
};

fn pick_passable_spawn_pos(map: &MapGrid, center: Vec2, rng: &mut SimpleRng) -> Vec2 {
    for _ in 0..10 {
        let angle = rng.gen_range_f32(0.0, std::f32::consts::TAU);
        let radius = rng.gen_range_f32(10.0, 26.0);
        let candidate = center + vec2(angle.cos() * radius, angle.sin() * radius);
        if let Some((cx, cy)) = map.world_to_cell(candidate)
            && map.cell(cx, cy).is_passable()
            && map.cell(cx, cy).region_id.is_some()
        {
            return candidate;
        }
    }
    center + vec2(CELL_SIZE * 0.1, 0.0)
}

/// Chooses which Army receives reinforcements according to `split_a1_pct` and supply status.
/// Cut-off Armies never receive reinforcements; if both are cut off, recruits hold in Reserve.
pub fn pick_reinforce_link(nation: &NationState) -> ArmyLink {
    let s0 = nation.armies.first().is_some_and(|a| a.supplied);
    let s1 = nation.armies.get(1).is_some_and(|a| a.supplied);

    match (s0, s1) {
        (false, false) => ArmyLink::Reserve,
        (true, false) => {
            if nation.split_a1_pct > 0 {
                ArmyLink::Army(0)
            } else {
                ArmyLink::Reserve
            }
        }
        (false, true) => {
            if nation.split_a1_pct < 100 {
                ArmyLink::Army(1)
            } else {
                ArmyLink::Reserve
            }
        }
        (true, true) => {
            if nation.split_a1_pct == 100 {
                return ArmyLink::Army(0);
            }
            if nation.split_a1_pct == 0 {
                return ArmyLink::Army(1);
            }
            let a0 = nation.armies[0].current as f32;
            let a1 = nation.armies[1].current as f32;
            let total = (a0 + a1).max(1.0);
            let target_ratio = nation.split_a1_pct as f32 / 100.0;
            if a0 / total < target_ratio {
                ArmyLink::Army(0)
            } else {
                ArmyLink::Army(1)
            }
        }
    }
}

/// Updates Mine income ramp-up, Population Cap, Gold income, queued road paving,
/// and Capital auto-training. Returns `true` if any queued road was paved this tick.
pub fn update_economy(
    dt: f32,
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    rng: &mut SimpleRng,
) -> bool {
    // 1. Ramp supplied owned Mines linearly 0% -> 100% over 10 seconds.
    for region in &mut map.regions {
        if region.kind != RegionKind::Mine {
            continue;
        }
        if region.owner.is_some() && region.supplied {
            region.mine_ramp = (region.mine_ramp + dt / MINE_RAMP_DURATION_SEC).clamp(0.0, 1.0);
        } else if region.owner.is_none() {
            region.mine_ramp = 0.0;
        }
    }

    // 2. Tally owned regions and income rate per nation.
    let mut owned_counts = vec![0usize; nations.len()];
    let mut income_per_sec = vec![0.0f32; nations.len()];

    for region in &map.regions {
        let Some(owner) = region.owner else {
            continue;
        };
        let fi = owner.index();
        if fi >= nations.len() || !nations[fi].alive {
            continue;
        }
        owned_counts[fi] += 1;
        if region.kind == RegionKind::Capital {
            income_per_sec[fi] += BASE_CAPITAL_GOLD_PER_SEC;
        } else if region.kind == RegionKind::Mine && region.supplied {
            income_per_sec[fi] += MINE_MAX_GOLD_PER_SEC * region.mine_ramp;
        }
    }

    for (fi, nation) in nations.iter_mut().enumerate() {
        if !nation.alive {
            nation.last_income_per_sec = 0.0;
            continue;
        }
        nation.pop_cap =
            (POP_CAP_BASE + POP_CAP_PER_REGION * owned_counts[fi]).min(POP_CAP_SOFT_MAX);
        nation.last_income_per_sec = income_per_sec[fi];
        nation.gold += income_per_sec[fi] * dt;
    }

    // 3. Refresh Army supply and auto-reinforce according to Force Split Ratio.
    recompute_army_supply(map, nations);
    recount_rosters(nations, pools);

    let mut any_built = false;
    let mut any_port_built = false;

    for nation in nations.iter_mut() {
        if !nation.alive {
            nation.build_queue.clear();
            continue;
        }

        // Prune queued orders whose region lost ownership, supply, or buildability.
        let faction = nation.faction;
        nation.build_queue.retain(|&order| match order {
            BuildOrder::Road(rid) => map.is_road_buildable(rid, faction),
            BuildOrder::Port(rid) => map.is_port_buildable(rid, faction),
        });

        // Process queued orders in strict FIFO order before Soldier auto-training spends Gold.
        while let Some(&order) = nation.build_queue.front() {
            let cost = order.cost();
            if nation.gold < cost {
                break;
            }
            match order {
                BuildOrder::Road(rid) => {
                    if !map.has_unbuilt_road(rid) {
                        nation.build_queue.pop_front();
                        continue;
                    }
                    nation.gold -= cost;
                    nation.build_queue.pop_front();
                    if map.build_roads_for_region(rid) > 0 {
                        any_built = true;
                    }
                }
                BuildOrder::Port(rid) => {
                    if !map.is_port_buildable(rid, faction) {
                        nation.build_queue.pop_front();
                        continue;
                    }
                    nation.gold -= cost;
                    nation.build_queue.pop_front();
                    if map.build_port_for_region(rid) > 0 {
                        any_built = true;
                        any_port_built = true;
                    }
                }
            }
        }

        let target_link = pick_reinforce_link(nation);

        // Drain any Reserve units held at the Capital into a supplied Army for free.
        if nation.reserve > 0
            && let ArmyLink::Army(a_idx) = target_link
        {
            let ids: Vec<EntityId> = pools
                .units
                .iter()
                .filter_map(|(id, u)| {
                    if u.faction == nation.faction
                        && pools.army_links.get(id) == Some(&ArmyLink::Reserve)
                    {
                        Some(id)
                    } else {
                        None
                    }
                })
                .collect();
            for id in ids {
                pools.army_links.insert(id, ArmyLink::Army(a_idx));
                pools.combat_states.insert(id, CombatState::Marching);
                nation.reserve = nation.reserve.saturating_sub(1);
                nation.armies[a_idx].current = nation.armies[a_idx].current.saturating_add(1);
            }
        }

        // Pause Soldier auto-training while a queued order waits for Gold.
        if !nation.build_queue.is_empty() {
            continue;
        }

        nation.train_cooldown -= dt;
        if nation.train_cooldown > 0.0 {
            continue;
        }

        let open_pop = nation.pop_cap.saturating_sub(nation.pop_used);
        if open_pop == 0 || nation.gold < SOLDIER_COST {
            continue;
        }

        let affordable = (nation.gold / SOLDIER_COST).floor() as usize;
        let spawn_count = (SQUAD_SIZE as usize).min(open_pop).min(affordable);
        if spawn_count == 0 {
            continue;
        }

        let cap_world = map.region(nation.capital_region).center_world;
        nation.gold -= spawn_count as f32 * SOLDIER_COST;
        for _ in 0..spawn_count {
            let pos = pick_passable_spawn_pos(map, cap_world, rng);
            pools.spawn_unit(nation.faction, pos, target_link);
            nation.pop_used += 1;
            match target_link {
                ArmyLink::Army(a_idx) => {
                    nation.armies[a_idx].current = nation.armies[a_idx].current.saturating_add(1);
                }
                ArmyLink::Reserve => {
                    nation.reserve = nation.reserve.saturating_add(1);
                }
            }
        }
        nation.train_cooldown = TRAIN_INTERVAL_SEC;
    }

    if any_port_built {
        recompute_army_supply(map, nations);
    }

    if any_built {
        for nation in nations.iter_mut() {
            for army in &mut nation.armies {
                army.flow_dirty = true;
            }
        }
    }

    any_built
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::map::grid::FactionId;
    use crate::sim::army::{init_nations, move_banner};

    #[test]
    fn test_mine_ramp_supply_cutoff_and_auto_training() {
        let mut map = generate_map(77);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(1);

        let mine_id = map
            .regions
            .iter()
            .find(|r| r.kind == RegionKind::Mine)
            .unwrap()
            .id;

        // Give faction 0 a mine that is cut off from supply: ramp stays 0, income is base trickle only.
        map.region_mut(mine_id).owner = Some(FactionId(0));
        map.region_mut(mine_id).supplied = false;
        map.region_mut(mine_id).mine_ramp = 0.0;
        let start_gold = nations[0].gold;
        update_economy(1.0, &mut map, &mut nations, &mut pools, &mut rng);
        assert_eq!(map.region(mine_id).mine_ramp, 0.0);
        // Auto-training spawned 1 squad (4 soldiers) on that tick, so check income rate directly.
        assert!((nations[0].last_income_per_sec - BASE_CAPITAL_GOLD_PER_SEC).abs() < 1e-3);
        assert!(nations[0].gold < start_gold + BASE_CAPITAL_GOLD_PER_SEC);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].pop_used, SQUAD_SIZE as usize);

        // Reconnect supply: over 5 seconds mine ramps to 0.5 and income increases.
        map.region_mut(mine_id).supplied = true;
        update_economy(5.0, &mut map, &mut nations, &mut pools, &mut rng);
        assert!((map.region(mine_id).mine_ramp - 0.5).abs() < 1e-3);
        assert!(nations[0].last_income_per_sec > BASE_CAPITAL_GOLD_PER_SEC + 3.0);

        // Move both Armies to an unreachable (unsupplied) neutral/enemy region -> recruits go to Reserve.
        let cap = nations[0].capital_region;
        let cap_neighbors: Vec<_> = map.navigable_neighbors(cap).collect();
        let isolated = map
            .regions
            .iter()
            .find(|r| {
                r.id != cap
                    && r.owner != Some(FactionId(0))
                    && !cap_neighbors.contains(&r.id)
                    && !map.has_neighbor(r.id, mine_id)
            })
            .expect("map has a region not adjacent to capital or mine")
            .id;
        move_banner(&mut nations[0], 0, isolated, &map);
        move_banner(&mut nations[0], 1, isolated, &map);
        nations[0].train_cooldown = 0.0;
        let reserve_before = nations[0].reserve;
        update_economy(0.016, &mut map, &mut nations, &mut pools, &mut rng);
        recount_rosters(&mut nations, &pools);
        assert!(!nations[0].armies[0].supplied);
        assert!(!nations[0].armies[1].supplied);
        assert!(nations[0].reserve > reserve_before);
    }

    #[test]
    fn test_newly_spawned_units_march_out_of_capital_to_army_rally_point() {
        use crate::sim::combat::{CombatWorld, step_combat};
        use coffeebean::toolkit::prelude::EventQueue;

        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut events = EventQueue::new();
        let mut rng = SimpleRng::new(7);

        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;
        let rally_region = map
            .navigable_neighbors(cap)
            .next()
            .expect("capital has neighbor");
        let rally_pos = map.region(rally_region).center_world;
        move_banner(&mut nations[0], 0, rally_region, &map);

        let dt = 1.0 / 60.0;
        for _ in 0..240 {
            update_economy(dt, &mut map, &mut nations, &mut pools, &mut rng);
            step_combat(
                dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
        }

        recount_rosters(&mut nations, &pools);
        assert!(
            nations[0].armies[0].current > 0,
            "newly spawned units should reinforce Army 1"
        );
        assert_eq!(
            nations[0].armies[1].current, 0,
            "idle Army 2 should not receive spawns under default 100/0 split"
        );

        let start_dist = cap_pos.distance(rally_pos);
        let avg_dist: f32 = pools
            .units
            .iter()
            .filter_map(|(id, u)| {
                if u.faction == FactionId(0) {
                    pools.positions.get(id).map(|p| p.distance(rally_pos))
                } else {
                    None
                }
            })
            .sum::<f32>()
            / nations[0].armies[0].current as f32;
        assert!(
            avg_dist < start_dist * 0.85,
            "spawned units should march out of the Capital toward the Army rally point (start={start_dist}, avg={avg_dist})"
        );
    }

    #[test]
    fn test_road_queue_pauses_training_then_paves_and_resumes() {
        let mut map = generate_map(1337);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(9);

        let target_rid = map
            .regions
            .iter()
            .find(|r| r.kind != RegionKind::Capital && map.has_unbuilt_road(r.id))
            .expect("map has an unbuilt road region")
            .id;
        map.region_mut(target_rid).owner = Some(FactionId(0));
        map.region_mut(target_rid).supplied = true;

        nations[0].gold = 10.0;
        nations[0].armies[0].flow_dirty = false;
        assert!(nations[0].toggle_road_queue(target_rid));

        let f0_count = |pools: &UnitPools| {
            pools
                .units
                .iter()
                .filter(|(_, u)| u.faction == FactionId(0))
                .count()
        };

        // While waiting to reach 40g, no new Soldiers should train for faction 0.
        let units_before = f0_count(&pools);
        let built_early = update_economy(1.0, &mut map, &mut nations, &mut pools, &mut rng);
        assert!(!built_early);
        assert_eq!(
            f0_count(&pools),
            units_before,
            "auto-training should pause for queued road"
        );
        assert!(nations[0].is_road_queued(target_rid));

        // Once Gold crosses 40g, the road paves, queue clears, and flow fields mark dirty.
        nations[0].gold = crate::map::grid::ROAD_BUILD_COST;
        let built_now = update_economy(0.1, &mut map, &mut nations, &mut pools, &mut rng);
        assert!(built_now);
        assert!(!map.has_unbuilt_road(target_rid));
        assert!(nations[0].build_queue.is_empty());
        assert!(nations[0].armies[0].flow_dirty);

        // Next tick with enough Gold resumes Soldier auto-training for faction 0.
        nations[0].gold = 20.0;
        nations[0].train_cooldown = 0.0;
        update_economy(0.1, &mut map, &mut nations, &mut pools, &mut rng);
        assert!(
            f0_count(&pools) > units_before,
            "auto-training should resume after road is paved"
        );
    }

    #[test]
    fn test_road_queue_prunes_lost_region_and_supports_cancel() {
        let mut map = generate_map(1337);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(9);

        let rids: Vec<_> = map
            .regions
            .iter()
            .filter(|r| r.kind != RegionKind::Capital && map.has_unbuilt_road(r.id))
            .take(2)
            .map(|r| r.id)
            .collect();
        let (r1, r2) = (rids[0], rids[1]);
        map.region_mut(r1).owner = Some(FactionId(0));
        map.region_mut(r1).supplied = true;
        map.region_mut(r2).owner = Some(FactionId(0));
        map.region_mut(r2).supplied = true;

        nations[0].gold = 10.0;
        assert!(nations[0].toggle_road_queue(r1));
        assert!(nations[0].toggle_road_queue(r2));

        // Cancelling r2 removes it without spending Gold.
        assert!(!nations[0].toggle_road_queue(r2));
        assert!(!nations[0].is_road_queued(r2));
        assert_eq!(nations[0].gold, 10.0);

        // Losing supply/ownership of r1 auto-prunes it and resumes auto-training.
        map.region_mut(r1).owner = Some(FactionId(1));
        let built = update_economy(0.1, &mut map, &mut nations, &mut pools, &mut rng);
        assert!(!built);
        assert!(nations[0].build_queue.is_empty());
    }

    #[test]
    fn test_unified_build_queue_executes_road_then_port_fifo() {
        use crate::map::r#gen::generate_map_with;
        use crate::map::grid::{MapArchetype, PORT_BUILD_COST, ROAD_BUILD_COST};

        let mut map = generate_map_with(1337, MapArchetype::TwinContinents);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(11);

        let road_rid = map
            .regions
            .iter()
            .find(|r| r.kind != RegionKind::Capital && map.has_unbuilt_road(r.id))
            .expect("map has unbuilt road region")
            .id;
        let port_rid = map
            .regions
            .iter()
            .find(|r| r.id != road_rid && r.port.is_some())
            .expect("TwinContinents has coastal port site")
            .id;
        map.region_mut(road_rid).owner = Some(FactionId(0));
        map.region_mut(road_rid).supplied = true;
        // Port should be buildable even when the coastal region is unsupplied.
        map.region_mut(port_rid).owner = Some(FactionId(0));
        map.region_mut(port_rid).supplied = false;

        assert!(nations[0].toggle_road_queue(road_rid));
        assert!(nations[0].toggle_port_queue(port_rid));

        // With 45g, only the front Road (40g) builds; Port (60g) stays queued.
        nations[0].gold = ROAD_BUILD_COST + 5.0;
        nations[0].armies[0].flow_dirty = false;
        assert!(update_economy(
            0.01,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng
        ));
        assert!(!map.has_unbuilt_road(road_rid));
        assert!(map.is_port_buildable(port_rid, FactionId(0)));
        assert_eq!(
            nations[0].build_queue.front(),
            Some(&BuildOrder::Port(port_rid))
        );
        assert!(nations[0].armies[0].flow_dirty);

        // Once Gold reaches 60g, the Port builds even while unsupplied.
        nations[0].gold = PORT_BUILD_COST;
        nations[0].armies[0].flow_dirty = false;
        assert!(update_economy(
            0.01,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng
        ));
        assert!(!map.is_port_buildable(port_rid, FactionId(0)));
        assert!(map.region(port_rid).port.is_some_and(|p| p.built));
        assert!(nations[0].build_queue.is_empty());
        assert!(nations[0].armies[0].flow_dirty);
    }
}
