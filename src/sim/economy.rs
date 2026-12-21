use coffeebean::toolkit::prelude::{EntityId, SimpleRng, Vec2, vec2};

use crate::map::grid::{CELL_SIZE, MapGrid, RegionKind};
use crate::sim::army::{NationState, recount_rosters};
use crate::sim::ecs::{ArmyLink, CombatState, UnitKind, UnitPools};

pub const BASE_CAPITAL_GOLD_PER_SEC: f32 = 3.5;
pub const MINE_MAX_GOLD_PER_SEC: f32 = 8.0;
pub const MINE_RAMP_DURATION_SEC: f32 = 10.0;
pub const POP_CAP_BASE: usize = 60;
pub const POP_CAP_PER_REGION: usize = 20;
pub const POP_CAP_SOFT_MAX: usize = 280;
pub const TRAIN_INTERVAL_SEC: f32 = 0.45;

fn pick_passable_spawn_pos(map: &MapGrid, center: Vec2, rng: &mut SimpleRng) -> Vec2 {
    for _ in 0..10 {
        let angle = rng.gen_range_f32(0.0, std::f32::consts::TAU);
        let radius = rng.gen_range_f32(10.0, 26.0);
        let candidate = center + vec2(angle.cos() * radius, angle.sin() * radius);
        if let Some((cx, cy)) = map.world_to_cell(candidate) {
            if map.cell(cx, cy).terrain.is_passable() {
                return candidate;
            }
        }
    }
    center + vec2(CELL_SIZE * 0.1, 0.0)
}

/// Updates Mine income ramp-up, Population Cap, Gold income, and Capital auto-training.
pub fn update_economy(
    dt: f32,
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    rng: &mut SimpleRng,
) {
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
        nation.pop_cap = (POP_CAP_BASE + POP_CAP_PER_REGION * owned_counts[fi]).min(POP_CAP_SOFT_MAX);
        nation.last_income_per_sec = income_per_sec[fi];
        nation.gold += income_per_sec[fi] * dt;
    }

    // 3. Auto-reinforce Armies that have current < wanted.
    recount_rosters(nations, pools);

    for nation in nations.iter_mut() {
        if !nation.alive {
            continue;
        }
        nation.train_cooldown -= dt;
        if nation.train_cooldown > 0.0 {
            continue;
        }

        // First pull any matching Reserve units into deficit Armies for free.
        let mut assigned_from_reserve = false;
        'reserve_pass: for a_idx in 0..nation.armies.len() {
            for kind in UnitKind::ALL {
                let cur = nation.armies[a_idx].current.get(kind);
                let want = nation.armies[a_idx].wanted.get(kind);
                if cur < want && nation.reserve.get(kind) > 0 {
                    let take = (want - cur).min(nation.reserve.get(kind)) as usize;
                    let ids: Vec<EntityId> = pools
                        .units
                        .iter()
                        .filter_map(|(id, u)| {
                            if u.faction == nation.faction
                                && u.kind == kind
                                && pools.army_links.get(id) == Some(&ArmyLink::Reserve)
                            {
                                Some(id)
                            } else {
                                None
                            }
                        })
                        .take(take)
                        .collect();
                    for id in ids {
                        pools.army_links.insert(id, ArmyLink::Army(a_idx));
                        pools.combat_states.insert(id, CombatState::Marching);
                        *nation.reserve.get_mut(kind) -= 1;
                        *nation.armies[a_idx].current.get_mut(kind) += 1;
                        assigned_from_reserve = true;
                    }
                    if assigned_from_reserve {
                        break 'reserve_pass;
                    }
                }
            }
        }

        // Train a small squad at Capital for the first Army with an open deficit.
        let cap_world = map.region(nation.capital_region).center_world;
        'train_pass: for a_idx in 0..nation.armies.len() {
            for kind in UnitKind::ALL {
                let cur = nation.armies[a_idx].current.get(kind);
                let want = nation.armies[a_idx].wanted.get(kind);
                if cur >= want {
                    continue;
                }
                let unit_cost = kind.cost_per_unit();
                let open_pop = nation.pop_cap.saturating_sub(nation.pop_used);
                if open_pop == 0 || nation.gold < unit_cost {
                    continue;
                }

                let desired = (want - cur).min(kind.squad_size()) as usize;
                let affordable = (nation.gold / unit_cost).floor() as usize;
                let spawn_count = desired.min(open_pop).min(affordable);
                if spawn_count == 0 {
                    continue;
                }

                nation.gold -= spawn_count as f32 * unit_cost;
                for _ in 0..spawn_count {
                    let pos = pick_passable_spawn_pos(map, cap_world, rng);
                    pools.spawn_unit(nation.faction, kind, pos, ArmyLink::Army(a_idx));
                    nation.pop_used += 1;
                    *nation.armies[a_idx].current.get_mut(kind) += 1;
                }
                nation.train_cooldown = TRAIN_INTERVAL_SEC;
                break 'train_pass;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::map::grid::FactionId;
    use crate::sim::army::init_nations;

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
        assert!((nations[0].gold - (start_gold + BASE_CAPITAL_GOLD_PER_SEC)).abs() < 1e-3);

        // Reconnect supply: over 5 seconds mine ramps to 0.5 and income increases.
        map.region_mut(mine_id).supplied = true;
        update_economy(5.0, &mut map, &mut nations, &mut pools, &mut rng);
        assert!((map.region(mine_id).mine_ramp - 0.5).abs() < 1e-3);
        assert!(nations[0].last_income_per_sec > BASE_CAPITAL_GOLD_PER_SEC + 3.0);

        // Request 1 squad of Swordsmen and tick economy -> spawns 4 units and deducts gold.
        nations[0].armies[0].wanted.set(UnitKind::Swordsman, 4);
        nations[0].train_cooldown = 0.0;
        let gold_before = nations[0].gold;
        update_economy(0.016, &mut map, &mut nations, &mut pools, &mut rng);
        recount_rosters(&mut nations, &pools);
        assert_eq!(nations[0].armies[0].current.get(UnitKind::Swordsman), 4);
        assert!((nations[0].gold - (gold_before - 4.0 * UnitKind::Swordsman.cost_per_unit())).abs() < 0.2);
    }
}
