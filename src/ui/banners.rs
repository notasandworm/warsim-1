use coffeebean::toolkit::prelude::*;

use crate::map::grid::{MapGrid, accent_color};
use crate::sim::army::NationState;
use crate::sim::combat::ArrowTracer;
use crate::sim::ecs::{UnitKind, UnitPools};

/// Draws units as high-saturation solid silhouettes and faction-tinted arrow tracers.
pub fn draw_units(pools: &UnitPools, tracers: &[ArrowTracer]) {
    for (id, unit) in pools.units.iter() {
        let Some(&pos) = pools.positions.get(id) else {
            continue;
        };
        let color = accent_color(Some(unit.faction));
        match unit.kind {
            UnitKind::Swordsman => {
                draw_rectangle(pos.x - 2.5, pos.y - 2.5, 5.0, 5.0, color);
            }
            UnitKind::Spearman => {
                draw_rectangle(pos.x - 4.0, pos.y - 2.0, 8.0, 4.0, color);
            }
            UnitKind::Archer => {
                let top = vec2(pos.x, pos.y - 3.0);
                let right = vec2(pos.x + 3.0, pos.y);
                let bottom = vec2(pos.x, pos.y + 3.0);
                let left = vec2(pos.x - 3.0, pos.y);
                draw_triangle(top, right, bottom, color);
                draw_triangle(top, bottom, left, color);
            }
        }
    }

    for tracer in tracers {
        let fc = accent_color(Some(tracer.faction));
        let color = Color::new(
            (fc.r + 1.0) * 0.5,
            (fc.g + 1.0) * 0.5,
            (fc.b + 0.85) * 0.5,
            0.9,
        );
        draw_line(
            tracer.start.x,
            tracer.start.y,
            tracer.end.x,
            tracer.end.y,
            1.2,
            color,
        );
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

/// Draws floating Army Banner pushpins (18x24) with live `A1: cur/want` nameplate badges.
pub fn draw_banners(
    nations: &[NationState],
    player_faction: usize,
    selected_army: usize,
    fonts: &FontRegistry,
    theme: &UiTheme,
) {
    for nation in nations {
        if !nation.alive {
            continue;
        }
        let color = accent_color(Some(nation.faction));
        for army in &nation.armies {
            // Hide empty enemy armies for cleaner map sightlines.
            if nation.faction.index() != player_faction
                && army.current.total() == 0
                && army.wanted.total() == 0
            {
                continue;
            }

            let is_selected =
                nation.faction.index() == player_faction && army.id == selected_army;
            let offset_x = if army.id == 0 { -18.0 } else { 18.0 };
            let pin_pos = army.banner_world + vec2(offset_x, -26.0);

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

            let badge = format!(
                "A{}: {}/{}",
                army.id + 1,
                army.current.total(),
                army.wanted.total()
            );
            draw_hover_nameplate(
                &badge,
                vec2(pin_pos.x, pin_pos.y - 16.0),
                0.0,
                fonts,
                12.0,
                theme.text,
                color,
            );
        }
    }
}
