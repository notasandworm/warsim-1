use coffeebean::toolkit::prelude::*;

use crate::map::grid::{FactionId, MapGrid, RegionId, RegionKind, accent_color};
use crate::sim::army::{ArmyOrder, NationState};
use crate::sim::ecs::UnitPools;
use crate::ui::banners::banner_pin_pos;
use crate::ui::debug_overlay::{dominant_combat_state_label, format_army_debug_tag};
use crate::ui::selection::Selection;

const STANDARD_LABEL_ZOOM_FACTOR: f32 = 1.45;
const CULL_MARGIN: f32 = 120.0;

fn is_on_screen(pos: Vec2, screen_size: Vec2) -> bool {
    pos.x >= -CULL_MARGIN
        && pos.x <= screen_size.x + CULL_MARGIN
        && pos.y >= -CULL_MARGIN
        && pos.y <= screen_size.y + CULL_MARGIN
}

/// Projects world-space region labels, Army Banner badges, and optional `[F3]` debug tags
/// into native screen coordinates so MSDF text stays crisp at every zoom level and DPI.
#[allow(clippy::too_many_arguments)]
pub fn draw_world_labels(
    camera: &PanZoomCamera,
    screen_size: Vec2,
    ui: &UiScale,
    map: &MapGrid,
    nations: &[NationState],
    pools: &UnitPools,
    player_faction: usize,
    selection: Selection,
    hovered_region: Option<RegionId>,
    debug_overlay: bool,
    fonts: &FontRegistry,
    theme: &UiTheme,
) {
    let show_standard_labels = camera.zoom >= camera.min_zoom * STANDARD_LABEL_ZOOM_FACTOR;

    // 1. Region labels (always show Capitals and Mines; show Standard R# on hover/select/zoom).
    for region in &map.regions {
        let is_hovered = hovered_region == Some(region.id);
        let is_selected = selection == Selection::Province(region.id);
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

    // 2. Army Banner badges and optional [F3] debug tags.
    let intercept_color = Color::from_rgba(255, 110, 70, 255);
    let cutoff_border = Color::from_rgba(255, 130, 60, 255);
    let debug_text_color = Color::from_rgba(245, 240, 210, 255);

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
            if !is_player && army.current == 0 {
                continue;
            }

            let is_targeted = !is_player && player_intercepts.contains(&(nation.faction, army.id));
            let pin_world = banner_pin_pos(army);
            let badge_screen =
                camera.world_to_screen(pin_world + vec2(0.0, -16.0), screen_size)
                    - vec2(0.0, ui.px(4.0));
            if !is_on_screen(badge_screen, screen_size) {
                continue;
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
                badge_screen,
                0.0,
                fonts,
                ui.font(12.0),
                theme.text,
                badge_border,
            );

            if debug_overlay && !is_player {
                let state_label = dominant_combat_state_label(pools, nation.faction, army.id);
                let tag = format_army_debug_tag(army, state_label);
                let tag_screen = badge_screen - vec2(0.0, ui.px(22.0));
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
