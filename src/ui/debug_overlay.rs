//! Developer debug overlay (`[F3]`) drawn in world space.
//!
//! Displays:
//! - Unbuilt `RoadSegment` blueprints as dashed tracks.
//! - Enemy Army target arrows (live soldier centroid -> `banner_world`).
//! - Enemy Army Order and dominant unit `CombatState` tags above each Banner pin.

use coffeebean::toolkit::prelude::*;

use crate::map::grid::{FactionId, MapGrid, accent_color};
use crate::sim::army::{Army, ArmyOrder, NationState};
use crate::sim::ecs::{ArmyLink, CombatState, UnitPools};
use crate::ui::banners::banner_pin_pos;

const BLUEPRINT_LINE_COLOR: Color = Color {
    r: 0.92,
    g: 0.82,
    b: 0.55,
    a: 0.65,
};
const SEA_LANE_BLUEPRINT_COLOR: Color = Color {
    r: 0.45,
    g: 0.85,
    b: 0.92,
    a: 0.72,
};

#[derive(Clone, Copy, Default)]
struct ArmyDebugStats {
    pos_sum: Vec2,
    pos_count: u32,
    marching: usize,
    engaging: usize,
    fighting: usize,
    retreating: usize,
}

impl ArmyDebugStats {
    fn dominant_label(self) -> &'static str {
        let total = self.marching + self.engaging + self.fighting + self.retreating;
        if total == 0 {
            return "Idle";
        }
        let max = self
            .marching
            .max(self.engaging)
            .max(self.fighting)
            .max(self.retreating);
        if self.fighting == max {
            "Fight"
        } else if self.engaging == max {
            "Engage"
        } else if self.retreating == max {
            "Retreat"
        } else {
            "March"
        }
    }

    fn centroid(self) -> Option<Vec2> {
        if self.pos_count == 0 {
            None
        } else {
            Some(self.pos_sum / self.pos_count as f32)
        }
    }
}

/// Returns a short label for the most common `CombatState` among live soldiers
/// belonging to `(faction, army_idx)`, or `"Idle"` if the Army has no live units.
#[allow(dead_code)]
pub fn dominant_combat_state_label(
    pools: &UnitPools,
    faction: FactionId,
    army_idx: usize,
) -> &'static str {
    let mut stats = ArmyDebugStats::default();
    for (id, unit) in pools.units.iter() {
        if unit.faction != faction {
            continue;
        }
        if pools.army_links.get(id) != Some(&ArmyLink::Army(army_idx)) {
            continue;
        }
        match pools.combat_states.get(id).copied() {
            Some(CombatState::Marching) | None => stats.marching += 1,
            Some(CombatState::Engaging(_)) => stats.engaging += 1,
            Some(CombatState::Fighting(_)) => stats.fighting += 1,
            Some(CombatState::Retreating) => stats.retreating += 1,
        }
    }
    stats.dominant_label()
}

/// Formats an Army's `ArmyOrder` paired with its dominant `CombatState` label.
pub fn format_army_debug_tag(army: &Army, state_label: &str) -> String {
    match army.order {
        ArmyOrder::Region(rid) => format!("R{} | {}", rid, state_label),
        ArmyOrder::Intercept {
            target_faction,
            target_army,
        } => format!(
            "INT {} A{} | {}",
            target_faction.name(),
            target_army + 1,
            state_label
        ),
    }
}

/// Computes the mean world position of all live soldiers in `(faction, army_idx)`.
#[allow(dead_code)]
pub fn army_centroid(pools: &UnitPools, faction: FactionId, army_idx: usize) -> Option<Vec2> {
    let mut stats = ArmyDebugStats::default();
    for (id, unit) in pools.units.iter() {
        if unit.faction != faction {
            continue;
        }
        if pools.army_links.get(id) != Some(&ArmyLink::Army(army_idx)) {
            continue;
        }
        if let Some(&pos) = pools.positions.get(id) {
            stats.pos_sum += pos;
            stats.pos_count += 1;
        }
    }
    stats.centroid()
}

fn draw_arrow(from: Vec2, to: Vec2, color: Color) {
    let delta = to - from;
    let dist = delta.length();
    if dist <= 12.0 {
        return;
    }

    let dir = delta / dist;
    let back = -dir;
    let head_len = 12.0;
    let angle = 28.0_f32.to_radians();
    let cos_a = angle.cos();
    let sin_a = angle.sin();

    let wing1 = vec2(
        back.x * cos_a - back.y * sin_a,
        back.x * sin_a + back.y * cos_a,
    ) * head_len;
    let wing2 = vec2(
        back.x * cos_a + back.y * sin_a,
        -back.x * sin_a + back.y * cos_a,
    ) * head_len;

    draw_circle_lines(from.x, from.y, 7.0, 1.5, color);
    draw_line(from.x, from.y, to.x, to.y, 2.5, color);
    draw_line(to.x, to.y, to.x + wing1.x, to.y + wing1.y, 2.5, color);
    draw_line(to.x, to.y, to.x + wing2.x, to.y + wing2.y, 2.5, color);
}

