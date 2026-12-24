use coffeebean::toolkit::prelude::{Color, Vec2};

use crate::map::grid::{FactionId, MapGrid, RegionId, Terrain, TileOverlay};
use crate::sim::army::NationState;
use crate::sim::ecs::{CombatState, UnitPools};

/// Bottom-left read-only or build-target inspector slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorTarget {
    #[default]
    None,
    Province(RegionId),
    EnemyArmy {
        faction: FactionId,
        army_idx: usize,
    },
}

/// Dual-slot UI selection: an always-active friendly Army at bottom-center
/// paired with an independent bottom-left inspector target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HudSelection {
    pub active_army: usize,
    pub inspector: InspectorTarget,
}

impl HudSelection {
    #[inline]
    pub const fn new() -> Self {
        Self {
            active_army: 0,
            inspector: InspectorTarget::None,
        }
    }

    #[inline]
    pub const fn province(self) -> Option<RegionId> {
        match self.inspector {
            InspectorTarget::Province(rid) => Some(rid),
            _ => None,
        }
    }

    #[inline]
    pub const fn enemy_army(self) -> Option<(FactionId, usize)> {
        match self.inspector {
            InspectorTarget::EnemyArmy { faction, army_idx } => Some((faction, army_idx)),
            _ => None,
        }
    }

    #[inline]
    pub const fn is_friendly_selected(self, army_idx: usize) -> bool {
        self.active_army == army_idx
    }

    #[inline]
    pub fn clear_inspector(&mut self) {
        self.inspector = InspectorTarget::None;
    }

    #[inline]
    pub fn select_army(&mut self, army_idx: usize) {
        self.active_army = army_idx;
    }
}

/// Modal UI overlay state independent of match outcome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HudOverlay {
    #[default]
    None,
    ControlsHelp,
    PauseMenu,
}

/// Brief expanding ring pulse rendered on the map when a right-click order is issued.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrderPulse {
    pub world_pos: Vec2,
    pub elapsed: f32,
    pub duration: f32,
    pub color: Color,
}

/// Pure UI presentation & interaction state isolated from gameplay simulation state.
#[derive(Clone, Debug)]
pub struct HudUiState {
    pub selection: HudSelection,
    pub nations_collapsed: bool,
    pub overlay: HudOverlay,
    pub order_pulse: Option<OrderPulse>,
}

impl Default for HudUiState {
    fn default() -> Self {
        Self::new()
    }
}

impl HudUiState {
    pub const fn new() -> Self {
        Self {
            selection: HudSelection::new(),
            nations_collapsed: false,
            overlay: HudOverlay::None,
            order_pulse: None,
        }
    }

    /// Layered `Esc` behavior: closes ControlsHelp -> PauseMenu -> Inspector -> opens PauseMenu.
    pub fn handle_escape(&mut self) {
        match self.overlay {
            HudOverlay::ControlsHelp | HudOverlay::PauseMenu => {
                self.overlay = HudOverlay::None;
            }
            HudOverlay::None => {
                if self.selection.inspector != InspectorTarget::None {
                    self.selection.clear_inspector();
                } else {
                    self.overlay = HudOverlay::PauseMenu;
                }
            }
        }
    }

    /// Toggles the `[F1]` Controls overlay (closing the Pause menu if it was open).
    pub fn toggle_help(&mut self) {
        self.overlay = match self.overlay {
            HudOverlay::ControlsHelp => HudOverlay::None,
            HudOverlay::None | HudOverlay::PauseMenu => HudOverlay::ControlsHelp,
        };
    }

    /// Returns true when either manual `[Space]` pause or the `Esc` PauseMenu is active.
    #[inline]
    pub const fn is_sim_paused(&self, manual_paused: bool) -> bool {
        manual_paused || matches!(self.overlay, HudOverlay::PauseMenu)
    }

    /// Triggers a brief world-space order confirmation pulse at `world_pos`.
    pub fn trigger_order_pulse(&mut self, world_pos: Vec2, color: Color) {
        self.order_pulse = Some(OrderPulse {
            world_pos,
            elapsed: 0.0,
            duration: 0.38,
            color,
        });
    }

    /// Advances UI animations such as the order confirmation pulse.
    pub fn update(&mut self, dt: f32) {
        if let Some(pulse) = &mut self.order_pulse {
            pulse.elapsed += dt;
            if pulse.elapsed >= pulse.duration {
                self.order_pulse = None;
            }
        }
    }

    /// Auto-clears an inspected enemy Army if eliminated or wiped out and clamps `active_army`.
    pub fn validate_selection(&mut self, nations: &[NationState], player_faction: usize) {
        let max_idx = nations
            .get(player_faction)
            .map_or(0, |n| n.armies.len().saturating_sub(1));
        if self.selection.active_army > max_idx {
            self.selection.active_army = 0;
        }
        self.validate_inspector(nations);
    }

