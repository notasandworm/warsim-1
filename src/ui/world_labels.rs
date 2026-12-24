use coffeebean::toolkit::prelude::*;

use crate::map::grid::{MapGrid, RegionId, RegionKind, accent_color};
use crate::sim::army::{ArmyOrder, NationState, is_army_actively_reinforcing};
use crate::sim::ecs::UnitPools;
use crate::ui::banners::{banner_pin_pos, banner_screen_center, banner_screen_size};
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
) -> f32 {
    let font_size = ui.font(11.5);
    let dims = fonts.measure_text(count_text, font_size);
    let icon_sz = ui.px(11.5);
    let icon_space = if cutoff && icons.is_some() {
        icon_sz + ui.px(3.5)
    } else {
        0.0
    };
    let pad_x = ui.px(5.0);
    let pad_y = ui.px(2.5);
    let pill_w = (dims.width + icon_space + pad_x * 2.0).round();
    let pill_h = (font_size + pad_y * 2.0).max(ui.px(15.0)).round();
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
        text_x += icon_sz + ui.px(3.5);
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
    pill_h
}

fn draw_reinforce_badge(
    bottom_center: Vec2,
    tier: u8,
    contested: bool,
    ui: &UiScale,
    fonts: &FontRegistry,
) {
    let plus_text = match tier {
        1 => "+",
        2 => "++",
        _ => "+++",
    };
    let font_size = ui.font(11.5);
    let dims = fonts.measure_text(plus_text, font_size);
    let heart_sz = ui.px(9.5);
    let gap = ui.px(2.5);
    let total_w = (heart_sz + gap + dims.width).round();
    let total_h = (font_size + ui.px(2.0)).max(ui.px(13.0)).round();
    let badge_x = (bottom_center.x - total_w * 0.5).round();
    let badge_y = (bottom_center.y - total_h).round();

    let shadow_color = Color::from_rgba(10, 14, 12, 210);
    let heart_color = Color::from_rgba(88, 224, 124, 255);
    let plus_color = if contested {
        Color::from_rgba(240, 194, 88, 255)
    } else {
        Color::from_rgba(220, 255, 228, 255)
    };

    // Draw procedural borderless green heart with a 1px dark drop-shadow.
    let hx = badge_x + heart_sz * 0.5;
    let hy = badge_y + total_h * 0.5;
    let r = heart_sz * 0.44;
    let draw_heart = |ox: f32, oy: f32, col: Color| {
        draw_circle(hx + ox - r * 0.50, hy + oy - r * 0.25, r * 0.58, col);
        draw_circle(hx + ox + r * 0.50, hy + oy - r * 0.25, r * 0.58, col);
        draw_triangle(
            vec2(hx + ox - r * 1.04, hy + oy - r * 0.06),
            vec2(hx + ox + r * 1.04, hy + oy - r * 0.06),
            vec2(hx + ox, hy + oy + r * 1.04),
            col,
        );
    };
    draw_heart(1.0, 1.0, shadow_color);
    draw_heart(0.0, 0.0, heart_color);

    let text_x = badge_x + heart_sz + gap;
    let text_w = (dims.width + ui.px(4.0)).max(ui.px(8.0));
    draw_ui_text_in_rect(
        plus_text,
        Rect::new(text_x + 1.0, badge_y + 1.0, text_w, total_h),
        font_size,
        shadow_color,
        TextAlign::Left,
        Some(fonts),
    );
    draw_ui_text_in_rect(
        plus_text,
        Rect::new(text_x, badge_y, text_w, total_h),
        font_size,
        plus_color,
        TextAlign::Left,
        Some(fonts),
    );
}

