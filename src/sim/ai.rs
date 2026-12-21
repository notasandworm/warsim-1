use std::collections::VecDeque;

use coffeebean::toolkit::prelude::{EventQueue, Timer};

use crate::map::grid::{FACTION_COUNT, FactionId, MapGrid, RegionId, RegionKind};
use crate::sim::army::{NationState, adjust_wanted, move_banner, recount_rosters, retreat_army};
use crate::sim::ecs::{SQUAD_SIZE, UnitKind, UnitPools};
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
        for &n in &map.region(curr).neighbors {
            if dist[n as usize] == u32::MAX {
                dist[n as usize] = d + 1;
                queue.push_back(n);
            }
        }
    }
    dist
}

fn counter_kind(enemy_counts: [u16; 3]) -> UnitKind {
    // Pick the enemy unit type with highest count and return its hard counter.
    let mut best_kind = UnitKind::Swordsman;
    let mut best_val = 0u16;
    for kind in UnitKind::ALL {
        let val = enemy_counts[kind.index()];
        if val > best_val {
            best_val = val;
            best_kind = kind;
        }
    }
    if best_val == 0 {
        return UnitKind::Swordsman;
    }
    match best_kind {
        UnitKind::Spearman => UnitKind::Archer,
        UnitKind::Swordsman => UnitKind::Spearman,
        UnitKind::Archer => UnitKind::Swordsman,
    }
}

fn round_to_squad(value: u16) -> u16 {
    ((value + SQUAD_SIZE / 2) / SQUAD_SIZE) * SQUAD_SIZE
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
        let mut enemy_kinds_in_region = vec![[0u16; 3]; region_count];
        let mut total_enemy_kinds = [0u16; 3];

        for (id, unit) in pools.units.iter() {
            let Some(&pos) = pools.positions.get(id) else {
                continue;
            };
            let Some(rid) = map.region_at_world(pos) else {
                continue;
            };
            let ufi = unit.faction.index();
            if ufi < FACTION_COUNT {
                units_in_region[rid as usize][ufi] =
                    units_in_region[rid as usize][ufi].saturating_add(1);
            }
            if unit.faction != brain.faction {
                enemy_kinds_in_region[rid as usize][unit.kind.index()] += 1;
                total_enemy_kinds[unit.kind.index()] += 1;
            }
        }

        // Detect which enemy nations are currently fighting a third nation.
        let mut fighting_third_party = [false; FACTION_COUNT];
        for rid in 0..region_count {
            let reg_owner = map.region(rid as RegionId).owner;
            for f in 0..FACTION_COUNT {
                if f == fi || units_in_region[rid][f] == 0 {
                    continue;
                }
                let other_enemy_present = (0..FACTION_COUNT)
                    .any(|o| o != fi && o != f && units_in_region[rid][o] > 0);
                let in_third_territory = reg_owner
                    .is_some_and(|o| o != brain.faction && o.index() != f);
                if other_enemy_present || in_third_territory {
                    fighting_third_party[f] = true;
                }
            }
        }

        let my_cap = nations[fi].capital_region;
        let dist_from_cap = graph_distances_from(map, my_cap);
        let p = brain.personality;

        // Score every candidate region (owned border regions + adjacent neutral/enemy regions).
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
                let is_border = region
                    .neighbors
                    .iter()
                    .any(|&n| map.region(n).owner != Some(brain.faction));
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
                let touches_mine = region
                    .neighbors
                    .iter()
                    .any(|&n| map.region(n).owner == Some(brain.faction));
                if !touches_mine {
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

                score -= enemy_units * 1.4;
                score += my_units * 0.6;
                score -= dist * 3.0;
                candidates.push((rid, score));
            }
        }

        candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        // Assign Army 1 to top priority, Army 2 to best distinct secondary target.
        let army1_target = candidates.first().map(|c| c.0).unwrap_or(my_cap);
        let army2_target = candidates
            .iter()
            .find(|c| c.0 != army1_target)
            .map(|c| c.0)
            .unwrap_or(army1_target);

        let nation = &mut nations[fi];
        let targets = [army1_target, army2_target];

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

        // Adjust wanted composition templates (~60% Army 1, ~40% Army 2 of 75% pop cap).
        let target_total = ((nation.pop_cap as f32 * 0.75).round() as u16).max(20);
        let a1_budget = round_to_squad(((target_total as f32 * 0.60) as u16).max(12));
        let a2_budget = round_to_squad(((target_total as f32 * 0.40) as u16).max(8));
        let budgets = [a1_budget, a2_budget];

        for (a_idx, &budget) in budgets.iter().enumerate() {
            if a_idx >= nation.armies.len() {
                break;
            }
            let target_reg = nation.armies[a_idx].banner_region as usize;
            let mut threat = enemy_kinds_in_region[target_reg];
            if threat[0] + threat[1] + threat[2] == 0 {
                threat = total_enemy_kinds;
            }
            let favored = counter_kind(threat);

            for kind in UnitKind::ALL {
                let share = if kind == favored { 0.50 } else { 0.25 };
                let desired = round_to_squad((budget as f32 * share) as u16);
                let cur_want = nation.armies[a_idx].wanted.get(kind);
                let delta_squads = (desired as i32 - cur_want as i32) / SQUAD_SIZE as i32;
                if delta_squads != 0 {
                    adjust_wanted(nation, a_idx, kind, delta_squads, pools);
                }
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

/// Checks Capital-capture defeat and anti-mop-up capitulation rules.
/// Returns `Some(winner)` when only 1 nation remains alive.
pub fn check_eliminations(
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    events: &mut EventQueue<GameEvent>,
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
        let capitulated = expansion_over
            && owned_mines == 0
            && (owned_regions as f32 / total_regions as f32) < CAPITULATION_REGION_RATIO;

        if cap_lost || capitulated {
            eliminate_nation(faction, map, nations, pools, events);
            any_eliminated = true;
        }
    }

    if any_eliminated {
        map.recompute_supply();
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

        pools.spawn_unit(FactionId(1), UnitKind::Swordsman, vec2(40.0, 40.0), ArmyLink::Army(0));
        pools.spawn_unit(FactionId(1), UnitKind::Archer, vec2(46.0, 40.0), ArmyLink::Reserve);

        // Capture Faction 1's Capital.
        map.region_mut(f1_cap).owner = Some(FactionId(0));
        check_eliminations(&mut map, &mut nations, &mut pools, &mut events);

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

        check_eliminations(&mut map, &mut nations, &mut pools, &mut events);
        assert!(!nations[2].alive, "nation with 0 mines and <15% map should capitulate");
    }

    #[test]
    fn test_four_ai_skirmish_expands_clashes_and_keeps_ecs_clean() {
        let mut map = generate_map(1337);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut combat = CombatWorld::new();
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
            check_eliminations(&mut map, &mut nations, &mut pools, &mut events);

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
}
