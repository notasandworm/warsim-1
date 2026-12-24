use coffeebean::toolkit::prelude::{EntityId, SimpleRng, Vec2, vec2};

use crate::map::grid::{MapGrid, RegionId, RegionKind};
use crate::sim::army::{
    ActiveBuild, BuildOrder, NationState, recompute_army_supply, recount_rosters,
    reinforce_speed_mult,
};
use crate::sim::ecs::{
    ArmyLink, CombatState, MANIPLE_CAPACITY, SOLDIER_COST, SOLDIER_MAX_HP, TRAIN_BATCH_SIZE,
    UnitPools,
};

pub use crate::balance::{
    BASE_CAPITAL_GOLD_PER_SEC, BUILD_ACTIVE_TRAIN_SPEED_MULT, FORT_UPKEEP_PER_SEC,
    MINE_MAX_GOLD_PER_SEC, MINE_RAMP_DURATION_SEC, POP_CAP_BASE, POP_CAP_PER_REGION,
    POP_CAP_SOFT_MAX, SOLDIER_UPKEEP_PER_SEC, TRAIN_INTERVAL_SEC,
};

fn sample_passable_ring_in_region(
    map: &MapGrid,
    region_id: RegionId,
    center: Vec2,
    min_radius: f32,
    max_radius: f32,
    attempts: usize,
    rng: &mut SimpleRng,
) -> Option<Vec2> {
    for _ in 0..attempts {
        let angle = rng.gen_range_f32(0.0, std::f32::consts::TAU);
        let radius = rng.gen_range_f32(min_radius, max_radius);
        let candidate = center + vec2(angle.cos() * radius, angle.sin() * radius);
        if let Some((cx, cy)) = map.world_to_cell(candidate)
            && map.cell(cx, cy).is_passable()
            && map.cell(cx, cy).region_id == Some(region_id)
        {
            return Some(candidate);
        }
    }
    None
}

fn pick_passable_spawn_pos_in_region(
    map: &MapGrid,
    region_id: RegionId,
    anchor: Vec2,
    rng: &mut SimpleRng,
) -> Vec2 {
    let hub = map.region(region_id).center_world;
    // When the Banner stands away from the province Stronghold, levy fresh squads from
    // around the Stronghold so they visibly march out to reinforce the Banner.
    if anchor.distance(hub) > 36.0 {
        if let Some(pos) = sample_passable_ring_in_region(map, region_id, hub, 14.0, 32.0, 12, rng)
        {
            return pos;
        }
        if let Some((cx, cy)) = map.world_to_cell(hub)
            && map.cell(cx, cy).is_passable()
            && map.cell(cx, cy).region_id == Some(region_id)
        {
            return hub;
        }
    }

    // When the Banner stands on or near the Stronghold, levy from a wider ring inside
    // the same region so fresh squads march in instead of popping directly on the pin.
    for (min_r, max_r, attempts) in [(40.0, 72.0, 14), (24.0, 40.0, 10), (8.0, 24.0, 8)] {
        if let Some(pos) =
            sample_passable_ring_in_region(map, region_id, anchor, min_r, max_r, attempts, rng)
        {
            return pos;
        }
    }
    if let Some((cx, cy)) = map.world_to_cell(anchor)
        && map.cell(cx, cy).is_passable()
        && map.cell(cx, cy).region_id == Some(region_id)
    {
        return anchor;
    }
    hub
}

/// Chooses which Army receives field reinforcements: picks the eligible Army (`can_reinforce()`
/// and `has_open_card_cap()`) with the lowest fill ratio relative to its card cap.
pub fn pick_reinforce_army(nation: &NationState) -> Option<usize> {
    nation
        .armies
        .iter()
        .enumerate()
        .filter(|(_, army)| army.can_reinforce() && army.has_open_card_cap())
        .min_by(|(ia, a), (ib, b)| {
            let ra = a.current as f32 / a.card_cap_total().max(1) as f32;
            let rb = b.current as f32 / b.card_cap_total().max(1) as f32;
            ra.total_cmp(&rb)
                .then_with(|| a.current.cmp(&b.current))
                .then_with(|| ia.cmp(ib))
        })
        .map(|(i, _)| i)
}

fn is_order_valid(map: &MapGrid, faction: crate::map::grid::FactionId, order: BuildOrder) -> bool {
    match order {
        BuildOrder::Road(rid) => map.is_road_buildable(rid, faction),
        BuildOrder::Port(rid) => map.is_port_buildable(rid, faction),
        BuildOrder::Fort(rid) => map.is_fort_buildable(rid, faction),
    }
}

