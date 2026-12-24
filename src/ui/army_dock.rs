use coffeebean::toolkit::prelude::*;

use crate::balance::MAX_ARMIES;
use crate::sim::army::{ArmyOrder, NationState, is_army_actively_reinforcing};
use crate::ui::icons::{IconAtlas, IconId};
use crate::ui::selection::{HudCommand, HudSelection};

/// Draws the persistent 2-line Army 1 / Army 2 dock on the left edge of the bottom-center deck.
#[allow(clippy::too_many_arguments)]
pub fn draw_army_dock(
    rect: Rect,
    ui: &UiScale,
    player: &NationState,
    selection: HudSelection,
    input: UiInput,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
    tooltip: &mut Tooltip,
    commands: &mut Vec<HudCommand>,
) {
    let pad = ui.px(10.0);
    let gap = ui.px(8.0);
    let btn_w = (rect.w - pad * 2.0).max(ui.px(100.0));
    let count = player.armies.len().clamp(1, MAX_ARMIES);
    let slot_h = ((rect.h - pad * 2.0 - gap) * 0.5).max(ui.px(38.0));
    let btn_h = if player.armies.len() <= 2 {
        slot_h
    } else {
        ((rect.h - pad * 2.0 - gap * (count.saturating_sub(1) as f32)) / count as f32).max(ui.px(38.0))
    };

    for (a_idx, army) in player.armies.iter().take(MAX_ARMIES).enumerate() {
        let btn_rect = Rect::new(
            rect.x + pad,
            rect.y + pad + a_idx as f32 * (btn_h + gap),
            btn_w,
            btn_h,
        );
        let selected = selection.is_friendly_selected(a_idx);
        let style = if selected {
            &theme.button_primary
        } else {
            &theme.button
        };
        let resp = ButtonResponse::check(btn_rect, input, player.alive);

        let (fill, border, text_color) = if !player.alive {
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
            btn_rect,
            &PanelStyle {
                bg_color: fill,
                border_color: border,
                border_thickness: if selected { 2.0 } else { style.border_thickness },
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: style.decor,
            },
        );

        let inner_x = btn_rect.x + ui.px(9.0);
        let inner_w = (btn_rect.w - ui.px(18.0)).max(ui.px(40.0));
        let top_y = btn_rect.y + ui.px(4.0);
        let line_h = ((btn_rect.h - ui.px(8.0)) * 0.5).max(ui.px(14.0));
        let bot_y = top_y + line_h;

        // Line 1: "[1] Army 1" on left, "[soldier] 42" on right.
        let title = format!("[{}] Army {}", a_idx + 1, a_idx + 1);
        let count_str = format!("{}", army.current);
        let count_w = fonts.measure_text(&count_str, ui.font(13.0)).width + ui.px(4.0);
        let soldier_sz = ui.px(16.0);
        let right_block_w = count_w + if icons.is_some() { soldier_sz + ui.px(4.0) } else { 0.0 };

        draw_ui_text_in_rect(
            &title,
            Rect::new(
                inner_x,
                top_y,
                (inner_w - right_block_w - ui.px(4.0)).max(ui.px(40.0)),
                line_h,
            ),
            ui.font(13.0),
            text_color,
            TextAlign::Left,
            Some(fonts),
        );
        if let Some(atlas) = icons {
            atlas.draw(
                IconId::Soldier,
                Rect::new(
                    inner_x + inner_w - right_block_w,
                    top_y + (line_h - soldier_sz) * 0.5,
                    soldier_sz,
                    soldier_sz,
                ),
                WHITE,
            );
        }
        draw_ui_text_in_rect(
            &count_str,
            Rect::new(inner_x + inner_w - count_w, top_y, count_w, line_h),
            ui.font(13.0),
            theme.accent,
            TextAlign::Right,
            Some(fonts),
        );

        // Line 2: plain status + optional Reinforce / Cut Off / Starving / Intercept icon.
        let actively_reinforcing = is_army_actively_reinforcing(player, a_idx);
        let tier_plus = match army.reinforce_tier {
            1 => "+",
            2 => "++",
            _ => "+++",
        };
        let (status_icon, status_text, status_color) = if !army.banner_supplied
            || (!actively_reinforcing && army.is_starving())
        {
            if army.is_starving() || (!army.banner_supplied && army.supply_reserve_sec <= 0.0) {
                (
                    Some(IconId::Cutoff),
                    format!("Starving (R{})", army.banner_region),
                    Color::from_rgba(255, 92, 82, 255),
                )
            } else {
                (
                    Some(IconId::Cutoff),
                    format!(
                        "Cut Off {:.0}s (R{})",
                        army.supply_reserve_sec.ceil(),
                        army.banner_region
                    ),
                    Color::from_rgba(255, 148, 84, 255),
                )
            }
        } else if !actively_reinforcing && !army.supplied {
            (
                Some(IconId::Cutoff),
                format!(
                    "Cut Off {:.0}s (R{})",
                    army.supply_reserve_sec.ceil(),
                    army.banner_region
                ),
                Color::from_rgba(255, 148, 84, 255),
            )
        } else if actively_reinforcing {
            let text = if army.reinforce_contested {
                format!("Reinforce + Contested (R{})", army.banner_region)
            } else {
                format!("Reinforce {} (R{})", tier_plus, army.banner_region)
            };
            (None, text, Color::from_rgba(92, 224, 132, 255))
        } else {
            match army.order {
                ArmyOrder::Region(rid) if rid == army.banner_region => (
                    None,
                    format!("Holding R{}", rid),
                    theme.text_muted,
                ),
                ArmyOrder::Region(rid) => (
                    None,
                    format!("Marching R{}", rid),
                    theme.text,
                ),
                ArmyOrder::Intercept { .. } => (
                    Some(IconId::Target),
                    "Intercepting".to_string(),
                    Color::from_rgba(255, 132, 102, 255),
                ),
                ArmyOrder::Merge { target_army } => (
                    None,
                    format!("Merging -> A{}", target_army + 1),
                    Color::from_rgba(116, 212, 245, 255),
                ),
            }
        };

        let mut sx = inner_x;
        if let (Some(icon_id), Some(atlas)) = (status_icon, icons) {
            let sz = ui.px(13.0);
            atlas.draw(
                icon_id,
                Rect::new(sx, bot_y + (line_h - sz) * 0.5, sz, sz),
                WHITE,
            );
            sx += sz + ui.px(4.0);
        }
        draw_ui_text_in_rect(
            &status_text,
            Rect::new(sx, bot_y, (inner_x + inner_w - sx).max(ui.px(30.0)), line_h),
            ui.font(11.5),
            status_color,
            TextAlign::Left,
            Some(fonts),
        );

        if resp.clicked {
            commands.push(HudCommand::SelectArmy(a_idx));
        }
        if btn_rect.contains(input.mouse_pos) {
            let straggler_note = if army.starving_soldiers > 0 && army.banner_supplied {
                format!("\n{} trapped stragglers starving out of supply.", army.starving_soldiers)
            } else {
                String::new()
            };
            tooltip.show(
                TooltipContent::titled(
                    format!("Army {} [{}]", a_idx + 1, a_idx + 1),
                    theme.accent,
                    format!(
                        "{} soldiers | {}{}\nRight-click map to move Banner or enemy troops to intercept.",
                        army.current, status_text, straggler_note
                    ),
                ),
                input,
            );
        }
    }
}
