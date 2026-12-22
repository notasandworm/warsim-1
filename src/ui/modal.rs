use coffeebean::toolkit::prelude::*;

use crate::map::grid::accent_color;
use crate::sim::rules::MatchOutcome;
use crate::ui::selection::HudCommand;

/// Draws the Victory / Defeat modal overlay scaled with `UiScale`.
pub fn draw_outcome_modal(
    ui: &UiScale,
    outcome: MatchOutcome,
    input: UiInput,
    fonts: &FontRegistry,
    theme: &UiTheme,
    commands: &mut Vec<HudCommand>,
) {
    draw_modal_scrim(vec2(ui.screen_width, ui.screen_height), 0.58);

    let modal_rect = ui.rect_at(UiAnchor::Center, Vec2::ZERO, 480.0, 232.0);
    draw_panel(modal_rect, &theme.panel);

    let (title, title_color, subtitle) = match outcome {
        MatchOutcome::Victory(winner) => (
            "VICTORY",
            accent_color(Some(winner)),
            format!("{} conquered the war room.", winner.name()),
        ),
        MatchOutcome::Defeat => (
            "DEFEAT",
            theme.danger,
            "Your nation has been eliminated.".to_string(),
        ),
        MatchOutcome::Ongoing => ("", theme.text, String::new()),
    };

    draw_ui_text_in_rect(
        title,
        Rect::new(
            modal_rect.x + ui.px(24.0),
            modal_rect.y + ui.px(28.0),
            modal_rect.w - ui.px(48.0),
            ui.px(48.0),
        ),
        ui.font(34.0),
        title_color,
        TextAlign::Center,
        Some(fonts),
    );
    draw_ui_text_in_rect(
        &subtitle,
        Rect::new(
            modal_rect.x + ui.px(24.0),
            modal_rect.y + ui.px(86.0),
            modal_rect.w - ui.px(48.0),
            ui.px(32.0),
        ),
        ui.font(16.0),
        theme.text,
        TextAlign::Center,
        Some(fonts),
    );

    let btn_w = ui.px(230.0);
    let btn_h = ui.px(46.0);
    let btn_rect = Rect::new(
        modal_rect.x + (modal_rect.w - btn_w) * 0.5,
        modal_rect.y + modal_rect.h - btn_h - ui.px(28.0),
        btn_w,
        btn_h,
    );
    if draw_button_with_hint(
        btn_rect,
        "New Map",
        "[F5]",
        ui.font(15.5),
        theme.text_muted,
        &theme.button_primary,
        Some(fonts),
        input,
        true,
    )
    .clicked
    {
        commands.push(HudCommand::NewMatch);
    }
}