/// Updates Mine income ramp-up, Population Cap, Gold income, FIFO Road/Port/Fort builds,
/// and in-field Army reinforcement. Returns `true` if any build completed this tick.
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

    // 2. Tally supplied owned regions, supplied forts, and income rate per nation.
    // Cut-off regions and cut-off forts contribute neither Pop Cap nor Fort upkeep.
    let mut supplied_owned_counts = vec![0usize; nations.len()];
    let mut fort_counts = vec![0usize; nations.len()];
    let mut income_per_sec = vec![0.0f32; nations.len()];

    for region in &map.regions {
        let Some(owner) = region.owner else {
            continue;
        };
        let fi = owner.index();
        if fi >= nations.len() || !nations[fi].alive {
            continue;
        }
        if region.supplied {
            supplied_owned_counts[fi] += 1;
            if region.fort {
                fort_counts[fi] += 1;
            }
        }
        if region.kind == RegionKind::Capital {
            income_per_sec[fi] += BASE_CAPITAL_GOLD_PER_SEC;
        } else if region.kind == RegionKind::Mine && region.supplied {
            income_per_sec[fi] += MINE_MAX_GOLD_PER_SEC * region.mine_ramp;
        }
    }

    recount_rosters(nations, pools);

    for (fi, nation) in nations.iter_mut().enumerate() {
        if !nation.alive {
            nation.last_gross_income_per_sec = 0.0;
            nation.last_upkeep_per_sec = 0.0;
            nation.last_income_per_sec = 0.0;
            continue;
        }
        let gross = income_per_sec[fi];
        let upkeep = nation.pop_used as f32 * SOLDIER_UPKEEP_PER_SEC
            + fort_counts[fi] as f32 * FORT_UPKEEP_PER_SEC;
        let net = gross - upkeep;
        nation.pop_cap =
            (POP_CAP_BASE + POP_CAP_PER_REGION * supplied_owned_counts[fi]).min(POP_CAP_SOFT_MAX);
        nation.sync_card_caps();
        nation.last_gross_income_per_sec = gross;
        nation.last_upkeep_per_sec = upkeep;
        nation.last_income_per_sec = net;
        nation.gold = (nation.gold + net * dt).max(0.0);
    }

    // 3. Advance FIFO infrastructure build queues (Road / Port / Fort), refresh Army
    // supply & reinforcement tiers, then auto-reinforce Armies directly in owned supplied territory.
    let mut any_built = false;

    for nation in nations.iter_mut() {
        if !nation.alive {
            nation.active_build = None;
            nation.build_queue.clear();
            continue;
        }

        // Prune active/queued orders whose region lost ownership, supply, or buildability.
        // Active builds that become invalid forfeit their already-paid Gold.
        let faction = nation.faction;
        if let Some(ab) = nation.active_build
            && !is_order_valid(map, faction, ab.order)
        {
            nation.active_build = None;
        }
        nation
            .build_queue
            .retain(|&order| is_order_valid(map, faction, order));

        // Process queued orders in strict FIFO order with upfront payment and build timers.
        let mut remaining_dt = dt;
        loop {
            if nation.active_build.is_none() {
                let Some(&order) = nation.build_queue.front() else {
                    break;
                };
                let cost = order.cost();
                if nation.gold < cost {
                    break;
                }
                nation.build_queue.pop_front();
                if !is_order_valid(map, faction, order) {
                    continue;
                }
                nation.gold -= cost;
                let total_sec = order.build_time().max(0.0);
                nation.active_build = Some(ActiveBuild {
                    order,
                    remaining_sec: total_sec,
                    total_sec,
                });
            }

            let Some(ref mut ab) = nation.active_build else {
                break;
            };
            let step = remaining_dt.min(ab.remaining_sec);
            ab.remaining_sec -= step;
            remaining_dt -= step;

            if ab.remaining_sec <= 1e-6 {
                let completed = nation.active_build.take().unwrap().order;
                match completed {
                    BuildOrder::Road(rid) => {
                        if map.build_roads_for_region(rid) > 0 {
                            any_built = true;
                        }
                    }
                    BuildOrder::Port(rid) => {
                        if map.build_port_for_region(rid) > 0 {
                            any_built = true;
                        }
                    }
                    BuildOrder::Fort(rid) => {
                        if map.build_fort_for_region(rid) > 0 {
                            any_built = true;
                        }
                    }
                }
            } else {
                break;
            }
        }
    }

    recompute_army_supply(map, nations, pools);

    for nation in nations.iter_mut() {
        if !nation.alive {
            continue;
        }

        // Pause Soldier reinforcement 100% while saving Gold for a queued order;
        // while an active build timer counts down, apply `BUILD_ACTIVE_TRAIN_SPEED_MULT`.
        if nation.active_build.is_none() && !nation.build_queue.is_empty() {
            continue;
        }
        let build_mult = if nation.active_build.is_some() {
            BUILD_ACTIVE_TRAIN_SPEED_MULT
        } else {
            1.0
        };
        if build_mult <= 0.0 {
            continue;
        }

        let Some(a_idx) = pick_reinforce_army(nation) else {
            continue;
        };
        let reinforce_mult = reinforce_speed_mult(
            nation.armies[a_idx].reinforce_tier,
            nation.armies[a_idx].reinforce_contested,
        );
        if reinforce_mult <= 0.0 {
            continue;
        }

        nation.train_cooldown -= dt * build_mult * reinforce_mult;
        if nation.train_cooldown > 0.0 {
            continue;
        }

        let open_pop = nation.pop_cap.saturating_sub(nation.pop_used);
        if open_pop == 0 || nation.gold < SOLDIER_COST {
            continue;
        }

        let Some(card_idx) = nation.armies[a_idx]
            .cards
            .iter()
            .position(|c| c.current < c.cap)
        else {
            continue;
        };
        let card_open = nation.armies[a_idx].cards[card_idx]
            .cap
            .saturating_sub(nation.armies[a_idx].cards[card_idx].current)
            as usize;

        let affordable = (nation.gold / SOLDIER_COST).floor() as usize;
        let mut remaining = (TRAIN_BATCH_SIZE as usize)
            .min(open_pop)
            .min(card_open)
            .min(affordable) as u16;
        if remaining == 0 {
            continue;
        }

        let spawn_region = nation.armies[a_idx].banner_region;
        let banner_world = nation.armies[a_idx].banner_world;
        let target_link = ArmyLink::army_card(a_idx, card_idx);

        // First top up wounded non-fighting Maniples of this Card already inside `spawn_region`.
        let mut wounded: Vec<(EntityId, f32, u16)> = pools
            .units
            .iter()
            .filter_map(|(id, u)| {
                if u.faction != nation.faction || pools.army_links.get(id) != Some(&target_link) {
                    return None;
                }
                if matches!(pools.combat_states.get(id), Some(CombatState::Fighting(_))) {
                    return None;
                }
                let alive = pools.alive_soldiers(id);
                if alive == 0 || alive >= MANIPLE_CAPACITY {
                    return None;
                }
                let pos = pools.positions.get(id).copied()?;
                if map.region_at_world(pos) != Some(spawn_region) {
                    return None;
                }
                Some((id, pos.distance_squared(banner_world), alive))
            })
            .collect();
        wounded.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.index.cmp(&b.0.index)));

        for (id, _, cur_alive) in wounded {
            if remaining == 0 {
                break;
            }
            let room = MANIPLE_CAPACITY.saturating_sub(cur_alive);
            let add = remaining.min(room);
            if add == 0 {
                continue;
            }
            if let Some(hp) = pools.health.get_mut(id) {
                let target_max = MANIPLE_CAPACITY as f32 * SOLDIER_MAX_HP;
                hp.max_hp = hp.max_hp.max(target_max);
                hp.hp = (hp.hp + add as f32 * SOLDIER_MAX_HP).min(hp.max_hp);
                nation.gold -= add as f32 * SOLDIER_COST;
                nation.pop_used += add as usize;
                nation.armies[a_idx].current =
                    nation.armies[a_idx].current.saturating_add(add);
                nation.armies[a_idx].cards[card_idx].current =
                    nation.armies[a_idx].cards[card_idx].current.saturating_add(add);
                nation.armies[a_idx].has_had_units = true;
                remaining -= add;
            }
        }

        // Spawn a fresh Maniple inside `spawn_region` for any remaining recruits.
        if remaining > 0 {
            let pos = pick_passable_spawn_pos_in_region(map, spawn_region, banner_world, rng);
            nation.gold -= remaining as f32 * SOLDIER_COST;
            pools.spawn_maniple(nation.faction, pos, target_link, remaining);
            nation.pop_used += remaining as usize;
            nation.armies[a_idx].current =
                nation.armies[a_idx].current.saturating_add(remaining);
            nation.armies[a_idx].cards[card_idx].current =
                nation.armies[a_idx].cards[card_idx].current.saturating_add(remaining);
            nation.armies[a_idx].has_had_units = true;
        }

        nation.train_cooldown = TRAIN_INTERVAL_SEC;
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
        // Auto-training spawned 1 squad (4 soldiers) on that tick after income/upkeep were tallied.
        assert!((nations[0].last_gross_income_per_sec - BASE_CAPITAL_GOLD_PER_SEC).abs() < 1e-3);
        assert!((nations[0].last_upkeep_per_sec - 0.0).abs() < 1e-3);
        assert!((nations[0].last_income_per_sec - BASE_CAPITAL_GOLD_PER_SEC).abs() < 1e-3);
        assert!(nations[0].gold < start_gold + BASE_CAPITAL_GOLD_PER_SEC);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].pop_used, TRAIN_BATCH_SIZE as usize);

        // Reconnect supply: over 5 seconds mine ramps to 0.5 and income increases minus soldier upkeep.
        map.region_mut(mine_id).supplied = true;
        update_economy(5.0, &mut map, &mut nations, &mut pools, &mut rng);
        assert!((map.region(mine_id).mine_ramp - 0.5).abs() < 1e-3);
        let expected_gross = BASE_CAPITAL_GOLD_PER_SEC + MINE_MAX_GOLD_PER_SEC * 0.5;
        let expected_upkeep = TRAIN_BATCH_SIZE as f32 * SOLDIER_UPKEEP_PER_SEC;
        assert!((nations[0].last_gross_income_per_sec - expected_gross).abs() < 0.1);
        assert!((nations[0].last_upkeep_per_sec - expected_upkeep).abs() < 0.05);
        assert!((nations[0].last_income_per_sec - (expected_gross - expected_upkeep)).abs() < 0.1);

        // Moving both Banners to non-owned regions stops reinforcements completely (gold stays saved),
        // while existing units in Capital keep their per-Maniple supply until crossing out of range.
        let cap = nations[0].capital_region;
        let cap_neighbors: Vec<_> = map.navigable_neighbors(cap).collect();
        let adj_hostile = cap_neighbors
            .iter()
            .copied()
            .find(|&n| n != mine_id && map.region(n).owner != Some(FactionId(0)))
            .expect("capital has neutral neighbor");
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

        // Adjacent 1-hop hostile Banner keeps unit supply, but blocks field reinforcement.
        // Also verify splitting produces 2 Banners that behave independently.
        let cap_pos = map.region(cap).center_world;
        pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        assert!(crate::sim::army::split_army(&mut nations[0], 0, &map, &mut pools).is_some());
        move_banner(&mut nations[0], 0, adj_hostile, &map);
        move_banner(&mut nations[0], 1, isolated, &map);
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(nations[0].armies[0].banner_supplied);
        assert!(!nations[0].armies[0].can_reinforce());
        assert!(
            nations[0].armies[0].supplied,
            "Army 0 should remain supplied while its live Maniple still stands in Capital"
        );
        let pop_before_hostile = nations[0].pop_used;
        nations[0].train_cooldown = 0.0;
        update_economy(0.016, &mut map, &mut nations, &mut pools, &mut rng);
        recount_rosters(&mut nations, &pools);
        assert_eq!(
            nations[0].pop_used, pop_before_hostile,
            "Banner in hostile land must not spawn reinforcements"
        );

        let iso_center = map.region(isolated).center_world;
        let unit_ids: Vec<_> = pools.units.iter().map(|(id, _)| id).collect();
        for id in unit_ids {
            pools.positions.insert(id, iso_center);
        }
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(!nations[0].armies[0].supplied);
        assert!(!nations[0].armies[1].supplied);
    }

    #[test]
    fn test_in_field_reinforce_spawns_at_banner_region_and_tops_up_wounded() {
        use crate::balance::{
            CONTESTED_REINFORCE_SPEED_MULT, REINFORCE_TIER1_MULT, REINFORCE_TIER2_MULT,
            REINFORCE_TIER3_MULT,
        };

        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(7);

        let cap = nations[0].capital_region;
        let front_rid = map
            .land_neighbors(cap)
            .find(|&n| map.region(n).kind != RegionKind::Capital)
            .expect("capital has non-capital neighbor");
        map.region_mut(front_rid).owner = Some(FactionId(0));
        map.region_mut(front_rid).has_road = false;
        map.recompute_supply();

        move_banner(&mut nations[0], 0, front_rid, &map);
        nations[0].gold = 300.0;
        nations[0].train_cooldown = 0.0;

        // Place a wounded non-fighting Maniple (MANIPLE_CAPACITY - 2 soldiers) and a fighting Maniple (2 soldiers)
        // in front_rid. Field reinforcement must top up the non-fighting Maniple first without skipping
        // straight to a new entity, and must NOT heal the actively fighting Maniple.
        let front_pos = map.region(front_rid).center_world;
        let partial_idle_soldiers = MANIPLE_CAPACITY.saturating_sub(2);
        let wounded_idle = pools.spawn_maniple(
            FactionId(0),
            front_pos + vec2(4.0, 0.0),
            ArmyLink::army_card(0, 0),
            partial_idle_soldiers,
        );
        let wounded_fighting = pools.spawn_maniple(
            FactionId(0),
            front_pos - vec2(4.0, 0.0),
            ArmyLink::army_card(0, 0),
            2,
        );
        let dummy_target = pools.spawn_unit(
            FactionId(2),
            front_pos + vec2(10.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        pools
            .combat_states
            .insert(wounded_fighting, CombatState::Fighting(dummy_target));

        // Contested non-Capital front_rid drops to CONTESTED_REINFORCE_SPEED_MULT (due to dummy_target).
        update_economy(0.016, &mut map, &mut nations, &mut pools, &mut rng);
        assert_eq!(nations[0].armies[0].reinforce_tier, 1);
        assert!(nations[0].armies[0].reinforce_contested);
        assert!(
            (crate::sim::army::reinforce_speed_mult(
                nations[0].armies[0].reinforce_tier,
                nations[0].armies[0].reinforce_contested
            ) - CONTESTED_REINFORCE_SPEED_MULT)
                .abs()
                < 1e-4
        );

        // Top-up added 2 to wounded_idle (to MANIPLE_CAPACITY) and spawned 1 fresh Maniple of 2 soldiers for the remainder.
        assert_eq!(pools.alive_soldiers(wounded_idle), MANIPLE_CAPACITY);
        assert_eq!(pools.alive_soldiers(wounded_fighting), 2);
        let front_entities_f0: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, u)| {
                if u.faction == FactionId(0) {
                    pools.positions.get(id).map(|&p| map.region_at_world(p))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(front_entities_f0.len(), 3);
        assert!(
            front_entities_f0.iter().all(|&r| r == Some(front_rid)),
            "all in-field reinforcements must spawn inside Banner region R{front_rid}"
        );

        // Remove enemy from front_rid -> tier 1 (+) uncontested, then connect road -> tier 2 (++).
        pools.queue_despawn(dummy_target);
        pools.flush_despawns();
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert_eq!(nations[0].armies[0].reinforce_tier, 1);
        assert!(!nations[0].armies[0].reinforce_contested);
        assert!((reinforce_speed_mult(1, false) - REINFORCE_TIER1_MULT).abs() < 1e-4);

        assert!(map.build_roads_for_region(front_rid) > 0);
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert_eq!(nations[0].armies[0].reinforce_tier, 2);
        assert!((reinforce_speed_mult(2, false) - REINFORCE_TIER2_MULT).abs() < 1e-4);

        // Contested Capital stays tier 3 (+++) at REINFORCE_TIER3_MULT.
        move_banner(&mut nations[0], 0, cap, &map);
        let _cap_enemy = pools.spawn_unit(
            FactionId(2),
            map.region(cap).center_world + vec2(6.0, 0.0),
            ArmyLink::army_card(0, 0),
        );
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert_eq!(nations[0].armies[0].reinforce_tier, 3);
        assert!(!nations[0].armies[0].reinforce_contested);
        assert!((reinforce_speed_mult(3, false) - REINFORCE_TIER3_MULT).abs() < 1e-4);
    }

    #[test]
    fn test_road_queue_pauses_training_then_paves_and_resumes() {
        use crate::balance::ROAD_BUILD_TIME_SEC;
        use crate::map::grid::ROAD_BUILD_COST;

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
            "auto-training should pause while saving for queued road"
        );
        assert!(nations[0].is_road_queued(target_rid));
        assert!(nations[0].active_build.is_none());

        // Once Gold crosses ROAD_BUILD_COST, Gold is deducted upfront and build timer starts.
        // Auto-training slows down by BUILD_ACTIVE_TRAIN_SPEED_MULT during active construction.
        nations[0].gold = ROAD_BUILD_COST + 120.0;
        nations[0].train_cooldown = TRAIN_INTERVAL_SEC;
        let active_dt = (ROAD_BUILD_TIME_SEC * 0.4).min(TRAIN_INTERVAL_SEC * 2.0);
        let built_mid = update_economy(active_dt, &mut map, &mut nations, &mut pools, &mut rng);
        assert!(!built_mid);
        assert!(nations[0].active_build.is_some());
        assert!(map.has_unbuilt_road(target_rid));
        assert!(
            nations[0].gold < ROAD_BUILD_COST + 120.0,
            "gold should be deducted upfront when construction starts"
        );
        let expected_rem_cd = TRAIN_INTERVAL_SEC
            - active_dt * BUILD_ACTIVE_TRAIN_SPEED_MULT * crate::balance::REINFORCE_TIER3_MULT;
        assert!(
            (nations[0].train_cooldown - expected_rem_cd).abs() < 1e-3,
            "train cooldown should advance at BUILD_ACTIVE_TRAIN_SPEED_MULT while building"
        );

        // Completing the remaining build time paves the road, clears active_build, and sets flow_dirty.
        let built_now = update_economy(
            ROAD_BUILD_TIME_SEC - active_dt + 0.05,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng,
        );
        assert!(built_now);
        assert!(!map.has_unbuilt_road(target_rid));
        assert!(!nations[0].has_pending_builds());
        assert!(nations[0].armies[0].flow_dirty);

        // Next tick with enough Gold resumes full-speed Soldier auto-training for faction 0.
        let soldiers_after_build = nations[0].armies[0].current;
        nations[0].gold = 40.0;
        nations[0].train_cooldown = 0.0;
        update_economy(0.1, &mut map, &mut nations, &mut pools, &mut rng);
        assert!(
            nations[0].armies[0].current > soldiers_after_build,
            "auto-training should resume at full speed after road construction completes"
        );
    }

    #[test]
    fn test_soldier_upkeep_drains_gold_and_floors_at_zero() {
        let mut map = generate_map(1337);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(5);

        // Isolate faction 0 from mines and spawn enough soldiers that upkeep exceeds base 3.5g/s.
        for r in &mut map.regions {
            if r.owner == Some(FactionId(0)) && r.kind != RegionKind::Capital {
                r.owner = None;
            }
        }
        let cap_pos = map.region(nations[0].capital_region).center_world;
        for _ in 0..100 {
            pools.spawn_unit(FactionId(0), cap_pos, ArmyLink::army_card(0, 0));
        }

        // Prevent new spawns so we observe pure net upkeep drain down to 0.0 Gold.
        nations[0].train_cooldown = 100.0;
        nations[0].gold = 5.0;
        update_economy(0.5, &mut map, &mut nations, &mut pools, &mut rng);

        let expected_upkeep = 100.0 * SOLDIER_UPKEEP_PER_SEC;
        let expected_net = BASE_CAPITAL_GOLD_PER_SEC - expected_upkeep;
        assert!(expected_net < 0.0);
        assert!((nations[0].last_upkeep_per_sec - expected_upkeep).abs() < 1e-2);
        assert!((nations[0].last_income_per_sec - expected_net).abs() < 1e-2);
        assert!(nations[0].gold < 5.0 && nations[0].gold > 0.0);

        // Further upkeep ticks clamp Gold cleanly at 0.0 without going negative.
        update_economy(5.0, &mut map, &mut nations, &mut pools, &mut rng);
        assert_eq!(nations[0].gold, 0.0);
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
        assert!(!nations[0].has_pending_builds());
    }

    #[test]
    fn test_active_build_manual_cancel_refunds_and_capture_forfeits_gold() {
        use crate::balance::{PORT_BUILD_TIME_SEC, ROAD_BUILD_TIME_SEC};
        use crate::map::grid::{PORT_BUILD_COST, ROAD_BUILD_COST};

        let mut map = generate_map(1337);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(9);

        let road_rid = map
            .regions
            .iter()
            .find(|r| r.kind == RegionKind::Standard && map.has_unbuilt_road(r.id))
            .expect("map has unbuilt standard road region")
            .id;
        let port_rid = map
            .regions
            .iter()
            .find(|r| r.kind == RegionKind::Standard && r.id != road_rid && r.port.is_some())
            .expect("map has standard coastal port site")
            .id;

        map.region_mut(road_rid).owner = Some(FactionId(0));
        map.region_mut(road_rid).supplied = true;
        map.region_mut(port_rid).owner = Some(FactionId(0));
        map.region_mut(port_rid).supplied = true;

        // Keep income isolated to verify exact Gold deduction, refund, and forfeiture.
        let cap_rid = nations[0].capital_region;
        map.region_mut(cap_rid).owner = None;
        nations[0].gold = ROAD_BUILD_COST;
        assert!(nations[0].toggle_road_queue(road_rid));

        // Start active road construction: upfront Gold deducted.
        update_economy(
            ROAD_BUILD_TIME_SEC * 0.4,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng,
        );
        assert!(nations[0].active_build.is_some());
        assert!((nations[0].gold - 0.0).abs() < 1e-3);

        // Manual cancel via toggle refunds 100% Gold and clears active build.
        assert!(!nations[0].toggle_road_queue(road_rid));
        assert!(nations[0].active_build.is_none());
        assert!((nations[0].gold - ROAD_BUILD_COST).abs() < 1e-3);

        // Start active port construction, then test cancel_front_build_order refund.
        nations[0].gold = PORT_BUILD_COST;
        assert!(nations[0].toggle_port_queue(port_rid));
        update_economy(
            PORT_BUILD_TIME_SEC * 0.3,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng,
        );
        assert!(nations[0].active_build.is_some());
        assert!((nations[0].gold - 0.0).abs() < 1e-3);
        assert!(nations[0].cancel_front_build_order());
        assert!(nations[0].active_build.is_none());
        assert!((nations[0].gold - PORT_BUILD_COST).abs() < 1e-3);

        // Re-start active road construction, then lose ownership -> active_build pruned & Gold forfeited.
        nations[0].gold = ROAD_BUILD_COST;
        assert!(nations[0].toggle_road_queue(road_rid));
        update_economy(
            ROAD_BUILD_TIME_SEC * 0.3,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng,
        );
        assert!(nations[0].active_build.is_some());
        assert!((nations[0].gold - 0.0).abs() < 1e-3);

        map.region_mut(road_rid).owner = Some(FactionId(1));
        let built = update_economy(0.1, &mut map, &mut nations, &mut pools, &mut rng);
        assert!(!built);
        assert!(nations[0].active_build.is_none());
        assert!((nations[0].gold - 0.0).abs() < 1e-3);
    }

    #[test]
    fn test_unified_build_queue_executes_road_then_port_fifo() {
        use crate::balance::{PORT_BUILD_TIME_SEC, ROAD_BUILD_TIME_SEC};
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

        // With 45g, Road (40g) starts active build; Port (150g) stays queued.
        nations[0].gold = ROAD_BUILD_COST + 5.0;
        nations[0].armies[0].flow_dirty = false;
        assert!(!update_economy(
            ROAD_BUILD_TIME_SEC * 0.5,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng
        ));
        assert_eq!(
            nations[0].active_build.map(|ab| ab.order),
            Some(BuildOrder::Road(road_rid))
        );
        assert_eq!(
            nations[0].build_queue.front(),
            Some(&BuildOrder::Port(port_rid))
        );

        // Complete Road build timer; Port still waits for Gold.
        assert!(update_economy(
            ROAD_BUILD_TIME_SEC,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng
        ));
        assert!(!map.has_unbuilt_road(road_rid));
        assert!(nations[0].active_build.is_none());
        assert!(map.is_port_buildable(port_rid, FactionId(0)));
        assert_eq!(
            nations[0].build_queue.front(),
            Some(&BuildOrder::Port(port_rid))
        );
        assert!(nations[0].armies[0].flow_dirty);

        // Once Gold reaches PORT_BUILD_COST, the Port starts and completes after PORT_BUILD_TIME_SEC even while unsupplied.
        nations[0].gold = PORT_BUILD_COST;
        nations[0].armies[0].flow_dirty = false;
        assert!(!update_economy(
            PORT_BUILD_TIME_SEC * 0.5,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng
        ));
        assert_eq!(
            nations[0].active_build.map(|ab| ab.order),
            Some(BuildOrder::Port(port_rid))
        );
        assert!(update_economy(
            PORT_BUILD_TIME_SEC,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng
        ));
        assert!(!map.is_port_buildable(port_rid, FactionId(0)));
        assert!(map.region(port_rid).port.is_some_and(|p| p.built));
        assert!(!nations[0].has_pending_builds());
        assert!(nations[0].armies[0].flow_dirty);
    }

    #[test]
    fn test_fort_build_timer_upkeep_and_forward_maniple_spawning() {
        use crate::balance::{
            FORT_BUILD_COST, FORT_BUILD_TIME_SEC, FORT_STRONGHOLD_MAX_HP, FORT_UPKEEP_PER_SEC,
        };

        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(17);

        let cap = nations[0].capital_region;
        let hop1 = map.land_neighbors(cap).next().expect("cap has neighbor");
        let fort_rid = map
            .land_neighbors(hop1)
            .find(|&n| n != cap && !map.has_neighbor(n, cap) && map.region(n).kind != RegionKind::Capital)
            .expect("map has a non-capital region 2 hops from capital");
        let front_rid = map
            .land_neighbors(fort_rid)
            .find(|&n| n != hop1 && n != cap)
            .unwrap_or(fort_rid);

        map.region_mut(hop1).owner = Some(FactionId(0));
        map.region_mut(fort_rid).owner = Some(FactionId(0));
        map.recompute_supply();
        assert!(map.is_fort_buildable(fort_rid, FactionId(0)));

        nations[0].gold = FORT_BUILD_COST + 100.0;
        assert!(nations[0].toggle_fort_queue(fort_rid));

        // Build completes after FORT_BUILD_TIME_SEC -> Fort active, Stronghold 300 HP.
        assert!(update_economy(
            FORT_BUILD_TIME_SEC + 0.1,
            &mut map,
            &mut nations,
            &mut pools,
            &mut rng
        ));
        assert!(map.region(fort_rid).fort);
        assert_eq!(map.region(fort_rid).stronghold_max_hp, FORT_STRONGHOLD_MAX_HP);

        // Move Army 0 Banner directly onto Fort R2 and drain train cooldown so next Maniple spawns in-field.
        move_banner(&mut nations[0], 0, fort_rid, &map);
        let before_entities = pools.units.len();
        nations[0].train_cooldown = 0.0;
        update_economy(0.05, &mut map, &mut nations, &mut pools, &mut rng);

        assert!(
            nations[0].last_upkeep_per_sec >= FORT_UPKEEP_PER_SEC,
            "upkeep should include active Frontier Fort cost"
        );
        assert_eq!(nations[0].armies[0].reinforce_tier, 2);
        assert_eq!(
            pools.units.len(),
            before_entities + 1,
            "auto-training should spawn 1 Maniple entity"
        );

        let fort_world = map.region(fort_rid).center_world;
        let cap_world = map.region(cap).center_world;
        let newest = pools
            .positions
            .iter()
            .map(|(_, &p)| p)
            .min_by(|a, b| a.distance_squared(fort_world).total_cmp(&b.distance_squared(fort_world)))
            .expect("spawned maniple position exists");
        assert!(
            newest.distance(fort_world) < newest.distance(cap_world),
            "new Maniple should spawn at forward Fort R{fort_rid}, not rear Capital R{cap}"
        );

        // Moving Banner into unowned frontline front_rid blocks spawning until captured.
        if front_rid != fort_rid {
            move_banner(&mut nations[0], 0, front_rid, &map);
            recompute_army_supply(&map, &mut nations, &mut pools);
            assert!(!nations[0].armies[0].can_reinforce());
            let count_before_hostile = pools.units.len();
            nations[0].train_cooldown = 0.0;
            update_economy(0.05, &mut map, &mut nations, &mut pools, &mut rng);
            assert_eq!(pools.units.len(), count_before_hostile);
        }
    }

    #[test]
    fn test_split_card_cap_no_overflow_when_other_army_ineligible() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(3);

        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;
        let hostile = map
            .navigable_neighbors(cap)
            .find(|&n| map.region(n).owner != Some(FactionId(0)))
            .expect("capital has hostile/neutral neighbor");

        // Spawn enough squads to split into 2 Armies (e.g. 24 soldiers -> 12 / 12), while
        // nation pop_cap will be 50 (25 / 25 split card caps).
        for i in 0..6 {
            pools.spawn_maniple(
                FactionId(0),
                cap_pos + vec2(i as f32 * 2.0, 0.0),
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        assert_eq!(crate::sim::army::split_army(&mut nations[0], 0, &map, &mut pools), Some(1));

        // Park Army 1 in hostile territory (ineligible to reinforce); keep Army 0 at Capital.
        move_banner(&mut nations[0], 1, hostile, &map);
        nations[0].gold = 500.0;

        for _ in 0..20 {
            nations[0].train_cooldown = 0.0;
            update_economy(0.1, &mut map, &mut nations, &mut pools, &mut rng);
        }
        recount_rosters(&mut nations, &pools);

        // pop_cap is 50 (Capital only) -> Army 0 cap = 25, Army 1 cap = 25.
        // Army 0 must stop cleanly at 25 rather than overflowing into Army 1's half!
        assert_eq!(nations[0].pop_cap, 50);
        assert_eq!(nations[0].armies[0].cards[0].cap, 25);
        assert_eq!(nations[0].armies[0].current, 25);
        assert_eq!(nations[0].armies[1].current, 12);
        assert_eq!(nations[0].pop_used, 37);
        assert!(!crate::sim::army::is_army_actively_reinforcing(&nations[0], 0));
    }

    #[test]
    fn test_reinforce_spawn_emerges_from_hub_or_outer_ring_inside_region() {
        let mut map = generate_map(42);
        let mut rng = SimpleRng::new(99);
        let cap = map
            .regions
            .iter()
            .find(|r| r.kind == RegionKind::Capital)
            .expect("map has capital")
            .id;
        map.recompute_supply();
        let hub = map.region(cap).center_world;

        // 1) When Banner sits on Stronghold, spawns stay strictly passable inside `cap`
        //    and emerge away from the Banner pin (outer ring when space permits).
        let mut outer_hits = 0usize;
        for _ in 0..20 {
            let pos = pick_passable_spawn_pos_in_region(&map, cap, hub, &mut rng);
            let cell = map.world_to_cell(pos).expect("spawn inside map bounds");
            assert!(map.cell(cell.0, cell.1).is_passable());
            assert_eq!(map.cell(cell.0, cell.1).region_id, Some(cap));
            if pos.distance(hub) >= 24.0 {
                outer_hits += 1;
            }
        }
        assert!(
            outer_hits > 0,
            "spawns around stronghold Banner should emerge in outer ring"
        );

        // 2) When Banner stands >36px away inside the same region, fresh spawns emerge near the Stronghold hub.
        let far_anchor = (0..map.height)
            .flat_map(|y| (0..map.width).map(move |x| (x, y)))
            .filter_map(|(x, y)| {
                let c = map.cell(x, y);
                if c.region_id == Some(cap) && c.is_passable() {
                    let w = map.cell_to_world_center(x, y);
                    (w.distance(hub) > 40.0).then_some(w)
                } else {
                    None
                }
            })
            .next()
            .expect("capital has passable cell >40px from hub");
        let spawned = pick_passable_spawn_pos_in_region(&map, cap, far_anchor, &mut rng);
        let sc = map.world_to_cell(spawned).expect("spawn inside map");
        assert!(map.cell(sc.0, sc.1).is_passable());
        assert_eq!(map.cell(sc.0, sc.1).region_id, Some(cap));
        assert!(
            spawned.distance(hub) <= 34.0,
            "when Banner is away from Stronghold, levied squad should spawn near Stronghold (dist={})",
            spawned.distance(hub)
        );
    }

    #[test]
    fn test_cutoff_reduces_pop_cap_halts_reinforcement_and_pauses_fort_upkeep() {
        use crate::balance::FORT_UPKEEP_PER_SEC;

        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(19);

        let cap = nations[0].capital_region;
        let hop1 = map
            .land_neighbors(cap)
            .find(|&n| map.region(n).kind != RegionKind::Capital)
            .expect("capital has non-capital neighbor");
        let hop2 = map
            .land_neighbors(hop1)
            .find(|&n| {
                n != cap && !map.has_neighbor(n, cap) && map.region(n).kind != RegionKind::Capital
            })
            .expect("hop1 has non-capital neighbor 2 hops from capital");

        map.region_mut(hop1).owner = Some(FactionId(0));
        map.region_mut(hop2).owner = Some(FactionId(0));
        map.recompute_supply();
        assert!(map.build_fort_for_region(hop2) > 0);

        // Spawn 60 live soldiers at Capital (above single-Capital cap of 50, below 3-region cap of 70).
        let cap_pos = map.region(cap).center_world;
        for i in 0..15 {
            pools.spawn_maniple(
                FactionId(0),
                cap_pos + vec2((i % 5) as f32 * 2.0, (i / 5) as f32 * 2.0),
                ArmyLink::army_card(0, 0),
                4,
            );
        }

        nations[0].gold = 500.0;
        nations[0].train_cooldown = 10.0;
        update_economy(0.05, &mut map, &mut nations, &mut pools, &mut rng);
        assert_eq!(nations[0].pop_cap, POP_CAP_BASE + 3 * POP_CAP_PER_REGION);
        assert_eq!(nations[0].pop_used, 60);
        let expected_supplied_upkeep = 60.0 * SOLDIER_UPKEEP_PER_SEC + FORT_UPKEEP_PER_SEC;
        assert!((nations[0].last_upkeep_per_sec - expected_supplied_upkeep).abs() < 1e-3);

        // Cut off hop2 (with its Fort) by flipping hop1 to Faction 1.
        map.region_mut(hop1).owner = Some(FactionId(1));
        map.recompute_supply();
        assert!(!map.region(hop2).supplied);

        nations[0].train_cooldown = 0.0;
        update_economy(0.05, &mut map, &mut nations, &mut pools, &mut rng);

        // Pop Cap drops to single supplied Capital (50), live soldiers stay intact at 60,
        // reinforcement halts, and cut-off Fort upkeep pauses.
        assert_eq!(nations[0].pop_cap, POP_CAP_BASE + POP_CAP_PER_REGION);
        assert_eq!(nations[0].pop_used, 60);
        assert!(!crate::sim::army::is_army_actively_reinforcing(&nations[0], 0));
        let expected_cutoff_upkeep = 60.0 * SOLDIER_UPKEEP_PER_SEC;
        assert!((nations[0].last_upkeep_per_sec - expected_cutoff_upkeep).abs() < 1e-3);

        // Reconnecting hop1 restores 3-region Pop Cap (70), Fort upkeep, and auto-training.
        map.region_mut(hop1).owner = Some(FactionId(0));
        map.recompute_supply();
        nations[0].train_cooldown = 0.0;
        update_economy(0.05, &mut map, &mut nations, &mut pools, &mut rng);
        assert_eq!(nations[0].pop_cap, POP_CAP_BASE + 3 * POP_CAP_PER_REGION);
        assert!(nations[0].pop_used > 60);
        assert!(
            nations[0].last_upkeep_per_sec > nations[0].pop_used as f32 * SOLDIER_UPKEEP_PER_SEC + 0.5
        );
    }

    #[test]
    fn test_sequential_recruits_consolidate_into_maniple_capacity() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(13);

        let f0_units = |pools: &UnitPools| -> Vec<EntityId> {
            pools
                .units
                .iter()
                .filter_map(|(id, u)| (u.faction == FactionId(0)).then_some(id))
                .collect()
        };

        nations[0].gold = 200.0;
        nations[0].train_cooldown = 0.0;
        update_economy(0.05, &mut map, &mut nations, &mut pools, &mut rng);
        assert_eq!(f0_units(&pools).len(), 1);
        assert_eq!(nations[0].pop_used, TRAIN_BATCH_SIZE as usize);

        // Second recruit tick tops up the existing partial Maniple to MANIPLE_CAPACITY (8)
        // instead of creating a second entity.
        nations[0].train_cooldown = 0.0;
        update_economy(0.05, &mut map, &mut nations, &mut pools, &mut rng);
        let after_second = f0_units(&pools);
        assert_eq!(
            after_second.len(),
            1,
            "sequential 4-soldier batches should consolidate into a single {MANIPLE_CAPACITY}-soldier Maniple"
        );
        assert_eq!(pools.alive_soldiers(after_second[0]), MANIPLE_CAPACITY);
        assert_eq!(nations[0].pop_used, MANIPLE_CAPACITY as usize);

        // Third recruit tick spawns a fresh entity once the first Maniple reaches MANIPLE_CAPACITY.
        nations[0].train_cooldown = 0.0;
        update_economy(0.05, &mut map, &mut nations, &mut pools, &mut rng);
        assert_eq!(f0_units(&pools).len(), 2);
        assert_eq!(
            nations[0].pop_used,
            MANIPLE_CAPACITY as usize + TRAIN_BATCH_SIZE as usize
        );
    }
}
