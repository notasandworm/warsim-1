use coffeebean::toolkit::prelude::*;

use crate::map::grid::{FactionId, MapGrid, accent_color};
use crate::sim::army::{Army, ArmyOrder, NationState};
use crate::sim::ecs::{ArmyLink, UnitPools};

/// World-space position of an Army's floating Banner pushpin.
pub fn banner_pin_pos(army: &Army) -> Vec2 {
    let offset_x = if army.id == 0 { -18.0 } else { 18.0 };
    army.banner_world + vec2(offset_x, -26.0)
}

/// Generous world-space hit rectangle covering both the flag head and nameplate badge.
pub fn banner_hit_rect(army: &Army) -> Rect {
    let pin = banner_pin_pos(army);
    Rect::new(pin.x - 28.0, pin.y - 36.0, 56.0, 50.0)
}

/// Returns `(faction, army_idx)` if `world_pos` hits a visible Army Banner pin.
pub fn hit_test_banner(
    nations: &[NationState],
    player_faction: usize,
    world_pos: Vec2,
) -> Option<(FactionId, usize)> {
    for nation in nations {
        if !nation.alive {
            continue;
        }
        let is_player = nation.faction.index() == player_faction;
        for army in &nation.armies {
            if !is_player && army.current == 0 {
                continue;
            }
            if banner_hit_rect(army).contains(world_pos) {
                return Some((nation.faction, army.id));
            }
        }
    }
    None
}

/// Returns `(faction, army_idx)` for the nearest live unit within `radius` of `world_pos`
/// that belongs to an active Army of an alive nation.
pub fn hit_test_unit_army(
    pools: &UnitPools,
    nations: &[NationState],
    world_pos: Vec2,
    radius: f32,
) -> Option<(FactionId, usize)> {
    let mut best: Option<(FactionId, usize)> = None;
    let mut best_dist_sq = radius * radius;

    for (id, unit) in pools.units.iter() {
        let fi = unit.faction.index();
        if fi >= nations.len() || !nations[fi].alive {
            continue;
        }
        let Some(&ArmyLink::Army(a_idx)) = pools.army_links.get(id) else {
            continue;
        };
        if a_idx >= nations[fi].armies.len() {
            continue;
        }
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let d_sq = pos.distance_squared(world_pos);
        if d_sq <= best_dist_sq {
            best_dist_sq = d_sq;
            best = Some((unit.faction, a_idx));
        }
    }

    best
}

/// Draws Soldiers as solid faction-colored squares, flashing briefly white when hit,
/// with a subtle 1px cream outline around units in the selected player Army.
pub fn draw_units(pools: &UnitPools, player_faction: usize, selected_army: usize) {
    let outline_color = Color::from_rgba(255, 250, 220, 190);
    let flash_color = Color::from_rgba(255, 252, 235, 255);
    for (id, unit) in pools.units.iter() {
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let flashing = pools.hit_flashes.get(id).copied().unwrap_or(0.0) > 0.0;
        let color = if flashing {
            flash_color
        } else {
            accent_color(Some(unit.faction))
        };
        draw_rectangle(pos.x - 2.5, pos.y - 2.5, 5.0, 5.0, color);

        if unit.faction.index() == player_faction
            && pools.army_links.get(id) == Some(&ArmyLink::Army(selected_army))
        {
            draw_rectangle_lines(pos.x - 3.0, pos.y - 3.0, 6.0, 6.0, 1.0, outline_color);
        }
    }
}

/// Draws compact HP bars above damaged Strongholds and Capitals.
pub fn draw_stronghold_bars(map: &MapGrid, theme: &UiTheme) {
    for region in &map.regions {
        if region.stronghold_hp >= region.stronghold_max_hp - 0.5 {
            continue;
        }
        let ratio = (region.stronghold_hp / region.stronghold_max_hp).clamp(0.0, 1.0);
        let bar_rect = Rect::new(
            region.center_world.x - 22.0,
            region.center_world.y - 34.0,
            44.0,
            6.0,
        );
        draw_progress_bar(bar_rect, ratio, None, &theme.progress_bar);
    }
}

/// Draws floating Army Banner pushpins (18x24) with live `A1: count` / `CUT` nameplate badges
/// and a target reticle on any enemy Banner being intercepted by the player.
pub fn draw_banners(
    nations: &[NationState],
    player_faction: usize,
    selected_army: usize,
    fonts: &FontRegistry,
    theme: &UiTheme,
) {
    let intercept_color = Color::from_rgba(255, 110, 70, 255);
    let cutoff_border = Color::from_rgba(255, 130, 60, 255);

    let player_intercepts: Vec<(FactionId, usize)> = nations
        .get(player_faction)
        .map(|p| {
            p.armies
                .iter()
                .filter_map(|a| match a.order {
                    ArmyOrder::Intercept {
                        target_faction,
                        target_army,
                    } => Some((target_faction, target_army)),
                    ArmyOrder::Region(_) => None,
                })
                .collect()
        })
        .unwrap_or_default();

    for nation in nations {
        if !nation.alive {
            continue;
        }
        let color = accent_color(Some(nation.faction));
        let is_player = nation.faction.index() == player_faction;

        for army in &nation.armies {
            // Hide empty enemy armies for cleaner map sightlines.
            if !is_player && army.current == 0 {
                continue;
            }

            let is_selected = is_player && army.id == selected_army;
            let is_targeted = !is_player && player_intercepts.contains(&(nation.faction, army.id));
            let pin_pos = banner_pin_pos(army);

            // Pushpin stem + flag head.
            draw_line(
                pin_pos.x,
                pin_pos.y + 12.0,
                pin_pos.x,
                pin_pos.y - 12.0,
                2.0,
                Color::from_rgba(24, 22, 20, 235),
            );
            draw_rectangle(pin_pos.x - 9.0, pin_pos.y - 12.0, 18.0, 12.0, color);
            if is_selected {
                draw_rectangle_lines(
                    pin_pos.x - 10.5,
                    pin_pos.y - 13.5,
                    21.0,
                    15.0,
                    2.0,
                    Color::from_rgba(255, 250, 210, 255),
                );
            }
            if is_targeted {
                draw_circle_lines(pin_pos.x, pin_pos.y - 6.0, 14.0, 2.0, intercept_color);
                draw_line(
                    pin_pos.x - 17.0,
                    pin_pos.y - 6.0,
                    pin_pos.x - 11.0,
                    pin_pos.y - 6.0,
                    2.0,
                    intercept_color,
                );
                draw_line(
                    pin_pos.x + 11.0,
                    pin_pos.y - 6.0,
                    pin_pos.x + 17.0,
                    pin_pos.y - 6.0,
                    2.0,
                    intercept_color,
                );
            }

            let badge = if army.supplied {
                format!("A{}: {}", army.id + 1, army.current)
            } else {
                format!("A{}: {} CUT", army.id + 1, army.current)
            };
            let badge_border = if is_targeted {
                intercept_color
            } else if !army.supplied {
                cutoff_border
            } else {
                color
            };
            draw_hover_nameplate(
                &badge,
                vec2(pin_pos.x, pin_pos.y - 16.0),
                0.0,
                fonts,
                12.0,
                theme.text,
                badge_border,
            );
        }
    }
}
