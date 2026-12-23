use std::collections::VecDeque;

use coffeebean::toolkit::prelude::Timer;

use crate::balance::{
    AI_AMPHIBIOUS_PENALTY, AI_BASE_PERSONALITIES, AI_DEFEND_BORDER_BASE,
    AI_DEFEND_BORDER_MINE_BONUS, AI_DEFEND_CAPITAL_BONUS, AI_DEFEND_ENEMY_UNIT_WEIGHT,
    AI_DEFEND_FORT_BONUS, AI_DEFEND_MINE_BONUS, AI_DEFEND_THREAT_BASE, AI_ENEMY_CAPITAL_SCORE,
    AI_ENEMY_MINE_AGGRO_WEIGHT, AI_ENEMY_MINE_GREED_WEIGHT, AI_ENEMY_STANDARD_SCORE,
    AI_FALLBACK_MAX_UNITS, AI_FALLBACK_OUTNUMBER_RATIO, AI_FORT_GOLD_RESERVE,
    AI_FORT_MIN_FRONT_HOPS, AI_HOP_DISTANCE_WEIGHT, AI_NEUTRAL_CAPITAL_SCORE,
    AI_NEUTRAL_MINE_SCORE, AI_NEUTRAL_STANDARD_SCORE, AI_OFFENSE_ENEMY_PENALTY,
    AI_OFFENSE_FRIENDLY_BONUS, AI_OPPORTUNISM_BONUS, AI_PERSONALITY_JITTER, AI_PERSONALITY_MIN,
    AI_SIEGE_COMMIT_BONUS, AI_SIEGE_COMMIT_HP_RATIO, AI_SPLIT_HEAVY_THREAT_ENEMIES,
    AI_SUPPLY_CUTOFF_MAX_BONUS, AI_SUPPLY_CUTOFF_MINE_BONUS, AI_SUPPLY_CUTOFF_REGION_BONUS,
    AI_TARGET_COMMIT_BONUS, AI_TICK_INTERVALS, AI_UNREACHABLE_HOPS, FORT_MAX_PER_NATION,
    MOVE_DISENGAGE_DURATION,
};
use crate::config::MAX_FACTIONS;
use crate::map::grid::{FactionId, MapGrid, RegionId, RegionKind};
use crate::sim::army::{
    BuildOrder, NationState, move_banner, recompute_army_supply, recount_rosters, set_force_split,
};
use crate::sim::ecs::{ArmyLink, CombatState, UnitPools};

#[derive(Clone, Copy, Debug)]
pub struct AiPersonality {
    pub aggression: f32,
    pub greed: f32,
    pub opportunism: f32,
}

pub struct AiBrain {
    pub faction: FactionId,
    pub enabled: bool,
    pub timer: Timer,
    pub personality: AiPersonality,
}

pub struct MacroAiState {
    pub brains: Vec<AiBrain>,
}

fn base_personality(index: usize) -> AiPersonality {
    let (aggression, greed, opportunism) = AI_BASE_PERSONALITIES[index % AI_BASE_PERSONALITIES.len()];
    AiPersonality {
        aggression,
        greed,
        opportunism,
    }
}

