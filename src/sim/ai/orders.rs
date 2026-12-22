use coffeebean::toolkit::prelude::Vec2;

use crate::balance::STARTING_ARMIES;
use crate::map::grid::{MapGrid, RegionId};
use crate::sim::army::{ArmyOrder, NationState};

#[derive(Clone, Copy)]
struct ArmySnap {
    region: RegionId,
    world: Vec2,
    cell: (usize, usize),
    current: u16,
}

struct NationSnap {
    alive: bool,
    armies: [ArmySnap; STARTING_ARMIES],
}

/// Resolves all `ArmyOrder::Intercept` orders against the target enemy Banner's current region.
/// Falls back to holding the current region if the target nation is eliminated or the target Army
/// has no live units left.
pub fn resolve_intercept_orders(_map: &MapGrid, nations: &mut [NationState]) {
    let snapshots: Vec<NationSnap> = nations
        .iter()
        .map(|n| {
            let mut armies = [ArmySnap {
                region: 0,
                world: Vec2::ZERO,
                cell: (0, 0),
                current: 0,
            }; STARTING_ARMIES];
            for (i, a) in n.armies.iter().enumerate().take(STARTING_ARMIES) {
                armies[i] = ArmySnap {
                    region: a.banner_region,
                    world: a.banner_world,
                    cell: a.banner_cell,
                    current: a.current,
                };
            }
            NationSnap {
                alive: n.alive,
                armies,
            }
        })
        .collect();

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
            let tfi = target_faction.index();
            let valid = target_faction != my_faction
                && tfi < snapshots.len()
                && snapshots[tfi].alive
                && target_army < STARTING_ARMIES
                && snapshots[tfi].armies[target_army].current > 0;

            if !valid {
                army.order = ArmyOrder::Region(army.banner_region);
                continue;
            }

            let target = snapshots[tfi].armies[target_army];
            if army.banner_cell != target.cell || army.banner_region != target.region {
                army.banner_region = target.region;
                army.banner_world = target.world;
                army.banner_cell = target.cell;
                army.flow_dirty = true;
            }
        }
    }
}
