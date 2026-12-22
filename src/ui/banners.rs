use coffeebean::toolkit::prelude::*;

use crate::map::grid::{FactionId, MapGrid, accent_color};
use crate::sim::army::{Army, ArmyOrder, NationState};
use crate::sim::ecs::{ArmyLink, UnitPools};
use crate::ui::debug_overlay::army_centroid;
use crate::ui::icons::IconAtlas;
use crate::ui::selection::{HudSelection, OrderPulse};

/// World-space position of an Army's floating Banner pushpin.
pub fn banner_pin_pos(army: &Army) -> Vec2 {
    let offset_x = if army.id == 0 { -18.0 } else { 18.0 };
    army.banner_world + vec2(offset_x, -26.0)
}

/// Generous world-space hit rectangle covering the Banner pole, cloth, and badge.
pub fn banner_hit_rect(army: &Army) -> Rect {
    let pin = banner_pin_pos(army);
    Rect::new(pin.x - 24.0, pin.y - 34.0, 48.0, 52.0)
}

/// Zoom-clamped screen-space Banner sprite size so slim Banners remain legible when zoomed out.
#[inline]
pub fn banner_screen_size(zoom: f32, ui: &UiScale) -> f32 {
    (40.0 * zoom).clamp(ui.px(28.0), ui.px(38.0))
}

/// Screen-space center for an Army's Banner icon, offset left/right of its anchor so two Armies
/// on a Capital stay separated from the centered Capital Crown at every zoom level.
pub fn banner_screen_center(
    camera: &PanZoomCamera,
    screen_size: Vec2,
    ui: &UiScale,
    army: &Army,
) -> Vec2 {
    let base = camera.world_to_screen(army.banner_world, screen_size);
    let offset_x = if army.id == 0 {
        -ui.px(24.0)
    } else {
        ui.px(24.0)
    };
    base + vec2(offset_x, -ui.px(14.0))
}

/// Tight screen-space hit rectangle covering the slim Banner pennant and the count pill above it.
pub fn banner_screen_hit_rect(
    camera: &PanZoomCamera,
    screen_size: Vec2,
    ui: &UiScale,
    army: &Army,
) -> Rect {
    let sz = banner_screen_size(camera.zoom, ui);
    let center = banner_screen_center(camera, screen_size, ui, army);
    let half_w = (sz * 0.38).max(ui.px(13.0));
    let half_h = (sz * 0.52).max(ui.px(16.0));
    Rect::new(
        center.x - half_w,
        center.y - half_h - ui.px(18.0),
        half_w * 2.0,
        half_h * 2.0 + ui.px(18.0),
    )
}

/// Returns `(faction, army_idx)` if `mouse_screen` hits a visible Army Banner in screen space.
/// Enemy banners are only hit-tested when `show_enemy_banners` (`[F3]` debug mode) is enabled.
pub fn hit_test_banner_screen(
    camera: &PanZoomCamera,
    screen_size: Vec2,
    ui: &UiScale,
    nations: &[NationState],
    player_faction: usize,
    show_enemy_banners: bool,
    mouse_screen: Vec2,
) -> Option<(FactionId, usize)> {
    for nation in nations {
        if !nation.alive {
            continue;
        }
        let is_player = nation.faction.index() == player_faction;
        if !is_player && !show_enemy_banners {
            continue;
        }
        for army in &nation.armies {
            if !is_player && army.current == 0 {
                continue;
            }
            if banner_screen_hit_rect(camera, screen_size, ui, army).contains(mouse_screen) {
                return Some((nation.faction, army.id));
            }
        }
    }
    None
}

/// Returns `(faction, army_idx)` if `world_pos` hits a visible Army Banner pin.
#[allow(dead_code)]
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
            world_rect.overlaps(&banner_hit_rect(army)) || world_rect.contains(banner_pin_pos(army))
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

fn draw_dashed_order_line(from: Vec2, to: Vec2, color: Color) {
    let delta = to - from;
    let dist = delta.length();
    if dist <= 24.0 {
        return;
    }
    let dir = delta / dist;
    let dash = 10.0;
    let gap = 8.0;
    let mut d = 8.0;
    while d < dist - 8.0 {
        let end = (d + dash).min(dist - 6.0);
        let a = from + dir * d;
        let b = from + dir * end;
        draw_line(a.x, a.y, b.x, b.y, 2.0, color);
        d += dash + gap;
    }
}

