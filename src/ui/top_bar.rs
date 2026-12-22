use coffeebean::toolkit::prelude::*;

use crate::map::grid::{MapGrid, RegionId, RegionKind, accent_color, format_tile_label};
use crate::sim::army::{BuildOrder, NationState};

/// Draws the cleaned-up top economy/scoreboard bar and status pills.
/// Returns the bounding rect of the top bar for HUD input masking.
#[allow(clippy::too_many_arguments)]
pub fn draw_top_bar(
    ui: &UiScale,
    seed: u64,
    map: &MapGrid,
    nations: &[NationState],
    player_faction: usize,
    hovered_region: Option<RegionId>,
    hovered_cell: Option<(usize, usize)>,
    paused: bool,
    debug_overlay: bool,
    fonts: &FontRegistry,
    theme: &UiTheme,
) -> Rect {
    let margin_x = ui.px(12.0);
    let top_rect = Rect::new(
        margin_x,
        ui.px(10.0),
        (ui.screen_width - margin_x * 2.0).max(ui.px(320.0)),
        ui.px(46.0),
    );
    draw_panel(top_rect, &theme.panel);

    let player = &nations[player_faction];
    let active_mines = map
        .regions
        .iter()
        .filter(|r| r.kind == RegionKind::Mine && r.owner == Some(player.faction) && r.supplied)
        .count();
    let cutoff_mines = map
        .regions
        .iter()
        .filter(|r| r.kind == RegionKind::Mine && r.owner == Some(player.faction) && !r.supplied)
        .count();

    // Left: scannable stat clusters.
    let mut x = top_rect.x + ui.px(16.0);
    let gold_text = format!(
        "Gold {:.0} (+{:.1}/s)",
        player.gold, player.last_income_per_sec
    );
    let gold_w = fonts.measure_text(&gold_text, ui.font(15.0)).width + ui.px(20.0);
    draw_ui_text_in_rect(
        &gold_text,
        Rect::new(x, top_rect.y, gold_w, top_rect.h),
        ui.font(15.0),
        theme.accent,
        TextAlign::Left,
        Some(fonts),
    );
    x += gold_w;

    let pop_text = format!("Pop {}/{}", player.pop_used, player.pop_cap);
    let pop_w = fonts.measure_text(&pop_text, ui.font(15.0)).width + ui.px(20.0);
    draw_ui_text_in_rect(
        &pop_text,
        Rect::new(x, top_rect.y, pop_w, top_rect.h),
        ui.font(15.0),
        theme.text,
        TextAlign::Left,
        Some(fonts),
    );
    x += pop_w;

    let (mine_text, mine_color) = if cutoff_mines > 0 {
        (
            format!("Mines {} ({} CUT)", active_mines, cutoff_mines),
            Color::from_rgba(255, 152, 86, 255),
        )
    } else {
        (format!("Mines {}", active_mines), theme.text)
    };
    let mine_w = fonts.measure_text(&mine_text, ui.font(15.0)).width + ui.px(20.0);
    draw_ui_text_in_rect(
        &mine_text,
        Rect::new(x, top_rect.y, mine_w, top_rect.h),
        ui.font(15.0),
        mine_color,
        TextAlign::Left,
        Some(fonts),
    );
    x += mine_w;

    // Muted seed + archetype tag if there is breathing room.
    let meta_text = format!("{} #{}", map.archetype.name(), seed);
    let badge_w = ui.px(110.0);
    let badge_gap = ui.px(8.0);
    let badges_total_w =
        nations.len() as f32 * badge_w + (nations.len().saturating_sub(1)) as f32 * badge_gap;
    let badges_start_x = (top_rect.x + top_rect.w * 0.52).max(x + ui.px(8.0));
    let meta_max_w = badges_start_x - x - ui.px(12.0);
    if meta_max_w > ui.px(90.0) {
        draw_ui_text_in_rect(
            &meta_text,
            Rect::new(x, top_rect.y, meta_max_w, top_rect.h),
            ui.font(12.5),
            theme.text_muted,
            TextAlign::Left,
            Some(fonts),
        );
    }

    // Center-right: 4-nation territory badges.
    let mut bx = badges_start_x;
    for nation in nations {
        let count = map
            .regions
            .iter()
            .filter(|r| r.owner == Some(nation.faction))
            .count();
        let color = accent_color(Some(nation.faction));
        let label = if nation.alive {
            format!("{} {}", nation.faction.name(), count)
        } else {
            format!("{} OUT", nation.faction.name())
        };
        let rect = Rect::new(bx, top_rect.y + ui.px(9.0), badge_w, top_rect.h - ui.px(18.0));
        draw_panel(
            rect,
            &PanelStyle {
                bg_color: Color::from_rgba(16, 18, 24, 235),
                border_color: if nation.alive {
                    color
                } else {
                    Color::from_rgba(80, 78, 74, 200)
                },
                border_thickness: 1.5,
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );
        let swatch = ui.px(10.0);
        draw_rectangle(
            rect.x + ui.px(7.0),
            rect.y + (rect.h - swatch) * 0.5,
            swatch,
            swatch,
            if nation.alive { color } else { GRAY },
        );
        draw_ui_text_in_rect(
            &label,
            Rect::new(
                rect.x + ui.px(22.0),
                rect.y,
                rect.w - ui.px(26.0),
                rect.h,
            ),
            ui.font(12.5),
            if nation.alive {
                theme.text
            } else {
                theme.text_muted
            },
            TextAlign::Left,
            Some(fonts),
        );
        bx += badge_w + badge_gap;
    }

    // Far-right: simplified cursor readout.
    let cursor_x = badges_start_x + badges_total_w + ui.px(12.0);
    let cursor_w = (top_rect.x + top_rect.w - ui.px(16.0)) - cursor_x;
    if cursor_w > ui.px(80.0) {
        let tile_label = hovered_cell.map(|(cx, cy)| {
            let c = map.cell(cx, cy);
            format_tile_label(c.terrain, c.overlay)
        });
        let hover_text = match (hovered_region, tile_label) {
            (Some(rid), Some(tile)) => format!("R{} · {}", rid, tile),
            (Some(rid), None) => format!("R{}", rid),
            (None, Some(tile)) => tile,
            (None, None) => String::new(),
        };
        if !hover_text.is_empty() {
            draw_ui_text_in_rect(
                &hover_text,
                Rect::new(cursor_x, top_rect.y, cursor_w, top_rect.h),
                ui.font(13.5),
                theme.text_muted,
                TextAlign::Right,
                Some(fonts),
            );
        }
    }

    // Status pills directly below the top bar.
    let mut pill_x = top_rect.x;
    let pill_y = top_rect.y + top_rect.h + ui.px(8.0);
    let pill_h = ui.px(26.0);

    if paused {
        let rect = Rect::new(pill_x, pill_y, ui.px(142.0), pill_h);
        draw_panel(
            rect,
            &PanelStyle {
                bg_color: Color::from_rgba(28, 22, 12, 235),
                border_color: Color::from_rgba(246, 192, 62, 255),
                border_thickness: 1.5,
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );
        draw_ui_text_in_rect(
            "PAUSED [Space]",
            rect,
            ui.font(12.5),
            Color::from_rgba(246, 210, 100, 255),
            TextAlign::Center,
            Some(fonts),
        );
        pill_x += rect.w + ui.px(8.0);
    }

    if debug_overlay {
        let rect = Rect::new(pill_x, pill_y, ui.px(110.0), pill_h);
        draw_panel(
            rect,
            &PanelStyle {
                bg_color: Color::from_rgba(14, 24, 28, 235),
                border_color: Color::from_rgba(110, 210, 230, 255),
                border_thickness: 1.5,
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );
        draw_ui_text_in_rect(
            "DEBUG [F3]",
            rect,
            ui.font(12.5),
            Color::from_rgba(150, 230, 245, 255),
            TextAlign::Center,
            Some(fonts),
        );
        pill_x += rect.w + ui.px(8.0);
    }

    if let Some(&front) = player.build_queue.front() {
        let kind_str = match front {
            BuildOrder::Road(_) => "Road",
            BuildOrder::Port(_) => "Port",
        };
        let label = if player.build_queue.len() > 1 {
            format!(
                "QUEUE: {} R{} ({:.0}/{:.0}g) [+{}]",
                kind_str,
                front.region_id(),
                player.gold,
                front.cost(),
                player.build_queue.len() - 1
            )
        } else {
            format!(
                "QUEUE: {} R{} ({:.0}/{:.0}g)",
                kind_str,
                front.region_id(),
                player.gold,
                front.cost()
            )
        };
        let pill_w = fonts.measure_text(&label, ui.font(12.5)).width + ui.px(24.0);
        let rect = Rect::new(pill_x, pill_y, pill_w, pill_h);
        draw_panel(
            rect,
            &PanelStyle {
                bg_color: Color::from_rgba(24, 20, 14, 235),
                border_color: Color::from_rgba(186, 152, 92, 255),
                border_thickness: 1.5,
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );
        draw_ui_text_in_rect(
            &label,
            rect,
            ui.font(12.5),
            Color::from_rgba(235, 210, 150, 255),
            TextAlign::Center,
            Some(fonts),
        );
    }

    top_rect
}