fn hash_jitter(seed: u64, faction_idx: usize, salt: u64) -> f32 {
    let mut x = seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((faction_idx as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add(salt.wrapping_mul(0x94D0_49BB_1331_11EB));
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let unit = ((x >> 40) as f32) / ((1u32 << 24) as f32);
    (unit * 2.0 - 1.0) * AI_PERSONALITY_JITTER
}

impl MacroAiState {
    /// Initializes `nation_count` nation brains with staggered 1.55s..2.00s utility-scoring timers.
    /// Pass `Some(FactionId(0))` for normal play, or `None` for an all-AI skirmish.
    pub fn new(human_faction: Option<FactionId>, nation_count: usize, seed: u64) -> Self {
        let count = nation_count.min(MAX_FACTIONS);

        let brains = (0..count)
            .map(|i| {
                let faction = FactionId(i as u8);
                let interval = AI_TICK_INTERVALS[i % AI_TICK_INTERVALS.len()];
                let mut timer = Timer::repeating(interval);
                timer.elapsed = (0.15 + 0.40 * i as f32) % interval;
                let base = base_personality(i);
                let personality = if i < AI_BASE_PERSONALITIES.len() {
                    base
                } else {
                    AiPersonality {
                        aggression: (base.aggression + hash_jitter(seed, i, 1))
                            .max(AI_PERSONALITY_MIN),
                        greed: (base.greed + hash_jitter(seed, i, 2)).max(AI_PERSONALITY_MIN),
                        opportunism: (base.opportunism + hash_jitter(seed, i, 3))
                            .max(AI_PERSONALITY_MIN),
                    }
                };
                AiBrain {
                    faction,
                    enabled: human_faction != Some(faction),
                    timer,
                    personality,
                }
            })
            .collect();

        Self { brains }
    }
}

fn graph_distances_from(map: &MapGrid, start: RegionId) -> Vec<u32> {
    let mut dist = vec![u32::MAX; map.regions.len()];
    let mut queue = VecDeque::new();
    dist[start as usize] = 0;
    queue.push_back(start);

    while let Some(curr) = queue.pop_front() {
        let d = dist[curr as usize];
        for n in map.navigable_neighbors(curr) {
            if dist[n as usize] == u32::MAX {
                dist[n as usize] = d + 1;
                queue.push_back(n);
            }
        }
    }
    dist
}

/// Estimates the supply-cutoff reward for capturing `blocked_rid` from `enemy_faction`.
/// Runs a lightweight Region Graph BFS from `enemy_cap` skipping `blocked_rid` and sums
/// values of supplied enemy regions (and Mines) that would lose supply.
fn supply_cutoff_bonus(
    map: &MapGrid,
    enemy_faction: FactionId,
    enemy_cap: RegionId,
    blocked_rid: RegionId,
    greed: f32,
) -> f32 {
    let blocked = map.region(blocked_rid);
    if blocked_rid == enemy_cap || !blocked.supplied {
        return 0.0;
    }

    // Leaf pre-check: a region with no built Port and fewer than 2 supplied enemy neighbors
    // cannot disconnect any other supplied region from the enemy Capital.
    let has_built_port = blocked.port.is_some_and(|p| p.built);
    let supplied_enemy_neighbors = map
        .supply_neighbors(blocked_rid)
        .filter(|&n| {
            let nr = map.region(n);
            nr.owner == Some(enemy_faction) && nr.supplied
        })
        .count();
    if !has_built_port && supplied_enemy_neighbors < 2 {
        return 0.0;
    }

    let region_count = map.regions.len();
    let mut visited = vec![false; region_count];
    let mut queue = VecDeque::new();
    visited[enemy_cap as usize] = true;
    queue.push_back(enemy_cap);

    while let Some(curr) = queue.pop_front() {
        for n in map.supply_neighbors(curr) {
            if n == blocked_rid || visited[n as usize] {
                continue;
            }
            let nr = map.region(n);
            if nr.owner == Some(enemy_faction) && nr.supplied {
                visited[n as usize] = true;
                queue.push_back(n);
            }
        }

        if let Some(port) = map.region(curr).port
            && port.built
        {
            let wb_id = port.water_body_id;
            for r in &map.regions {
                if r.id != blocked_rid
                    && !visited[r.id as usize]
                    && r.owner == Some(enemy_faction)
                    && r.supplied
                    && r.port.is_some_and(|p| p.built && p.water_body_id == wb_id)
                {
                    visited[r.id as usize] = true;
                    queue.push_back(r.id);
                }
            }
        }
    }

    let mut bonus = 0.0;
    for r in &map.regions {
        if r.id != blocked_rid
            && r.owner == Some(enemy_faction)
            && r.supplied
            && !visited[r.id as usize]
        {
            bonus += if r.kind == RegionKind::Mine {
                AI_SUPPLY_CUTOFF_MINE_BONUS * greed
            } else {
                AI_SUPPLY_CUTOFF_REGION_BONUS
            };
        }
    }
    bonus.min(AI_SUPPLY_CUTOFF_MAX_BONUS)
}

/// Runs staggered utility-scoring Macro AI for each enabled, alive nation.
pub fn update_macro_ai(
    dt: f32,
    map: &MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    ai: &mut MacroAiState,
) {
    for brain in &mut ai.brains {
        if !brain.enabled {
            continue;
        }
        let fi = brain.faction.index();
        if fi >= nations.len() || !nations[fi].alive {
            continue;
        }
        if !brain.timer.tick(dt) {
            continue;
        }

        recount_rosters(nations, pools);

        let active_factions = nations.len().min(MAX_FACTIONS);
        let region_count = map.regions.len();
        let mut units_in_region = vec![[0u16; MAX_FACTIONS]; region_count];
        let mut army_region_counts = vec![vec![0u16; region_count]; nations[fi].armies.len()];

        for (id, unit) in pools.units.iter() {
            let Some(&pos) = pools.positions.get(id) else {
                continue;
            };
            let ufi = unit.faction.index();
            if ufi >= active_factions {
                continue;
            }
            let soldiers = pools.alive_soldiers(id);
            if soldiers == 0 {
                continue;
            }
            let land_rid = map.region_at_world(pos);
            if unit.faction == brain.faction
                && let Some(rid) = land_rid
                && let Some(ArmyLink::Army(a_idx)) = pools.army_links.get(id).copied()
                && let Some(counts) = army_region_counts.get_mut(a_idx)
            {
                counts[rid as usize] = counts[rid as usize].saturating_add(soldiers);
            }

            // If a unit is crossing a Sea Lane (`region_at_world == None`), attribute it to its
            // Army's `banner_region` so defending Macro AI detects incoming naval threats.
            let rid_opt = land_rid.or_else(|| {
                if !nations[ufi].alive {
                    return None;
                }
                match pools.army_links.get(id).copied() {
                    Some(ArmyLink::Army(a_idx)) => {
                        nations[ufi].armies.get(a_idx).map(|a| a.banner_region)
                    }
                    _ => None,
                }
            });
            let Some(rid) = rid_opt else {
                continue;
            };
            units_in_region[rid as usize][ufi] =
                units_in_region[rid as usize][ufi].saturating_add(soldiers);
        }

        // Detect which enemy nations are currently fighting a third nation.
        let mut fighting_third_party = [false; MAX_FACTIONS];
        for (rid, counts) in units_in_region.iter().enumerate() {
            let reg_owner = map.region(rid as RegionId).owner;
            for f in 0..active_factions {
                if f == fi || counts[f] == 0 {
                    continue;
                }
                let other_enemy_present =
                    (0..active_factions).any(|o| o != fi && o != f && counts[o] > 0);
                let in_third_territory =
                    reg_owner.is_some_and(|o| o != brain.faction && o.index() != f);
                if other_enemy_present || in_third_territory {
                    fighting_third_party[f] = true;
                }
            }
        }

        let my_cap = nations[fi].capital_region;
        let cur_targets: Vec<RegionId> =
            nations[fi].armies.iter().map(|a| a.banner_region).collect();
        let dist_from_cap = graph_distances_from(map, my_cap);
        let p = brain.personality;

        // Precompute coastal WaterBodyIds touched by owned regions and whether land targets exist.
        let mut my_coastal_wbs: Vec<u16> = Vec::new();
        let mut has_land_expansion = false;
        for region in &map.regions {
            if region.owner == Some(brain.faction) {
                for &wb in &region.coastal_water_bodies {
                    if !my_coastal_wbs.contains(&wb) {
                        my_coastal_wbs.push(wb);
                    }
                }
                if map
                    .land_neighbors(region.id)
                    .any(|n| map.region(n).owner != Some(brain.faction))
                {
                    has_land_expansion = true;
                }
            }
        }

        // Score every candidate region (owned border regions, land neighbors, and opportunistic
        // amphibious targets across shared WaterBodyIds).
        let mut candidates: Vec<(RegionId, f32)> = Vec::new();
        for region in &map.regions {
            let rid = region.id;
            let ri = rid as usize;
            let my_units = units_in_region[ri][fi] as f32;
            let enemy_units: f32 = (0..active_factions)
                .filter(|&f| f != fi)
                .map(|f| units_in_region[ri][f] as f32)
                .sum();
            let dist = if dist_from_cap[ri] == u32::MAX {
                AI_UNREACHABLE_HOPS
            } else {
                dist_from_cap[ri] as f32
            };

            if region.owner == Some(brain.faction) {
                let is_border = map
                    .land_neighbors(rid)
                    .any(|n| map.region(n).owner != Some(brain.faction));
                if !is_border && enemy_units == 0.0 && rid != my_cap {
                    continue;
                }

                let mut score = 0.0;
                if enemy_units > 0.0 {
                    score += AI_DEFEND_THREAT_BASE + enemy_units * AI_DEFEND_ENEMY_UNIT_WEIGHT;
                    if region.kind == RegionKind::Capital {
                        score += AI_DEFEND_CAPITAL_BONUS;
                    } else if region.kind == RegionKind::Mine {
                        score += AI_DEFEND_MINE_BONUS * p.greed;
                    }
                    if region.fort {
                        score += AI_DEFEND_FORT_BONUS;
                    }
                } else if is_border {
                    score += AI_DEFEND_BORDER_BASE;
                    if region.kind == RegionKind::Mine {
                        score += AI_DEFEND_BORDER_MINE_BONUS * p.greed;
                    }
                }
                candidates.push((rid, score));
            } else {
                let touches_mine = map
                    .land_neighbors(rid)
                    .any(|n| map.region(n).owner == Some(brain.faction));
                let shares_water_body = !touches_mine
                    && region
                        .coastal_water_bodies
                        .iter()
                        .any(|wb| my_coastal_wbs.contains(wb));
                let allow_amphibious =
                    shares_water_body && (!has_land_expansion || enemy_units == 0.0);
                if !touches_mine && !allow_amphibious {
                    continue;
                }

                let mut score = match region.owner {
                    None => match region.kind {
                        RegionKind::Mine => AI_NEUTRAL_MINE_SCORE * p.greed,
                        RegionKind::Capital => AI_NEUTRAL_CAPITAL_SCORE,
                        RegionKind::Standard => AI_NEUTRAL_STANDARD_SCORE,
                    },
                    Some(enemy_faction) => {
                        let base = match region.kind {
                            RegionKind::Capital => AI_ENEMY_CAPITAL_SCORE * p.aggression,
                            RegionKind::Mine => {
                                AI_ENEMY_MINE_GREED_WEIGHT * p.greed
                                    + AI_ENEMY_MINE_AGGRO_WEIGHT * p.aggression
                            }
                            RegionKind::Standard => AI_ENEMY_STANDARD_SCORE * p.aggression,
                        };
                        let opp_bonus = if fighting_third_party[enemy_faction.index()] {
                            AI_OPPORTUNISM_BONUS * p.opportunism
                        } else {
                            0.0
                        };
                        let enemy_cap = nations[enemy_faction.index()].capital_region;
                        let cutoff =
                            supply_cutoff_bonus(map, enemy_faction, enemy_cap, rid, p.greed);
                        base + opp_bonus + cutoff
                    }
                };

                if allow_amphibious && has_land_expansion {
                    // Land-first penalty so amphibious raids are opportunistic rather than constant.
                    score -= AI_AMPHIBIOUS_PENALTY;
                }
                score -= enemy_units * AI_OFFENSE_ENEMY_PENALTY;
                score += my_units * AI_OFFENSE_FRIENDLY_BONUS;
                score -= dist * AI_HOP_DISTANCE_WEIGHT;
                if cur_targets.contains(&rid) {
                    score += AI_TARGET_COMMIT_BONUS;
                    if region.stronghold_hp < region.stronghold_max_hp * AI_SIEGE_COMMIT_HP_RATIO {
                        score += AI_SIEGE_COMMIT_BONUS;
                    }
                }
                candidates.push((rid, score));
            }
        }

        candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        // Assign Army 1 and Army 2 to the top two distinct targets while preserving
        // existing Army-to-target matching so they never swap back and forth.
        let top0 = candidates.first().map(|c| c.0).unwrap_or(my_cap);
        let top1 = candidates
            .iter()
            .find(|c| c.0 != top0)
            .map(|c| c.0)
            .unwrap_or(top0);

        let nation = &mut nations[fi];
        let targets = if top0 != top1 && nation.armies.len() >= 2 {
            let cur0 = nation.armies[0].banner_region;
            let cur1 = nation.armies[1].banner_region;
            let keep_direct = usize::from(cur0 == top0) + usize::from(cur1 == top1);
            let keep_swapped = usize::from(cur0 == top1) + usize::from(cur1 == top0);
            if keep_swapped > keep_direct {
                [top1, top0]
            } else if keep_swapped == keep_direct {
                let b0 = nation.armies[0].banner_world;
                let b1 = nation.armies[1].banner_world;
                let p0 = map.region(top0).center_world;
                let p1 = map.region(top1).center_world;
                let d_direct = b0.distance(p0) + b1.distance(p1);
                let d_swapped = b0.distance(p1) + b1.distance(p0);
                if d_swapped + 1.0 < d_direct {
                    [top1, top0]
                } else {
                    [top0, top1]
                }
            } else {
                [top0, top1]
            }
        } else {
            [top0, top1]
        };
        let army1_target = targets[0];
        let army2_target = targets[1];

        for (a_idx, &target) in targets.iter().enumerate().take(nation.armies.len().min(2)) {
            let dominant_region = army_region_counts.get(a_idx).and_then(|counts| {
                counts
                    .iter()
                    .enumerate()
                    .filter(|&(_, &c)| c > 0)
                    .max_by_key(|&(_, &c)| c)
                    .map(|(rid, _)| rid as RegionId)
            });

            let mut ordered_target = target;
            let mut triggered_fallback = false;
            if let Some(real_rid) = dominant_region {
                let my_here = units_in_region[real_rid as usize][fi];
                let enemy_here: u16 = (0..active_factions)
                    .filter(|&f| f != fi)
                    .map(|f| units_in_region[real_rid as usize][f])
                    .sum();

                if real_rid != my_cap
                    && my_here > 0
                    && my_here < AI_FALLBACK_MAX_UNITS
                    && enemy_here > my_here.saturating_mul(AI_FALLBACK_OUTNUMBER_RATIO)
                {
                    let fallback_rid = map
                        .navigable_neighbors(real_rid)
                        .filter(|&n| map.region(n).owner == Some(brain.faction))
                        .max_by_key(|&n| {
                            let enemy_in_n: u16 = (0..active_factions)
                                .filter(|&f| f != fi)
                                .map(|f| units_in_region[n as usize][f])
                                .sum();
                            (
                                enemy_in_n == 0,
                                std::cmp::Reverse(enemy_in_n),
                                std::cmp::Reverse(dist_from_cap[n as usize]),
                            )
                        })
                        .unwrap_or(my_cap);
                    ordered_target = fallback_rid;
                    triggered_fallback = true;
                }
            }

            move_banner(nation, a_idx, ordered_target, map);
            if triggered_fallback {
                nation.armies[a_idx].disengage_timer = MOVE_DISENGAGE_DURATION;
                for (id, unit) in pools.units.iter() {
                    if unit.faction == brain.faction
                        && pools.army_links.get(id) == Some(&ArmyLink::Army(a_idx))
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
            }
        }

        recompute_army_supply(map, std::slice::from_mut(nation), pools);

        // Adjust Force Split ratio based on threat concentration.
        let cap_enemy: u16 = (0..active_factions)
            .filter(|&f| f != fi)
            .map(|f| units_in_region[my_cap as usize][f])
            .sum();
        let target_enemy: u16 = (0..active_factions)
            .filter(|&f| f != fi)
            .map(|f| units_in_region[army1_target as usize][f])
            .sum();
        let desired_split = if army1_target == army2_target {
            100
        } else if cap_enemy > 0 || target_enemy >= AI_SPLIT_HEAVY_THREAT_ENEMIES {
            75
        } else {
            50
        };
        set_force_split(nation, desired_split, pools);

        // Queue a Port build order on both shores to establish Port-to-Port overseas Supply:
        // 1. Prioritize an unsupplied coastal beachhead with an unbuilt Port.
        // 2. Otherwise build a home coastal Port when crossing a WaterBodyId or flush with Gold.
        if !nation.has_pending_builds() {
            let my_landmasses: Vec<u16> = map
                .regions
                .iter()
                .filter(|r| r.owner == Some(brain.faction))
                .map(|r| r.landmass_id)
                .collect();
            let has_local_expansion = map
                .regions
                .iter()
                .any(|r| r.owner != Some(brain.faction) && my_landmasses.contains(&r.landmass_id));

            let unsupplied_beachhead_port = map
                .regions
                .iter()
                .find(|r| !r.supplied && map.is_port_buildable(r.id, brain.faction))
                .map(|r| r.id);

            let home_port = if unsupplied_beachhead_port.is_none()
                && (!has_local_expansion || nation.gold >= crate::map::grid::PORT_BUILD_COST)
            {
                let my_cap_lm = map.region(my_cap).landmass_id;
                let overseas_wbs: Vec<u16> = map
                    .regions
                    .iter()
                    .filter(|r| r.owner == Some(brain.faction) && r.landmass_id != my_cap_lm)
                    .flat_map(|r| r.coastal_water_bodies.iter().copied())
                    .collect();

                map.regions
                    .iter()
                    .filter(|r| r.supplied && map.is_port_buildable(r.id, brain.faction))
                    .filter_map(|r| {
                        let wb = r.port?.water_body_id;
                        let already_built_on_wb = map.regions.iter().any(|o| {
                            o.owner == Some(brain.faction)
                                && o.landmass_id == r.landmass_id
                                && o.port.is_some_and(|p| p.built && p.water_body_id == wb)
                        });
                        if already_built_on_wb {
                            return None;
                        }
                        let priority = if overseas_wbs.contains(&wb) { 2 } else { 1 };
                        Some((r.id, priority))
                    })
                    .max_by_key(|&(_, prio)| prio)
                    .map(|(rid, _)| rid)
            } else {
                None
            };

            if let Some(port_rid) = unsupplied_beachhead_port.or(home_port) {
                nation.build_queue.push_back(BuildOrder::Port(port_rid));
            } else if nation.gold >= AI_FORT_GOLD_RESERVE
                && map.owned_fort_count(brain.faction) < FORT_MAX_PER_NATION
            {
                let mut dist_from_hubs = vec![u32::MAX; region_count];
                let mut hub_q = VecDeque::new();
                for r in &map.regions {
                    if r.owner == Some(brain.faction) && r.supplied && (r.id == my_cap || r.fort) {
                        dist_from_hubs[r.id as usize] = 0;
                        hub_q.push_back(r.id);
                    }
                }
                while let Some(curr) = hub_q.pop_front() {
                    let d = dist_from_hubs[curr as usize];
                    for n in map.navigable_neighbors(curr) {
                        if dist_from_hubs[n as usize] == u32::MAX {
                            dist_from_hubs[n as usize] = d + 1;
                            hub_q.push_back(n);
                        }
                    }
                }

                let far_target = [army1_target, army2_target]
                    .into_iter()
                    .filter(|&t| dist_from_hubs[t as usize] >= AI_FORT_MIN_FRONT_HOPS)
                    .max_by_key(|&t| dist_from_hubs[t as usize]);

                if let Some(front_rid) = far_target {
                    let dist_to_front = graph_distances_from(map, front_rid);
                    let front_pos = map.region(front_rid).center_world;
                    let best_fort = map
                        .regions
                        .iter()
                        .filter(|r| map.is_fort_buildable(r.id, brain.faction))
                        .filter(|r| {
                            let enemy_here: u16 = (0..active_factions)
                                .filter(|&f| f != fi)
                                .map(|f| units_in_region[r.id as usize][f])
                                .sum();
                            enemy_here == 0
                        })
                        .min_by(|a, b| {
                            let da = dist_to_front[a.id as usize];
                            let db = dist_to_front[b.id as usize];
                            (da == u32::MAX)
                                .cmp(&(db == u32::MAX))
                                .then_with(|| da.cmp(&db))
                                .then_with(|| {
                                    let wa = a.center_world.distance_squared(front_pos);
                                    let wb = b.center_world.distance_squared(front_pos);
                                    wa.total_cmp(&wb)
                                })
                        })
                        .map(|r| r.id);
                    if let Some(fort_rid) = best_fort {
                        nation.build_queue.push_back(BuildOrder::Fort(fort_rid));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::init_nations;
    use crate::sim::combat::{CombatWorld, step_combat};
    use crate::sim::economy::update_economy;
    use crate::sim::events::GameEvent;
    use crate::sim::rules::check_eliminations;
    use coffeebean::toolkit::prelude::{EventQueue, SimpleRng};

    #[test]
    fn test_four_ai_skirmish_expands_clashes_and_keeps_ecs_clean() {
        let mut map = generate_map(1337);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut ai = MacroAiState::new(None, nations.len(), 1337);
        let mut events = EventQueue::new();
        let mut rng = SimpleRng::new(999);

        let dt = 0.05;
        let mut total_captures = 0usize;
        for _ in 0..800 {
            recount_rosters(&mut nations, &pools);
            update_economy(dt, &mut map, &mut nations, &mut pools, &mut rng);
            step_combat(
                dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
            update_macro_ai(dt, &map, &mut nations, &mut pools, &mut ai);
            check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);

            events.flip();
            for ev in events.drain() {
                if matches!(ev, GameEvent::RegionCaptured { .. }) {
                    total_captures += 1;
                }
            }
        }

        let owned_non_cap = map
            .regions
            .iter()
            .filter(|r| r.kind != RegionKind::Capital && r.owner.is_some())
            .count();
        assert!(
            total_captures > 0 || owned_non_cap > 0,
            "expected 4 AI nations to expand and capture neutral regions"
        );

        for (_, &pos) in pools.positions.iter() {
            assert!(
                pos.x.is_finite() && pos.y.is_finite(),
                "unit position became non-finite"
            );
        }
        pools.audit_no_leaks();
    }

    #[test]
    fn test_ai_does_not_oscillate_between_two_equal_adjacent_mines() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut ai = MacroAiState::new(None, nations.len(), 1337);
        let mut events = EventQueue::new();
        let mut rng = SimpleRng::new(123);

        // Enable only Faction 0's AI.
        for brain in &mut ai.brains {
            brain.enabled = brain.faction == FactionId(0);
        }

        let cap = nations[0].capital_region;
        let mine_pair: Vec<RegionId> = map
            .navigable_neighbors(cap)
            .filter(|&n| map.region(n).owner.is_none())
            .take(2)
            .collect();
        assert_eq!(
            mine_pair.len(),
            2,
            "capital should have at least 2 neutral neighbors"
        );
        for &m in &mine_pair {
            let reg = map.region_mut(m);
            reg.kind = RegionKind::Mine;
            reg.stronghold_hp = 60.0;
            reg.stronghold_max_hp = 60.0;
        }

        let dt = 0.05;
        let mut prev: Option<(RegionId, RegionId)> = None;
        let mut swaps = 0usize;
        for _ in 0..300 {
            recount_rosters(&mut nations, &pools);
            update_economy(dt, &mut map, &mut nations, &mut pools, &mut rng);
            step_combat(
                dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
            update_macro_ai(dt, &map, &mut nations, &mut pools, &mut ai);

            let cur = (
                nations[0].armies[0].banner_region,
                nations[0].armies[1].banner_region,
            );
            if let Some((pa, pb)) = prev
                && pa != pb
                && cur == (pb, pa)
            {
                swaps += 1;
            }
            prev = Some(cur);
        }

        assert_eq!(
            swaps, 0,
            "AI armies must not swap back and forth between equal targets"
        );
        let captured = mine_pair
            .iter()
            .any(|&m| map.region(m).owner == Some(FactionId(0)));
        assert!(
            captured,
            "AI should capture at least one of the two adjacent mines"
        );
    }

    #[test]
    fn test_four_ai_skirmish_on_twin_continents_builds_port_and_stays_clean() {
        use crate::map::r#gen::generate_map_with;
        use crate::map::grid::MapArchetype;
        use crate::sim::combat::{CombatWorld, step_combat};
        use crate::sim::economy::update_economy;
        use coffeebean::toolkit::prelude::SimpleRng;

        let mut map = generate_map_with(1337, MapArchetype::TwinContinents);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut ai = MacroAiState::new(None, nations.len(), 1337);
        let mut events = EventQueue::new();
        let mut rng = SimpleRng::new(77);

        // Give the faction whose Capital shares a landmass with port_rid a coastal Port site
        // and enough Gold so the skirmish reliably tests AI Port queueing and activation.
        let port_rid = map
            .regions
            .iter()
            .find(|r| r.port.is_some() && r.kind != RegionKind::Capital)
            .expect("TwinContinents has a non-capital coastal port site")
            .id;
        let port_lm = map.region(port_rid).landmass_id;
        let port_faction = map
            .regions
            .iter()
            .find(|r| r.kind == RegionKind::Capital && r.landmass_id == port_lm)
            .and_then(|r| r.owner)
            .expect("port landmass has a capital");
        map.region_mut(port_rid).owner = Some(port_faction);
        map.region_mut(port_rid).supplied = true;
        nations[port_faction.index()].gold = crate::balance::PORT_BUILD_COST + 40.0;
        nations[port_faction.index()].train_cooldown = 1.5;

        let dt = 0.05;
        let steps = ((crate::balance::PORT_BUILD_TIME_SEC + 8.0) / dt).ceil() as usize;
        for _ in 0..steps {
            recount_rosters(&mut nations, &pools);
            update_economy(dt, &mut map, &mut nations, &mut pools, &mut rng);
            step_combat(
                dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
            update_macro_ai(dt, &map, &mut nations, &mut pools, &mut ai);
            check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);
            events.flip();
            events.drain().for_each(drop);
        }

        assert!(
            map.regions.iter().any(|r| r.port.is_some_and(|p| p.built)),
            "expected AI to build at least one port on TwinContinents"
        );
        for (_, pos) in pools.positions.iter() {
            assert!(
                pos.x.is_finite() && pos.y.is_finite(),
                "unit position became non-finite"
            );
        }
        pools.audit_no_leaks();
    }

    #[test]
    fn test_macro_ai_personalities_base_and_deterministic_jitter() {
        let a = MacroAiState::new(Some(FactionId(0)), 12, 1337);
        let b = MacroAiState::new(Some(FactionId(0)), 12, 1337);
        let c = MacroAiState::new(Some(FactionId(0)), 12, 9999);

        assert_eq!(a.brains.len(), 12);
        assert!(!a.brains[0].enabled);
        for brain in a.brains.iter().skip(1) {
            assert!(brain.enabled);
        }

        for (i, brain) in a
            .brains
            .iter()
            .enumerate()
            .take(AI_BASE_PERSONALITIES.len())
        {
            let base = base_personality(i);
            assert_eq!(brain.personality.aggression, base.aggression);
            assert_eq!(brain.personality.greed, base.greed);
            assert_eq!(brain.personality.opportunism, base.opportunism);
        }

        for i in 4..12 {
            assert_eq!(
                a.brains[i].personality.aggression,
                b.brains[i].personality.aggression
            );
            assert_eq!(a.brains[i].personality.greed, b.brains[i].personality.greed);
            assert_eq!(
                a.brains[i].personality.opportunism,
                b.brains[i].personality.opportunism
            );
        }

        let any_seed_diff = (4..12).any(|i| {
            (a.brains[i].personality.aggression - c.brains[i].personality.aggression).abs() > 1e-6
                || (a.brains[i].personality.greed - c.brains[i].personality.greed).abs() > 1e-6
                || (a.brains[i].personality.opportunism - c.brains[i].personality.opportunism).abs()
                    > 1e-6
        });
        assert!(
            any_seed_diff,
            "different seeds should jitter extra AI personalities"
        );
    }

    #[test]
    #[ignore = "Large 12-nation 2000-tick skirmish; run in release with --ignored --nocapture"]
    fn test_large_twelve_nation_skirmish_2000_ticks() {
        use std::time::Instant;

        use crate::config::{MapSize, MatchSettings};
        use crate::map::r#gen::generate_map_from;
        use crate::map::grid::MapArchetype;
        use crate::sim::combat::{CombatWorld, step_combat};
        use crate::sim::economy::update_economy;
        use coffeebean::toolkit::prelude::SimpleRng;

        let settings = MatchSettings {
            map_size: MapSize::Large,
            nation_count: 12,
            archetype: MapArchetype::InlandSea,
            seed: 1337,
        };
        let t0 = Instant::now();
        let mut map = generate_map_from(&settings);
        let gen_elapsed = t0.elapsed();
        let initial_owners: Vec<_> = map.regions.iter().map(|r| r.owner).collect();

        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut ai = MacroAiState::new(None, nations.len(), settings.seed);
        let mut events = EventQueue::new();
        let mut rng = SimpleRng::new(settings.seed.wrapping_mul(31).wrapping_add(7));

        let fixed_dt = 1.0 / 60.0;
        let sim_start = Instant::now();
        for _ in 0..2000 {
            recount_rosters(&mut nations, &pools);
            update_economy(fixed_dt, &mut map, &mut nations, &mut pools, &mut rng);
            step_combat(
                fixed_dt,
                &mut map,
                &mut nations,
                &mut pools,
                &mut combat,
                &mut events,
            );
            update_macro_ai(fixed_dt, &map, &mut nations, &mut pools, &mut ai);
            check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);
            events.flip();
            events.drain().for_each(drop);
        }
        let sim_elapsed = sim_start.elapsed();
        let changed_regions = map
            .regions
            .iter()
            .zip(initial_owners.iter())
            .filter(|(r, prev)| r.owner != **prev)
            .count();
        let alive_count = nations.iter().filter(|n| n.alive).count();
        eprintln!(
            "Large 12-nation skirmish: gen={gen_elapsed:?}, 2000 ticks={sim_elapsed:?}, units={}, changed_regions={changed_regions}, alive={alive_count}",
            pools.units.len()
        );
        assert!(
            changed_regions >= 1,
            "expected at least one region to change owner"
        );
        assert!(alive_count >= 1, "expected at least one nation alive");
        pools.audit_no_leaks();
    }

    #[test]
    fn test_macro_ai_prefers_supply_cutoff_chokepoint_over_equal_leaf() {
        use crate::map::grid::{ConnectionKind, Region, RegionConnection};

        let mut map = MapGrid::new(40, 20);
        let mk_region = |id: RegionId,
                         cell: (usize, usize),
                         kind: RegionKind,
                         owner: Option<FactionId>,
                         neighbors: &[RegionId]| {
            Region {
                id,
                center_cell: cell,
                center_world: map.cell_to_world_center(cell.0, cell.1),
                kind,
                owner,
                supplied: false,
                fort: false,
                stronghold_hp: 100.0,
                stronghold_max_hp: 100.0,
                mine_ramp: 0.0,
                cell_count: 16,
                landmass_id: 0,
                is_coastal: false,
                coastal_water_bodies: Vec::new(),
                port: None,
                connections: neighbors
                    .iter()
                    .map(|&neighbor| RegionConnection {
                        neighbor,
                        kind: ConnectionKind::Land,
                    })
                    .collect(),
            }
        };

        // R0 (F0 Cap) connects equally to R1 and R2 (both F1 Standard).
        // R3 (F1 Cap) connects to both R1 and R2, while R4 (F1 Mine) connects ONLY through R1.
        let regions = vec![
            mk_region(0, (5, 10), RegionKind::Capital, Some(FactionId(0)), &[1, 2]),
            mk_region(1, (15, 5), RegionKind::Standard, Some(FactionId(1)), &[0, 3, 4]),
            mk_region(2, (15, 15), RegionKind::Standard, Some(FactionId(1)), &[0, 3]),
            mk_region(3, (25, 10), RegionKind::Capital, Some(FactionId(1)), &[1, 2]),
            mk_region(4, (15, 0), RegionKind::Mine, Some(FactionId(1)), &[1]),
        ];
        map.regions = regions;
        map.nation_count = 2;
        map.recompute_supply();

        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 2, 1);
        ai.brains[0].enabled = true;
        ai.brains[1].enabled = false;

        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(
            nations[0].armies[0].banner_region, 1,
            "AI should prefer chokepoint R1 (cuts off Mine R4) over equal leaf R2"
        );
    }

    #[test]
    fn test_macro_ai_outnumbered_fallback_uses_real_unit_position_and_disengages() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, nations.len(), 42);
        for brain in &mut ai.brains {
            brain.enabled = brain.faction == FactionId(0);
        }

        let cap = nations[0].capital_region;
        let front_reg = map
            .navigable_neighbors(cap)
            .next()
            .expect("capital has navigable neighbor");
        map.region_mut(front_reg).owner = Some(FactionId(0));
        map.region_mut(front_reg).supplied = true;

        let quiet_reg = map
            .regions
            .iter()
            .find(|r| r.id != cap && r.id != front_reg && !map.has_neighbor(r.id, front_reg))
            .expect("map has quiet region away from front")
            .id;

        // Banner is parked on quiet_reg (0 enemies there), while Army 0's real units are
        // outnumbered 10-to-3 in front_reg (adjacent to owned Capital).
        move_banner(&mut nations[0], 0, quiet_reg, &map);
        let front_pos = map.region(front_reg).center_world;
        assert_eq!(map.region_at_world(front_pos), Some(front_reg));

        let mut enemy0 = None;
        for i in 0..10 {
            let e = pools.spawn_unit(
                FactionId(1),
                front_pos + coffeebean::toolkit::prelude::vec2((i as f32) * 0.5, 2.0),
                ArmyLink::Army(0),
            );
            if enemy0.is_none() {
                enemy0 = Some(e);
            }
        }
        let enemy0 = enemy0.unwrap();

        let mut friendly_ids = Vec::new();
        for i in 0..3 {
            let f = pools.spawn_unit(
                FactionId(0),
                front_pos + coffeebean::toolkit::prelude::vec2((i as f32) * 0.5, -2.0),
                ArmyLink::Army(0),
            );
            friendly_ids.push(f);
        }
        pools
            .combat_states
            .insert(friendly_ids[0], CombatState::Fighting(enemy0));
        pools.engage_origins.insert(friendly_ids[0], front_pos);
        pools.engage_timers.insert(friendly_ids[0], 0.4);

        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);

        assert_eq!(
            nations[0].armies[0].banner_region, cap,
            "outnumbered Army 0 should regroup to safe adjacent owned Capital based on real unit position"
        );
        assert!(
            nations[0].armies[0].disengage_timer > 0.0,
            "outnumbered fallback should set disengage_timer"
        );
        assert_eq!(
            pools.combat_states.get(friendly_ids[0]),
            Some(&CombatState::Marching),
            "fallback should disengage fighting units back to Marching"
        );
        assert!(
            pools.engage_origins.get(friendly_ids[0]).is_none()
                && pools.engage_timers.get(friendly_ids[0]).is_none(),
            "fallback disengage should clear chase tracking sparse sets"
        );
        pools.audit_no_leaks();
    }

    #[test]
    fn test_macro_ai_queues_frontier_fort_when_front_is_far_and_gold_available() {
        use crate::balance::AI_FORT_GOLD_RESERVE;
        use crate::map::grid::{ConnectionKind, Region, RegionConnection};

        let mut map = MapGrid::new(60, 12);
        let mk_region = |id: RegionId,
                         cell: (usize, usize),
                         kind: RegionKind,
                         owner: Option<FactionId>,
                         neighbors: &[RegionId]| {
            Region {
                id,
                center_cell: cell,
                center_world: map.cell_to_world_center(cell.0, cell.1),
                kind,
                owner,
                supplied: false,
                fort: false,
                stronghold_hp: 150.0,
                stronghold_max_hp: 150.0,
                mine_ramp: 0.0,
                cell_count: 16,
                landmass_id: 0,
                is_coastal: false,
                coastal_water_bodies: Vec::new(),
                port: None,
                connections: neighbors
                    .iter()
                    .map(|&neighbor| RegionConnection {
                        neighbor,
                        kind: ConnectionKind::Land,
                    })
                    .collect(),
            }
        };

        // Chain: R0 (F0 Cap) - R1 (F0) - R2 (F0) - R3 (F0) - R4 (F1 Mine, 4 hops) - R5 (F1 Cap).
        map.regions = vec![
            mk_region(0, (4, 6), RegionKind::Capital, Some(FactionId(0)), &[1]),
            mk_region(1, (14, 6), RegionKind::Standard, Some(FactionId(0)), &[0, 2]),
            mk_region(2, (24, 6), RegionKind::Standard, Some(FactionId(0)), &[1, 3]),
            mk_region(3, (34, 6), RegionKind::Standard, Some(FactionId(0)), &[2, 4]),
            mk_region(4, (44, 6), RegionKind::Mine, Some(FactionId(1)), &[3, 5]),
            mk_region(5, (54, 6), RegionKind::Capital, Some(FactionId(1)), &[4]),
        ];
        map.nation_count = 2;
        map.recompute_supply();

        let mut nations = init_nations(&map);
        nations[0].gold = AI_FORT_GOLD_RESERVE + 40.0;
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 2, 1);
        ai.brains[0].enabled = true;
        ai.brains[1].enabled = false;

        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(
            nations[0].build_queue.front().copied(),
            Some(BuildOrder::Fort(3)),
            "AI with spare gold pushing 4 hops from Capital should queue a forward Fort on safe border R3"
        );
    }
}