    /// Auto-clears an inspected enemy Army if eliminated or wiped out without altering `active_army`.
    pub fn validate_inspector(&mut self, nations: &[NationState]) {
        if let InspectorTarget::EnemyArmy { faction, army_idx } = self.selection.inspector {
            let valid = nations
                .get(faction.index())
                .is_some_and(|n| n.alive && n.armies.get(army_idx).is_some_and(|a| a.current > 0));
            if !valid {
                self.selection.clear_inspector();
            }
        }
    }
}

/// Declarative commands emitted by HUD widgets and applied by `PlayScene`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HudCommand {
    SelectArmy(usize),
    CloseInspector,
    SplitArmy {
        army_idx: usize,
    },
    MergeArmy {
        src_idx: usize,
        dst_idx: usize,
    },
    CancelMerge {
        army_idx: usize,
    },
    ToggleStance {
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
    BuildFort {
        region_id: RegionId,
    },
    CancelFrontBuildOrder,
    PanCameraTo(Vec2),
    ToggleNationsCollapsed,
    TogglePause,
    ToggleHelp,
    CloseOverlay,
    CycleArchetype,
    CycleMapSize,
    CycleNationCount,
    NewMatch,
    QuitGame,
}

/// Live soldier state counts for a single Army.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArmyUnitBreakdown {
    pub marching: usize,
    pub fighting: usize,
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
        if pools.army_links.get(id).is_none_or(|l| l.army_idx() != army_idx) {
            continue;
        }
        let soldiers = pools.alive_soldiers(id) as usize;
        if soldiers == 0 {
            continue;
        }
        let embarked = pools
            .positions
            .get(id)
            .and_then(|&pos| map.world_to_cell(pos))
            .is_some_and(|(cx, cy)| map.cell(cx, cy).terrain.is_water());
        if embarked {
            breakdown.embarked += soldiers;
            continue;
        }
        match pools.combat_states.get(id).copied() {
            Some(CombatState::Engaging(_)) | Some(CombatState::Fighting(_)) => {
                breakdown.fighting += soldiers;
            }
            Some(CombatState::Marching) | None => breakdown.marching += soldiers,
        }
    }
    breakdown
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArmyTerrainSummary {
    pub forest: usize,
    pub hills: usize,
    pub road: usize,
}

/// Tallies live soldiers of `(faction, army_idx)` currently standing in Forest, Hills, or Road cells.
pub fn compute_army_terrain_summary(
    map: &MapGrid,
    pools: &UnitPools,
    faction: FactionId,
    army_idx: usize,
) -> ArmyTerrainSummary {
    let mut summary = ArmyTerrainSummary::default();
    for (id, unit) in pools.units.iter() {
        if unit.faction != faction {
            continue;
        }
        if pools.army_links.get(id).is_none_or(|l| l.army_idx() != army_idx) {
            continue;
        }
        let soldiers = pools.alive_soldiers(id) as usize;
        if soldiers == 0 {
            continue;
        }
        let Some((cx, cy)) = pools.positions.get(id).and_then(|&p| map.world_to_cell(p)) else {
            continue;
        };
        let cell = map.cell(cx, cy);
        match cell.terrain {
            Terrain::Forest => summary.forest += soldiers,
            Terrain::Hills => summary.hills += soldiers,
            _ => {}
        }
        if cell.overlay == Some(TileOverlay::Road) {
            summary.road += soldiers;
        }
    }
    summary
}

