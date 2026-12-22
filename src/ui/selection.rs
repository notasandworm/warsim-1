use crate::map::grid::{FactionId, MapGrid, RegionId};
use crate::sim::army::NationState;
use crate::sim::ecs::{ArmyLink, CombatState, UnitPools};

/// Active UI selection state for the war-room command deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    None,
    FriendlyArmy(usize),
    EnemyArmy {
        faction: FactionId,
        army_idx: usize,
    },
    Province(RegionId),
}

impl Selection {
    #[inline]
    pub const fn friendly_army(self) -> Option<usize> {
        match self {
            Selection::FriendlyArmy(idx) => Some(idx),
            _ => None,
        }
    }

    #[inline]
    pub const fn province(self) -> Option<RegionId> {
        match self {
            Selection::Province(rid) => Some(rid),
            _ => None,
        }
    }
}

/// Commands emitted by HUD widgets and applied by `PlayScene`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudCommand {
    SelectArmy(usize),
    #[allow(dead_code)]
    ClearSelection,
    SetForceSplit(u8),
    RetreatArmy {
        army_idx: usize,
    },
    CancelIntercept {
        army_idx: usize,
    },
    BuildRoad {
        region_id: RegionId,
    },
    BuildPort {
        region_id: RegionId,
    },
    NewMatch,
}

/// Live soldier state counts for a single Army.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArmyUnitBreakdown {
    pub marching: usize,
    pub fighting: usize,
    pub retreating: usize,
    pub embarked: usize,
}

/// Tallies live soldiers belonging to `(faction, army_idx)` by state.
/// Units currently on water cells are counted under `embarked`.
pub fn compute_army_breakdown(
    map: &MapGrid,
    pools: &UnitPools,
    faction: FactionId,
    army_idx: usize,
) -> ArmyUnitBreakdown {
    let mut breakdown = ArmyUnitBreakdown::default();
    for (id, unit) in pools.units.iter() {
        if unit.faction != faction {
            continue;
        }
        if pools.army_links.get(id) != Some(&ArmyLink::Army(army_idx)) {
            continue;
        }
        let embarked = pools
            .positions
            .get(id)
            .and_then(|&pos| map.world_to_cell(pos))
            .is_some_and(|(cx, cy)| map.cell(cx, cy).terrain.is_water());
        if embarked {
            breakdown.embarked += 1;
            continue;
        }
        match pools.combat_states.get(id).copied() {
            Some(CombatState::Retreating) => breakdown.retreating += 1,
            Some(CombatState::Engaging(_)) | Some(CombatState::Fighting(_)) => {
                breakdown.fighting += 1;
            }
            Some(CombatState::Marching) | None => breakdown.marching += 1,
        }
    }
    breakdown
}

/// Resolves the target region for Road (`[B]`) or Port (`[P]`) commands.
/// Priority: selected Province, then hovered Province, then selected friendly Army's region.
pub fn resolve_build_target_region(
    selection: Selection,
    hovered_region: Option<RegionId>,
    player: &NationState,
    predicate: impl Fn(RegionId) -> bool,
) -> Option<RegionId> {
    let army_region = selection
        .friendly_army()
        .and_then(|idx| player.armies.get(idx))
        .map(|a| a.banner_region);

    [selection.province(), hovered_region, army_region]
        .into_iter()
        .flatten()
        .find(|&rid| predicate(rid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::{init_nations, move_banner};
    use coffeebean::toolkit::prelude::vec2;

    #[test]
    fn test_compute_army_breakdown_counts_states_and_embarked_separately() {
        let map = generate_map(42);
        let mut pools = UnitPools::new();

        // Find a land cell and a water cell.
        let mut land_pos = vec2(0.0, 0.0);
        let mut water_pos = None;
        for y in 0..map.height {
            for x in 0..map.width {
                let c = map.cell(x, y);
                let t = c.terrain;
                if t.is_water() && water_pos.is_none() {
                    water_pos = Some(map.cell_to_world_center(x, y));
                } else if c.is_passable() && !t.is_water() {
                    land_pos = map.cell_to_world_center(x, y);
                }
            }
        }
        let water_pos = water_pos.expect("generated map has water cells");

        let target = pools.spawn_unit(FactionId(1), land_pos, ArmyLink::Army(0));
        let u_march = pools.spawn_unit(FactionId(0), land_pos, ArmyLink::Army(0));
        let u_engage = pools.spawn_unit(FactionId(0), land_pos, ArmyLink::Army(0));
        let u_fight = pools.spawn_unit(FactionId(0), land_pos, ArmyLink::Army(0));
        let u_retreat = pools.spawn_unit(FactionId(0), land_pos, ArmyLink::Army(0));
        let u_water = pools.spawn_unit(FactionId(0), water_pos, ArmyLink::Army(0));
        let _u_other_army = pools.spawn_unit(FactionId(0), land_pos, ArmyLink::Army(1));

        pools.combat_states.insert(u_march, CombatState::Marching);
        pools
            .combat_states
            .insert(u_engage, CombatState::Engaging(target));
        pools
            .combat_states
            .insert(u_fight, CombatState::Fighting(target));
        pools
            .combat_states
            .insert(u_retreat, CombatState::Retreating);
        pools
            .combat_states
            .insert(u_water, CombatState::Fighting(target));

        let b = compute_army_breakdown(&map, &pools, FactionId(0), 0);
        assert_eq!(
            b,
            ArmyUnitBreakdown {
                marching: 1,
                fighting: 2,
                retreating: 1,
                embarked: 1,
            }
        );
    }

    #[test]
    fn test_resolve_build_target_region_priority_and_fallthrough() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let cap = nations[0].capital_region;
        let other = map
            .navigable_neighbors(cap)
            .next()
            .expect("capital has neighbor");
        let third = map
            .navigable_neighbors(other)
            .find(|&n| n != cap)
            .expect("second neighbor exists");
        move_banner(&mut nations[0], 0, third, &map);

        // Selected province wins over hovered province.
        assert_eq!(
            resolve_build_target_region(
                Selection::Province(cap),
                Some(other),
                &nations[0],
                |rid| rid == cap || rid == other
            ),
            Some(cap)
        );

        // Unbuildable selected province falls through to hovered province.
        assert_eq!(
            resolve_build_target_region(
                Selection::Province(cap),
                Some(other),
                &nations[0],
                |rid| rid == other
            ),
            Some(other)
        );

        // Hovered province beats friendly army's banner region.
        assert_eq!(
            resolve_build_target_region(
                Selection::FriendlyArmy(0),
                Some(other),
                &nations[0],
                |rid| rid == other || rid == third
            ),
            Some(other)
        );

        // Friendly army's banner region is used when nothing is hovered.
        assert_eq!(
            resolve_build_target_region(
                Selection::FriendlyArmy(0),
                None,
                &nations[0],
                |rid| rid == third
            ),
            Some(third)
        );

        // None selection with no hover returns None.
        assert_eq!(
            resolve_build_target_region(Selection::None, None, &nations[0], |_| true),
            None
        );
    }
}