/// Draws unbuilt road blueprints and enemy Army target arrows + Order/State tags in world space.
pub fn draw_debug_overlay(
    map: &MapGrid,
    nations: &[NationState],
    pools: &UnitPools,
    player_faction: usize,
    fonts: &FontRegistry,
    _theme: &UiTheme,
) {
    // 1. Unbuilt road blueprint cells as dashed world-space paths.
    for seg in &map.road_segments {
        for (i, pair) in seg.cells.windows(2).enumerate() {
            if !i.is_multiple_of(2) {
                continue;
            }
            let c0 = map.cell(pair[0].0, pair[0].1);
            let c1 = map.cell(pair[1].0, pair[1].1);
            let unbuilt0 = c0.road_blueprint && c0.overlay.is_none();
            let unbuilt1 = c1.road_blueprint && c1.overlay.is_none();
            if !unbuilt0 && !unbuilt1 {
                continue;
            }
            let a = map.cell_to_world_center(pair[0].0, pair[0].1);
            let b = map.cell_to_world_center(pair[1].0, pair[1].1);
            draw_line(a.x, a.y, b.x, b.y, 2.0, BLUEPRINT_LINE_COLOR);
        }
    }

    // 1b. Inactive Sea Lane blueprints as dashed cyan/teal tracks over water.
    for seg in &map.sea_lanes {
        if seg.active {
            continue;
        }
        for (i, pair) in seg.centerline.windows(2).enumerate() {
            if !i.is_multiple_of(2) {
                continue;
            }
            let a = map.cell_to_world_center(pair[0].0, pair[0].1);
            let b = map.cell_to_world_center(pair[1].0, pair[1].1);
            draw_line(a.x, a.y, b.x, b.y, 2.5, SEA_LANE_BLUEPRINT_COLOR);
        }
    }

    // 2. Aggregate enemy Army centroids and combat-state tallies in a single pass.
    let mut stats_by_nation: Vec<Vec<ArmyDebugStats>> = nations
        .iter()
        .map(|n| vec![ArmyDebugStats::default(); n.armies.len()])
        .collect();

    for (id, unit) in pools.units.iter() {
        let fi = unit.faction.index();
        if fi == player_faction || fi >= nations.len() || !nations[fi].alive {
            continue;
        }
        let Some(&ArmyLink::Army(a_idx)) = pools.army_links.get(id) else {
            continue;
        };
        let Some(entry) = stats_by_nation[fi].get_mut(a_idx) else {
            continue;
        };
        if let Some(&pos) = pools.positions.get(id) {
            entry.pos_sum += pos;
            entry.pos_count += 1;
        }
        match pools.combat_states.get(id).copied() {
            Some(CombatState::Marching) | None => entry.marching += 1,
            Some(CombatState::Engaging(_)) => entry.engaging += 1,
            Some(CombatState::Fighting(_)) => entry.fighting += 1,
            Some(CombatState::Retreating) => entry.retreating += 1,
        }
    }

    // 3. Enemy Army target arrows and Order | State tags.
    let tag_text_color = Color::from_rgba(245, 240, 210, 255);
    for (fi, nation) in nations.iter().enumerate() {
        if !nation.alive || fi == player_faction {
            continue;
        }
        let base_accent = accent_color(Some(nation.faction));
        let arrow_color = Color::new(base_accent.r, base_accent.g, base_accent.b, 0.78);

        for army in &nation.armies {
            if army.current == 0 {
                continue;
            }
            let stats = stats_by_nation[fi]
                .get(army.id)
                .copied()
                .unwrap_or_default();

            if let Some(from) = stats.centroid() {
                draw_arrow(from, army.banner_world, arrow_color);
            }

            let tag = format_army_debug_tag(army, stats.dominant_label());
            let pin_pos = banner_pin_pos(army);
            draw_hover_nameplate(
                &tag,
                vec2(pin_pos.x, pin_pos.y - 36.0),
                0.0,
                fonts,
                11.0,
                tag_text_color,
                base_accent,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::init_nations;

    #[test]
    fn test_dominant_combat_state_label_and_centroid() {
        let mut pools = UnitPools::new();
        assert_eq!(
            dominant_combat_state_label(&pools, FactionId(1), 0),
            "Idle"
        );
        assert_eq!(army_centroid(&pools, FactionId(1), 0), None);

        let u1 = pools.spawn_unit(FactionId(1), vec2(10.0, 20.0), ArmyLink::Army(0));
        let u2 = pools.spawn_unit(FactionId(1), vec2(30.0, 40.0), ArmyLink::Army(0));
        let u3 = pools.spawn_unit(FactionId(1), vec2(20.0, 30.0), ArmyLink::Army(0));
        let other = pools.spawn_unit(FactionId(2), vec2(200.0, 200.0), ArmyLink::Army(0));

        pools.combat_states.insert(u1, CombatState::Fighting(other));
        pools.combat_states.insert(u2, CombatState::Fighting(other));
        pools.combat_states.insert(u3, CombatState::Marching);

        assert_eq!(
            dominant_combat_state_label(&pools, FactionId(1), 0),
            "Fight"
        );
        let c = army_centroid(&pools, FactionId(1), 0).expect("centroid should exist");
        assert!((c.x - 20.0).abs() < 0.01 && (c.y - 30.0).abs() < 0.01);
    }

    #[test]
    fn test_format_army_debug_tag_region_and_intercept() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let army = &mut nations[1].armies[0];

        army.order = ArmyOrder::Region(17);
        assert_eq!(format_army_debug_tag(army, "March"), "R17 | March");

        army.order = ArmyOrder::Intercept {
            target_faction: FactionId(0),
            target_army: 1,
        };
        assert_eq!(
            format_army_debug_tag(army, "Fight"),
            "INT Azure A2 | Fight"
        );
    }
}
