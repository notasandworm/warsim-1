use coffeebean::toolkit::prelude::Vec2;

use crate::balance::{
    INTERCEPT_CLUSTER_BREAK_RADIUS, INTERCEPT_CLUSTER_RADIUS, INTERCEPT_REPATH_COOLDOWN,
    INTERCEPT_REPATH_DIST, STRONGHOLD_SNAP_RADIUS,
};
use crate::config::MAX_FACTIONS;
use crate::map::grid::{FactionId, MapGrid, RegionId};
use crate::sim::army::{
    ArmyOrder, NationState, complete_merge, is_army_physically_at_region, resolve_intercept_spot,
};
use crate::sim::ecs::UnitPools;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RmbOrderTarget {
    MergeFriendly {
        target_army: usize,
    },
    Stronghold(RegionId),
    InterceptEnemy {
        target_faction: FactionId,
        target_army: usize,
        click_world: Vec2,
    },
    WorldPoint(Vec2),
}

/// Resolves right-click priority for an active friendly Army:
/// 1. Hovering the other friendly Army's Banner orders a Merge.
/// 2. Stronghold/Mine/Capital within `STRONGHOLD_SNAP_RADIUS` always targets the Stronghold.
/// 3. Enemy soldiers in the open trigger live-unit Intercept.
/// 4. Walkable ground moves the Banner there.
///
/// Enemy Banner pins never hijack RMB.
pub fn resolve_rmb_target(
    map: &MapGrid,
    world_mouse: Vec2,
    player_faction: usize,
    active_army: usize,
    hovered_banner: Option<(FactionId, usize)>,
    hovered_unit_army: Option<(FactionId, usize)>,
) -> RmbOrderTarget {
    if let Some((f, target_army)) = hovered_banner
        && f.index() == player_faction
        && target_army != active_army
    {
        return RmbOrderTarget::MergeFriendly { target_army };
    }

    let stronghold_hit = map
        .regions
        .iter()
        .filter_map(|r| {
            let d = r.center_world.distance(world_mouse);
            if d <= STRONGHOLD_SNAP_RADIUS {
                Some((r.id, d))
            } else {
                None
            }
        })
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(rid, _)| rid);

    if let Some(rid) = stronghold_hit {
        return RmbOrderTarget::Stronghold(rid);
    }

    if let Some((target_faction, target_army)) =
        hovered_unit_army.filter(|(f, _)| f.index() != player_faction)
    {
        return RmbOrderTarget::InterceptEnemy {
            target_faction,
            target_army,
            click_world: world_mouse,
        };
    }

    RmbOrderTarget::WorldPoint(world_mouse)
}

