use coffeebean::toolkit::prelude::*;

use crate::balance::{
    MANIPLE_COL_SPACING, MANIPLE_FRONT_COLS, MANIPLE_ROW_SPACING, MANIPLE_SOLDIER_SIZE,
    SOLDIER_MAX_HP, VISUAL_SOLDIERS_PER_POP,
};
use crate::map::grid::{FactionId, MapGrid, accent_color};
use crate::sim::army::{Army, ArmyOrder, NationState};
use crate::sim::ecs::{CombatState, UnitPools};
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
        let Some(link) = pools.army_links.get(id).copied() else {
            continue;
        };
        let a_idx = link.army_idx();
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
        let Some(link) = pools.army_links.get(id).copied() else {
            continue;
        };
        let a_idx = link.army_idx();
        if a_idx >= counts.len() {
            continue;
        }
        let soldiers = pools.alive_soldiers(id) as usize;
        if soldiers == 0 {
            continue;
        }
        if let Some(&pos) = pools.positions.get(id)
            && world_rect.contains(pos)
        {
            counts[a_idx] += soldiers;
        }
    }

    counts
        .iter()
        .enumerate()
        .filter(|&(_, &c)| c > 0)
        .max_by(|(ia, ca), (ib, cb)| ca.cmp(cb).then_with(|| ib.cmp(ia)))
        .map(|(i, _)| i)
}

