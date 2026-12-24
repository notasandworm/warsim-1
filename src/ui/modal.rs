use coffeebean::toolkit::prelude::*;

use crate::config::MatchSettings;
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

/// Draws the `[F1]` Controls & Quick Reference overlay.
pub fn draw_controls_modal(
    ui: &UiScale,
    input: UiInput,
    fonts: &FontRegistry,
    theme: &UiTheme,
    commands: &mut Vec<HudCommand>,
) {
    draw_modal_scrim(vec2(ui.screen_width, ui.screen_height), 0.55);

    let max_w = ((ui.screen_width - ui.px(32.0)) / ui.scale).max(400.0);
    let max_h = ((ui.screen_height - ui.px(32.0)) / ui.scale).max(360.0);
    let modal_rect = ui.rect_at(
        UiAnchor::Center,
        Vec2::ZERO,
        740.0_f32.min(max_w),
        486.0_f32.min(max_h),
    );
    draw_panel(modal_rect, &theme.panel);

    let pad = ui.px(24.0);
    draw_ui_text_in_rect(
        "CONTROLS & WAR ROOM GUIDE",
        Rect::new(
            modal_rect.x + pad,
            modal_rect.y + ui.px(18.0),
            modal_rect.w - pad * 2.0,
            ui.px(34.0),
        ),
        ui.font(21.0),
        theme.accent,
        TextAlign::Left,
        Some(fonts),
    );

    let col_gap = ui.px(22.0);
    let col_w = (modal_rect.w - pad * 2.0 - col_gap) * 0.5;
    let left_x = modal_rect.x + pad;
    let right_x = left_x + col_w + col_gap;
    let start_y = modal_rect.y + ui.px(64.0);
    let row_h = ui.px(22.0);

    let left_rows: &[(&str, &str, bool)] = &[
        ("SELECTION & ORDERS", "", true),
        ("LMB Army / Drag-Box", "Switch active Army (bottom-center)", false),
        ("1 / 2", "Select Army 1 or Army 2", false),
        ("LMB Province / Enemy", "Inspect at bottom-left", false),
        ("LMB Water / Esc", "Close inspector panel", false),
        ("RMB Map / Stronghold", "Move active Army Banner", false),
        ("RMB Enemy Soldiers", "Intercept live enemy cluster", false),
        ("", "", false),
        ("ARMIES & SUPPLY", "", true),
        ("Split / Merge", "Divide Army 50/50 or combine Armies", false),
        ("RMB Friendly Banner", "March & Merge Armies", false),
        ("H", "Toggle Hold vs Chase stance", false),
        ("Supply Cut Off", "-25% damage & 0g/s mine income", false),
    ];

    let right_rows: &[(&str, &str, bool)] = &[
        ("ECONOMY & BUILDING", "", true),
        ("B", "Pave/Queue Road (40g, +speed)", false),
        ("P", "Build/Queue Port (150g, sea supply)", false),
        ("F", "Build/Queue Fort (180g, +reinforce & HP)", false),
        ("Build Queue", "Pauses/slows training; click pill to cancel", false),
        ("Mines", "Ramp gold over time when supplied", false),
        ("", "", false),
        ("CAMERA & MATCH", "", true),
        ("Scroll / Mid-Drag / Arrows", "Zoom and pan map", false),
        ("Click Nation Row", "Center camera on Capital", false),
        ("Space", "Pause / Resume simulation", false),
        ("F5 / F6 / F7 / F8", "New Seed / Archetype / Size / Nations", false),
        ("F1 / F3 / F11 / Esc", "Controls / Debug / Fullscreen / Menu", false),
    ];

    for (col_x, rows) in [(left_x, left_rows), (right_x, right_rows)] {
        let mut y = start_y;
        for &(key, desc, is_header) in rows {
            if is_header {
                draw_ui_text_in_rect(
                    key,
                    Rect::new(col_x, y, col_w, row_h),
                    ui.font(12.5),
                    theme.accent,
                    TextAlign::Left,
                    Some(fonts),
                );
            } else if !key.is_empty() {
                let key_w = ui.px(138.0).min(col_w * 0.44);
                draw_ui_text_in_rect(
                    key,
                    Rect::new(col_x, y, key_w, row_h),
                    ui.font(12.0),
                    theme.text,
                    TextAlign::Left,
                    Some(fonts),
                );
                draw_ui_text_in_rect(
                    desc,
                    Rect::new(col_x + key_w + ui.px(6.0), y, col_w - key_w - ui.px(6.0), row_h),
                    ui.font(12.0),
                    theme.text_muted,
                    TextAlign::Left,
                    Some(fonts),
                );
            }
            y += row_h + ui.px(4.0);
        }
    }

    let close_w = ui.px(210.0);
    let close_h = ui.px(40.0);
    let close_rect = Rect::new(
        modal_rect.x + (modal_rect.w - close_w) * 0.5,
        modal_rect.y + modal_rect.h - close_h - ui.px(18.0),
        close_w,
        close_h,
    );
    if draw_button_with_hint(
        close_rect,
        "Close",
        "[Esc / F1]",
        ui.font(14.0),
        theme.text_muted,
        &theme.button_primary,
        Some(fonts),
        input,
        true,
    )
    .clicked
    {
        commands.push(HudCommand::CloseOverlay);
    }
}