/// Resolves all `ArmyOrder::Intercept` orders against the target enemy Army's nearest live
/// unit cluster, ignoring distant Capital reinforcement streams and throttling flow-field rebuilds.
/// Falls back to holding the last position once the target nation is eliminated or no units
/// remain near the tracked cluster.
pub fn resolve_intercept_orders(
    dt: f32,
    map: &MapGrid,
    nations: &mut [NationState],
    pools: &UnitPools,
) {
    let any_intercept = nations.iter().any(|n| {
        n.alive
            && n.armies
                .iter()
                .any(|a| matches!(a.order, ArmyOrder::Intercept { .. }))
    });
    if !any_intercept {
        return;
    }

    let mut alive_armies = [(false, 0usize); MAX_FACTIONS];
    for (fi, n) in nations.iter().enumerate().take(MAX_FACTIONS) {
        alive_armies[fi] = (n.alive, n.armies.len());
    }

    let mut target_positions: Vec<Vec2> = Vec::with_capacity(64);
    let cluster_radius_sq = INTERCEPT_CLUSTER_RADIUS * INTERCEPT_CLUSTER_RADIUS;
    let break_radius_sq = INTERCEPT_CLUSTER_BREAK_RADIUS * INTERCEPT_CLUSTER_BREAK_RADIUS;
    let repath_dist_sq = INTERCEPT_REPATH_DIST * INTERCEPT_REPATH_DIST;

    for nation in nations.iter_mut() {
        if !nation.alive {
            continue;
        }
        let my_faction = nation.faction;

        for army in &mut nation.armies {
            let ArmyOrder::Intercept {
                target_faction,
                target_army,
            } = army.order
            else {
                continue;
            };

            army.intercept_repath_timer = (army.intercept_repath_timer - dt).max(0.0);

            let tfi = target_faction.index();
            let valid_target = target_faction != my_faction
                && tfi < alive_armies.len()
                && alive_armies[tfi].0
                && target_army < alive_armies[tfi].1;

            let mut seed_pos: Option<Vec2> = None;
            if valid_target {
                target_positions.clear();
                let mut best_dist_sq = f32::INFINITY;
                for (id, unit) in pools.units.iter() {
                    if unit.faction != target_faction {
                        continue;
                    }
                    if pools.army_links.get(id).is_none_or(|l| l.army_idx() != target_army) {
                        continue;
                    }
                    let Some(&pos) = pools.positions.get(id) else {
                        continue;
                    };
                    target_positions.push(pos);
                    let d_sq = pos.distance_squared(army.banner_world);
                    if d_sq < best_dist_sq {
                        best_dist_sq = d_sq;
                        seed_pos = Some(pos);
                    }
                }
            }

            let Some(seed) = seed_pos.filter(|s| s.distance_squared(army.banner_world) <= break_radius_sq)
            else {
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
                continue;
            };

            let mut sum = Vec2::ZERO;
            let mut count = 0u32;
            for &p in &target_positions {
                if p.distance_squared(seed) <= cluster_radius_sq {
                    sum += p;
                    count += 1;
                }
            }
            let cluster_center = if count > 0 {
                sum / count as f32
            } else {
                seed
            };

            army.banner_world = cluster_center;

            let cell_world = map.cell_to_world_center(army.banner_cell.0, army.banner_cell.1);
            if cluster_center.distance_squared(cell_world) >= repath_dist_sq
                && army.intercept_repath_timer <= 0.0
            {
                if let Some((rid, _, cell)) =
                    resolve_intercept_spot(map, cluster_center, army.banner_region)
                    && (army.banner_region != rid || army.banner_cell != cell)
                {
                    army.banner_region = rid;
                    army.banner_cell = cell;
                    army.flow_dirty = true;
                }
                army.intercept_repath_timer = INTERCEPT_REPATH_COOLDOWN;
            }
        }
    }
}