/// Resolves the target region for Road (`[B]`), Port (`[P]`), or Fort (`[F]`) commands.
/// Priority: inspected Province, then hovered Province, then active friendly Army's region.
pub fn resolve_build_target_region(
    selection: HudSelection,
    hovered_region: Option<RegionId>,
    player: &NationState,
    predicate: impl Fn(RegionId) -> bool,
) -> Option<RegionId> {
    let army_region = player
        .armies
        .get(selection.active_army)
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
    use crate::sim::ecs::ArmyLink;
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

        let target = pools.spawn_unit(FactionId(1), land_pos, ArmyLink::army_card(0, 0));
        let u_march = pools.spawn_unit(FactionId(0), land_pos, ArmyLink::army_card(0, 0));
        let u_engage = pools.spawn_unit(FactionId(0), land_pos, ArmyLink::army_card(0, 0));
        let u_fight = pools.spawn_unit(FactionId(0), land_pos, ArmyLink::army_card(0, 0));
        let u_water = pools.spawn_unit(FactionId(0), water_pos, ArmyLink::army_card(0, 0));
        let _u_other_army = pools.spawn_unit(FactionId(0), land_pos, ArmyLink::army_card(1, 0));

        pools.combat_states.insert(u_march, CombatState::Marching);
        pools
            .combat_states
            .insert(u_engage, CombatState::Engaging(target));
        pools
            .combat_states
            .insert(u_fight, CombatState::Fighting(target));
        pools
            .combat_states
            .insert(u_water, CombatState::Fighting(target));

        let b = compute_army_breakdown(&map, &pools, FactionId(0), 0);
        assert_eq!(
            b,
            ArmyUnitBreakdown {
                marching: 1,
                fighting: 2,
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

        // Inspected province wins over hovered province and active army.
        assert_eq!(
            resolve_build_target_region(
                HudSelection {
                    active_army: 0,
                    inspector: InspectorTarget::Province(cap),
                },
                Some(other),
                &nations[0],
                |rid| rid == cap || rid == other
            ),
            Some(cap)
        );

        // Unbuildable inspected province falls through to hovered province.
        assert_eq!(
            resolve_build_target_region(
                HudSelection {
                    active_army: 0,
                    inspector: InspectorTarget::Province(cap),
                },
                Some(other),
                &nations[0],
                |rid| rid == other
            ),
            Some(other)
        );

        // Hovered province beats active friendly army's banner region.
        assert_eq!(
            resolve_build_target_region(
                HudSelection::new(),
                Some(other),
                &nations[0],
                |rid| rid == other || rid == third
            ),
            Some(other)
        );

        // Active friendly army's banner region is used when nothing is hovered or inspected.
        assert_eq!(
            resolve_build_target_region(HudSelection::new(), None, &nations[0], |rid| rid == third),
            Some(third)
        );
    }

    #[test]
    fn test_hud_escape_peels_layers_and_pause_invariant() {
        let mut state = HudUiState::new();
        state.selection.select_army(1);
        state.selection.inspector = InspectorTarget::Province(5);
        state.overlay = HudOverlay::ControlsHelp;

        assert!(!state.is_sim_paused(false));
        assert!(state.is_sim_paused(true));

        // 1. Esc closes ControlsHelp first, leaving inspector intact.
        state.handle_escape();
        assert_eq!(state.overlay, HudOverlay::None);
        assert_eq!(state.selection.inspector, InspectorTarget::Province(5));

        // 2. Next Esc closes bottom-left inspector, keeping active_army intact.
        state.handle_escape();
        assert_eq!(state.selection.inspector, InspectorTarget::None);
        assert_eq!(state.selection.active_army, 1);

        // 3. Next Esc opens PauseMenu, which pauses simulation even when manual_paused is false.
        state.handle_escape();
        assert_eq!(state.overlay, HudOverlay::PauseMenu);
        assert!(state.is_sim_paused(false));

        // 4. Esc from PauseMenu resumes.
        state.handle_escape();
        assert_eq!(state.overlay, HudOverlay::None);
        assert!(!state.is_sim_paused(false));
    }

    #[test]
    fn test_validate_inspector_clears_wiped_enemy_without_touching_active_army() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        nations[1].armies[0].current = 12;

        let mut state = HudUiState::new();
        state.selection.select_army(1);
        state.selection.inspector = InspectorTarget::EnemyArmy {
            faction: FactionId(1),
            army_idx: 0,
        };

        state.validate_inspector(&nations);
        assert_eq!(
            state.selection.enemy_army(),
            Some((FactionId(1), 0)),
            "alive enemy army with units stays inspected"
        );

        nations[1].armies[0].current = 0;
        state.validate_inspector(&nations);
        assert_eq!(state.selection.inspector, InspectorTarget::None);
        assert_eq!(
            state.selection.active_army, 1,
            "clearing inspector must preserve active friendly army"
        );
    }

    #[test]
    fn test_compute_army_terrain_summary_tallies_multi_terrain_maniples() {
        use crate::map::r#gen::generate_map;

        let mut map = generate_map(42);
        map.cell_mut(2, 2).terrain = Terrain::Forest;
        map.cell_mut(2, 2).overlay = Some(TileOverlay::Road);
        map.cell_mut(4, 2).terrain = Terrain::Hills;
        map.cell_mut(4, 2).overlay = None;
        map.cell_mut(6, 2).terrain = Terrain::Plains;
        map.cell_mut(6, 2).overlay = None;

        let mut pools = UnitPools::new();
        let u_forest_road =
            pools.spawn_unit(FactionId(0), map.cell_to_world_center(2, 2), ArmyLink::army_card(0, 0));
        let u_hills =
            pools.spawn_unit(FactionId(0), map.cell_to_world_center(4, 2), ArmyLink::army_card(0, 0));
        let _u_plains =
            pools.spawn_unit(FactionId(0), map.cell_to_world_center(6, 2), ArmyLink::army_card(0, 0));

        let summary = compute_army_terrain_summary(&map, &pools, FactionId(0), 0);
        assert_eq!(summary.forest, pools.alive_soldiers(u_forest_road) as usize);
        assert_eq!(summary.road, pools.alive_soldiers(u_forest_road) as usize);
        assert_eq!(summary.hills, pools.alive_soldiers(u_hills) as usize);
    }
}
