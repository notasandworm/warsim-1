use std::collections::VecDeque;

use coffeebean::toolkit::prelude::{EventQueue, Timer};

use crate::map::grid::{FACTION_COUNT, FactionId, MapGrid, RegionId, RegionKind};
use crate::sim::army::{
    BuildOrder, NationState, move_banner, recompute_army_supply, recount_rosters, retreat_army,
    set_force_split,
};
use crate::sim::ecs::{ArmyLink, UnitPools};
use crate::sim::events::GameEvent;

const CAPITULATION_REGION_RATIO: f32 = 0.15;
const NEUTRAL_STRONGHOLD_HP: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchOutcome {
    Ongoing,
    Victory(FactionId),
    Defeat,
}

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

impl MacroAiState {
    /// Initializes 4 nation brains with staggered 1.55s..2.00s utility-scoring timers.
    /// Pass `Some(FactionId(0))` for normal play, or `None` for a 4-AI skirmish.
    pub fn new(human_faction: Option<FactionId>) -> Self {
        let personalities = [
            AiPersonality {
                aggression: 1.05,
                greed: 1.0,
                opportunism: 1.0,
            },
            AiPersonality {
                aggression: 1.25,
                greed: 0.9,
                opportunism: 1.15,
            },
            AiPersonality {
                aggression: 0.9,
                greed: 1.3,
                opportunism: 1.05,
            },
            AiPersonality {
                aggression: 1.0,
                greed: 1.05,
                opportunism: 1.3,
            },
        ];
        let intervals = [1.55, 1.70, 1.85, 2.00];
        let offsets = [0.15, 0.55, 0.95, 1.35];

        let brains = (0..FACTION_COUNT)
            .map(|i| {
                let faction = FactionId(i as u8);
                let mut timer = Timer::repeating(intervals[i]);
                timer.elapsed = offsets[i];
                AiBrain {
                    faction,
                    enabled: human_faction != Some(faction),
                    timer,
                    personality: personalities[i],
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

        let region_count = map.regions.len();
        let mut units_in_region = vec![[0u16; FACTION_COUNT]; region_count];

        for (id, unit) in pools.units.iter() {
            let Some(&pos) = pools.positions.get(id) else {
                continue;
            };
            let ufi = unit.faction.index();
            if ufi >= FACTION_COUNT {
                continue;
            }
            // If a unit is crossing a Sea Lane (`region_at_world == None`), attribute it to its
            // Army's `banner_region` so defending Macro AI detects incoming naval threats.
            let rid_opt = map.region_at_world(pos).or_else(|| {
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
                units_in_region[rid as usize][ufi].saturating_add(1);
        }

        // Detect which enemy nations are currently fighting a third nation.
        let mut fighting_third_party = [false; FACTION_COUNT];
        for (rid, counts) in units_in_region.iter().enumerate() {
            let reg_owner = map.region(rid as RegionId).owner;
            for f in 0..FACTION_COUNT {
                if f == fi || counts[f] == 0 {
                    continue;
                }
                let other_enemy_present = (0..FACTION_COUNT)
                    .any(|o| o != fi && o != f && counts[o] > 0);
                let in_third_territory =
                    reg_owner.is_some_and(|o| o != brain.faction && o.index() != f);
                if other_enemy_present || in_third_territory {
                    fighting_third_party[f] = true;
                }
            }
        }

        let my_cap = nations[fi].capital_region;
        let cur_targets: Vec<RegionId> = nations[fi]
            .armies
            .iter()
            .map(|a| a.banner_region)
            .collect();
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
            let enemy_units: f32 = (0..FACTION_COUNT)
                .filter(|&f| f != fi)
                .map(|f| units_in_region[ri][f] as f32)
                .sum();
            let dist = if dist_from_cap[ri] == u32::MAX {
                8.0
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
                    score += 35.0 + enemy_units * 3.5;
                    if region.kind == RegionKind::Capital {
                        score += 65.0;
                    } else if region.kind == RegionKind::Mine {
                        score += 30.0 * p.greed;
                    }
                } else if is_border {
                    score += 8.0;
                    if region.kind == RegionKind::Mine {
                        score += 12.0 * p.greed;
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
                        RegionKind::Mine => 48.0 * p.greed,
                        RegionKind::Capital => 30.0,
                        RegionKind::Standard => 28.0,
                    },
                    Some(enemy_faction) => {
                        let base = match region.kind {
                            RegionKind::Capital => 56.0 * p.aggression,
                            RegionKind::Mine => 42.0 * p.greed + 10.0 * p.aggression,
                            RegionKind::Standard => 22.0 * p.aggression,
                        };
                        let opp_bonus = if fighting_third_party[enemy_faction.index()] {
                            18.0 * p.opportunism
                        } else {
                            0.0
                        };
                        base + opp_bonus
                    }
                };

                if allow_amphibious && has_land_expansion {
                    // Land-first penalty so amphibious raids are opportunistic rather than constant.
                    score -= 18.0;
                }
                score -= enemy_units * 1.4;
                score += my_units * 0.6;
                score -= dist * 3.0;
                if cur_targets.contains(&rid) {
                    score += 14.0;
                    if region.stronghold_hp < region.stronghold_max_hp * 0.95 {
                        score += 16.0;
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

        for a_idx in 0..nation.armies.len().min(2) {
            let cur_region = nation.armies[a_idx].banner_region;
            let ri = cur_region as usize;
            let my_here = units_in_region[ri][fi];
            let enemy_here: u16 = (0..FACTION_COUNT)
                .filter(|&f| f != fi)
                .map(|f| units_in_region[ri][f])
                .sum();

            if enemy_here > my_here.saturating_mul(2) && my_here < 6 && cur_region != my_cap {
                retreat_army(nation, a_idx, map, pools);
            } else {
                move_banner(nation, a_idx, targets[a_idx], map);
            }
        }

        recompute_army_supply(map, std::slice::from_mut(nation));

        // Adjust Force Split ratio based on threat concentration.
        let cap_enemy: u16 = (0..FACTION_COUNT)
            .filter(|&f| f != fi)
            .map(|f| units_in_region[my_cap as usize][f])
            .sum();
        let target_enemy: u16 = (0..FACTION_COUNT)
            .filter(|&f| f != fi)
            .map(|f| units_in_region[army1_target as usize][f])
            .sum();
        let desired_split = if army1_target == army2_target {
            100
        } else if cap_enemy > 0 || target_enemy >= 12 {
            75
        } else {
            50
        };
        set_force_split(nation, desired_split, pools);

        // Queue a Port build order on both shores to establish Port-to-Port overseas Supply:
        // 1. Prioritize an unsupplied coastal beachhead with an unbuilt Port.
        // 2. Otherwise build a home coastal Port when crossing a WaterBodyId or flush with Gold.
        if nation.build_queue.is_empty() {
            let my_landmasses: Vec<u16> = map
                .regions
                .iter()
                .filter(|r| r.owner == Some(brain.faction))
                .map(|r| r.landmass_id)
                .collect();
            let has_local_expansion = map.regions.iter().any(|r| {
                r.owner != Some(brain.faction) && my_landmasses.contains(&r.landmass_id)
            });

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
            }
        }
    }
}

fn eliminate_nation(
    faction: FactionId,
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    events: &mut EventQueue<GameEvent>,
) {
    let fi = faction.index();
    nations[fi].alive = false;
    nations[fi].gold = 0.0;
    nations[fi].last_income_per_sec = 0.0;

    for region in &mut map.regions {
        if region.owner == Some(faction) {
            region.owner = None;
            region.supplied = false;
            region.mine_ramp = 0.0;
            region.stronghold_max_hp = NEUTRAL_STRONGHOLD_HP;
            region.stronghold_hp = NEUTRAL_STRONGHOLD_HP;
        }
    }

    let doomed: Vec<_> = pools
        .units
        .iter()
        .filter_map(|(id, u)| if u.faction == faction { Some(id) } else { None })
        .collect();
    for id in doomed {
        pools.queue_despawn(id);
    }
    pools.flush_despawns();

    events.send(GameEvent::NationEliminated { faction });
}

/// Checks Capital-capture defeat and AI-only anti-mop-up capitulation rules.
/// Returns `Some(winner)` when only 1 nation remains alive.
pub fn check_eliminations(
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    events: &mut EventQueue<GameEvent>,
    human_faction: Option<FactionId>,
) -> Option<FactionId> {
    let total_regions = map.regions.len().max(1);
    let neutral_count = map.regions.iter().filter(|r| r.owner.is_none()).count();
    let expansion_over = neutral_count <= total_regions / 3;

    let mut any_eliminated = false;

    for fi in 0..nations.len() {
        if !nations[fi].alive {
            continue;
        }
        let faction = nations[fi].faction;
        let cap_lost = map.region(nations[fi].capital_region).owner != Some(faction);

        let owned_regions = map
            .regions
            .iter()
            .filter(|r| r.owner == Some(faction))
            .count();
        let owned_mines = map
            .regions
            .iter()
            .filter(|r| r.owner == Some(faction) && r.kind == RegionKind::Mine)
            .count();
        let capitulated = human_faction != Some(faction)
            && expansion_over
            && owned_mines == 0
            && (owned_regions as f32 / total_regions as f32) < CAPITULATION_REGION_RATIO;

        if cap_lost || capitulated {
            eliminate_nation(faction, map, nations, pools, events);
            any_eliminated = true;
        }
    }

    if any_eliminated {
        map.recompute_supply();
        recompute_army_supply(map, nations);
        events.send(GameEvent::SupplyUpdated);
    }

    let alive: Vec<FactionId> = nations
        .iter()
        .filter(|n| n.alive)
        .map(|n| n.faction)
        .collect();
    if alive.len() == 1 {
        Some(alive[0])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::init_nations;
    use crate::sim::combat::{CombatWorld, step_combat};
    use crate::sim::economy::update_economy;
    use crate::sim::ecs::ArmyLink;
    use coffeebean::toolkit::prelude::{SimpleRng, vec2};

    #[test]
    fn test_capital_capture_eliminates_nation_and_clears_units() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut events = EventQueue::new();

        let f1_cap = nations[1].capital_region;
        let extra = map
            .regions
            .iter()
            .find(|r| r.owner.is_none())
            .unwrap()
            .id;
        map.region_mut(extra).owner = Some(FactionId(1));

        pools.spawn_unit(FactionId(1), vec2(40.0, 40.0), ArmyLink::Army(0));
        pools.spawn_unit(FactionId(1), vec2(46.0, 40.0), ArmyLink::Reserve);

        // Capture Faction 1's Capital.
        map.region_mut(f1_cap).owner = Some(FactionId(0));
        check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);

        assert!(!nations[1].alive);
        assert_eq!(map.region(extra).owner, None, "remaining regions must turn neutral");
        assert_eq!(pools.units.len(), 0, "eliminated nation units must be cleared");
        pools.audit_no_leaks();

        events.flip();
        assert!(events.iter().any(|e| matches!(
            e,
            GameEvent::NationEliminated { faction: FactionId(1) }
        )));
    }

    #[test]
    fn test_anti_mop_up_capitulation_triggers_after_expansion() {
        let mut map = generate_map(55);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut events = EventQueue::new();

        // Assign nearly all regions so expansion_over is true, leaving Faction 2 with only 1 Capital (0 Mines, <15%).
        let f2_cap = nations[2].capital_region;
        for r in &mut map.regions {
            if r.id != f2_cap && r.owner.is_none() {
                r.owner = Some(FactionId(0));
            }
        }
        assert!(map.region(f2_cap).owner == Some(FactionId(2)));

        check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);
        assert!(!nations[2].alive, "nation with 0 mines and <15% map should capitulate");
    }

    #[test]
    fn test_human_player_never_auto_capitulates_while_holding_capital() {
        let mut map = generate_map(55);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut events = EventQueue::new();

        // Give nearly all neutral regions to Faction 1 so expansion_over is true,
        // leaving Faction 0 (human) and Faction 2 (AI) with only their Capitals (0 Mines, <15% map).
        let f0_cap = nations[0].capital_region;
        let f2_cap = nations[2].capital_region;
        for r in &mut map.regions {
            if r.id != f0_cap && r.id != f2_cap && r.owner.is_none() {
                r.owner = Some(FactionId(1));
            }
        }

        check_eliminations(
            &mut map,
            &mut nations,
            &mut pools,
            &mut events,
            Some(FactionId(0)),
        );
        assert!(
            nations[0].alive,
            "human player must not auto-capitulate while holding their capital"
        );
        assert!(
            !nations[2].alive,
            "AI nation with 0 mines and <15% map should still capitulate"
        );
    }

    #[test]
    fn test_four_ai_skirmish_expands_clashes_and_keeps_ecs_clean() {
        let mut map = generate_map(1337);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut ai = MacroAiState::new(None);
        let mut events = EventQueue::new();
        let mut rng = SimpleRng::new(999);

        let dt = 0.05;
        let mut total_captures = 0usize;
        for _ in 0..800 {
            recount_rosters(&mut nations, &pools);
            update_economy(dt, &mut map, &mut nations, &mut pools, &mut rng);
            step_combat(dt, &mut map, &mut nations, &mut pools, &mut combat, &mut events);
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
            assert!(pos.x.is_finite() && pos.y.is_finite(), "unit position became non-finite");
        }
        pools.audit_no_leaks();
    }

    #[test]
    fn test_ai_does_not_oscillate_between_two_equal_adjacent_mines() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new(map.world_width(), map.world_height());
        let mut ai = MacroAiState::new(None);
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
        assert_eq!(mine_pair.len(), 2, "capital should have at least 2 neutral neighbors");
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
            step_combat(dt, &mut map, &mut nations, &mut pools, &mut combat, &mut events);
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

        assert_eq!(swaps, 0, "AI armies must not swap back and forth between equal targets");
        let captured = mine_pair
            .iter()
            .any(|&m| map.region(m).owner == Some(FactionId(0)));
        assert!(captured, "AI should capture at least one of the two adjacent mines");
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
        let mut ai = MacroAiState::new(None);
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
        nations[port_faction.index()].gold = 120.0;
        nations[port_faction.index()].train_cooldown = 1.5;

        let dt = 0.05;
        for _ in 0..240 {
            recount_rosters(&mut nations, &pools);
            update_economy(dt, &mut map, &mut nations, &mut pools, &mut rng);
            step_combat(dt, &mut map, &mut nations, &mut pools, &mut combat, &mut events);
            update_macro_ai(dt, &map, &mut nations, &mut pools, &mut ai);
            check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);
            events.flip();
            events.drain().for_each(drop);
        }

        assert!(
            map.regions
                .iter()
                .any(|r| r.port.is_some_and(|p| p.built)),
            "expected AI to build at least one port on TwinContinents"
        );
        for (_, pos) in pools.positions.iter() {
            assert!(pos.x.is_finite() && pos.y.is_finite(), "unit position became non-finite");
        }
        pools.audit_no_leaks();
    }
}