/// Tracks friendly `ArmyOrder::Merge` marches toward the target Army Banner and
/// completes the merge once the marching Army's soldiers physically arrive in the target region.
pub fn resolve_merge_orders(map: &MapGrid, nations: &mut [NationState], pools: &mut UnitPools) {
    for fi in 0..nations.len() {
        if !nations[fi].alive || nations[fi].armies.len() < 2 {
            continue;
        }
        let faction = nations[fi].faction;

        for a_idx in 0..nations[fi].armies.len() {
            let ArmyOrder::Merge { target_army } = nations[fi].armies[a_idx].order else {
                continue;
            };

            if target_army >= nations[fi].armies.len() || target_army == a_idx {
                let br = nations[fi].armies[a_idx].banner_region;
                nations[fi].armies[a_idx].order = ArmyOrder::Region(br);
                continue;
            }

            let dst_region = nations[fi].armies[target_army].banner_region;
            let dst_world = nations[fi].armies[target_army].banner_world;
            let dst_cell = nations[fi].armies[target_army].banner_cell;
            let src_empty_same = nations[fi].armies[a_idx].current == 0
                && nations[fi].armies[a_idx].banner_region == dst_region;
            let arrived = src_empty_same
                || (nations[fi].armies[a_idx].current > 0
                    && is_army_physically_at_region(
                        map,
                        pools,
                        faction,
                        a_idx,
                        dst_region,
                        dst_world,
                    ));

            if arrived {
                complete_merge(nations, fi, a_idx, target_army, map, pools);
                break;
            }

            let src = &mut nations[fi].armies[a_idx];
            if src.banner_region != dst_region || src.banner_cell != dst_cell {
                src.banner_region = dst_region;
                src.banner_world = dst_world;
                src.banner_cell = dst_cell;
                src.flow_dirty = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::{init_nations, move_banner, order_intercept, recount_rosters, split_army};
    use crate::sim::ecs::ArmyLink;
    use coffeebean::toolkit::prelude::vec2;

    #[test]
    fn test_rmb_stronghold_with_enemy_units_targets_stronghold_not_intercept_and_friendly_banner_merges() {
        let map = generate_map(42);
        let enemy_reg = map
            .regions
            .iter()
            .find(|r| r.owner == Some(FactionId(1)))
            .expect("map has faction 1 region");
        let click_on_stronghold = enemy_reg.center_world + vec2(12.0, -8.0);

        // Hovering the other friendly Banner always takes priority to trigger MergeFriendly.
        assert_eq!(
            resolve_rmb_target(
                &map,
                click_on_stronghold,
                0,
                0,
                Some((FactionId(0), 1)),
                Some((FactionId(1), 0)),
            ),
            RmbOrderTarget::MergeFriendly { target_army: 1 }
        );

        // Hovering own active Banner or enemy Banner does NOT trigger MergeFriendly.
        // Even with enemy soldiers hovered inside STRONGHOLD_SNAP_RADIUS, RMB targets Stronghold.
        let target = resolve_rmb_target(
            &map,
            click_on_stronghold,
            0,
            0,
            Some((FactionId(1), 0)),
            Some((FactionId(1), 0)),
        );
        assert_eq!(target, RmbOrderTarget::Stronghold(enemy_reg.id));

        // Clicking enemy soldiers out in the open (> STRONGHOLD_SNAP_RADIUS from any stronghold)
        // triggers live-unit Intercept.
        let open_pos = map
            .regions
            .iter()
            .find(|r| {
                let p = r.center_world + vec2(STRONGHOLD_SNAP_RADIUS + 30.0, 0.0);
                map.regions
                    .iter()
                    .all(|o| o.center_world.distance(p) > STRONGHOLD_SNAP_RADIUS)
            })
            .map(|r| r.center_world + vec2(STRONGHOLD_SNAP_RADIUS + 30.0, 0.0))
            .expect("map has open point outside stronghold snap radius");

        assert_eq!(
            resolve_rmb_target(&map, open_pos, 0, 0, None, Some((FactionId(1), 1))),
            RmbOrderTarget::InterceptEnemy {
                target_faction: FactionId(1),
                target_army: 1,
                click_world: open_pos,
            }
        );

        // Friendly units or empty ground resolve to WorldPoint.
        assert_eq!(
            resolve_rmb_target(&map, open_pos, 0, 0, None, Some((FactionId(0), 0))),
            RmbOrderTarget::WorldPoint(open_pos)
        );
    }

    #[test]
    fn test_resolve_merge_orders_follows_target_banner_and_completes_on_arrival() {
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
        pools.spawn_maniple(FactionId(0), cap_pos + vec2(10.0, 0.0), ArmyLink::army_card(0, 0), 4);
        split_army(&mut nations[0], 0, &map, &mut pools).expect("split succeeds");

        // Place Army 1 in `other` and issue a march-to-merge into Army 0 (at `cap`).
        move_banner(&mut nations[0], 1, other, &map);
        let a1_ids: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, u)| {
                (u.faction == FactionId(0)
                    && pools.army_links.get(id).is_some_and(|l| l.army_idx() == 1))
                .then_some(id)
            })
            .collect();
        for &id in &a1_ids {
            pools.positions.insert(id, other_pos);
        }

        let outcome = crate::sim::army::order_merge(&mut nations, 0, 1, 0, &map, &mut pools);
        assert_eq!(outcome, crate::sim::army::MergeOutcome::MarchingToMerge);

        // Before soldiers arrive, resolving keeps both Armies and follows Army 0 if it moves.
        resolve_merge_orders(&map, &mut nations, &mut pools);
        assert_eq!(nations[0].armies.len(), 2);

        // Move soldiers into Capital -> resolve_merge_orders finishes the merge cleanly.
        for &id in &a1_ids {
            pools.positions.insert(id, cap_pos);
        }
        resolve_merge_orders(&map, &mut nations, &mut pools);
        assert_eq!(nations[0].armies.len(), 1);
        assert_eq!(nations[0].armies[0].current, 8);
    }

    #[test]
    fn test_intercept_tracks_live_enemy_cluster_not_distant_banner() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        // Enemy Army 0's banner is planted far away at a neighbor of Faction 1's Capital,
        // while its actual live soldiers stand in a mid-map region far from that banner.
        let enemy_cap = nations[1].capital_region;
        let distant_banner_reg = map
            .navigable_neighbors(enemy_cap)
            .next()
            .expect("enemy capital has neighbor");
        move_banner(&mut nations[1], 0, distant_banner_reg, &map);

        let distant_banner_pos = map.region(distant_banner_reg).center_world;
        let field_reg = map
            .regions
            .iter()
            .max_by(|a, b| {
                a.center_world
                    .distance_squared(distant_banner_pos)
                    .partial_cmp(&b.center_world.distance_squared(distant_banner_pos))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap();
        let field_pos = field_reg.center_world;

        let u1 = pools.spawn_unit(FactionId(1), field_pos + vec2(-6.0, 0.0), ArmyLink::army_card(0, 0));
        let u2 = pools.spawn_unit(FactionId(1), field_pos + vec2(6.0, 0.0), ArmyLink::army_card(0, 0));
        recount_rosters(&mut nations, &pools);

        order_intercept(&mut nations[0], 0, FactionId(1), 0, field_pos, &map);
        assert!(
            nations[0].armies[0].banner_world.distance(field_pos) < 20.0,
            "initial intercept must anchor at live soldiers, not enemy banner"
        );
        assert_ne!(
            nations[0].armies[0].banner_region, distant_banner_reg,
            "intercept must ignore enemy's distant banner region"
        );

        // Enemy soldiers move 60px -> after cooldown, intercept follows the soldiers.
        let shift = vec2(60.0, 0.0);
        let target_cell = map
            .nearest_banner_cell(field_pos + shift)
            .unwrap_or(field_reg.center_cell);
        let shifted_center = map.cell_to_world_center(target_cell.0, target_cell.1);
        pools.positions.insert(u1, shifted_center + vec2(-5.0, 0.0));
        pools.positions.insert(u2, shifted_center + vec2(5.0, 0.0));

        nations[0].armies[0].flow_dirty = false;
        resolve_intercept_orders(INTERCEPT_REPATH_COOLDOWN + 0.1, &map, &mut nations, &pools);
        assert!(
            nations[0].armies[0]
                .banner_world
                .distance(shifted_center)
                < 10.0,
            "intercept should track moved live cluster"
        );
        assert_ne!(nations[0].armies[0].banner_region, distant_banner_reg);
    }

    #[test]
    fn test_intercept_ignores_distant_capital_recruits_and_falls_back_when_cluster_wiped() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        let enemy_cap = nations[1].capital_region;
        let cap_pos = map.region(enemy_cap).center_world;
        let frontline_reg = map
            .regions
            .iter()
            .find(|r| r.center_world.distance(cap_pos) > INTERCEPT_CLUSTER_BREAK_RADIUS + 80.0)
            .expect("map has a region well beyond break radius from enemy capital");
        let front_pos = frontline_reg.center_world;

        // Fresh recruits at enemy Capital + frontline soldiers far away.
        let _recruit1 = pools.spawn_unit(FactionId(1), cap_pos, ArmyLink::army_card(0, 0));
        let _recruit2 = pools.spawn_unit(FactionId(1), cap_pos + vec2(8.0, 0.0), ArmyLink::army_card(0, 0));
        let _recruit3 = pools.spawn_unit(FactionId(1), cap_pos + vec2(16.0, 0.0), ArmyLink::army_card(0, 0));
        let front1 = pools.spawn_unit(FactionId(1), front_pos, ArmyLink::army_card(0, 0));
        let front2 = pools.spawn_unit(FactionId(1), front_pos + vec2(6.0, 0.0), ArmyLink::army_card(0, 0));
        recount_rosters(&mut nations, &pools);

        order_intercept(&mut nations[0], 0, FactionId(1), 0, front_pos, &map);
        resolve_intercept_orders(0.1, &map, &mut nations, &pools);
        assert!(
            nations[0].armies[0].banner_world.distance(front_pos) < 20.0,
            "intercept must stay centered on frontline cluster and ignore distant Capital recruits"
        );

        // Wipe the frontline cluster -> even though recruits remain alive at enemy Capital,
        // Intercept must fall back to holding the last fought region instead of suiciding to Capital.
        pools.queue_despawn(front1);
        pools.queue_despawn(front2);
        pools.flush_despawns();
        recount_rosters(&mut nations, &pools);

        resolve_intercept_orders(0.1, &map, &mut nations, &pools);
        assert_eq!(
            nations[0].armies[0].order,
            ArmyOrder::Region(frontline_reg.id),
            "intercept must drop cleanly to local hold once local cluster is wiped"
        );
        assert!(
            nations[0].armies[0].banner_world.distance(cap_pos) > INTERCEPT_CLUSTER_BREAK_RADIUS
        );
    }

    #[test]
    fn test_intercept_throttles_flow_field_repaths() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        let enemy_pos = map.region(nations[1].capital_region).center_world;
        let enemy = pools.spawn_unit(FactionId(1), enemy_pos, ArmyLink::army_card(0, 0));
        recount_rosters(&mut nations, &pools);

        order_intercept(&mut nations[0], 0, FactionId(1), 0, enemy_pos, &map);
        // Simulate flow field having just been built and cooldown active.
        nations[0].armies[0].flow_dirty = false;
        nations[0].armies[0].intercept_repath_timer = INTERCEPT_REPATH_COOLDOWN;

        // Small move (< INTERCEPT_REPATH_DIST) updates banner_world without dirtying flow field.
        let small_shift = enemy_pos + vec2(15.0, 0.0);
        pools.positions.insert(enemy, small_shift);
        resolve_intercept_orders(0.6, &map, &mut nations, &pools);
        assert!(nations[0].armies[0].banner_world.distance(small_shift) < 1.0);
        assert!(
            !nations[0].armies[0].flow_dirty,
            "small cluster shift below INTERCEPT_REPATH_DIST must not dirty flow field"
        );

        // Large move (>= INTERCEPT_REPATH_DIST) while cooldown still active does NOT repath yet.
        let big_shift = enemy_pos + vec2(INTERCEPT_REPATH_DIST + 20.0, 0.0);
        let safe_big_cell = map.nearest_banner_cell(big_shift).unwrap();
        let safe_big_pos = map.cell_to_world_center(safe_big_cell.0, safe_big_cell.1);
        pools.positions.insert(enemy, safe_big_pos);
        nations[0].armies[0].intercept_repath_timer = 0.4;
        resolve_intercept_orders(0.1, &map, &mut nations, &pools);
        assert!(
            !nations[0].armies[0].flow_dirty,
            "repath must wait until intercept_repath_timer expires"
        );

        // Once cooldown expires, large shift updates banner_cell and marks flow_dirty.
        resolve_intercept_orders(0.35, &map, &mut nations, &pools);
        assert!(
            nations[0].armies[0].flow_dirty,
            "large cluster shift after cooldown must mark flow_dirty"
        );
        assert_eq!(nations[0].armies[0].banner_cell, safe_big_cell);
    }
}