/// Draws the `[Esc]` Pause & Match Settings menu overlay.
pub fn draw_pause_menu_modal(
    ui: &UiScale,
    settings: &MatchSettings,
    input: UiInput,
    fonts: &FontRegistry,
    theme: &UiTheme,
    commands: &mut Vec<HudCommand>,
) {
    draw_modal_scrim(vec2(ui.screen_width, ui.screen_height), 0.58);

    let modal_rect = ui.rect_at(UiAnchor::Center, Vec2::ZERO, 390.0, 422.0);
    draw_panel(modal_rect, &theme.panel);

    let pad = ui.px(24.0);
    draw_ui_text_in_rect(
        "PAUSED",
        Rect::new(
            modal_rect.x + pad,
            modal_rect.y + ui.px(20.0),
            modal_rect.w - pad * 2.0,
            ui.px(36.0),
        ),
        ui.font(26.0),
        theme.accent,
        TextAlign::Center,
        Some(fonts),
    );

    let btn_w = modal_rect.w - pad * 2.0;
    let btn_h = ui.px(38.0);
    let gap = ui.px(8.0);
    let mut y = modal_rect.y + ui.px(68.0);

    let items: Vec<(String, &str, &ButtonStyle, HudCommand)> = vec![
        (
            "Resume".to_string(),
            "[Esc]",
            &theme.button_primary,
            HudCommand::CloseOverlay,
        ),
        (
            "Controls & Guide".to_string(),
            "[F1]",
            &theme.button,
            HudCommand::ToggleHelp,
        ),
        (
            format!("Archetype: {}", settings.archetype.name()),
            "[F6]",
            &theme.button,
            HudCommand::CycleArchetype,
        ),
        (
            format!("Map Size: {}", settings.map_size.name()),
            "[F7]",
            &theme.button,
            HudCommand::CycleMapSize,
        ),
        (
            format!("Nations: {}", settings.nation_count),
            "[F8]",
            &theme.button,
            HudCommand::CycleNationCount,
        ),
        (
            "New Map".to_string(),
            "[F5]",
            &theme.button,
            HudCommand::NewMatch,
        ),
        (
            "Quit Game".to_string(),
            "",
            &theme.button_danger,
            HudCommand::QuitGame,
        ),
    ];

    for (label, hint, style, cmd) in items {
        let btn_rect = Rect::new(modal_rect.x + pad, y, btn_w, btn_h);
        let resp = if hint.is_empty() {
            draw_button(
                btn_rect,
                &label,
                ui.font(14.0),
                style,
                Some(fonts),
                input,
                true,
            )
        } else {
            draw_button_with_hint(
                btn_rect,
                &label,
                hint,
                ui.font(14.0),
                theme.text_muted,
                style,
                Some(fonts),
                input,
                true,
            )
        };
        if resp.clicked {
            commands.push(cmd);
        }
        y += btn_h + gap;
    }
}
