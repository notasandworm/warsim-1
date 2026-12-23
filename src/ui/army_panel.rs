use coffeebean::toolkit::prelude::*;

use crate::map::grid::{FactionId, MapGrid, accent_color};
use crate::sim::army::{
    ArmyOrder, ArmyStance, NationState, SPLIT_PRESETS, is_army_actively_reinforcing,
    reinforce_speed_mult,
};
use crate::sim::ecs::UnitPools;
use crate::ui::icons::{IconAtlas, IconId};
use crate::ui::selection::{HudCommand, compute_army_breakdown};

fn format_order_summary(order: ArmyOrder, banner_region: u16) -> String {
    match order {
        ArmyOrder::Region(rid) => {
            if rid == banner_region {
                format!("Holding R{}", rid)
            } else {
                format!("Marching to R{}", rid)
            }
        }
        ArmyOrder::Intercept {
            target_faction,
            target_army,
        } => format!(
            "Intercept {} Army {}",
            target_faction.name(),
            target_army + 1
        ),
    }
}

fn format_breakdown_text(
    map: &MapGrid,
    pools: &UnitPools,
    faction: FactionId,
    army_idx: usize,
) -> String {
    let b = compute_army_breakdown(map, pools, faction, army_idx);
    format!(
        "{} March  |  {} Fight  |  {} Sea",
        b.marching, b.fighting, b.embarked
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_badge(
    rect: Rect,
    text: &str,
    font_size: f32,
    text_color: Color,
    border_color: Color,
    icon: Option<IconId>,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
) {
    draw_panel(
        rect,
        &PanelStyle {
            bg_color: Color::from_rgba(16, 18, 24, 230),
            border_color,
            border_thickness: 1.25,
            shadow_offset: Vec2::ZERO,
            shadow_color: BLANK,
            decor: FrameDecor::Plain,
        },
    );
    let icon_pad = if let (Some(id), Some(atlas)) = (icon, icons) {
        let sz = (rect.h - 4.0).max(10.0);
        atlas.draw(id, Rect::new(rect.x + 5.0, rect.y + (rect.h - sz) * 0.5, sz, sz), WHITE);
        sz + 5.0
    } else {
        0.0
    };
    draw_ui_text_in_rect(
        text,
        Rect::new(
            rect.x + icon_pad,
            rect.y,
            (rect.w - icon_pad).max(10.0),
            rect.h,
        ),
        font_size,
        text_color,
        TextAlign::Center,
        Some(fonts),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_labeled_icon_button(
    rect: Rect,
    icon: IconId,
    label: &str,
    hint: Option<&str>,
    style: &ButtonStyle,
    enabled: bool,
    input: UiInput,
    ui: &UiScale,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
) -> ButtonResponse {
    if icons.is_none() {
        return if let Some(h) = hint {
            draw_button_with_hint(
                rect,
                label,
                h,
                ui.font(12.5),
                theme.text_muted,
                style,
                Some(fonts),
                input,
                enabled,
            )
        } else {
            draw_button(
                rect,
                label,
                ui.font(12.5),
                style,
                Some(fonts),
                input,
                enabled,
            )
        };
    }

    let resp = ButtonResponse::check(rect, input, enabled);
    let (fill, border, text_color) = if !enabled {
        (
            style.disabled_bg_color,
            style.disabled_border_color,
            style.disabled_text_color,
        )
    } else if resp.pressed {
        (
            style.pressed_color,
            style.pressed_border_color,
            style.text_color,
        )
    } else if resp.hovered {
        (
            style.hover_color,
            style.hover_border_color,
            style.text_color,
        )
    } else {
        (style.bg_color, style.border_color, style.text_color)
    };

    draw_panel(
        rect,
        &PanelStyle {
            bg_color: fill,
            border_color: border,
            border_thickness: style.border_thickness,
            shadow_offset: Vec2::ZERO,
            shadow_color: BLANK,
            decor: style.decor,
        },
    );

    let pad = ui.px(8.0);
    let sz = ui.px(16.0);
    if let Some(atlas) = icons {
        atlas.draw(
            icon,
            Rect::new(rect.x + pad, rect.y + (rect.h - sz) * 0.5, sz, sz),
            WHITE,
        );
    }
    let text_x = rect.x + pad + sz + ui.px(6.0);
    let hint_w = hint
        .map(|h| fonts.measure_text(h, ui.font(11.5)).width + ui.px(6.0))
        .unwrap_or(0.0);
    draw_ui_text_in_rect(
        label,
        Rect::new(
            text_x,
            rect.y,
            (rect.x + rect.w - pad - hint_w - text_x).max(ui.px(20.0)),
            rect.h,
        ),
        ui.font(12.5),
        text_color,
        TextAlign::Left,
        Some(fonts),
    );
    if let Some(h) = hint {
        draw_ui_text_in_rect(
            h,
            Rect::new(rect.x + rect.w - pad - hint_w, rect.y, hint_w, rect.h),
            ui.font(11.5),
            theme.text_muted,
            TextAlign::Right,
            Some(fonts),
        );
    }
    resp
}

/// Draws the bottom-center context panel for the active friendly Army, including Force Split presets
/// and Stance Toggle / Cancel Intercept actions.
#[allow(clippy::too_many_arguments)]
pub fn draw_friendly_army_panel(
    rect: Rect,
    ui: &UiScale,
    map: &MapGrid,
    pools: &UnitPools,
    player: &NationState,
    army_idx: usize,
    input: UiInput,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
    tooltip: &mut Tooltip,
    commands: &mut Vec<HudCommand>,
) {
    let Some(army) = player.armies.get(army_idx) else {
        return;
    };

    let pad = ui.px(12.0);
    let inner_x = rect.x + pad;
    let inner_w = (rect.w - pad * 2.0).max(ui.px(200.0));

    // Top row: Header + Supply/Reinforcement pill + Order.
    let header_y = rect.y + ui.px(10.0);
    let header_h = ui.px(26.0);
    let title = format!("Army {} ({})", army_idx + 1, army.current);
    let title_w = fonts.measure_text(&title, ui.font(16.0)).width + ui.px(12.0);
    draw_ui_text_in_rect(
        &title,
        Rect::new(inner_x, header_y, title_w, header_h),
        ui.font(16.0),
        accent_color(Some(player.faction)),
        TextAlign::Left,
        Some(fonts),
    );

    let actively_reinforcing = is_army_actively_reinforcing(player, army_idx);
    let tier_plus = match army.reinforce_tier {
        1 => "+",
        2 => "++",
        _ => "+++",
    };
    let (sup_label, sup_color, sup_icon) = if actively_reinforcing {
        let label = if army.reinforce_contested {
            "Reinforce +".to_string()
        } else {
            format!("Reinforce {}", tier_plus)
        };
        let color = if army.reinforce_contested {
            Color::from_rgba(232, 186, 86, 255)
        } else {
            Color::from_rgba(92, 224, 132, 255)
        };
        (label, color, None)
    } else if !army.banner_supplied || army.is_starving() {
        if army.is_starving() || (!army.banner_supplied && army.supply_reserve_sec <= 0.0) {
            (
                "STARVING".to_string(),
                Color::from_rgba(255, 92, 82, 255),
                Some(IconId::Cutoff),
            )
        } else {
            (
                format!("CUT OFF ({:.0}s)", army.supply_reserve_sec.ceil()),
                Color::from_rgba(255, 130, 72, 255),
                Some(IconId::Cutoff),
            )
        }
    } else if !army.supplied {
        (
            format!("CUT OFF ({:.0}s)", army.supply_reserve_sec.ceil()),
            Color::from_rgba(255, 130, 72, 255),
            Some(IconId::Cutoff),
        )
    } else if !army.can_reinforce() {
        (
            "Supplied (Hostile)".to_string(),
            Color::from_rgba(148, 210, 178, 255),
            None,
        )
    } else {
        (
            format!("Supplied {}", tier_plus),
            Color::from_rgba(92, 208, 132, 255),
            None,
        )
    };
    let sup_icon_extra = if sup_icon.is_some() && icons.is_some() {
        ui.px(18.0)
    } else {
        0.0
    };
    let sup_w = fonts.measure_text(&sup_label, ui.font(11.5)).width + ui.px(18.0) + sup_icon_extra;
    let sup_x = inner_x + title_w + ui.px(4.0);
    let sup_rect = Rect::new(sup_x, header_y + ui.px(2.0), sup_w, header_h - ui.px(4.0));
    draw_badge(
        sup_rect,
        &sup_label,
        ui.font(11.5),
        sup_color,
        sup_color,
        sup_icon,
        icons,
        fonts,
    );
    if sup_rect.contains(input.mouse_pos) {
        let straggler_note = if army.starving_soldiers > 0 && army.banner_supplied {
            format!(
                "\nNote: {} distant stragglers are starving out of supply.",
                army.starving_soldiers
            )
        } else {
            String::new()
        };
        let tip = if actively_reinforcing {
            let mult = reinforce_speed_mult(army.reinforce_tier, army.reinforce_contested);
            let reg = map.region(army.banner_region);
            let mut notes = Vec::new();
            if army.reinforce_contested {
                notes.push("Contested non-Capital (rate lowered)");
            } else {
                if reg.road_supplied {
                    notes.push("Connected Road");
                }
                if map.is_local_reinforce_hub(army.banner_region, player.faction) {
                    notes.push("Local Hub");
                }
                if notes.is_empty() {
                    notes.push("Base Supply");
                }
            }
            format!(
                "In-Field Reinforcement ({:.2}x speed): {}.\nTops up wounded Maniples here first, then spawns fresh squads.{}",
                mult,
                notes.join(" + "),
                straggler_note
            )
        } else if !army.banner_supplied || army.is_starving() {
            if army.is_starving() || (!army.banner_supplied && army.supply_reserve_sec <= 0.0) {
                "Starving: Supply reserve exhausted (-40% combat, -25% speed, -75% siege, taking HP attrition).\nReconnect to Capital/Port supply or pull Banner back to owned land.".to_string()
            } else {
                "Cut Off: Out of Capital/Port supply (-25% combat, -50% siege, no reinforcements).\nReconnect before supply reserve runs out to avoid starvation attrition.".to_string()
            }
        } else if !army.supplied {
            "Cut Off: Soldiers out of Capital/Port supply (-25% combat, -50% siege).\nPull units back into 1-hop supply before reserve runs out.".to_string()
        } else if !army.can_reinforce() {
            format!(
                "Supplied (Hostile Territory): 1-hop offensive supply keeps soldiers at 100% combat strength.\nCapture this province or step back to owned supplied land to reinforce.{}",
                straggler_note
            )
        } else {
            format!(
                "Supplied ({}): Reinforcements paused by Pop Cap, Gold, 0% Split, or Build Queue.{}",
                tier_plus, straggler_note
            )
        };
        tooltip.show(tip, input);
    }

    let order_text = format_order_summary(army.order, army.banner_region);
    let order_x = sup_x + sup_w + ui.px(12.0);
    let order_w = (inner_x + inner_w - order_x).max(ui.px(80.0));
    draw_ui_text_in_rect(
        &order_text,
        Rect::new(order_x, header_y, order_w, header_h),
        ui.font(13.0),
        theme.text,
        TextAlign::Left,
        Some(fonts),
    );

    // Sub-row: Live unit breakdown.
    let sub_y = header_y + header_h + ui.px(3.0);
    let sub_h = ui.px(20.0);
    let breakdown = format_breakdown_text(map, pools, player.faction, army_idx);
    let share_pct = if army_idx == 0 {
        player.split_a1_pct
    } else {
        100 - player.split_a1_pct
    };
    let sub_text = format!("Target {}%  |  {}", share_pct, breakdown);
    draw_ui_text_in_rect(
        &sub_text,
        Rect::new(inner_x, sub_y, inner_w, sub_h),
        ui.font(12.0),
        theme.text_muted,
        TextAlign::Left,
        Some(fonts),
    );

    // Bottom row: Force Split presets on left, Stance Toggle / Cancel Intercept on right.
    let controls_y = rect.y + rect.h - ui.px(44.0);
    let controls_h = ui.px(34.0);
    let is_intercepting = matches!(army.order, ArmyOrder::Intercept { .. });
    let stance_w = ui.px(124.0);
    let cancel_w = ui.px(108.0);
    let actions_w = if is_intercepting {
        stance_w + cancel_w + ui.px(8.0)
    } else {
        stance_w
    };
    let split_area_w = (inner_w - actions_w - ui.px(14.0)).max(ui.px(210.0));
    let split_label_w = ui.px(74.0);
    let split_label_rect = Rect::new(inner_x, controls_y, split_label_w, controls_h);
    draw_ui_text_in_rect(
        "Split [Q/E]",
        split_label_rect,
        ui.font(11.5),
        theme.text_muted,
        TextAlign::Left,
        Some(fonts),
    );

    let preset_gap = ui.px(5.0);
    let preset_total_w = (split_area_w - split_label_w).max(ui.px(150.0));
    let btn_w = (preset_total_w - preset_gap * (SPLIT_PRESETS.len() as f32 - 1.0))
        / SPLIT_PRESETS.len() as f32;
    let mut bx = inner_x + split_label_w;
    for &pct in &SPLIT_PRESETS {
        let btn_rect = Rect::new(bx, controls_y, btn_w, controls_h);
        let label = format!("{}/{}", pct, 100 - pct);
        let style = if player.split_a1_pct == pct {
            &theme.button_primary
        } else {
            &theme.button
        };
        let resp = draw_button(
            btn_rect,
            &label,
            ui.font(12.0),
            style,
            Some(fonts),
            input,
            player.alive,
        );
        if resp.clicked {
            commands.push(HudCommand::SetForceSplit(pct));
        }
        if resp.hovered {
            tooltip.show(
                TooltipContent::titled(
                    "Force Split [Q / E]",
                    theme.accent,
                    format!(
                        "Assign {}% of soldiers to Army 1 and {}% to Army 2.\nAuto-training and live units rebalance toward this split.",
                        pct, 100 - pct
                    ),
                ),
                input,
            );
        }
        bx += btn_w + preset_gap;
    }

    // Right actions.
    let mut ax = inner_x + inner_w - stance_w;
    let (stance_icon, stance_label, stance_style, stance_tip) = match army.stance {
        ArmyStance::Hold => (
            IconId::StanceHold,
            "Hold",
            &theme.button,
            "Hold Stance [H]: soldiers guard the Banner perimeter tightly and only engage nearby threats.",
        ),
        ArmyStance::Chase => (
            IconId::StanceChase,
            "Chase",
            &theme.button_primary,
            "Chase Stance [H]: soldiers aggressively pursue nearby enemy troops within a wide leash.",
        ),
    };
    let stance_rect = Rect::new(ax, controls_y, stance_w, controls_h);
    let stance_resp = draw_labeled_icon_button(
        stance_rect,
        stance_icon,
        stance_label,
        Some("[H]"),
        stance_style,
        player.alive,
        input,
        ui,
        icons,
        fonts,
        theme,
    );
    if stance_resp.clicked {
        commands.push(HudCommand::ToggleStance { army_idx });
    }
    if stance_rect.contains(input.mouse_pos) {
        tooltip.show(
            TooltipContent::titled(format!("Stance: {}", stance_label), theme.accent, stance_tip),
            input,
        );
    }

    if is_intercepting {
        ax -= cancel_w + ui.px(8.0);
        let cancel_rect = Rect::new(ax, controls_y, cancel_w, controls_h);
        let cancel_resp = draw_labeled_icon_button(
            cancel_rect,
            IconId::Target,
            "Cancel Int",
            None,
            &theme.button,
            player.alive,
            input,
            ui,
            icons,
            fonts,
            theme,
        );
        if cancel_resp.clicked {
            commands.push(HudCommand::CancelIntercept { army_idx });
        }
        if cancel_rect.contains(input.mouse_pos) {
            tooltip.show("Cancel Intercept and hold the Banner's current ground.", input);
        }
    }
}

/// Draws the bottom-left read-only inspector panel for a selected enemy Army.
/// Secret movement orders and Banner targets are hidden unless `debug_overlay` (`[F3]`) is enabled.
#[allow(clippy::too_many_arguments)]
pub fn draw_enemy_army_panel(
    rect: Rect,
    ui: &UiScale,
    map: &MapGrid,
    pools: &UnitPools,
    enemy: &NationState,
    army_idx: usize,
    debug_overlay: bool,
    input: UiInput,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
    tooltip: &mut Tooltip,
    commands: &mut Vec<HudCommand>,
) {
    let Some(army) = enemy.armies.get(army_idx) else {
        return;
    };

    let pad = ui.px(12.0);
    let inner_x = rect.x + pad;
    let inner_w = (rect.w - pad * 2.0).max(ui.px(180.0));
    let color = accent_color(Some(enemy.faction));

    // Top row: Faction Army header + Supply pill + Close button.
    let header_y = rect.y + ui.px(10.0);
    let header_h = ui.px(24.0);

    let close_sz = ui.px(22.0);
    let close_rect = Rect::new(
        inner_x + inner_w - close_sz,
        header_y + (header_h - close_sz) * 0.5,
        close_sz,
        close_sz,
    );
    let close_resp = draw_button(
        close_rect,
        "x",
        ui.font(12.0),
        &theme.button,
        Some(fonts),
        input,
        true,
    );
    if close_resp.clicked {
        commands.push(HudCommand::CloseInspector);
    }
    if close_resp.hovered {
        tooltip.show("Close enemy inspector [Esc]", input);
    }

    let title = format!(
        "{} Army {} ({})",
        enemy.faction.name(),
        army_idx + 1,
        army.current
    );
    let title_w = fonts.measure_text(&title, ui.font(15.5)).width + ui.px(10.0);
    draw_ui_text_in_rect(
        &title,
        Rect::new(inner_x, header_y, title_w, header_h),
        ui.font(15.5),
        color,
        TextAlign::Left,
        Some(fonts),
    );

    let (sup_label, sup_color, sup_icon) = if army.supplied {
        ("Supplied", Color::from_rgba(92, 208, 132, 255), None)
    } else if army.is_starving() {
        ("Starving", Color::from_rgba(255, 92, 82, 255), Some(IconId::Cutoff))
    } else {
        ("Cut Off", Color::from_rgba(255, 130, 72, 255), Some(IconId::Cutoff))
    };
    let sup_extra = if sup_icon.is_some() && icons.is_some() {
        ui.px(16.0)
    } else {
        0.0
    };
    let sup_w = fonts.measure_text(sup_label, ui.font(11.0)).width + ui.px(14.0) + sup_extra;
    let sup_rect = Rect::new(
        inner_x + title_w + ui.px(4.0),
        header_y + ui.px(2.0),
        sup_w,
        header_h - ui.px(4.0),
    );
    if sup_rect.x + sup_rect.w < close_rect.x - ui.px(4.0) {
        draw_badge(
            sup_rect,
            sup_label,
            ui.font(11.0),
            sup_color,
            sup_color,
            sup_icon,
            icons,
            fonts,
        );
    }

    // Middle row: Order & intel tag (orders hidden outside [F3] debug mode).
    let mid_y = header_y + header_h + ui.px(12.0);
    let (order_text, order_color) = if debug_overlay {
        (
            format!(
                "Order: {}   |   Banner R{}",
                format_order_summary(army.order, army.banner_region),
                army.banner_region
            ),
            theme.text,
        )
    } else {
        (
            "Orders hidden (enable [F3] debug to reveal)".to_string(),
            theme.text_muted,
        )
    };
    draw_ui_text_in_rect(
        &order_text,
        Rect::new(inner_x, mid_y, inner_w, ui.px(20.0)),
        ui.font(12.5),
        order_color,
        TextAlign::Left,
        Some(fonts),
    );

    // Bottom row: Combat state breakdown + Read-only tag.
    let bot_y = mid_y + ui.px(26.0);
    let tag_w = ui.px(110.0);
    let breakdown = format_breakdown_text(map, pools, enemy.faction, army_idx);
    draw_ui_text_in_rect(
        &breakdown,
        Rect::new(
            inner_x,
            bot_y,
            (inner_w - tag_w - ui.px(8.0)).max(ui.px(80.0)),
            ui.px(20.0),
        ),
        ui.font(12.0),
        theme.text_muted,
        TextAlign::Left,
        Some(fonts),
    );
    draw_ui_text_in_rect(
        "ENEMY INTEL",
        Rect::new(inner_x + inner_w - tag_w, bot_y, tag_w, ui.px(20.0)),
        ui.font(11.0),
        theme.text_muted,
        TextAlign::Right,
        Some(fonts),
    );
}