/// Draws layered faction Banner sprites, selected-army dashed order feedback line,
/// right-click confirmation pulse, and intercept target reticles in world space.
/// Nameplate badges and army numbers are rendered in native screen space by `world_labels::draw_world_labels`.
#[allow(clippy::too_many_arguments)]
pub fn draw_banners(
    nations: &[NationState],
    pools: &UnitPools,
    player_faction: usize,
    selection: HudSelection,
    order_pulse: Option<&OrderPulse>,
    show_enemy_banners: bool,
    icons: Option<&IconAtlas>,
) {
    let intercept_color = Color::from_rgba(255, 110, 70, 255);
    let selected_halo_ring = Color::from_rgba(255, 248, 200, 235);

    // 1. Subtle order line from the active friendly Army's live centroid to its Banner.
    if let Some(player) = nations.get(player_faction)
        && player.alive
        && let Some(active) = player.armies.get(selection.active_army)
        && let Some(centroid) = army_centroid(pools, player.faction, active.id)
    {
        let base_col = if matches!(active.order, ArmyOrder::Intercept { .. }) {
            intercept_color
        } else {
            accent_color(Some(player.faction))
        };
        let line_col = Color::new(base_col.r, base_col.g, base_col.b, 0.55);
        draw_dashed_order_line(centroid, active.banner_world, line_col);
    }

    // 2. Expanding right-click order pulse.
    if let Some(pulse) = order_pulse {
        let t = (pulse.elapsed / pulse.duration.max(0.01)).clamp(0.0, 1.0);
        let radius = 8.0 + 22.0 * t;
        let alpha = 0.85 * (1.0 - t);
        let col = Color::new(pulse.color.r, pulse.color.g, pulse.color.b, alpha);
        draw_circle_lines(pulse.world_pos.x, pulse.world_pos.y, radius, 2.5, col);
    }

    // 3. Procedural Banner pin fallback (screen-space sprites are drawn by world_labels when icons are present) & intercept reticles.
    for nation in nations {
        if !nation.alive {
            continue;
        }
        let color = accent_color(Some(nation.faction));
        let is_player = nation.faction.index() == player_faction;
        if !is_player && !show_enemy_banners {
            continue;
        }

        for army in &nation.armies {
            // Hide empty enemy armies for cleaner map sightlines.
            if !is_player && army.current == 0 {
                continue;
            }

            if icons.is_none() {
                let is_selected = if is_player {
                    selection.is_friendly_selected(army.id)
                } else {
                    selection.enemy_army() == Some((nation.faction, army.id))
                };
                let pin_pos = banner_pin_pos(army);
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
                        selected_halo_ring,
                    );
                }
            }

            if is_player && matches!(army.order, ArmyOrder::Intercept { .. }) {
                let target = army.banner_world;
                draw_circle_lines(target.x, target.y, 16.0, 2.0, intercept_color);
                draw_line(
                    target.x - 20.0,
                    target.y,
                    target.x - 12.0,
                    target.y,
                    2.0,
                    intercept_color,
                );
                draw_line(
                    target.x + 12.0,
                    target.y,
                    target.x + 20.0,
                    target.y,
                    2.0,
                    intercept_color,
                );
                draw_line(
                    target.x,
                    target.y - 20.0,
                    target.x,
                    target.y - 12.0,
                    2.0,
                    intercept_color,
                );
                draw_line(
                    target.x,
                    target.y + 12.0,
                    target.x,
                    target.y + 20.0,
                    2.0,
                    intercept_color,
                );
            }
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
            pools.spawn_unit(
                FactionId(0),
                field + vec2(i as f32 * 4.0, 0.0),
                ArmyLink::Army(0),
            );
        }
        for i in 0..3 {
            pools.spawn_unit(
                FactionId(0),
                field + vec2(i as f32 * 4.0, 8.0),
                ArmyLink::Army(1),
            );
        }
        for i in 0..5 {
            pools.spawn_unit(
                FactionId(1),
                field + vec2(i as f32 * 4.0, 16.0),
                ArmyLink::Army(0),
            );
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
        assert_eq!(
            select_army_in_rect(&pools, &nations, 0, enemy_only_box),
            None
        );
        let empty_box = Rect::new(10.0, 10.0, 30.0, 30.0);
        assert_eq!(select_army_in_rect(&pools, &nations, 0, empty_box), None);
    }

    #[test]
    fn test_banner_screen_hit_test_stays_clickable_and_separated_when_zoomed_out() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        nations[1].armies[0].current = 18;
        let screen_size = vec2(1600.0, 900.0);
        let ui = UiScale::from_dimensions(
            screen_size.x,
            screen_size.y,
            UiScale::DEFAULT_REF_HEIGHT,
            1.0,
        );
        let bounds = Rect::new(0.0, 0.0, map.world_width(), map.world_height());
        let cap_world = nations[0].armies[0].banner_world;
        let camera = PanZoomCamera::new(cap_world, 0.35, bounds).with_zoom_limits(0.2, 2.5);

        let c0 = banner_screen_center(&camera, screen_size, &ui, &nations[0].armies[0]);
        let c1 = banner_screen_center(&camera, screen_size, &ui, &nations[0].armies[1]);
        assert!(
            (c1.x - c0.x).abs() >= 36.0,
            "co-located banners should remain separated horizontally at zoom 0.35"
        );
        assert_eq!(
            hit_test_banner_screen(&camera, screen_size, &ui, &nations, 0, false, c0),
            Some((FactionId(0), 0))
        );
        assert_eq!(
            hit_test_banner_screen(&camera, screen_size, &ui, &nations, 0, false, c1),
            Some((FactionId(0), 1))
        );

        // Enemy banner hit-testing is disabled outside [F3] debug mode and enabled inside [F3].
        let enemy_c0 = banner_screen_center(&camera, screen_size, &ui, &nations[1].armies[0]);
        assert_eq!(
            hit_test_banner_screen(&camera, screen_size, &ui, &nations, 0, false, enemy_c0),
            None
        );
        assert_eq!(
            hit_test_banner_screen(&camera, screen_size, &ui, &nations, 0, true, enemy_c0),
            Some((FactionId(1), 0))
        );
    }
}
