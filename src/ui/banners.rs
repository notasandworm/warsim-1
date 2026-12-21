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

/// Selects a friendly Army inside a world-space drag rectangle.
/// Prefers matching friendly Banner pins (highest unit count, tie-break lowest ID),
/// otherwise picks the friendly Army with the most Soldiers inside `world_rect`.
pub fn select_army_in_rect(
    pools: &UnitPools,
    nations: &[NationState],
    player_faction: usize,
    world_rect: Rect,
) -> Option<usize> {
    let nation = nations.get(player_faction)?;
    if !nation.alive {
        return None;
    }

    let banner_pick = nation
        .armies
        .iter()
        .filter(|army| {
            world_rect.overlaps(&banner_hit_rect(army))
                || world_rect.contains(banner_pin_pos(army))
        })
        .max_by(|a, b| a.current.cmp(&b.current).then_with(|| b.id.cmp(&a.id)))
        .map(|a| a.id);
    if banner_pick.is_some() {
        return banner_pick;
    }

    let mut counts = vec![0usize; nation.armies.len()];
    for (id, unit) in pools.units.iter() {
        if unit.faction.index() != player_faction {
            continue;
        }
        let Some(&ArmyLink::Army(a_idx)) = pools.army_links.get(id) else {
            continue;
        };
        if a_idx >= counts.len() {
            continue;
        }
        if let Some(&pos) = pools.positions.get(id)
            && world_rect.contains(pos)
        {
            counts[a_idx] += 1;
        }
    }

    counts
        .iter()
        .enumerate()
        .filter(|&(_, &c)| c > 0)
        .max_by(|(ia, ca), (ib, cb)| ca.cmp(cb).then_with(|| ib.cmp(ia)))
        .map(|(i, _)| i)
}

/// Draws Soldiers as solid faction-colored squares on land, or compact transport boats
/// when embarked on `ShallowWater`/`DeepWater`. Flashes briefly white when hit, shows a
/// subtle cyan outline during the post-landing disembark debuff, and adds a 1px cream
/// outline around units in the selected player Army.
pub fn draw_units(
    map: &MapGrid,
    pools: &UnitPools,
    player_faction: usize,
    selected_army: Option<usize>,
) {
    let outline_color = Color::from_rgba(255, 250, 220, 190);
    let flash_color = Color::from_rgba(255, 252, 235, 255);
    let hull_color = Color::from_rgba(44, 34, 24, 245);
    let wet_outline_color = Color::from_rgba(120, 215, 245, 220);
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
        let embarked = map
            .world_to_cell(pos)
            .is_some_and(|(cx, cy)| map.cell(cx, cy).terrain.is_water());
        let disembarking = !embarked && pools.disembark_debuff.get(id).is_some();
        let selected = unit.faction.index() == player_faction
            && selected_army
                .is_some_and(|sel| pools.army_links.get(id) == Some(&ArmyLink::Army(sel)));

        if embarked {
            // Compact transport boat: dark hull + faction sail pennant.
            draw_rectangle(pos.x - 4.0, pos.y - 1.0, 8.0, 3.0, hull_color);
            draw_triangle(
                vec2(pos.x, pos.y - 5.0),
                vec2(pos.x - 3.0, pos.y - 1.0),
                vec2(pos.x + 3.0, pos.y - 1.0),
                color,
            );
            if selected {
                draw_rectangle_lines(pos.x - 4.5, pos.y - 5.5, 9.0, 8.0, 1.0, outline_color);
            }
        } else {
            draw_rectangle(pos.x - 2.5, pos.y - 2.5, 5.0, 5.0, color);
            if disembarking {
                draw_rectangle_lines(pos.x - 3.5, pos.y - 3.5, 7.0, 7.0, 1.0, wet_outline_color);
            } else if selected {
                draw_rectangle_lines(pos.x - 3.0, pos.y - 3.0, 6.0, 6.0, 1.0, outline_color);
            }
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
    selected_army: Option<usize>,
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

            let is_selected = is_player && selected_army == Some(army.id);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::{init_nations, recount_rosters};

    #[test]
    fn test_select_army_in_rect_prefers_banner_then_majority_units() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        // Move Army 2's Banner away from Army 1's Banner so hit rects do not overlap,
        // and place Army 1 Soldiers inside Army 2's Banner box.
        let cap = nations[0].capital_region;
        let other = map
            .navigable_neighbors(cap)
            .next()
            .expect("capital has neighbor");
        crate::sim::army::move_banner(&mut nations[0], 1, other, &map);
        let pin2 = banner_pin_pos(&nations[0].armies[1]);
        pools.spawn_unit(FactionId(0), pin2, ArmyLink::Army(0));
        pools.spawn_unit(FactionId(0), pin2 + vec2(4.0, 0.0), ArmyLink::Army(0));
        recount_rosters(&mut nations, &pools);

        let banner_box = Rect::new(pin2.x - 10.0, pin2.y - 10.0, 20.0, 20.0);
        assert_eq!(
            select_army_in_rect(&pools, &nations, 0, banner_box),
            Some(1),
            "drag box overlapping a friendly Banner should prefer that Banner"
        );

        // Place Soldiers far from any Banner: 2 from Army 0, 3 from Army 1, plus 5 enemies.
        let field = vec2(2500.0, 1500.0);
        for i in 0..2 {
            pools.spawn_unit(FactionId(0), field + vec2(i as f32 * 4.0, 0.0), ArmyLink::Army(0));
        }
        for i in 0..3 {
            pools.spawn_unit(FactionId(0), field + vec2(i as f32 * 4.0, 8.0), ArmyLink::Army(1));
        }
        for i in 0..5 {
            pools.spawn_unit(FactionId(1), field + vec2(i as f32 * 4.0, 16.0), ArmyLink::Army(0));
        }
        recount_rosters(&mut nations, &pools);

        let unit_box = Rect::new(field.x - 10.0, field.y - 10.0, 40.0, 40.0);
        assert_eq!(
            select_army_in_rect(&pools, &nations, 0, unit_box),
            Some(1),
            "drag box over Soldiers only should select the friendly Army with the most Soldiers"
        );

        // Drag box over enemy Soldiers only or empty space returns None.
        let enemy_only_box = Rect::new(field.x - 4.0, field.y + 14.0, 30.0, 8.0);
        assert_eq!(select_army_in_rect(&pools, &nations, 0, enemy_only_box), None);
        let empty_box = Rect::new(10.0, 10.0, 30.0, 30.0);
        assert_eq!(select_army_in_rect(&pools, &nations, 0, empty_box), None);
    }
}
