use coffeebean::toolkit::prelude::*;

use crate::map::grid::{FactionId, MapGrid, accent_color};
use crate::sim::army::{ArmyOrder, ArmyStance, NationState, SPLIT_PRESETS};
use crate::sim::ecs::UnitPools;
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
        } => format!("Intercept {} A{}", target_faction.name(), target_army + 1),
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

fn draw_badge(
    rect: Rect,
    text: &str,
    font_size: f32,
    text_color: Color,
    border_color: Color,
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
    draw_ui_text_in_rect(
        text,
        rect,
        font_size,
        text_color,
        TextAlign::Center,
        Some(fonts),
    );
}

/// Draws the context panel for a selected friendly Army, including Force Split presets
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
    fonts: &FontRegistry,
    theme: &UiTheme,
    commands: &mut Vec<HudCommand>,
) {
    let Some(army) = player.armies.get(army_idx) else {
        return;
    };

    let pad = ui.px(12.0);
    let inner_x = rect.x + pad;
    let inner_w = (rect.w - pad * 2.0).max(ui.px(200.0));

    // Top row: Header + Supply pill + Order + Breakdown.
    let header_y = rect.y + ui.px(10.0);
    let header_h = ui.px(26.0);
    let title = format!("Army {} ({})", army_idx + 1, army.current);
    let title_w = fonts.measure_text(&title, ui.font(16.0)).width + ui.px(14.0);
    draw_ui_text_in_rect(
        &title,
        Rect::new(inner_x, header_y, title_w, header_h),
        ui.font(16.0),
        accent_color(Some(player.faction)),
        TextAlign::Left,
        Some(fonts),
    );

    let (sup_label, sup_color) = if army.supplied {
        ("Supplied", Color::from_rgba(92, 208, 132, 255))
    } else {
        ("CUT OFF (-25% DMG)", Color::from_rgba(255, 130, 72, 255))
    };
    let sup_w = fonts.measure_text(sup_label, ui.font(11.5)).width + ui.px(18.0);
    let sup_x = inner_x + title_w + ui.px(4.0);
    draw_badge(
        Rect::new(sup_x, header_y + ui.px(2.0), sup_w, header_h - ui.px(4.0)),
        sup_label,
        ui.font(11.5),
        sup_color,
        sup_color,
        fonts,
    );

    let order_text = format_order_summary(army.order, army.banner_region);
    let order_x = sup_x + sup_w + ui.px(12.0);
    let right_reserve_w = if player.reserve > 0 {
        ui.px(110.0)
    } else {
        0.0
    };
    let order_w = (inner_x + inner_w - right_reserve_w - order_x).max(ui.px(80.0));
    draw_ui_text_in_rect(
        &order_text,
        Rect::new(order_x, header_y, order_w, header_h),
        ui.font(13.5),
        theme.text,
        TextAlign::Left,
        Some(fonts),
    );

    if player.reserve > 0 {
        let res_text = format!("Reserve: {}", player.reserve);
        draw_ui_text_in_rect(
            &res_text,
            Rect::new(
                inner_x + inner_w - right_reserve_w,
                header_y,
                right_reserve_w,
                header_h,
            ),
            ui.font(12.5),
            theme.accent,
            TextAlign::Right,
            Some(fonts),
        );
    }

    // Sub-row: Live unit breakdown.
    let sub_y = header_y + header_h + ui.px(2.0);
    let sub_h = ui.px(20.0);
    let breakdown = format_breakdown_text(map, pools, player.faction, army_idx);
    let share_pct = if army_idx == 0 {
        player.split_a1_pct
    } else {
        100 - player.split_a1_pct
    };
    let sub_text = format!("Target {}%   |   {}", share_pct, breakdown);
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
    let actions_w = if is_intercepting {
        ui.px(284.0)
    } else {
        ui.px(164.0)
    };
    let split_area_w = (inner_w - actions_w - ui.px(16.0)).max(ui.px(240.0));
    let split_label_w = ui.px(96.0);
    draw_ui_text_in_rect(
        "Split [Q/E]",
        Rect::new(inner_x, controls_y, split_label_w, controls_h),
        ui.font(12.0),
        theme.text_muted,
        TextAlign::Left,
        Some(fonts),
    );

    let preset_gap = ui.px(6.0);
    let preset_total_w = (split_area_w - split_label_w).max(ui.px(160.0));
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
        if draw_button(
            btn_rect,
            &label,
            ui.font(13.0),
            style,
            Some(fonts),
            input,
            player.alive,
        )
        .clicked
        {
            commands.push(HudCommand::SetForceSplit(pct));
        }
        bx += btn_w + preset_gap;
    }

    // Right actions.
    let mut ax = inner_x + inner_w;
    let stance_w = ui.px(154.0);
    ax -= stance_w;
    let (stance_label, stance_style) = match army.stance {
        ArmyStance::Hold => ("Stance: Hold", &theme.button),
        ArmyStance::Chase => ("Stance: Chase", &theme.button_primary),
    };
    if draw_button_with_hint(
        Rect::new(ax, controls_y, stance_w, controls_h),
        stance_label,
        "[H]",
        ui.font(13.5),
        theme.text_muted,
        stance_style,
        Some(fonts),
        input,
        player.alive,
    )
    .clicked
    {
        commands.push(HudCommand::ToggleStance { army_idx });
    }

    if is_intercepting {
        let cancel_w = ui.px(120.0);
        ax -= cancel_w + ui.px(8.0);
        if draw_button(
            Rect::new(ax, controls_y, cancel_w, controls_h),
            "Cancel Int",
            ui.font(12.5),
            &theme.button,
            Some(fonts),
            input,
            player.alive,
        )
        .clicked
        {
            commands.push(HudCommand::CancelIntercept { army_idx });
        }
    }
}