/// Projects slim Army Banners (hiding enemy Banners unless `[F3]` debug overlay is active),
/// Region labels, and living Capital crowns into native screen coordinates.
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
    // 1. Slim Army Banners (friendly always visible; enemy only when [F3] debug_overlay is enabled).
    let intercept_color = Color::from_rgba(255, 110, 70, 255);
    let merge_color = Color::from_rgba(116, 212, 245, 255);
    let cutoff_border = Color::from_rgba(255, 130, 60, 255);
    let debug_text_color = Color::from_rgba(245, 240, 210, 255);
    let selected_fill = Color::from_rgba(255, 248, 200, 42);
    let selected_ring = Color::from_rgba(255, 248, 200, 235);
    let banner_sz = banner_screen_size(camera.zoom, ui);

    for nation in nations {
        if !nation.alive {
            continue;
        }
        let color = accent_color(Some(nation.faction));
        let is_player = nation.faction.index() == player_faction;
        if !is_player && !debug_overlay {
            continue;
        }

        for army in &nation.armies {
            if !is_player && army.current == 0 {
                continue;
            }

            let is_selected = if is_player {
                selection.is_friendly_selected(army.id)
            } else {
                selection.enemy_army() == Some((nation.faction, army.id))
            };
            let is_intercepting = is_player && matches!(army.order, ArmyOrder::Intercept { .. });
            let is_merging = is_player && matches!(army.order, ArmyOrder::Merge { .. });

            let (cloth_screen, badge_screen) = if let Some(atlas) = icons {
                let banner_center = banner_screen_center(camera, screen_size, ui, army);
                if !is_on_screen(banner_center, screen_size) {
                    continue;
                }
                if is_selected {
                    let hl_w = banner_sz * 0.56;
                    let hl_h = banner_sz * 0.94;
                    let hl_rect = Rect::new(
                        banner_center.x - hl_w * 0.5,
                        banner_center.y - hl_h * 0.5,
                        hl_w,
                        hl_h,
                    );
                    draw_rectangle(hl_rect.x, hl_rect.y, hl_rect.w, hl_rect.h, selected_fill);
                    draw_rectangle_lines(
                        hl_rect.x,
                        hl_rect.y,
                        hl_rect.w,
                        hl_rect.h,
                        2.0,
                        selected_ring,
                    );
                }
                atlas.draw_centered(IconId::BannerPole, banner_center, banner_sz, WHITE);
                atlas.draw_centered(IconId::BannerCloth, banner_center, banner_sz, color);

                (
                    banner_center + vec2(0.0, banner_sz * 0.04),
                    banner_center - vec2(0.0, banner_sz * 0.50 + ui.px(2.0)),
                )
            } else {
                let pin_world = banner_pin_pos(army);
                let cloth = camera.world_to_screen(pin_world + vec2(0.0, -2.5), screen_size);
                let badge = camera.world_to_screen(pin_world + vec2(0.0, -22.0), screen_size)
                    - vec2(0.0, ui.px(4.0));
                if !is_on_screen(badge, screen_size) {
                    continue;
                }
                (cloth, badge)
            };

            let num_str = format!("{}", army.id + 1);
            let num_font = ui.font(11.5);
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

            let show_reinforce = is_player && is_army_actively_reinforcing(nation, army.id);
            let show_cutoff = if army.current > 0 {
                army.is_starving() || (!show_reinforce && army.is_cut_off())
            } else {
                !army.banner_supplied
            };
            let count_text = if show_cutoff && icons.is_none() {
                format!("{} CUT", army.current)
            } else {
                format!("{}", army.current)
            };
            let badge_border = if is_intercepting {
                intercept_color
            } else if is_merging {
                merge_color
            } else if show_cutoff {
                cutoff_border
            } else {
                color
            };
            let pill_h = draw_banner_count_badge(
                badge_screen,
                &count_text,
                show_cutoff,
                badge_border,
                ui,
                icons,
                fonts,
                theme,
            );
            if show_reinforce {
                draw_reinforce_badge(
                    badge_screen - vec2(0.0, pill_h + ui.px(3.0)),
                    army.reinforce_tier,
                    army.reinforce_contested,
                    ui,
                    fonts,
                );
            }

            if debug_overlay && !is_player {
                let state_label = dominant_combat_state_label(pools, nation.faction, army.id);
                let tag = format_army_debug_tag(army, state_label, nation.ai_state);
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

    // 2. Region labels (always show Capitals and Mines; show Standard R# on hover/select/zoom).
    let show_standard_labels = camera.zoom >= camera.min_zoom * STANDARD_LABEL_ZOOM_FACTOR;
    let label_offset_y = (24.0 * camera.zoom).max(ui.px(14.0)) + ui.px(4.0);
    for region in &map.regions {
        let is_hovered = hovered_region == Some(region.id);
        let is_selected = selection.province() == Some(region.id);
        let show = match region.kind {
            RegionKind::Capital | RegionKind::Mine => true,
            RegionKind::Standard => region.fort || is_hovered || is_selected || show_standard_labels,
        };
        if !show {
            continue;
        }

        let screen_pos =
            camera.world_to_screen(region.center_world, screen_size) + vec2(0.0, label_offset_y);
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
                } else if region.fort {
                    (
                        format!("MINE {} [F]", region.id),
                        ui.font(11.0),
                        Color::from_rgba(246, 224, 150, 255),
                    )
                } else {
                    (
                        format!("MINE {}", region.id),
                        ui.font(11.0),
                        Color::from_rgba(246, 224, 150, 255),
                    )
                }
            }
            RegionKind::Standard => {
                if region.fort {
                    if region.owner.is_some() && !region.supplied {
                        (
                            format!("FORT {} CUT", region.id),
                            ui.font(11.0),
                            Color::from_rgba(255, 168, 108, 255),
                        )
                    } else {
                        (
                            format!("FORT {}", region.id),
                            ui.font(11.5),
                            Color::from_rgba(232, 218, 168, 255),
                        )
                    }
                } else {
                    (
                        format!("R{}", region.id),
                        ui.font(11.0),
                        if is_selected {
                            Color::from_rgba(255, 240, 175, 255)
                        } else {
                            Color::from_rgba(240, 236, 224, 245)
                        },
                    )
                }
            }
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

    // 3. Crown icons above living nations' Capitals.
    if let Some(atlas) = icons {
        let crown_size = ui.px(24.0);
        let cap_half_screen = (24.0 * camera.zoom).max(ui.px(10.0));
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
            let cap_screen = camera.world_to_screen(region.center_world, screen_size);
            let crown_screen =
                cap_screen - vec2(0.0, cap_half_screen + ui.px(if damaged { 22.0 } else { 13.0 }));
            if !is_on_screen(crown_screen, screen_size) {
                continue;
            }
            atlas.draw_centered(IconId::Crown, crown_screen, crown_size, WHITE);
        }
    }
}