/// Draws Roman Maniples as staggered, facing-aligned ranked formations on land,
/// or compact transport galleys when embarked on `ShallowWater`/`DeepWater`.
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
    let starving_outline_color = Color::from_rgba(255, 76, 68, 235);
    let time = get_time() as f32;
    let visual_per_pop = VISUAL_SOLDIERS_PER_POP.max(1) as f32;
    let dot_sz = MANIPLE_SOLDIER_SIZE;
    let dot_half = dot_sz * 0.5;

    for (id, unit) in pools.units.iter() {
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let Some(hp) = pools.health.get(id) else {
            continue;
        };
        if hp.hp <= 0.0 {
            continue;
        }

        let max_visual =
            ((hp.max_hp / SOLDIER_MAX_HP).round().max(1.0) * visual_per_pop).max(1.0) as u16;
        let visual_alive =
            ((hp.hp / SOLDIER_MAX_HP) * visual_per_pop)
                .ceil()
                .clamp(1.0, max_visual as f32) as u16;

        let flashing = pools.hit_flashes.get(id).copied().unwrap_or(0.0) > 0.0;
        let starving = pools.is_unit_starving(id);
        let base_color = accent_color(Some(unit.faction));
        let unit_color = if starving {
            Color::new(
                base_color.r * 0.65 + 0.35,
                base_color.g * 0.45,
                base_color.b * 0.45,
                base_color.a,
            )
        } else {
            base_color
        };
        let embarked = map
            .world_to_cell(pos)
            .is_some_and(|(cx, cy)| map.cell(cx, cy).terrain.is_water());
        let disembarking = !embarked && pools.disembark_debuff.get(id).is_some();
        let selected = unit.faction.index() == player_faction
            && selected_army
                .is_some_and(|sel| pools.army_links.get(id).is_some_and(|l| l.army_idx() == sel));

        if embarked {
            let color = if flashing { flash_color } else { unit_color };
            let scale = if visual_alive > 4 { 1.15 } else { 0.95 };
            let hull_w = 10.0 * scale;
            let hull_h = 3.5 * scale;
            let sail_h = 4.5 * scale;
            let sail_half = 3.2 * scale;
            draw_rectangle(
                pos.x - hull_w * 0.5,
                pos.y - hull_h * 0.3,
                hull_w,
                hull_h,
                hull_color,
            );
            draw_triangle(
                vec2(pos.x, pos.y - hull_h * 0.3 - sail_h),
                vec2(pos.x - sail_half, pos.y - hull_h * 0.3),
                vec2(pos.x + sail_half, pos.y - hull_h * 0.3),
                color,
            );
            if starving || selected {
                draw_rectangle_lines(
                    pos.x - hull_w * 0.5 - 1.0,
                    pos.y - hull_h * 0.3 - sail_h - 1.0,
                    hull_w + 2.0,
                    hull_h + sail_h + 2.0,
                    1.0,
                    if starving {
                        starving_outline_color
                    } else {
                        outline_color
                    },
                );
            }
            continue;
        }

        let raw_facing = pools.facings.get(id).copied().unwrap_or(Vec2::X);
        let forward = if raw_facing.length_squared() > 0.001 {
            raw_facing.normalize()
        } else {
            Vec2::X
        };
        let right = vec2(-forward.y, forward.x);

        let cols = MANIPLE_FRONT_COLS.min(max_visual).max(1);
        let active_rows = visual_alive.div_ceil(cols);

        if starving || disembarking || selected {
            let frame_color = if starving {
                starving_outline_color
            } else if disembarking {
                wet_outline_color
            } else {
                outline_color
            };
            let hw = ((cols - 1) as f32 * MANIPLE_COL_SPACING + dot_sz) * 0.5 + 1.5;
            let hd = ((active_rows - 1) as f32 * MANIPLE_ROW_SPACING + dot_sz) * 0.5 + 1.5;
            let c0 = pos + forward * hd - right * hw;
            let c1 = pos + forward * hd + right * hw;
            let c2 = pos - forward * hd + right * hw;
            let c3 = pos - forward * hd - right * hw;
            draw_line(c0.x, c0.y, c1.x, c1.y, 1.0, frame_color);
            draw_line(c1.x, c1.y, c2.x, c2.y, 1.0, frame_color);
            draw_line(c2.x, c2.y, c3.x, c3.y, 1.0, frame_color);
            draw_line(c3.x, c3.y, c0.x, c0.y, 1.0, frame_color);
        }

        let is_fighting = matches!(pools.combat_states.get(id), Some(CombatState::Fighting(_)));
        let vel_len_sq = pools.velocities.get(id).map_or(0.0, |v| v.length_squared());

        for s in 0..visual_alive {
            let row = s / cols;
            let col = s % cols;
            let row_cols = if row + 1 == active_rows {
                visual_alive - row * cols
            } else {
                cols
            };
            let mut col_off = (col as f32 - (row_cols - 1) as f32 * 0.5) * MANIPLE_COL_SPACING;
            let mut row_off =
                ((active_rows - 1) as f32 * 0.5 - row as f32) * MANIPLE_ROW_SPACING;
            let h = (id.index.wrapping_mul(31) ^ (s as u32).wrapping_mul(17)) as f32;
            if is_fighting {
                row_off += (time * 16.0 + h).sin() * 0.85;
                col_off += (time * 11.0 + h * 0.7).cos() * 0.45;
            } else if vel_len_sq > 9.0 {
                row_off += (time * 9.0 + h).sin() * 0.35;
            }

            let s_pos = pos + right * col_off + forward * row_off;
            let sub_flash = flashing && (row == 0 || ((s + id.index as u16) & 1 == 0));
            let s_color = if sub_flash { flash_color } else { unit_color };
            draw_rectangle(
                s_pos.x - dot_half,
                s_pos.y - dot_half,
                dot_sz,
                dot_sz,
                s_color,
            );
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
    let merge_color = Color::from_rgba(116, 212, 245, 255);
    let selected_halo_ring = Color::from_rgba(255, 248, 200, 235);

    // 1. Subtle order line from the active friendly Army's live centroid to its Banner
    // (or to the target friendly Banner when marching to Merge).
    if let Some(player) = nations.get(player_faction)
        && player.alive
        && let Some(active) = player.armies.get(selection.active_army)
        && let Some(centroid) = army_centroid(pools, player.faction, active.id)
    {
        let (base_col, dest) = match active.order {
            ArmyOrder::Intercept { .. } => (intercept_color, active.banner_world),
            ArmyOrder::Merge { target_army } => {
                let target_pos = player
                    .armies
                    .get(target_army)
                    .map_or(active.banner_world, |a| a.banner_world);
                (merge_color, target_pos)
            }
            ArmyOrder::Region(_) => (accent_color(Some(player.faction)), active.banner_world),
        };
        let line_col = Color::new(base_col.r, base_col.g, base_col.b, 0.65);
        draw_dashed_order_line(centroid, dest, line_col);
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
    use crate::sim::ecs::ArmyLink;
    use crate::sim::army::{init_nations, recount_rosters, split_army};

    #[test]
    fn test_select_army_in_rect_prefers_banner_then_majority_units() {
        let map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();

        // Split Army 0 into 2 Armies, then move Army 2's Banner away so hit rects do not overlap.
        let cap = nations[0].capital_region;
        let cap_pos = map.region(cap).center_world;
        pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        pools.spawn_maniple(FactionId(0), cap_pos + vec2(8.0, 0.0), ArmyLink::army_card(0, 0), 4);
        assert_eq!(split_army(&mut nations[0], 0, &map, &mut pools), Some(1));

        let other = map
            .navigable_neighbors(cap)
            .next()
            .expect("capital has neighbor");
        crate::sim::army::move_banner(&mut nations[0], 1, other, &map);
        let pin2 = banner_pin_pos(&nations[0].armies[1]);
        pools.spawn_unit(FactionId(0), pin2, ArmyLink::army_card(0, 0));
        pools.spawn_unit(FactionId(0), pin2 + vec2(4.0, 0.0), ArmyLink::army_card(0, 0));
        recount_rosters(&mut nations, &pools);

        let banner_box = Rect::new(pin2.x - 10.0, pin2.y - 10.0, 20.0, 20.0);
        assert_eq!(
            select_army_in_rect(&pools, &nations, 0, banner_box),
            Some(1),
            "drag box overlapping a friendly Banner should prefer that Banner"
        );

        // Place Soldiers far from any Banner: 2 from Army 0, 10 from Army 1, plus 5 enemies.
        let field = vec2(2500.0, 1500.0);
        for i in 0..2 {
            pools.spawn_unit(
                FactionId(0),
                field + vec2(i as f32 * 4.0, 0.0),
                ArmyLink::army_card(0, 0),
            );
        }
        for i in 0..6 {
            pools.spawn_unit(
                FactionId(0),
                field + vec2(i as f32 * 4.0, 8.0),
                ArmyLink::army_card(1, 0),
            );
        }
        for i in 0..5 {
            pools.spawn_unit(
                FactionId(1),
                field + vec2(i as f32 * 4.0, 16.0),
                ArmyLink::army_card(0, 0),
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
        let mut pools = UnitPools::new();
        let cap_pos = map.region(nations[0].capital_region).center_world;
        pools.spawn_maniple(FactionId(0), cap_pos, ArmyLink::army_card(0, 0), 4);
        pools.spawn_maniple(FactionId(0), cap_pos + vec2(8.0, 0.0), ArmyLink::army_card(0, 0), 4);
        assert_eq!(split_army(&mut nations[0], 0, &map, &mut pools), Some(1));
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
