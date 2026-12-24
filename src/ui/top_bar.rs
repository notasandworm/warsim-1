use coffeebean::toolkit::prelude::*;

use crate::balance::{
    BUILD_ACTIVE_TRAIN_SPEED_MULT, FORT_BUILD_COST, PORT_BUILD_COST, ROAD_BUILD_COST,
};
use crate::map::grid::{MapGrid, RegionKind};
use crate::sim::army::{BuildOrder, NationState};
use crate::sim::economy::POP_CAP_PER_REGION;
use crate::ui::icons::{IconAtlas, IconId};
use crate::ui::selection::HudCommand;

#[allow(clippy::too_many_arguments)]
fn draw_stat_with_icon(
    x: f32,
    y: f32,
    h: f32,
    icon: Option<IconId>,
    text: &str,
    text_color: Color,
    ui: &UiScale,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
) -> (Rect, f32) {
    let font_size = ui.font(14.5);
    let icon_size = ui.px(18.0);
    let icon_gap = if icon.is_some() && icons.is_some() {
        icon_size + ui.px(6.0)
    } else {
        0.0
    };
    let text_w = fonts.measure_text(text, font_size).width;
    let total_w = icon_gap + text_w + ui.px(8.0);
    let rect = Rect::new(x, y, total_w, h);

    if let (Some(id), Some(atlas)) = (icon, icons) {
        atlas.draw(
            id,
            Rect::new(x, y + (h - icon_size) * 0.5, icon_size, icon_size),
            WHITE,
        );
    }
    draw_ui_text_in_rect(
        text,
        Rect::new(x + icon_gap, y, text_w + ui.px(4.0), h),
        font_size,
        text_color,
        TextAlign::Left,
        Some(fonts),
    );
    (rect, total_w + ui.px(12.0))
}

