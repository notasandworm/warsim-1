use coffeebean::toolkit::prelude::*;

use crate::map::grid::{MapGrid, RegionId, RegionKind, accent_color};
use crate::sim::army::{ArmyOrder, NationState};
use crate::sim::ecs::UnitPools;
use crate::ui::banners::banner_pin_pos;
use crate::ui::debug_overlay::{dominant_combat_state_label, format_army_debug_tag};
use crate::ui::icons::{IconAtlas, IconId};
use crate::ui::selection::HudSelection;

const STANDARD_LABEL_ZOOM_FACTOR: f32 = 1.45;
const CULL_MARGIN: f32 = 120.0;

fn is_on_screen(pos: Vec2, screen_size: Vec2) -> bool {
    pos.x >= -CULL_MARGIN
        && pos.x <= screen_size.x + CULL_MARGIN
        && pos.y >= -CULL_MARGIN
        && pos.y <= screen_size.y + CULL_MARGIN
}

#[allow(clippy::too_many_arguments)]
fn draw_banner_count_badge(
    center_pos: Vec2,
    count_text: &str,
    cutoff: bool,
    border_color: Color,
    ui: &UiScale,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
) {
    let font_size = ui.font(12.0);
    let dims = fonts.measure_text(count_text, font_size);
    let icon_sz = ui.px(12.0);
    let icon_space = if cutoff && icons.is_some() {
        icon_sz + ui.px(4.0)
    } else {
        0.0
    };
    let pad_x = ui.px(6.0);
    let pad_y = ui.px(3.0);
    let pill_w = (dims.width + icon_space + pad_x * 2.0).round();
    let pill_h = (font_size + pad_y * 2.0).max(ui.px(16.0)).round();
    let pill_rect = Rect::new(
        (center_pos.x - pill_w * 0.5).round(),
        (center_pos.y - pill_h).round(),
        pill_w,
        pill_h,
    );

    draw_panel(
        pill_rect,
        &PanelStyle {
            bg_color: Color::from_rgba(15, 18, 24, 232),
            border_color,
            border_thickness: 1.25,
            shadow_offset: vec2(1.5, 1.5),
            shadow_color: Color::from_rgba(0, 0, 0, 160),
            decor: FrameDecor::Plain,
        },
    );

    let mut text_x = pill_rect.x + pad_x;
    if cutoff && let Some(atlas) = icons {
        atlas.draw(
            IconId::Cutoff,
            Rect::new(
                text_x,
                pill_rect.y + (pill_rect.h - icon_sz) * 0.5,
                icon_sz,
                icon_sz,
            ),
            WHITE,
        );
        text_x += icon_sz + ui.px(4.0);
    }

    draw_ui_text_in_rect(
        count_text,
        Rect::new(
            text_x,
            pill_rect.y,
            (pill_rect.x + pill_rect.w - pad_x - text_x).max(ui.px(10.0)),
            pill_rect.h,
        ),
        font_size,
        theme.text,
        TextAlign::Center,
        Some(fonts),
    );
}

