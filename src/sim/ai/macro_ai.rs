use std::collections::VecDeque;

use coffeebean::toolkit::prelude::Timer;

use crate::balance::{
    AI_AMPHIBIOUS_ABORT_COOLDOWN_SEC, AI_AMPHIBIOUS_ABORT_MIN_SOLDIERS,
    AI_AMPHIBIOUS_ABORT_OUTNUMBER_RATIO, AI_AMPHIBIOUS_ABORT_SURVIVOR_RATIO,
    AI_AMPHIBIOUS_MIN_SOLDIERS, AI_AMPHIBIOUS_PENALTY, AI_ATTACK_ENEMY_BONUS,
    AI_BASE_PERSONALITIES, AI_DEFEND_BORDER_BASE, AI_DEFEND_BORDER_MINE_BONUS,
    AI_DEFEND_CAPITAL_BONUS, AI_DEFEND_ENEMY_UNIT_WEIGHT, AI_DEFEND_FORT_BONUS,
    AI_DEFEND_MINE_BONUS, AI_DEFEND_STATE_MULT, AI_DEFEND_THREAT_BASE,
    AI_DEFEND_TRIGGER_ENEMIES, AI_ENEMY_CAPITAL_SCORE, AI_ENEMY_MINE_AGGRO_WEIGHT,
    AI_ENEMY_MINE_GREED_WEIGHT, AI_ENEMY_STANDARD_SCORE, AI_EXPAND_NEUTRAL_BONUS,
    AI_FALLBACK_MAX_UNITS, AI_FALLBACK_OUTNUMBER_RATIO, AI_FORT_GOLD_RESERVE,
    AI_FORT_MIN_FRONT_HOPS, AI_HOP_DISTANCE_WEIGHT, AI_MIN_SPLIT_SOLDIERS,
    AI_NAVAL_DETECT_RADIUS, AI_NEUTRAL_CAPITAL_SCORE, AI_NEUTRAL_MINE_SCORE,
    AI_NEUTRAL_STANDARD_SCORE, AI_OFFENSE_FORCE_RATIO_BONUS_CAP, AI_OFFENSE_LOCAL_COMMIT_CAP,
    AI_OFFENSE_LOCAL_COMMIT_WEIGHT, AI_OFFENSE_OUTNUMBERED_PENALTY_CAP, AI_OFFENSE_RATIO_WEIGHT,
    AI_OPENING_MUSTER_SOLDIERS, AI_OPPORTUNISM_BONUS, AI_PERSONALITY_JITTER, AI_PERSONALITY_MIN,
    AI_REGROUP_ENTER_MIN_SOLDIERS, AI_REGROUP_ENTER_POP_RATIO, AI_REGROUP_EXIT_MIN_SOLDIERS,
    AI_REGROUP_EXIT_POP_RATIO, AI_REINFORCE_ENTER_RATIO, AI_REINFORCE_EXIT_RATIO,
    AI_REINFORCE_FINISH_SIEGE_HP_RATIO, AI_REINFORCE_MIN_GOLD, AI_ROAD_GOLD_RESERVE,
    AI_ROAD_MIN_SOLDIERS, AI_SIEGE_COMMIT_BONUS, AI_SIEGE_COMMIT_HP_RATIO,
    AI_STARVING_FINISH_SIEGE_HP_RATIO, AI_SUPPLY_CUTOFF_MAX_BONUS, AI_SUPPLY_CUTOFF_MINE_BONUS,
    AI_SUPPLY_CUTOFF_REGION_BONUS, AI_TARGET_COMMIT_BONUS, AI_TICK_INTERVALS, AI_UNREACHABLE_HOPS,
    FORT_MAX_PER_NATION, MOVE_DISENGAGE_DURATION, SOLDIER_COST,
};
use crate::config::MAX_FACTIONS;
use crate::map::grid::{ConnectionKind, FactionId, MapGrid, RegionId, RegionKind};
pub use crate::sim::army::AiState;
use crate::sim::army::{
    ArmyOrder, BuildOrder, NationState, can_split_army, move_banner, order_merge,
    recompute_army_supply, recount_rosters, split_army,
};
use crate::sim::ecs::{CombatState, UnitPools};

