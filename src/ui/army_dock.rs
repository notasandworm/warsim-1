use coffeebean::toolkit::prelude::*;

use crate::sim::army::{ArmyOrder, NationState};
use crate::ui::selection::{HudCommand, Selection};

/// Draws the persistent compact Army 1 / Army 2 dock on the left edge of the bottom command deck.
pub fn draw_army_dock(
    rect: Rect,
    ui: &UiScale,
    player: &NationState,
    selection: Selection,
    input: UiInput,
    fonts: &FontRegistry,
    theme: &UiTheme,
    commands: &mut Vec<HudCommand>,
) {
    let pad = ui.px(12.0);
    let gap = ui.px(8.0);
    let btn_w = (rect.w - pad * 2.0).max(ui.px(80.0));
    let count = player.armies.len().min(2);
    let btn_h = ((rect.h - pad * 2.0 - gap * (count.saturating_sub(1) as f32))
        / count.max(1) as f32)
        .max(ui.px(28.0));

    for a_idx in 0..count {
        let army = &player.armies[a_idx];
        let btn_rect = Rect::new(
            rect.x + pad,
            rect.y + pad + a_idx as f32 * (btn_h + gap),
            btn_w,
            btn_h,
        );
        let mut status = String::new();
        if !army.supplied {
            status.push_str(" CUT");
        }
        if matches!(army.order, ArmyOrder::Intercept { .. }) {
            status.push_str(" INT");
        }
        let label = format!(
            "A{} ({}) R{}{}",
            a_idx + 1,
            army.current,
            army.banner_region,
            status
        );
        let hint = format!("[{}]", a_idx + 1);
        let style = if selection == Selection::FriendlyArmy(a_idx) {
            &theme.button_primary
        } else {
            &theme.button
        };
        if draw_button_with_hint(
            btn_rect,
            &label,
            &hint,
            ui.font(13.5),
            theme.text_muted,
            style,
            Some(fonts),
            input,
            player.alive,
        )
        .clicked
        {
            commands.push(HudCommand::SelectArmy(a_idx));
        }
    }
}