/// Projects world-space region labels, living Capital crowns, Army Banner numbers/counts,
/// and optional `[F3]` debug tags into native screen coordinates so icons and text stay crisp.
#[allow(clippy::too_many_arguments)]
pub fn draw_world_labels(
    camera: &PanZoomCamera,
    screen_size: Vec2,
    ui: &UiScale,
    map: &MapGrid,
    nations: &[NationState],
    pools: &UnitPools,
    player_faction: usize,
    selection: HudSelection,
    hovered_region: Option<RegionId>,
    debug_overlay: bool,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
) {
    let show_standard_labels = camera.zoom >= camera.min_zoom * STANDARD_LABEL_ZOOM_FACTOR;

    // 1. Region labels (always show Capitals and Mines; show Standard R# on hover/select/zoom).
    for region in &map.regions {
        let is_hovered = hovered_region == Some(region.id);
        let is_selected = selection.province() == Some(region.id);
        let show = match region.kind {
            RegionKind::Capital | RegionKind::Mine => true,
            RegionKind::Standard => is_hovered || is_selected || show_standard_labels,
        };
        if !show {
            continue;
        }

        let world_anchor = region.center_world + vec2(0.0, 26.0);
        let screen_pos = camera.world_to_screen(world_anchor, screen_size) + vec2(0.0, ui.px(4.0));
        if !is_on_screen(screen_pos, screen_size) {
            continue;
        }

        let (label, font_size, text_color) = match region.kind {
            RegionKind::Capital => (
                format!("CAP {}", region.id),
                ui.font(11.5),
                Color::from_rgba(248, 232, 178, 255),
            ),
            RegionKind::Mine => {
                if region.owner.is_some() && !region.supplied {
                    (
                        format!("MINE {} CUT", region.id),
                        ui.font(11.0),
                        Color::from_rgba(255, 168, 108, 255),
                    )
                } else {
                    (
                        format!("MINE {}", region.id),
                        ui.font(11.0),
                        Color::from_rgba(246, 224, 150, 255),
                    )
                }
            }
            RegionKind::Standard => (
                format!("R{}", region.id),
                ui.font(11.0),
                if is_selected {
                    Color::from_rgba(255, 240, 175, 255)
                } else {
                    Color::from_rgba(240, 236, 224, 245)
                },
            ),
        };

        let dims = fonts.measure_text(&label, font_size);
        let pad_x = ui.px(4.0);
        let pad_y = ui.px(1.5);
        let bg_rect = Rect::new(
            screen_pos.x - dims.width * 0.5 - pad_x,
            screen_pos.y - pad_y,
            dims.width + pad_x * 2.0,
            font_size + pad_y * 2.0,
        );
        draw_rectangle(
            bg_rect.x,
            bg_rect.y,
            bg_rect.w,
            bg_rect.h,
            Color::from_rgba(14, 16, 20, 185),
        );
        if is_selected {
            draw_rectangle_lines(
                bg_rect.x,
                bg_rect.y,
                bg_rect.w,
                bg_rect.h,
                1.0,
                Color::from_rgba(255, 224, 110, 220),
            );
        }
        draw_ui_text_in_rect(
            &label,
            bg_rect,
            font_size,
            text_color,
            TextAlign::Center,
            Some(fonts),
        );
    }

    // 2. Crown icons above living nations' Capitals.
    if let Some(atlas) = icons {
        let crown_size = ui.px(24.0);
        for nation in nations {
            if !nation.alive {
                continue;
            }
            let Some(region) = map.regions.get(nation.capital_region as usize) else {
                continue;
            };
            if region.owner != Some(nation.faction) {
                continue;
            }
            let damaged = region.stronghold_hp < region.stronghold_max_hp - 0.5;
            let crown_world = region.center_world + vec2(0.0, if damaged { -48.0 } else { -34.0 });
            let crown_screen = camera.world_to_screen(crown_world, screen_size);
            if !is_on_screen(crown_screen, screen_size) {
                continue;
            }
            atlas.draw_centered(IconId::Crown, crown_screen, crown_size, WHITE);
        }
    }

    // 3. Army Banner cloth numbers, soldier count pills, and optional [F3] debug tags.
    let intercept_color = Color::from_rgba(255, 110, 70, 255);
    let cutoff_border = Color::from_rgba(255, 130, 60, 255);
    let debug_text_color = Color::from_rgba(245, 240, 210, 255);

    for nation in nations {
        if !nation.alive {
            continue;
        }
        let color = accent_color(Some(nation.faction));
        let is_player = nation.faction.index() == player_faction;

        for army in &nation.armies {
            if !is_player && army.current == 0 {
                continue;
            }

            let is_intercepting = is_player && matches!(army.order, ArmyOrder::Intercept { .. });
            let pin_world = banner_pin_pos(army);

            // Cloth center is just below sprite_center (pin_world + (0, -4)).
            let cloth_screen = camera.world_to_screen(pin_world + vec2(0.0, -2.5), screen_size);
            if is_on_screen(cloth_screen, screen_size) {
                let num_str = format!("{}", army.id + 1);
                let num_font = ui.font(12.0);
                // Crisp dark outline behind the cloth numeral so it stays readable on any faction color.
                for (ox, oy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                    fonts.draw_text_aligned(
                        &num_str,
                        cloth_screen.x + ox,
                        cloth_screen.y + oy,
                        num_font,
                        Color::from_rgba(16, 14, 14, 240),
                        TextAlign::CenterXY,
                    );
                }
                fonts.draw_text_aligned(
                    &num_str,
                    cloth_screen.x,
                    cloth_screen.y,
                    num_font,
                    Color::from_rgba(252, 248, 236, 255),
                    TextAlign::CenterXY,
                );
            }

            let badge_screen = camera.world_to_screen(pin_world + vec2(0.0, -22.0), screen_size)
                - vec2(0.0, ui.px(4.0));
            if !is_on_screen(badge_screen, screen_size) {
                continue;
            }

            let count_text = if !army.supplied && icons.is_none() {
                format!("{} CUT", army.current)
            } else {
                format!("{}", army.current)
            };
            let badge_border = if is_intercepting {
                intercept_color
            } else if !army.supplied {
                cutoff_border
            } else {
                color
            };
            draw_banner_count_badge(
                badge_screen,
                &count_text,
                !army.supplied,
                badge_border,
                ui,
                icons,
                fonts,
                theme,
            );

            if debug_overlay && !is_player {
                let state_label = dominant_combat_state_label(pools, nation.faction, army.id);
                let tag = format_army_debug_tag(army, state_label);
                let tag_screen = badge_screen - vec2(0.0, ui.px(24.0));
                draw_hover_nameplate(
                    &tag,
                    tag_screen,
                    0.0,
                    fonts,
                    ui.font(10.5),
                    debug_text_color,
                    color,
                );
            }
        }
    }
}