#[derive(Clone, Copy, Debug)]
pub struct AiPersonality {
    pub aggression: f32,
    pub greed: f32,
    pub opportunism: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmphibiousPhase {
    Staging,
    Assaulting,
    SecuringPort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AmphibiousOp {
    pub staging_region: RegionId,
    pub target_region: RegionId,
    pub water_body_id: u16,
    pub phase: AmphibiousPhase,
    pub launch_soldiers: u16,
}

pub struct AiBrain {
    pub faction: FactionId,
    pub enabled: bool,
    pub timer: Timer,
    pub personality: AiPersonality,
    pub state: AiState,
    pub amphibious_op: Option<AmphibiousOp>,
    pub amphibious_cooldown: f32,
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
                    state: AiState::Expand,
                    amphibious_op: None,
                    amphibious_cooldown: 0.0,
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

fn best_reinforce_hub(
    map: &MapGrid,
    faction: FactionId,
    fi: usize,
    active_factions: usize,
    units_in_region: &[[u16; MAX_FACTIONS]],
    ref_pos: coffeebean::toolkit::prelude::Vec2,
    fallback: RegionId,
) -> RegionId {
    map.regions
        .iter()
        .filter(|r| r.owner == Some(faction) && r.supplied)
        .max_by(|a, b| {
            let ea: u16 = (0..active_factions)
                .filter(|&f| f != fi)
                .map(|f| units_in_region[a.id as usize][f])
                .sum();
            let eb: u16 = (0..active_factions)
                .filter(|&f| f != fi)
                .map(|f| units_in_region[b.id as usize][f])
                .sum();
            let ta = map.region_reinforce_tier(a.id, faction, ea > 0);
            let tb = map.region_reinforce_tier(b.id, faction, eb > 0);
            (ea == 0)
                .cmp(&(eb == 0))
                .then_with(|| ta.cmp(&tb))
                .then_with(|| {
                    b.center_world
                        .distance_squared(ref_pos)
                        .total_cmp(&a.center_world.distance_squared(ref_pos))
                })
        })
        .map(|r| r.id)
        .unwrap_or(fallback)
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

fn pick_coastal_staging_region(
    map: &MapGrid,
    faction: FactionId,
    active_factions: usize,
    units_in_region: &[[u16; MAX_FACTIONS]],
    wb_filter: Option<u16>,
    dist_from_cap: &[u32],
    fallback: RegionId,
) -> RegionId {
    let fi = faction.index();
    map.regions
        .iter()
        .filter(|r| {
            r.owner == Some(faction)
                && r.supplied
                && r.is_coastal
                && wb_filter.is_none_or(|wb| r.coastal_water_bodies.contains(&wb))
        })
        .max_by_key(|r| {
            let enemy_here: u16 = (0..active_factions)
                .filter(|&f| f != fi)
                .map(|f| units_in_region[r.id as usize][f])
                .sum();
            let built_port = r.port.is_some_and(|p| p.built);
            let shares_target_sea = map.regions.iter().any(|o| {
                o.owner != Some(faction)
                    && o.coastal_water_bodies.iter().any(|wb| {
                        wb_filter.map_or_else(
                            || r.coastal_water_bodies.contains(wb),
                            |req| *wb == req && r.coastal_water_bodies.contains(&req),
                        )
                    })
            });
            (
                enemy_here == 0,
                built_port,
                shares_target_sea,
                std::cmp::Reverse(dist_from_cap[r.id as usize]),
            )
        })
        .map(|r| r.id)
        .unwrap_or(fallback)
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
        brain.amphibious_cooldown = (brain.amphibious_cooldown - dt).max(0.0);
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
                && let Some(link) = pools.army_links.get(id).copied()
                && let Some(counts) = army_region_counts.get_mut(link.army_idx())
            {
                counts[rid as usize] = counts[rid as usize].saturating_add(soldiers);
            }

            // If a unit is crossing a Sea Lane (`region_at_world == None`), attribute it to its
            // Army's `banner_region` unconditionally for the owning AI, and for enemies only
            // once within `AI_NAVAL_DETECT_RADIUS` of the target shore/banner.
            let rid_opt = land_rid.or_else(|| {
                if !nations[ufi].alive {
                    return None;
                }
                let link = pools.army_links.get(id).copied()?;
                let army = nations[ufi].armies.get(link.army_idx())?;
                let target_rid = army.banner_region;
                if ufi != fi {
                    let detect_sq = AI_NAVAL_DETECT_RADIUS * AI_NAVAL_DETECT_RADIUS;
                    let dist_sq = pos
                        .distance_squared(map.region(target_rid).center_world)
                        .min(pos.distance_squared(army.banner_world));
                    if dist_sq > detect_sq {
                        return None;
                    }
                }
                Some(target_rid)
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
        let total_my_soldiers = nations[fi].pop_used as u16;
        let pop_cap = nations[fi].pop_cap;
        let supplied_cur_targets: Vec<RegionId> = nations[fi]
            .armies
            .iter()
            .filter(|a| a.supplied && !a.is_starving())
            .map(|a| a.banner_region)
            .collect();
        let dist_from_cap = graph_distances_from(map, my_cap);
        let p = brain.personality;

        // Precompute coastal WaterBodyIds, land expansion flags, and homeland threat diagnostics.
        let mut owned_region_count = 0usize;
        let mut my_coastal_wbs: Vec<u16> = Vec::new();
        let mut has_land_expansion = false;
        let mut has_neutral_land_neighbor = false;
        let mut any_enemy_land_neighbor = false;
        let mut min_enemy_on_front = u16::MAX;
        let mut homeland_threat_enemies = 0u16;
        let mut high_value_threat = false;

        for region in &map.regions {
            let ri = region.id as usize;
            let enemy_here: u16 = (0..active_factions)
                .filter(|&f| f != fi)
                .map(|f| units_in_region[ri][f])
                .sum();

            if region.owner == Some(brain.faction) {
                owned_region_count += 1;
                if enemy_here > 0 {
                    homeland_threat_enemies = homeland_threat_enemies.saturating_add(enemy_here);
                    if region.kind == RegionKind::Capital
                        || region.kind == RegionKind::Mine
                        || region.fort
                    {
                        high_value_threat = true;
                    }
                }
                for &wb in &region.coastal_water_bodies {
                    if !my_coastal_wbs.contains(&wb) {
                        my_coastal_wbs.push(wb);
                    }
                }
                for n in map.land_neighbors(region.id) {
                    let nr = map.region(n);
                    if nr.owner != Some(brain.faction) {
                        has_land_expansion = true;
                        if nr.owner.is_none() {
                            has_neutral_land_neighbor = true;
                        } else {
                            any_enemy_land_neighbor = true;
                            let enemy_n: u16 = (0..active_factions)
                                .filter(|&f| f != fi)
                                .map(|f| units_in_region[n as usize][f])
                                .sum();
                            if enemy_n < min_enemy_on_front {
                                min_enemy_on_front = enemy_n;
                            }
                        }
                    }
                }
            }
        }

        let cap_enemy: u16 = (0..active_factions)
            .filter(|&f| f != fi)
            .map(|f| units_in_region[my_cap as usize][f])
            .sum();
        let has_defended_enemy_front = !has_neutral_land_neighbor
            && any_enemy_land_neighbor
            && min_enemy_on_front > total_my_soldiers;

        let regroup_enter = ((pop_cap as f32 * AI_REGROUP_ENTER_POP_RATIO).round() as u16)
            .max(AI_REGROUP_ENTER_MIN_SOLDIERS);
        let regroup_exit = ((pop_cap as f32 * AI_REGROUP_EXIT_POP_RATIO).round() as u16)
            .max(AI_REGROUP_EXIT_MIN_SOLDIERS);

        let next_state =
            if cap_enemy > 0 || high_value_threat || homeland_threat_enemies >= AI_DEFEND_TRIGGER_ENEMIES {
                AiState::Defend
            } else if has_neutral_land_neighbor {
                AiState::Expand
            } else if (brain.state == AiState::Regroup && total_my_soldiers < regroup_exit
                || total_my_soldiers < regroup_enter)
                && has_defended_enemy_front
            {
                AiState::Regroup
            } else {
                AiState::Attack
            };
        brain.state = next_state;
        nations[fi].ai_state = Some(next_state);

        let can_launch_amphibious = !has_land_expansion
            && total_my_soldiers >= AI_AMPHIBIOUS_MIN_SOLDIERS
            && brain.amphibious_cooldown <= 0.0;

        let mut aborted_recall_target: Option<RegionId> = None;
        if cap_enemy > 0 {
            if brain.amphibious_op.is_some() {
                brain.amphibious_op = None;
                brain.amphibious_cooldown = AI_AMPHIBIOUS_ABORT_COOLDOWN_SEC;
            }
        } else if let Some(mut op) = brain.amphibious_op {
            let t_reg = map.region(op.target_region);
            let target_enemies: u16 = (0..active_factions)
                .filter(|&f| f != fi)
                .map(|f| units_in_region[op.target_region as usize][f])
                .sum();
            let op_complete = t_reg.owner == Some(brain.faction)
                && (t_reg.supplied || t_reg.port.is_none_or(|p| p.built));
            if op_complete {
                brain.amphibious_op = None;
            } else {
                match op.phase {
                    AmphibiousPhase::Staging => {
                        if has_land_expansion
                            || next_state == AiState::Defend
                            || next_state == AiState::Regroup
                        {
                            brain.amphibious_op = None;
                        } else if can_launch_amphibious {
                            op.phase = AmphibiousPhase::Assaulting;
                            op.launch_soldiers = total_my_soldiers;
                            brain.amphibious_op = Some(op);
                        }
                    }
                    AmphibiousPhase::Assaulting => {
                        if t_reg.owner == Some(brain.faction) {
                            op.phase = AmphibiousPhase::SecuringPort;
                            brain.amphibious_op = Some(op);
                        } else {
                            let finishing_siege = t_reg.stronghold_hp
                                <= t_reg.stronghold_max_hp * AI_STARVING_FINISH_SIEGE_HP_RATIO;
                            let too_few = total_my_soldiers < AI_AMPHIBIOUS_ABORT_MIN_SOLDIERS;
                            let heavy_losses = target_enemies > 0
                                && (total_my_soldiers as f32)
                                    < (op.launch_soldiers as f32
                                        * AI_AMPHIBIOUS_ABORT_SURVIVOR_RATIO);
                            let heavily_outnumbered = target_enemies > 0
                                && (target_enemies as f32)
                                    > (total_my_soldiers as f32
                                        * AI_AMPHIBIOUS_ABORT_OUTNUMBER_RATIO);
                            if !finishing_siege && (too_few || heavy_losses || heavily_outnumbered)
                            {
                                brain.amphibious_op = None;
                                brain.amphibious_cooldown = AI_AMPHIBIOUS_ABORT_COOLDOWN_SEC;
                                let staging_ok = map.region(op.staging_region).owner
                                    == Some(brain.faction)
                                    && map.region(op.staging_region).supplied;
                                aborted_recall_target = Some(if staging_ok {
                                    op.staging_region
                                } else {
                                    my_cap
                                });
                            }
                        }
                    }
                    AmphibiousPhase::SecuringPort => {
                        let beachhead_lost = t_reg.owner != Some(brain.faction);
                        let overwhelmed = total_my_soldiers < AI_AMPHIBIOUS_ABORT_MIN_SOLDIERS
                            && target_enemies > total_my_soldiers.saturating_mul(2);
                        if beachhead_lost || overwhelmed {
                            brain.amphibious_op = None;
                            brain.amphibious_cooldown = AI_AMPHIBIOUS_ABORT_COOLDOWN_SEC;
                            let staging_ok = map.region(op.staging_region).owner
                                == Some(brain.faction)
                                && map.region(op.staging_region).supplied;
                            aborted_recall_target = Some(if staging_ok {
                                op.staging_region
                            } else {
                                my_cap
                            });
                        }
                    }
                }
            }
        }

        // Score every candidate region (owned border/threatened regions, land neighbors, and
        // overseas amphibious targets when no land expansion remains and force is ready).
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
                if !is_border && enemy_units == 0.0 {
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
                if next_state == AiState::Defend {
                    score *= AI_DEFEND_STATE_MULT;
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
                let allow_amphibious = shares_water_body && can_launch_amphibious;
                if !touches_mine && !allow_amphibious {
                    continue;
                }

                let mut score = match region.owner {
                    None => {
                        let base = match region.kind {
                            RegionKind::Mine => AI_NEUTRAL_MINE_SCORE * p.greed,
                            RegionKind::Capital => AI_NEUTRAL_CAPITAL_SCORE,
                            RegionKind::Standard => AI_NEUTRAL_STANDARD_SCORE,
                        };
                        if next_state == AiState::Expand {
                            base + AI_EXPAND_NEUTRAL_BONUS
                        } else {
                            base
                        }
                    }
                    Some(enemy_faction) => {
                        let mut base = match region.kind {
                            RegionKind::Capital => AI_ENEMY_CAPITAL_SCORE * p.aggression,
                            RegionKind::Mine => {
                                AI_ENEMY_MINE_GREED_WEIGHT * p.greed
                                    + AI_ENEMY_MINE_AGGRO_WEIGHT * p.aggression
                            }
                            RegionKind::Standard => AI_ENEMY_STANDARD_SCORE * p.aggression,
                        };
                        if next_state == AiState::Attack {
                            base += AI_ATTACK_ENEMY_BONUS;
                        }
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

                if allow_amphibious {
                    score -= AI_AMPHIBIOUS_PENALTY;
                }
                let local_commit =
                    (my_units * AI_OFFENSE_LOCAL_COMMIT_WEIGHT).min(AI_OFFENSE_LOCAL_COMMIT_CAP);
                if enemy_units > 0.0 {
                    let avail_force = (total_my_soldiers as f32 * 0.55 + my_units).max(4.0);
                    let ratio = avail_force / enemy_units.max(1.0);
                    if ratio >= 1.0 {
                        score += ((ratio - 1.0) * AI_OFFENSE_RATIO_WEIGHT)
                            .min(AI_OFFENSE_FORCE_RATIO_BONUS_CAP);
                    } else {
                        score -= ((1.0 / ratio - 1.0) * AI_OFFENSE_RATIO_WEIGHT)
                            .min(AI_OFFENSE_OUTNUMBERED_PENALTY_CAP);
                    }
                }
                score += local_commit;
                score -= dist * AI_HOP_DISTANCE_WEIGHT;
                if supplied_cur_targets.contains(&rid) {
                    score += AI_TARGET_COMMIT_BONUS;
                    if region.stronghold_hp < region.stronghold_max_hp * AI_SIEGE_COMMIT_HP_RATIO {
                        score += AI_SIEGE_COMMIT_BONUS;
                    }
                }
                candidates.push((rid, score));
            }
        }

        candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let pre_amphibious_staging = next_state != AiState::Defend
            && next_state != AiState::Regroup
            && !has_land_expansion
            && !can_launch_amphibious
            && brain.amphibious_op.is_none()
            && candidates
                .iter()
                .all(|&(rid, _)| map.region(rid).owner == Some(brain.faction));

        if aborted_recall_target.is_none()
            && next_state != AiState::Defend
            && next_state != AiState::Regroup
        {
            if let Some(op) = &mut brain.amphibious_op
                && op.phase == AmphibiousPhase::Assaulting
                && map.region(op.target_region).owner != Some(brain.faction)
                && let Some(&(top0, _)) = candidates.first()
            {
                let top0_overseas = map.region(top0).owner != Some(brain.faction)
                    && !map
                        .land_neighbors(top0)
                        .any(|n| map.region(n).owner == Some(brain.faction));
                if top0_overseas && let Some(&wb) = map
                    .region(top0)
                    .coastal_water_bodies
                    .iter()
                    .find(|wb| my_coastal_wbs.contains(wb))
                {
                    op.target_region = top0;
                    op.water_body_id = wb;
                }
            } else if brain.amphibious_op.is_none() && can_launch_amphibious {
                if let Some(&(top0, _)) = candidates.first() {
                    let top0_overseas = map.region(top0).owner != Some(brain.faction)
                        && !map
                            .land_neighbors(top0)
                            .any(|n| map.region(n).owner == Some(brain.faction));
                    if top0_overseas
                        && let Some(&wb) = map
                            .region(top0)
                            .coastal_water_bodies
                            .iter()
                            .find(|wb| my_coastal_wbs.contains(wb))
                    {
                        let staging_region = pick_coastal_staging_region(
                            map,
                            brain.faction,
                            active_factions,
                            &units_in_region,
                            Some(wb),
                            &dist_from_cap,
                            my_cap,
                        );
                        brain.amphibious_op = Some(AmphibiousOp {
                            staging_region,
                            target_region: top0,
                            water_body_id: wb,
                            phase: AmphibiousPhase::Assaulting,
                            launch_soldiers: total_my_soldiers,
                        });
                    }
                }
            } else if brain.amphibious_op.is_none()
                && pre_amphibious_staging
                && brain.amphibious_cooldown <= 0.0
            {
                let stage_rid = pick_coastal_staging_region(
                    map,
                    brain.faction,
                    active_factions,
                    &units_in_region,
                    None,
                    &dist_from_cap,
                    my_cap,
                );
                if let Some((overseas_rid, wb)) = map.regions.iter().find_map(|o| {
                    if o.owner == Some(brain.faction) {
                        return None;
                    }
                    let wb = o
                        .coastal_water_bodies
                        .iter()
                        .copied()
                        .find(|wb| map.region(stage_rid).coastal_water_bodies.contains(wb))?;
                    Some((o.id, wb))
                }) {
                    brain.amphibious_op = Some(AmphibiousOp {
                        staging_region: stage_rid,
                        target_region: overseas_rid,
                        water_body_id: wb,
                        phase: AmphibiousPhase::Staging,
                        launch_soldiers: total_my_soldiers,
                    });
                }
            }
        }

        let nation = &mut nations[fi];
        let targets = if let Some(recall_rid) = aborted_recall_target {
            [recall_rid, recall_rid]
        } else if let Some(op) = brain.amphibious_op {
            let op_target = match op.phase {
                AmphibiousPhase::Staging => op.staging_region,
                AmphibiousPhase::Assaulting | AmphibiousPhase::SecuringPort => op.target_region,
            };
            [op_target, op_target]
        } else if next_state == AiState::Regroup {
            let rally_rid = map
                .regions
                .iter()
                .filter(|r| r.owner == Some(brain.faction) && r.supplied)
                .max_by_key(|r| {
                    let enemy_here: u16 = (0..active_factions)
                        .filter(|&f| f != fi)
                        .map(|f| units_in_region[r.id as usize][f])
                        .sum();
                    let tier = map.region_reinforce_tier(r.id, brain.faction, enemy_here > 0);
                    let is_border = map
                        .land_neighbors(r.id)
                        .any(|n| map.region(n).owner != Some(brain.faction));
                    (
                        enemy_here == 0,
                        tier,
                        is_border,
                        std::cmp::Reverse(dist_from_cap[r.id as usize]),
                    )
                })
                .map(|r| r.id)
                .unwrap_or(my_cap);
            [rally_rid, rally_rid]
        } else if pre_amphibious_staging {
            let stage_rid = pick_coastal_staging_region(
                map,
                brain.faction,
                active_factions,
                &units_in_region,
                None,
                &dist_from_cap,
                my_cap,
            );
            [stage_rid, stage_rid]
        } else {
            // Assign Army 1 and Army 2 to the top two distinct targets while preserving
            // existing Army-to-target matching so they never swap back and forth.
            let top0 = candidates.first().map(|c| c.0).unwrap_or(my_cap);
            let top1 = candidates
                .iter()
                .find(|c| c.0 != top0)
                .map(|c| c.0)
                .unwrap_or(top0);

            if top0 != top1 && nation.armies.len() >= 2 {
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
            }
        };
        let army1_target = targets[0];
        let army2_target = targets[1];
        let train_blocked_by_build =
            nations[fi].active_build.is_none() && !nations[fi].build_queue.is_empty();
        let opening_muster = owned_region_count <= 1
            && cap_enemy == 0
            && !train_blocked_by_build
            && total_my_soldiers < AI_OPENING_MUSTER_SOLDIERS
            && nations[fi].gold >= SOLDIER_COST * 2.0;

        let want_single = next_state == AiState::Regroup
            || pre_amphibious_staging
            || brain.amphibious_op.is_some()
            || aborted_recall_target.is_some()
            || army1_target == army2_target
            || cap_enemy > 0;

        if !opening_muster
            && !want_single
            && nations[fi].armies.len() == 1
            && nations[fi].armies[0].current >= AI_MIN_SPLIT_SOLDIERS
            && can_split_army(&nations[fi], 0, pools)
        {
            split_army(&mut nations[fi], 0, map, pools);
        }

        let nation = &mut nations[fi];
        let order_count = if want_single {
            1
        } else {
            nation.armies.len().min(2)
        };
        for (a_idx, &target) in targets.iter().enumerate().take(order_count) {
            let dominant_region = army_region_counts.get(a_idx).and_then(|counts| {
                counts
                    .iter()
                    .enumerate()
                    .filter(|&(_, &c)| c > 0)
                    .max_by_key(|&(_, &c)| c)
                    .map(|(rid, _)| rid as RegionId)
            });

            let in_amphibious_commit = brain.amphibious_op.is_some_and(|op| {
                matches!(
                    op.phase,
                    AmphibiousPhase::Assaulting | AmphibiousPhase::SecuringPort
                )
            });

            let mut ordered_target = target;
            let mut triggered_fallback = aborted_recall_target.is_some();
            if aborted_recall_target.is_none() && !in_amphibious_commit && nation.armies[a_idx].is_starving() {
                let t_reg = map.region(ordered_target);
                let finishing_siege = t_reg.owner != Some(brain.faction)
                    && t_reg.stronghold_hp <= t_reg.stronghold_max_hp * AI_STARVING_FINISH_SIEGE_HP_RATIO;
                if !finishing_siege {
                    let ref_pos = dominant_region
                        .map(|rid| map.region(rid).center_world)
                        .unwrap_or(nation.armies[a_idx].banner_world);
                    let recall_rid = dominant_region
                        .and_then(|real_rid| {
                            map.navigable_neighbors(real_rid)
                                .filter(|&n| {
                                    let nr = map.region(n);
                                    nr.owner == Some(brain.faction) && nr.supplied
                                })
                                .max_by_key(|&n| {
                                    let enemy_in_n: u16 = (0..active_factions)
                                        .filter(|&f| f != fi)
                                        .map(|f| units_in_region[n as usize][f])
                                        .sum();
                                    (enemy_in_n == 0, std::cmp::Reverse(enemy_in_n))
                                })
                        })
                        .or_else(|| {
                            map.regions
                                .iter()
                                .filter(|r| r.owner == Some(brain.faction) && r.supplied)
                                .min_by(|a, b| {
                                    let ea: u16 = (0..active_factions)
                                        .filter(|&f| f != fi)
                                        .map(|f| units_in_region[a.id as usize][f])
                                        .sum();
                                    let eb: u16 = (0..active_factions)
                                        .filter(|&f| f != fi)
                                        .map(|f| units_in_region[b.id as usize][f])
                                        .sum();
                                    (ea > 0)
                                        .cmp(&(eb > 0))
                                        .then_with(|| {
                                            a.center_world
                                                .distance_squared(ref_pos)
                                                .total_cmp(&b.center_world.distance_squared(ref_pos))
                                        })
                                })
                                .map(|r| r.id)
                        })
                        .unwrap_or(my_cap);
                    ordered_target = recall_rid;
                    triggered_fallback = true;
                }
            } else if let Some(real_rid) = dominant_region {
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
                                map.region(n).supplied,
                                enemy_in_n == 0,
                                std::cmp::Reverse(enemy_in_n),
                                std::cmp::Reverse(dist_from_cap[n as usize]),
                            )
                        })
                        .unwrap_or(my_cap);
                    ordered_target = fallback_rid;
                    triggered_fallback = true;
                }
            } else if nation.armies[a_idx].current == 0
                && map.region(nation.armies[a_idx].banner_region).owner != Some(brain.faction)
            {
                // Empty Army whose Banner was stranded in hostile territory rallies to the best
                // owned supplied hub near `ordered_target` so field reinforcements can resume.
                let ref_pos = map.region(ordered_target).center_world;
                ordered_target = best_reinforce_hub(
                    map,
                    brain.faction,
                    fi,
                    active_factions,
                    &units_in_region,
                    ref_pos,
                    my_cap,
                );
            }

            if in_amphibious_commit {
                nation.armies[a_idx].ai_reinforcing = false;
            } else if !triggered_fallback {
                if opening_muster && a_idx == 0 {
                    nation.armies[a_idx].ai_reinforcing = false;
                    ordered_target = my_cap;
                } else if owned_region_count <= 1 {
                    nation.armies[a_idx].ai_reinforcing = false;
                } else {
                    let army_cap = nation.armies[a_idx].card_cap_total().max(1) as f32;
                    let army_ratio = nation.armies[a_idx].current as f32 / army_cap;
                    let t_reg = map.region(ordered_target);
                    let finishing_siege = t_reg.owner != Some(brain.faction)
                        && t_reg.stronghold_hp
                            <= t_reg.stronghold_max_hp * AI_REINFORCE_FINISH_SIEGE_HP_RATIO;

                    if cap_enemy > 0
                        || train_blocked_by_build
                        || nation.gold < SOLDIER_COST * 2.0
                        || nation.pop_used >= nation.pop_cap
                        || army_ratio >= AI_REINFORCE_EXIT_RATIO
                    {
                        nation.armies[a_idx].ai_reinforcing = false;
                    } else if !nation.armies[a_idx].ai_reinforcing
                        && nation.gold >= AI_REINFORCE_MIN_GOLD
                        && army_ratio < AI_REINFORCE_ENTER_RATIO
                        && !finishing_siege
                        && (next_state != AiState::Defend || nation.armies.len() >= 2)
                    {
                        let other_reinforcing = nation.armies.len() >= 2
                            && next_state == AiState::Expand
                            && nation
                                .armies
                                .iter()
                                .enumerate()
                                .any(|(o, a)| o != a_idx && a.ai_reinforcing);
                        if !other_reinforcing {
                            nation.armies[a_idx].ai_reinforcing = true;
                        }
                    }

                    if nation.armies[a_idx].ai_reinforcing {
                        let ref_pos = map.region(ordered_target).center_world;
                        ordered_target = best_reinforce_hub(
                            map,
                            brain.faction,
                            fi,
                            active_factions,
                            &units_in_region,
                            ref_pos,
                            my_cap,
                        );
                    }
                }
            }

            move_banner(nation, a_idx, ordered_target, map);
            if triggered_fallback {
                nation.armies[a_idx].disengage_timer = MOVE_DISENGAGE_DURATION;
                for (id, unit) in pools.units.iter() {
                    if unit.faction == brain.faction
                        && pools.army_links.get(id).is_some_and(|l| l.army_idx() == a_idx)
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

        if want_single && nations[fi].armies.len() >= 2 {
            let already_merging = matches!(
                nations[fi].armies[1].order,
                ArmyOrder::Merge { target_army: 0 }
            );
            if already_merging {
                crate::sim::ai::orders::resolve_merge_orders(map, nations, pools);
            } else {
                order_merge(nations, fi, 1, 0, map, pools);
            }
        }

        let nation = &mut nations[fi];
        recompute_army_supply(map, std::slice::from_mut(nation), pools);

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

            let op_port_target = brain
                .amphibious_op
                .map(|op| op.target_region)
                .filter(|&rid| map.is_port_buildable(rid, brain.faction));
            let unsupplied_beachhead_port = op_port_target.or_else(|| {
                map.regions
                    .iter()
                    .find(|r| !r.supplied && map.is_port_buildable(r.id, brain.faction))
                    .map(|r| r.id)
            });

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
                        let priority = if brain
                            .amphibious_op
                            .is_some_and(|op| op.water_body_id == wb)
                        {
                            3
                        } else if overseas_wbs.contains(&wb) {
                            2
                        } else {
                            1
                        };
                        Some((r.id, priority))
                    })
                    .max_by_key(|&(_, prio)| prio)
                    .map(|(rid, _)| rid)
            } else {
                None
            };

            if let Some(port_rid) = unsupplied_beachhead_port.or(home_port) {
                nation.build_queue.push_back(BuildOrder::Port(port_rid));
            }
            if !nation.has_pending_builds()
                && nation.gold >= AI_FORT_GOLD_RESERVE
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
            if !nation.has_pending_builds()
                && matches!(next_state, AiState::Expand | AiState::Attack)
                && nation.gold >= AI_ROAD_GOLD_RESERVE
                && total_my_soldiers >= AI_ROAD_MIN_SOLDIERS
            {
                let dist_to_a1 = graph_distances_from(map, army1_target);
                let dist_to_a2 = graph_distances_from(map, army2_target);
                let best_road = map
                    .regions
                    .iter()
                    .filter(|r| map.is_road_buildable(r.id, brain.faction))
                    .filter(|r| {
                        let enemy_here: u16 = (0..active_factions)
                            .filter(|&f| f != fi)
                            .map(|f| units_in_region[r.id as usize][f])
                            .sum();
                        enemy_here == 0
                            && map.land_neighbors(r.id).any(|n| {
                                let nr = map.region(n);
                                nr.owner == Some(brain.faction) && nr.has_road
                            })
                    })
                    .max_by_key(|r| {
                        let mut score = 0i32;
                        if r.fort {
                            score += 35;
                        }
                        if r.kind == RegionKind::Mine {
                            score += 30;
                        }
                        if r.port.is_some_and(|p| p.built) {
                            score += 25;
                        }
                        if map
                            .land_neighbors(r.id)
                            .any(|n| map.region(n).owner != Some(brain.faction))
                        {
                            score += 20;
                        }
                        if r.connections
                            .iter()
                            .any(|c| c.kind == ConnectionKind::Bridge)
                        {
                            score += 15;
                        }
                        let min_dist = dist_to_a1[r.id as usize].min(dist_to_a2[r.id as usize]);
                        score += (10i32 - min_dist.min(10) as i32) * 3;
                        (score, std::cmp::Reverse(r.id))
                    })
                    .map(|r| r.id);
                if let Some(road_rid) = best_road {
                    nation.build_queue.push_back(BuildOrder::Road(road_rid));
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
    use crate::sim::ecs::ArmyLink;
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

            if nations[0].armies.len() >= 2 {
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
                road_supplied: false,
                fort: false,
                has_road: false,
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
        nations[0].gold = 0.0;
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
                ArmyLink::army_card(0, 0),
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
                ArmyLink::army_card(0, 0),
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
                road_supplied: false,
                fort: false,
                has_road: false,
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

    fn stamp_region_cells(map: &mut MapGrid) {
        for i in 0..map.regions.len() {
            let rid = map.regions[i].id;
            let (cx, cy) = map.regions[i].center_cell;
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if map.in_bounds(nx, ny) {
                        map.cell_mut(nx as usize, ny as usize).region_id = Some(rid);
                    }
                }
            }
        }
    }

    #[test]
    fn test_macro_ai_state_transitions_expand_attack_defend_and_regroup_exit() {
        use crate::map::grid::{ConnectionKind, Region, RegionConnection};

        let mut map = MapGrid::new(50, 12);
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
                road_supplied: false,
                fort: false,
                has_road: false,
                stronghold_hp: 150.0,
                stronghold_max_hp: 150.0,
                mine_ramp: 0.0,
                cell_count: 25,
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

        // R0 (F0 Cap) - R1 (F0) - R2 (Neutral) / R3 (F1 border Mine) - R4 (F1 Cap).
        map.regions = vec![
            mk_region(0, (4, 6), RegionKind::Capital, Some(FactionId(0)), &[1]),
            mk_region(1, (14, 6), RegionKind::Standard, Some(FactionId(0)), &[0, 2, 3]),
            mk_region(2, (24, 2), RegionKind::Standard, None, &[1]),
            mk_region(3, (24, 9), RegionKind::Mine, Some(FactionId(1)), &[1, 4]),
            mk_region(4, (36, 9), RegionKind::Capital, Some(FactionId(1)), &[3]),
        ];
        stamp_region_cells(&mut map);
        map.nation_count = 2;
        map.recompute_supply();

        let mut nations = init_nations(&map);
        nations[0].pop_cap = 100;
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 2, 1);
        ai.brains[0].enabled = true;
        ai.brains[1].enabled = false;

        // Spawn 48 soldiers (> regroup_exit = 36) for F0 and 40 defenders on R3.
        for _ in 0..12 {
            pools.spawn_maniple(
                FactionId(0),
                map.region(1).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        for _ in 0..10 {
            pools.spawn_maniple(
                FactionId(1),
                map.region(3).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }

        // 1. Neutral neighbor R2 open -> Expand.
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Expand);
        assert_eq!(nations[0].ai_state, Some(AiState::Expand));

        // 2. Claim neutral R2 while force is healthy (48 soldiers) -> Attack.
        map.region_mut(2).owner = Some(FactionId(0));
        map.recompute_supply();
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Attack);

        // 3. Threaten Capital R0 with an enemy Maniple -> Defend.
        let invader = pools.spawn_maniple(
            FactionId(1),
            map.region(0).center_world,
            ArmyLink::army_card(0, 0),
            4,
        );
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Defend);

        // Clear invader and deplete F0 to 12 soldiers (< regroup_enter = 20) facing 24 enemies on R3 -> Regroup.
        pools.queue_despawn(invader);
        let f0_ids: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, u)| (u.faction == FactionId(0)).then_some(id))
            .collect();
        for &id in f0_ids.iter().skip(3) {
            pools.queue_despawn(id);
        }
        pools.flush_despawns();
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Regroup);

        // Rebuild F0 to 28 soldiers (between enter=20 and exit=36, while front has 40) -> stays Regroup via hysteresis.
        for _ in 0..4 {
            pools.spawn_maniple(
                FactionId(0),
                map.region(0).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Regroup);

        // Rebuild F0 past exit threshold (36 soldiers >= AI_REGROUP_EXIT_MIN_SOLDIERS) -> exits cleanly back to Attack.
        for _ in 0..2 {
            pools.spawn_maniple(
                FactionId(0),
                map.region(0).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Attack);
    }

    #[test]
    fn test_macro_ai_force_ratio_punches_through_defended_border_instead_of_turtling_at_capital() {
        use crate::map::grid::{ConnectionKind, Region, RegionConnection};

        let mut map = MapGrid::new(40, 12);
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
                road_supplied: false,
                fort: false,
                has_road: false,
                stronghold_hp: 150.0,
                stronghold_max_hp: 150.0,
                mine_ramp: 0.0,
                cell_count: 25,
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

        // R0 (F0 Cap) - R1 (F0 border) - R2 (F1 defended border, 24 defenders) - R3 (F1 Cap).
        map.regions = vec![
            mk_region(0, (4, 6), RegionKind::Capital, Some(FactionId(0)), &[1]),
            mk_region(1, (14, 6), RegionKind::Standard, Some(FactionId(0)), &[0, 2]),
            mk_region(2, (24, 6), RegionKind::Standard, Some(FactionId(1)), &[1, 3]),
            mk_region(3, (34, 6), RegionKind::Capital, Some(FactionId(1)), &[2]),
        ];
        stamp_region_cells(&mut map);
        map.nation_count = 2;
        map.recompute_supply();

        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 2, 1);
        ai.brains[0].enabled = true;
        ai.brains[1].enabled = false;

        // 120 F0 soldiers vs 24 F1 defenders on R2: under old linear penalty (-24*1.4 = -33.6),
        // R2 scored negative below R1's border score (+8). Force-ratio scoring must push into R2!
        for _ in 0..30 {
            pools.spawn_maniple(
                FactionId(0),
                map.region(0).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        for _ in 0..6 {
            pools.spawn_maniple(
                FactionId(1),
                map.region(2).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }

        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Attack);
        assert_eq!(
            nations[0].armies[0].banner_region, 2,
            "superior AI army should attack defended border R2 instead of camping Capital or R1"
        );
    }

    #[test]
    fn test_macro_ai_blocks_amphibious_while_land_open_and_stages_before_sailing() {
        use crate::map::grid::{ConnectionKind, Region, RegionConnection};

        let mut map = MapGrid::new(40, 20);
        let mk_region = |id: RegionId,
                         cell: (usize, usize),
                         kind: RegionKind,
                         owner: Option<FactionId>,
                         landmass_id: u16,
                         is_coastal: bool,
                         wbs: Vec<u16>,
                         neighbors: &[RegionId]| {
            Region {
                id,
                center_cell: cell,
                center_world: map.cell_to_world_center(cell.0, cell.1),
                kind,
                owner,
                supplied: false,
                road_supplied: false,
                fort: false,
                has_road: false,
                stronghold_hp: 150.0,
                stronghold_max_hp: 150.0,
                mine_ramp: 0.0,
                cell_count: 25,
                landmass_id,
                is_coastal,
                coastal_water_bodies: wbs,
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

        // Island 0: R0 (F0 coastal Cap) - R1 (Neutral inland Standard).
        // Island 1 across sea wb=0: R2 (Neutral juicy coastal Mine).
        map.regions = vec![
            mk_region(0, (6, 10), RegionKind::Capital, Some(FactionId(0)), 0, true, vec![0], &[1]),
            mk_region(1, (14, 10), RegionKind::Standard, None, 0, false, vec![], &[0]),
            mk_region(2, (32, 10), RegionKind::Mine, None, 1, true, vec![0], &[]),
        ];
        stamp_region_cells(&mut map);
        map.nation_count = 1;
        map.recompute_supply();

        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 1, 1);

        // 1. Even with 36 soldiers (>= 32), land expansion R1 is open -> must NOT pick overseas Mine R2.
        for _ in 0..9 {
            pools.spawn_maniple(
                FactionId(0),
                map.region(0).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(nations[0].armies[0].banner_region, 1);
        assert_ne!(
            nations[0].armies[1].banner_region, 2,
            "neither army should sail overseas while land expansion R1 remains open"
        );

        // 2. Claim land R1, and deplete force to 12 soldiers (< AI_AMPHIBIOUS_MIN_SOLDIERS=32) -> stage on coast R0.
        map.region_mut(1).owner = Some(FactionId(0));
        map.recompute_supply();
        let f0_ids: Vec<_> = pools.units.iter().map(|(id, _)| id).collect();
        for &id in f0_ids.iter().skip(3) {
            pools.queue_despawn(id);
        }
        pools.flush_despawns();
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(
            nations[0].armies[0].banner_region, 0,
            "undersized coastal AI (<32) must stage at home shore instead of trickling overseas"
        );

        // 3. Build up to 36 soldiers (>= 32) -> launches amphibious raid to overseas Mine R2.
        for _ in 0..6 {
            pools.spawn_maniple(
                FactionId(0),
                map.region(0).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        nations[0].gold = 0.0;
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(nations[0].armies[0].banner_region, 2);
    }

    #[test]
    fn test_macro_ai_amphibious_op_commits_through_capture_and_port_completion() {
        use crate::map::grid::{ConnectionKind, PortSite, Region, RegionConnection};

        let mut map = MapGrid::new(40, 20);
        let mk_region = |id: RegionId,
                         cell: (usize, usize),
                         kind: RegionKind,
                         owner: Option<FactionId>,
                         landmass_id: u16,
                         port: Option<PortSite>,
                         neighbors: &[RegionId]| {
            Region {
                id,
                center_cell: cell,
                center_world: map.cell_to_world_center(cell.0, cell.1),
                kind,
                owner,
                supplied: false,
                road_supplied: false,
                fort: false,
                has_road: false,
                stronghold_hp: 150.0,
                stronghold_max_hp: 150.0,
                mine_ramp: 0.0,
                cell_count: 25,
                landmass_id,
                is_coastal: true,
                coastal_water_bodies: vec![0],
                port,
                connections: neighbors
                    .iter()
                    .map(|&neighbor| RegionConnection {
                        neighbor,
                        kind: ConnectionKind::Land,
                    })
                    .collect(),
            }
        };

        // Island 0: R0 (F0 coastal Cap with built Port).
        // Island 1 across sea wb=0: R1 (Neutral coastal Mine with unbuilt PortSite).
        map.regions = vec![
            mk_region(
                0,
                (6, 10),
                RegionKind::Capital,
                Some(FactionId(0)),
                0,
                Some(PortSite {
                    cell: (6, 10),
                    world: map.cell_to_world_center(6, 10),
                    water_body_id: 0,
                    built: true,
                }),
                &[],
            ),
            mk_region(
                1,
                (32, 10),
                RegionKind::Mine,
                None,
                1,
                Some(PortSite {
                    cell: (32, 10),
                    world: map.cell_to_world_center(32, 10),
                    water_body_id: 0,
                    built: false,
                }),
                &[],
            ),
        ];
        stamp_region_cells(&mut map);
        map.nation_count = 1;
        map.recompute_supply();

        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 1, 1);

        for _ in 0..9 {
            pools.spawn_maniple(
                FactionId(0),
                map.region(0).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }

        // 1. Launch starts Assaulting op toward R1.
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(
            ai.brains[0].amphibious_op.map(|op| (op.phase, op.target_region)),
            Some((AmphibiousPhase::Assaulting, 1))
        );
        assert_eq!(nations[0].armies[0].banner_region, 1);

        // 2. Capture R1 (still unsupplied until Port completes) and simulate starving units:
        // SecuringPort must hold R1 and queue BuildOrder::Port(1) instead of starving-recalling.
        map.region_mut(1).owner = Some(FactionId(0));
        map.recompute_supply();
        assert!(!map.region(1).supplied);
        for (id, _) in pools.units.iter() {
            pools.positions.insert(id, map.region(1).center_world);
            pools.supply_reserves.insert(id, 0.0);
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(
            ai.brains[0].amphibious_op.map(|op| op.phase),
            Some(AmphibiousPhase::SecuringPort)
        );
        assert_eq!(
            nations[0].armies[0].banner_region, 1,
            "SecuringPort must commit at the beachhead instead of starving-recalling home"
        );
        assert!(nations[0].is_port_queued(1));

        // 3. Complete Port in R1 -> beachhead becomes supplied and op completes cleanly.
        assert_eq!(map.build_port_for_region(1), 1);
        assert!(map.region(1).supplied);
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].amphibious_op, None);
    }

    #[test]
    fn test_macro_ai_amphibious_op_aborts_on_heavy_losses_and_sets_cooldown() {
        use crate::map::grid::{ConnectionKind, Region, RegionConnection};

        let mut map = MapGrid::new(40, 20);
        let mk_region = |id: RegionId,
                         cell: (usize, usize),
                         kind: RegionKind,
                         owner: Option<FactionId>,
                         landmass_id: u16| {
            Region {
                id,
                center_cell: cell,
                center_world: map.cell_to_world_center(cell.0, cell.1),
                kind,
                owner,
                supplied: false,
                road_supplied: false,
                fort: false,
                has_road: false,
                stronghold_hp: 150.0,
                stronghold_max_hp: 150.0,
                mine_ramp: 0.0,
                cell_count: 25,
                landmass_id,
                is_coastal: true,
                coastal_water_bodies: vec![0],
                port: None,
                connections: Vec::<RegionConnection>::new(),
            }
        };

        // F0 owns R0 (Island 0); F1 owns defended R1 (Island 1) + R2 (F1 Cap).
        map.regions = vec![
            mk_region(0, (6, 10), RegionKind::Capital, Some(FactionId(0)), 0),
            mk_region(1, (32, 10), RegionKind::Mine, Some(FactionId(1)), 1),
            mk_region(2, (36, 10), RegionKind::Capital, Some(FactionId(1)), 1),
        ];
        map.regions[1].connections.push(RegionConnection {
            neighbor: 2,
            kind: ConnectionKind::Land,
        });
        map.regions[2].connections.push(RegionConnection {
            neighbor: 1,
            kind: ConnectionKind::Land,
        });
        stamp_region_cells(&mut map);
        map.nation_count = 2;
        map.recompute_supply();

        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 2, 1);
        ai.brains[0].enabled = true;
        ai.brains[1].enabled = false;

        // Launch 36 F0 soldiers toward overseas R1.
        for _ in 0..9 {
            pools.spawn_maniple(
                FactionId(0),
                map.region(0).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(
            ai.brains[0].amphibious_op.map(|op| op.phase),
            Some(AmphibiousPhase::Assaulting)
        );

        // Simulate heavy casualties (only 8 F0 survivors left) against 20 F1 defenders on R1.
        let f0_ids: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, u)| (u.faction == FactionId(0)).then_some(id))
            .collect();
        for &id in f0_ids.iter().skip(2) {
            pools.queue_despawn(id);
        }
        pools.flush_despawns();
        for _ in 0..5 {
            pools.spawn_maniple(
                FactionId(1),
                map.region(1).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }

        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].amphibious_op, None);
        assert!(ai.brains[0].amphibious_cooldown > 0.0);
        assert_eq!(
            nations[0].armies[0].banner_region, 0,
            "aborted amphibious assault must pull survivors back to staging_region R0"
        );
        assert!(nations[0].armies[0].disengage_timer > 0.0);
    }

    #[test]
    fn test_macro_ai_naval_detection_respects_detect_radius() {
        use crate::balance::AI_NAVAL_DETECT_RADIUS;
        use crate::map::grid::{CELL_SIZE, ConnectionKind, Region, RegionConnection, Terrain};
        use coffeebean::toolkit::prelude::vec2;

        // Wide map so Faction 1's embarked raiders can sit beyond AI_NAVAL_DETECT_RADIUS
        // of Faction 0's coastal Capital R0.
        let mut map = MapGrid::new(60, 12);
        for y in 0..12 {
            for x in 0..60 {
                map.cell_mut(x, y).terrain = Terrain::DeepWater;
                map.cell_mut(x, y).region_id = None;
            }
        }
        let mk_region = |id: RegionId,
                         x_range: std::ops::Range<usize>,
                         cell: (usize, usize),
                         owner: Option<FactionId>,
                         landmass_id: u16,
                         neighbors: &[RegionId]| {
            Region {
                id,
                center_cell: cell,
                center_world: vec2(
                    (cell.0 as f32 + 0.5) * CELL_SIZE,
                    (cell.1 as f32 + 0.5) * CELL_SIZE,
                ),
                kind: RegionKind::Capital,
                owner,
                supplied: true,
                road_supplied: false,
                fort: false,
                has_road: false,
                stronghold_hp: 450.0,
                stronghold_max_hp: 450.0,
                mine_ramp: 0.0,
                cell_count: (x_range.len()) * 12,
                landmass_id,
                is_coastal: true,
                coastal_water_bodies: vec![0],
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
        map.regions = vec![
            mk_region(0, 0..8, (4, 6), Some(FactionId(0)), 0, &[]),
            mk_region(1, 52..60, (55, 6), Some(FactionId(1)), 1, &[]),
        ];
        for y in 0..12 {
            for x in 0..8 {
                map.cell_mut(x, y).terrain = Terrain::Plains;
                map.cell_mut(x, y).region_id = Some(0);
            }
            for x in 52..60 {
                map.cell_mut(x, y).terrain = Terrain::Plains;
                map.cell_mut(x, y).region_id = Some(1);
            }
        }
        map.nation_count = 2;
        map.recompute_supply();

        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 2, 1);
        ai.brains[0].enabled = true;
        ai.brains[1].enabled = false;

        // Faction 1 targets Faction 0's Capital R0, but ships are still far out at sea.
        move_banner(&mut nations[1], 0, 0, &map);
        let cap0_center = map.region(0).center_world;
        let far_sea_pos = cap0_center + vec2(AI_NAVAL_DETECT_RADIUS + 60.0, 0.0);
        assert!(far_sea_pos.distance(cap0_center) > AI_NAVAL_DETECT_RADIUS);
        let raider = pools.spawn_maniple(
            FactionId(1),
            far_sea_pos,
            ArmyLink::army_card(0, 0),
            4,
        );
        // Also ensure Faction 0 is healthy and would otherwise stay in Attack (not Defend).
        pools.spawn_maniple(FactionId(0), cap0_center, ArmyLink::army_card(0, 0), 4);

        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_ne!(
            ai.brains[0].state,
            AiState::Defend,
            "far embarked fleet beyond AI_NAVAL_DETECT_RADIUS must not trigger Defend"
        );

        // Once the fleet sails inside AI_NAVAL_DETECT_RADIUS, defending AI detects it and enters Defend.
        let near_sea_pos = cap0_center + vec2(AI_NAVAL_DETECT_RADIUS - 30.0, 0.0);
        assert!(map.region_at_world(near_sea_pos).is_none());
        pools.positions.insert(raider, near_sea_pos);
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(
            ai.brains[0].state,
            AiState::Defend,
            "approaching fleet inside AI_NAVAL_DETECT_RADIUS must trigger Defend"
        );
    }

    #[test]
    fn test_macro_ai_recalls_starving_army_unless_finishing_low_hp_siege() {
        use crate::map::grid::{ConnectionKind, Region, RegionConnection};

        let mut map = MapGrid::new(50, 12);
        let mk_region = |id: RegionId,
                         cell: (usize, usize),
                         kind: RegionKind,
                         owner: Option<FactionId>,
                         hp: f32,
                         neighbors: &[RegionId]| {
            Region {
                id,
                center_cell: cell,
                center_world: map.cell_to_world_center(cell.0, cell.1),
                kind,
                owner,
                supplied: false,
                road_supplied: false,
                fort: false,
                has_road: false,
                stronghold_hp: hp,
                stronghold_max_hp: 150.0,
                mine_ramp: 0.0,
                cell_count: 25,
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

        // R0 (F0 Cap) - R1 (F1 blocking) - R2 (F1 cutoff pocket) - R3 (F1 deep Mine).
        map.regions = vec![
            mk_region(0, (4, 6), RegionKind::Capital, Some(FactionId(0)), 450.0, &[1]),
            mk_region(1, (14, 6), RegionKind::Standard, Some(FactionId(1)), 150.0, &[0, 2]),
            mk_region(2, (24, 6), RegionKind::Standard, Some(FactionId(0)), 150.0, &[1, 3]),
            mk_region(3, (34, 6), RegionKind::Mine, Some(FactionId(1)), 150.0, &[2, 4]),
            mk_region(4, (44, 6), RegionKind::Capital, Some(FactionId(1)), 450.0, &[3]),
        ];
        stamp_region_cells(&mut map);
        map.nation_count = 2;
        map.recompute_supply();
        assert!(!map.region(2).supplied);

        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 2, 1);
        ai.brains[0].enabled = true;
        ai.brains[1].enabled = false;

        // Place Army 0 inside cut-off R2, banner on full-HP R3, with reserve == 0 (starving).
        for _ in 0..8 {
            let id = pools.spawn_maniple(
                FactionId(0),
                map.region(2).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
            pools.supply_reserves.insert(id, 0.0);
        }
        move_banner(&mut nations[0], 0, 3, &map);
        recompute_army_supply(&map, &mut nations, &mut pools);
        assert!(nations[0].armies[0].is_starving());

        // With R3 at 100% HP, starving Army 0 recalls back toward supplied Capital R0.
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(
            nations[0].armies[0].banner_region, 0,
            "starving AI army should recall to safe supplied owned region when target is not nearly captured"
        );
        assert!(nations[0].armies[0].disengage_timer > 0.0);

        // Now drop R3 Mine Stronghold HP to <= 35% (nearly captured): starving Army 0
        // stays committed to finish the capture instead of recalling to R0.
        map.region_mut(3).stronghold_hp = 30.0;
        move_banner(&mut nations[0], 0, 3, &map);
        nations[0].armies[0].disengage_timer = 0.0;
        recompute_army_supply(&map, &mut nations, &mut pools);
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(
            nations[0].armies[0].banner_region, 3,
            "starving AI army should finish a low-HP (<=35%) stronghold capture instead of recalling"
        );
        assert_eq!(nations[0].armies[0].disengage_timer, 0.0);
    }

    #[test]
    fn test_macro_ai_extends_road_network_from_capital_with_surplus_gold() {
        use crate::balance::{AI_ROAD_GOLD_RESERVE, AI_ROAD_MIN_SOLDIERS};
        use crate::map::grid::{ConnectionKind, Region, RegionConnection};

        let mut map = MapGrid::new(50, 20);
        let mk_region = |id: RegionId,
                         cell: (usize, usize),
                         kind: RegionKind,
                         owner: Option<FactionId>,
                         has_road: bool,
                         neighbors: &[RegionId]| {
            Region {
                id,
                center_cell: cell,
                center_world: map.cell_to_world_center(cell.0, cell.1),
                kind,
                owner,
                supplied: false,
                road_supplied: false,
                fort: false,
                has_road,
                stronghold_hp: 150.0,
                stronghold_max_hp: 150.0,
                mine_ramp: 0.0,
                cell_count: 25,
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

        // R0 (F0 Cap, roaded) connects to:
        // - R1 (F0 Standard dead-end leaf)
        // - R2 (F0 Mine bordering neutral R3)
        // - R4 (F1 Cap, disconnected, so FactionId(1) is an active nation in Defend test)
        map.regions = vec![
            mk_region(0, (14, 10), RegionKind::Capital, Some(FactionId(0)), true, &[1, 2]),
            mk_region(1, (4, 10), RegionKind::Standard, Some(FactionId(0)), false, &[0]),
            mk_region(2, (24, 10), RegionKind::Mine, Some(FactionId(0)), false, &[0, 3]),
            mk_region(3, (34, 10), RegionKind::Standard, None, false, &[2]),
            mk_region(4, (44, 10), RegionKind::Capital, Some(FactionId(1)), true, &[]),
        ];
        stamp_region_cells(&mut map);
        map.nation_count = 2;
        map.recompute_supply();

        let mut nations = init_nations(&map);
        nations[0].gold = AI_ROAD_GOLD_RESERVE + 10.0;
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, 2, 1);
        ai.brains[0].enabled = true;
        ai.brains[1].enabled = false;

        // 1. Below AI_ROAD_MIN_SOLDIERS -> does NOT queue a Road yet.
        let maniple_count = (AI_ROAD_MIN_SOLDIERS / 4).saturating_sub(1).max(1);
        for _ in 0..maniple_count {
            pools.spawn_maniple(
                FactionId(0),
                map.region(0).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert!(
            !nations[0].has_pending_builds(),
            "AI below AI_ROAD_MIN_SOLDIERS must prioritize recruiting over roads"
        );

        // 2. Reach AI_ROAD_MIN_SOLDIERS in Expand state with surplus gold -> paves R2 (Mine + frontline) over R1.
        for _ in 0..2 {
            pools.spawn_maniple(
                FactionId(0),
                map.region(0).center_world,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Expand);
        assert_eq!(
            nations[0].build_queue.front().copied(),
            Some(BuildOrder::Road(2)),
            "AI in Expand with surplus gold should extend its road network toward frontline Mine R2"
        );

        // 3. In Defend state (enemy on Capital) -> does NOT queue a Road.
        nations[0].build_queue.clear();
        pools.spawn_maniple(
            FactionId(1),
            map.region(0).center_world,
            ArmyLink::army_card(0, 0),
            4,
        );
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Defend);
        assert!(
            !nations[0].has_pending_builds(),
            "AI in Defend state must not spend surplus gold on roads"
        );
    }

    #[test]
    fn test_ai_splits_at_threshold_with_two_fronts_and_merges_on_regroup() {
        use coffeebean::toolkit::prelude::vec2;

        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, nations.len(), 7);
        for b in &mut ai.brains {
            b.enabled = b.faction == FactionId(0);
        }

        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;
        let n_list: Vec<RegionId> = map
            .land_neighbors(cap)
            .filter(|&n| map.region(n).owner.is_none())
            .take(2)
            .collect();
        assert_eq!(n_list.len(), 2, "capital has 2 neutral neighbors");

        // 1. Below AI_MIN_SPLIT_SOLDIERS -> stays at 1 Army.
        let low_cnt = (AI_MIN_SPLIT_SOLDIERS / 4).saturating_sub(1).max(1);
        for _ in 0..low_cnt {
            pools.spawn_maniple(
                FactionId(0),
                cap_pos,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(nations[0].armies.len(), 1);

        // 2. Reach AI_MIN_SPLIT_SOLDIERS -> splits into 2 Armies with distinct targets.
        for _ in 0..2 {
            pools.spawn_maniple(
                FactionId(0),
                cap_pos,
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(nations[0].armies.len(), 2);
        assert_ne!(
            nations[0].armies[0].banner_region,
            nations[0].armies[1].banner_region
        );

        // 3. Place Army 1's units far away at n_list[0] and remove all open neutrals while keeping
        // F0 weak against a defended enemy border -> enters Regroup and orders Army 1 to merge.
        for r in &mut map.regions {
            if r.owner.is_none() {
                r.owner = Some(FactionId(1));
            }
        }
        let border_enemies: Vec<RegionId> = map
            .regions
            .iter()
            .filter(|r| {
                r.owner == Some(FactionId(0))
            })
            .flat_map(|r| map.land_neighbors(r.id))
            .filter(|&n| map.region(n).owner == Some(FactionId(1)))
            .collect();
        assert!(!border_enemies.is_empty(), "border enemy exists");
        for &nb in &border_enemies {
            for _ in 0..10 {
                pools.spawn_maniple(
                    FactionId(1),
                    map.region(nb).center_world,
                    ArmyLink::army_card(0, 0),
                    4,
                );
            }
        }

        // Remove excess F0 soldiers down to Regroup range (< AI_REGROUP_ENTER_MIN_SOLDIERS) across 2 Armies.
        let far_pos = map.region(n_list[0]).center_world;
        let mut keep_a0 = 1usize;
        let mut keep_a1 = 1usize;
        let mut to_remove = Vec::new();
        for (id, u) in pools.units.iter() {
            if u.faction != FactionId(0) {
                continue;
            }
            let a_idx = pools.army_links.get(id).map_or(0, |l| l.army_idx());
            if a_idx == 0 && keep_a0 > 0 {
                keep_a0 -= 1;
            } else if a_idx == 1 && keep_a1 > 0 {
                keep_a1 -= 1;
                pools.positions.insert(id, far_pos);
            } else {
                to_remove.push(id);
            }
        }
        for id in to_remove {
            pools.queue_despawn(id);
        }
        pools.flush_despawns();
        crate::sim::army::move_banner(&mut nations[0], 1, n_list[0], &map);

        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(ai.brains[0].state, AiState::Regroup);
        assert!(
            nations[0].armies.len() == 1
                || matches!(nations[0].armies[1].order, ArmyOrder::Merge { target_army: 0 }),
            "AI in Regroup must order secondary Army to merge into Army 0"
        );
        let _ = vec2(0.0, 0.0);
    }

    #[test]
    fn test_ai_opening_muster_and_per_army_reinforce_cycle() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut ai = MacroAiState::new(None, nations.len(), 7);
        for b in &mut ai.brains {
            b.enabled = b.faction == FactionId(0);
        }

        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;
        let neighbors: Vec<RegionId> = map
            .land_neighbors(cap)
            .filter(|&n| map.region(n).owner.is_none())
            .take(2)
            .collect();
        assert_eq!(neighbors.len(), 2, "capital has 2 neutral neighbors");

        // 1) Opening muster: with only Capital, 4 soldiers, and Gold available,
        //    AI holds at Capital instead of marching straight onto neutral land.
        pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        nations[0].gold = 120.0;
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert_eq!(nations[0].armies[0].banner_region, cap);

        // 2) Once reaching AI_OPENING_MUSTER_SOLDIERS, AI marches out onto neutral territory.
        for _ in 0..4 {
            pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        }
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert!(!nations[0].armies[0].ai_reinforcing);
        assert_ne!(nations[0].armies[0].banner_region, cap);

        // 3) Per-Army reinforce cycle: give F0 both neighbors (pop_cap = 70 -> 35/35 split),
        //    split into 2 Armies, push Army 0 to >= 85% cap (healthy) and batter Army 1 to 20% cap.
        map.region_mut(neighbors[0]).owner = Some(FactionId(0));
        map.region_mut(neighbors[1]).owner = Some(FactionId(0));
        map.recompute_supply();
        nations[0].pop_cap = 70;
        if nations[0].armies.len() == 1 {
            assert!(split_army(&mut nations[0], 0, &map, &mut pools).is_some());
        }
        // Top Army 0 up to 32/35 (healthy) and drop Army 1 down to 8/35 (< 50% cap).
        let mut a1_units: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, u)| {
                (u.faction == FactionId(0)
                    && pools.army_links.get(id).is_some_and(|l| l.army_idx() == 1))
                .then_some(id)
            })
            .collect();
        while a1_units.len() > 2 {
            if let Some(id) = a1_units.pop() {
                pools.queue_despawn(id);
            }
        }
        pools.flush_despawns();
        while pools
            .units
            .iter()
            .filter(|&(id, u)| {
                u.faction == FactionId(0)
                    && pools.army_links.get(id).is_some_and(|l| l.army_idx() == 0)
            })
            .map(|(id, _)| pools.alive_soldiers(id) as usize)
            .sum::<usize>()
            < 32
        {
            pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        }
        recount_rosters(&mut nations, &pools);
        nations[0].gold = AI_REINFORCE_MIN_GOLD + 20.0;
        for a in &mut nations[0].armies {
            a.ai_reinforcing = false;
        }

        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert!(!nations[0].armies[0].ai_reinforcing);
        assert!(nations[0].armies[1].ai_reinforcing);
        assert_eq!(
            map.region(nations[0].armies[1].banner_region).owner,
            Some(FactionId(0)),
            "battered Army 1 must hold at an owned supplied hub while reinforcing"
        );
        assert_ne!(
            map.region(nations[0].armies[0].banner_region).owner,
            Some(FactionId(0)),
            "healthy Army 0 must keep pushing onto hostile/neutral targets"
        );

        // 4) Once Army 1 reaches >= AI_REINFORCE_EXIT_RATIO, it resumes offensive orders.
        for _ in 0..6 {
            pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(1, 0), 4);
        }
        recount_rosters(&mut nations, &pools);
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert!(!nations[0].armies[1].ai_reinforcing);
        assert_ne!(
            map.region(nations[0].armies[1].banner_region).owner,
            Some(FactionId(0)),
            "rebuilt Army 1 should resume expanding onto non-owned targets"
        );
    }

    #[test]
    fn test_ai_does_not_stall_reinforcing_when_over_pop_cap() {
        use crate::sim::economy::update_economy;

        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut rng = SimpleRng::new(23);
        let mut ai = MacroAiState::new(None, nations.len(), 11);
        for b in &mut ai.brains {
            b.enabled = b.faction == FactionId(0);
        }

        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;
        let isolated = map
            .regions
            .iter()
            .find(|r| {
                r.id != cap
                    && r.owner.is_none()
                    && !map.has_neighbor(r.id, cap)
                    && map.region(r.id).kind != RegionKind::Capital
            })
            .expect("map has non-adjacent isolated region")
            .id;

        // Faction 0 owns Capital (supplied) + 1 cut-off region -> owned_region_count = 2, pop_cap = 50.
        map.region_mut(isolated).owner = Some(FactionId(0));
        map.recompute_supply();
        assert!(!map.region(isolated).supplied);

        for _ in 0..16 {
            pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        }
        assert!(split_army(&mut nations[0], 0, &map, &mut pools).is_some());
        // Make Army 0 over cap (32 + 28 = 60) and Army 1 depleted (8 < 50% of 25).
        for _ in 0..7 {
            pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        }
        while pools
            .units
            .iter()
            .filter(|&(id, u)| {
                u.faction == FactionId(0)
                    && pools.army_links.get(id).is_some_and(|l| l.army_idx() == 1)
            })
            .map(|(id, _)| pools.alive_soldiers(id) as usize)
            .sum::<usize>()
            > 8
        {
            let drop_id = pools
                .units
                .iter()
                .find_map(|(id, u)| {
                    (u.faction == FactionId(0)
                        && pools.army_links.get(id).is_some_and(|l| l.army_idx() == 1))
                    .then_some(id)
                })
                .expect("army 1 has unit");
            pools.queue_despawn(drop_id);
            pools.flush_despawns();
        }

        nations[0].gold = 500.0;
        nations[0].train_cooldown = 10.0;
        update_economy(0.05, &mut map, &mut nations, &mut pools, &mut rng);
        assert_eq!(nations[0].pop_cap, 50);
        assert_eq!(nations[0].pop_used, 68);

        nations[0].armies[1].ai_reinforcing = true;
        update_macro_ai(2.5, &map, &mut nations, &mut pools, &mut ai);
        assert!(
            !nations[0].armies[1].ai_reinforcing,
            "over-cap AI must clear reinforce hold on depleted Army 1 instead of stalling"
        );
    }

    #[test]
    fn test_surviving_army_preserves_ai_reinforcing_flag_when_army_zero_wipes() {
        use crate::sim::army::cleanup_wiped_armies;
        use coffeebean::toolkit::prelude::vec2;

        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        let f1_cap = map.region(nations[1].capital_region).center_world;
        for i in 0..6 {
            pools.spawn_maniple(
                FactionId(1),
                f1_cap + vec2(i as f32 * 2.0, 0.0),
                ArmyLink::army_card(0, 0),
                4,
            );
        }
        assert_eq!(split_army(&mut nations[1], 0, &map, &mut pools), Some(1));

        // Army 0 is reinforcing (true); Army 1 is healthy and pushing (false).
        nations[1].armies[0].ai_reinforcing = true;
        nations[1].armies[1].ai_reinforcing = false;

        // Wipe Army 0's units and dissolve it via cleanup_wiped_armies.
        let a0_units: Vec<_> = pools
            .units
            .iter()
            .filter_map(|(id, u)| {
                (u.faction == FactionId(1)
                    && pools.army_links.get(id).is_some_and(|l| l.army_idx() == 0))
                .then_some(id)
            })
            .collect();
        for id in a0_units {
            pools.queue_despawn(id);
        }
        pools.flush_despawns();

        cleanup_wiped_armies(&map, &mut nations, &mut pools);
        assert_eq!(nations[1].armies.len(), 1);
        assert!(
            !nations[1].armies[0].ai_reinforcing,
            "surviving Army 1 re-indexed to 0 must retain ai_reinforcing == false"
        );
    }
}