/// Draws a read-only inspector panel for a selected enemy Army.
#[allow(clippy::too_many_arguments)]
pub fn draw_enemy_army_panel(
    rect: Rect,
    ui: &UiScale,
    map: &MapGrid,
    pools: &UnitPools,
    enemy: &NationState,
    army_idx: usize,
    fonts: &FontRegistry,
    theme: &UiTheme,
) {
    let Some(army) = enemy.armies.get(army_idx) else {
        return;
    };

    let pad = ui.px(14.0);
    let inner_x = rect.x + pad;
    let inner_w = (rect.w - pad * 2.0).max(ui.px(200.0));
    let color = accent_color(Some(enemy.faction));

    // Top row: Faction Army header + Supply pill + Read-only tag.
    let header_y = rect.y + ui.px(14.0);
    let header_h = ui.px(28.0);
    let title = format!(
        "{} Army {} ({})",
        enemy.faction.name(),
        army_idx + 1,
        army.current
    );
    let title_w = fonts.measure_text(&title, ui.font(17.0)).width + ui.px(16.0);
    draw_ui_text_in_rect(
        &title,
        Rect::new(inner_x, header_y, title_w, header_h),
        ui.font(17.0),
        color,
        TextAlign::Left,
        Some(fonts),
    );

    let (sup_label, sup_color) = if army.supplied {
        ("Supplied", Color::from_rgba(92, 208, 132, 255))
    } else {
        ("CUT OFF", Color::from_rgba(255, 130, 72, 255))
    };
    let sup_w = fonts.measure_text(sup_label, ui.font(11.5)).width + ui.px(18.0);
    draw_badge(
        Rect::new(
            inner_x + title_w + ui.px(4.0),
            header_y + ui.px(3.0),
            sup_w,
            header_h - ui.px(6.0),
        ),
        sup_label,
        ui.font(11.5),
        sup_color,
        sup_color,
        fonts,
    );

    draw_ui_text_in_rect(
        "ENEMY INTEL (READ-ONLY)",
        Rect::new(
            inner_x + inner_w - ui.px(200.0),
            header_y,
            ui.px(200.0),
            header_h,
        ),
        ui.font(11.5),
        theme.text_muted,
        TextAlign::Right,
        Some(fonts),
    );

    // Middle row: Order & location.
    let mid_y = header_y + header_h + ui.px(8.0);
    let order_text = format!(
        "Order: {}   |   Banner at R{}",
        format_order_summary(army.order, army.banner_region),
        army.banner_region
    );
    draw_ui_text_in_rect(
        &order_text,
        Rect::new(inner_x, mid_y, inner_w, ui.px(22.0)),
        ui.font(13.5),
        theme.text,
        TextAlign::Left,
        Some(fonts),
    );

    // Bottom row: Combat state breakdown.
    let bot_y = mid_y + ui.px(24.0);
    let breakdown = format_breakdown_text(map, pools, enemy.faction, army_idx);
    draw_ui_text_in_rect(
        &breakdown,
        Rect::new(inner_x, bot_y, inner_w, ui.px(22.0)),
        ui.font(12.5),
        theme.text_muted,
        TextAlign::Left,
        Some(fonts),
    );
}