/// Draws the top economy bar, build-queue pill, and pause/help controls.
/// Returns the bounding rect of the top bar for HUD input masking and right-panel anchoring.
#[allow(clippy::too_many_arguments)]
pub fn draw_top_bar(
    ui: &UiScale,
    seed: u64,
    map: &MapGrid,
    player: &NationState,
    sim_paused: bool,
    help_open: bool,
    debug_overlay: bool,
    input: UiInput,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
    tooltip: &mut Tooltip,
    commands: &mut Vec<HudCommand>,
) -> Rect {
    let margin_x = ui.px(12.0);
    let top_rect = Rect::new(
        margin_x,
        ui.px(10.0),
        (ui.screen_width - margin_x * 2.0).max(ui.px(320.0)),
        ui.px(46.0),
    );
    draw_panel(top_rect, &theme.panel);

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

    // Left: icon + scannable stat clusters.
    let mut x = top_rect.x + ui.px(14.0);
    let gold_text = format!("{:.0} ({:+.1}/s)", player.gold, player.last_income_per_sec);
    let (gold_rect, gold_adv) = draw_stat_with_icon(
        x,
        top_rect.y,
        top_rect.h,
        Some(IconId::Gold),
        &gold_text,
        theme.accent,
        ui,
        icons,
        fonts,
    );
    if gold_rect.contains(input.mouse_pos) {
        tooltip.show(
            TooltipContent::titled(
                "Gold & Income",
                theme.accent,
                format!(
                    "Current: {:.0}g ({:+.1}/s net | +{:.1}/s income, -{:.1}/s upkeep).\nAuto-trains soldiers and funds Roads ({:.0}g), Ports ({:.0}g), and Forts ({:.0}g).",
                    player.gold,
                    player.last_income_per_sec,
                    player.last_gross_income_per_sec,
                    player.last_upkeep_per_sec,
                    ROAD_BUILD_COST,
                    PORT_BUILD_COST,
                    FORT_BUILD_COST
                ),
            ),
            input,
        );
    }
    x += gold_adv;

    let cutoff_regions = map
        .regions
        .iter()
        .filter(|r| r.owner == Some(player.faction) && !r.supplied)
        .count();

    let over_cap = player.pop_used > player.pop_cap;
    let pop_color = if over_cap {
        Color::from_rgba(255, 152, 86, 255)
    } else {
        theme.text
    };
    let pop_text = format!("{}/{}", player.pop_used, player.pop_cap);
    let (pop_rect, pop_adv) = draw_stat_with_icon(
        x,
        top_rect.y,
        top_rect.h,
        Some(IconId::Soldier),
        &pop_text,
        pop_color,
        ui,
        icons,
        fonts,
    );
    if pop_rect.contains(input.mouse_pos) {
        let mut tip = format!(
            "{} / {} soldiers fielded.\nEach supplied province adds +{} Pop Cap.",
            player.pop_used, player.pop_cap, POP_CAP_PER_REGION
        );
        if cutoff_regions > 0 {
            tip.push_str(&format!(
                "\n{} cut-off province{} currently add{} +0 Pop Cap.",
                cutoff_regions,
                if cutoff_regions == 1 { "" } else { "s" },
                if cutoff_regions == 1 { "s" } else { "" },
            ));
        }
        if over_cap {
            tip.push_str("\nOver Pop Cap: reinforcements halted until below cap.");
        }
        tooltip.show(TooltipContent::titled("Population Cap", pop_color, tip), input);
    }
    x += pop_adv;

    let mine_text = format!("{}", active_mines);
    let (mine_rect, mine_adv) = draw_stat_with_icon(
        x,
        top_rect.y,
        top_rect.h,
        Some(IconId::Mine),
        &mine_text,
        theme.text,
        ui,
        icons,
        fonts,
    );
    let mut mine_hover_rect = mine_rect;
    let mut cutoff_adv = 0.0;
    if cutoff_mines > 0 {
        let cut_text = format!("{}", cutoff_mines);
        let cut_x = x + mine_adv - ui.px(6.0);
        let (cut_rect, adv) = draw_stat_with_icon(
            cut_x,
            top_rect.y,
            top_rect.h,
            Some(IconId::Cutoff),
            &cut_text,
            Color::from_rgba(255, 152, 86, 255),
            ui,
            icons,
            fonts,
        );
        mine_hover_rect = Rect::new(
            mine_rect.x,
            mine_rect.y,
            (cut_rect.x + cut_rect.w) - mine_rect.x,
            mine_rect.h,
        );
        cutoff_adv = adv - ui.px(6.0);
    }
    if mine_hover_rect.contains(input.mouse_pos) {
        tooltip.show(
            TooltipContent::titled(
                "Gold Mines",
                theme.accent,
                format!(
                    "{} supplied, {} cut off.\nSupplied mines ramp up income over time; cut-off mines yield 0g/s until reconnected.",
                    active_mines, cutoff_mines
                ),
            ),
            input,
        );
    }
    x += mine_adv + cutoff_adv;

    // Right controls: [Meta] [Pause/Play] [? Controls [F1]].
    let btn_h = ui.px(30.0);
    let btn_y = top_rect.y + (top_rect.h - btn_h) * 0.5;
    let right_edge = top_rect.x + top_rect.w - ui.px(12.0);

    let help_w = ui.px(74.0);
    let help_rect = Rect::new(right_edge - help_w, btn_y, help_w, btn_h);
    let help_style = if help_open {
        &theme.button_primary
    } else {
        &theme.button
    };
    let help_resp = draw_button_with_hint(
        help_rect,
        "?",
        "[F1]",
        ui.font(13.0),
        theme.text_muted,
        help_style,
        Some(fonts),
        input,
        true,
    );
    if help_resp.clicked {
        commands.push(HudCommand::ToggleHelp);
    }
    if help_resp.hovered {
        tooltip.show("Controls & Quick Reference [F1]", input);
    }

    let pause_w = ui.px(34.0);
    let pause_rect = Rect::new(help_rect.x - ui.px(8.0) - pause_w, btn_y, pause_w, btn_h);
    let pause_style = if sim_paused {
        &theme.button_primary
    } else {
        &theme.button
    };
    let pause_resp = draw_button(
        pause_rect,
        if icons.is_some() {
            ""
        } else if sim_paused {
            ">"
        } else {
            "||"
        },
        ui.font(12.5),
        pause_style,
        Some(fonts),
        input,
        true,
    );
    if let Some(atlas) = icons {
        let icon_id = if sim_paused {
            IconId::Play
        } else {
            IconId::Pause
        };
        let sz = ui.px(16.0);
        atlas.draw_centered(icon_id, pause_rect.center(), sz, WHITE);
    }
    if pause_resp.clicked {
        commands.push(HudCommand::TogglePause);
    }
    if pause_resp.hovered {
        tooltip.show(
            if sim_paused {
                "Resume simulation [Space]"
            } else {
                "Pause simulation [Space]"
            },
            input,
        );
    }

    let meta_text = format!(
        "{} / {} #{}",
        map.archetype.name(),
        map.map_size.name(),
        seed
    );
    let meta_w = fonts.measure_text(&meta_text, ui.font(12.0)).width + ui.px(12.0);
    let meta_x = pause_rect.x - ui.px(10.0) - meta_w;
    if meta_x > x + ui.px(16.0) {
        draw_ui_text_in_rect(
            &meta_text,
            Rect::new(meta_x, top_rect.y, meta_w, top_rect.h),
            ui.font(12.0),
            theme.text_muted,
            TextAlign::Right,
            Some(fonts),
        );
    }

    // Center-left pills inside remaining top-bar space (clickable queue cancel, paused, debug).
    let avail_right = if meta_x > x + ui.px(16.0) {
        meta_x - ui.px(8.0)
    } else {
        pause_rect.x - ui.px(8.0)
    };
    let mut px = x + ui.px(4.0);
    let pill_h = ui.px(28.0);
    let pill_y = top_rect.y + (top_rect.h - pill_h) * 0.5;

    let front_display = if let Some(active) = player.active_build {
        Some((active.order, Some(active.remaining_sec), player.build_queue.len()))
    } else {
        player
            .build_queue
            .front()
            .map(|&order| (order, None, player.build_queue.len().saturating_sub(1)))
    };

    if let Some((front, remaining_opt, queued_more)) = front_display {
        let (kind_str, icon_id) = match front {
            BuildOrder::Road(_) => ("Road", IconId::Road),
            BuildOrder::Port(_) => ("Port", IconId::Port),
            BuildOrder::Fort(_) => ("Fort", IconId::StanceHold),
        };
        let status_part = if let Some(rem) = remaining_opt {
            format!("BUILD: {} R{} ({:.1}s)", kind_str, front.region_id(), rem.max(0.0))
        } else {
            format!(
                "QUEUE: {} R{} ({:.0}/{:.0}g)",
                kind_str,
                front.region_id(),
                player.gold,
                front.cost()
            )
        };
        let label = if queued_more > 0 {
            format!("{} [+{}]  [x]", status_part, queued_more)
        } else {
            format!("{}  [x]", status_part)
        };
        let icon_pad = if icons.is_some() { ui.px(20.0) } else { 0.0 };
        let pill_w = fonts.measure_text(&label, ui.font(12.0)).width + ui.px(22.0) + icon_pad;
        if px + pill_w <= avail_right {
            let rect = Rect::new(px, pill_y, pill_w, pill_h);
            let resp = ButtonResponse::check(rect, input, player.alive);
            draw_panel(
                rect,
                &PanelStyle {
                    bg_color: if resp.hovered {
                        Color::from_rgba(44, 34, 22, 245)
                    } else {
                        Color::from_rgba(26, 22, 16, 235)
                    },
                    border_color: if resp.hovered {
                        Color::from_rgba(235, 192, 108, 255)
                    } else {
                        Color::from_rgba(186, 152, 92, 255)
                    },
                    border_thickness: 1.5,
                    shadow_offset: Vec2::ZERO,
                    shadow_color: BLANK,
                    decor: FrameDecor::Plain,
                },
            );
            if let Some(atlas) = icons {
                let sz = ui.px(15.0);
                atlas.draw(
                    icon_id,
                    Rect::new(rect.x + ui.px(7.0), rect.y + (rect.h - sz) * 0.5, sz, sz),
                    WHITE,
                );
            }
            draw_ui_text_in_rect(
                &label,
                Rect::new(
                    rect.x + ui.px(6.0) + icon_pad,
                    rect.y,
                    rect.w - ui.px(12.0) - icon_pad,
                    rect.h,
                ),
                ui.font(12.0),
                Color::from_rgba(238, 214, 158, 255),
                TextAlign::Center,
                Some(fonts),
            );
            if resp.clicked {
                commands.push(HudCommand::CancelFrontBuildOrder);
            }
            if resp.hovered {
                let tip = if remaining_opt.is_some() {
                    if BUILD_ACTIVE_TRAIN_SPEED_MULT <= 0.0 {
                        "Construction active: soldier auto-training pauses until built.\nClick to cancel and refund 100% Gold."
                    } else {
                        "Construction active: soldier auto-training runs at reduced speed until built.\nClick to cancel and refund 100% Gold."
                    }
                } else {
                    "Build Queue active: soldier auto-training pauses while saving Gold.\nClick to cancel the front build order."
                };
                tooltip.show(tip, input);
            }
            px += pill_w + ui.px(8.0);
        }
    }

    if sim_paused {
        let paused_w = ui.px(84.0);
        if px + paused_w <= avail_right {
            let rect = Rect::new(px, pill_y, paused_w, pill_h);
            draw_panel(
                rect,
                &PanelStyle {
                    bg_color: Color::from_rgba(32, 24, 12, 235),
                    border_color: Color::from_rgba(246, 192, 62, 255),
                    border_thickness: 1.5,
                    shadow_offset: Vec2::ZERO,
                    shadow_color: BLANK,
                    decor: FrameDecor::Plain,
                },
            );
            draw_ui_text_in_rect(
                "PAUSED",
                rect,
                ui.font(12.0),
                Color::from_rgba(246, 210, 100, 255),
                TextAlign::Center,
                Some(fonts),
            );
            px += paused_w + ui.px(8.0);
        }
    }

    if debug_overlay {
        let dbg_w = ui.px(94.0);
        if px + dbg_w <= avail_right {
            let rect = Rect::new(px, pill_y, dbg_w, pill_h);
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
                ui.font(11.5),
                Color::from_rgba(150, 230, 245, 255),
                TextAlign::Center,
                Some(fonts),
            );
        }
    }

    top_rect
}
