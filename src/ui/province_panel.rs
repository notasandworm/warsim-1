use coffeebean::toolkit::prelude::*;

use crate::map::grid::{
    MapGrid, PORT_BUILD_COST, ROAD_BUILD_COST, RegionId, RegionKind, accent_color,
};
use crate::sim::army::NationState;
use crate::sim::economy::{BASE_CAPITAL_GOLD_PER_SEC, MINE_MAX_GOLD_PER_SEC, POP_CAP_PER_REGION};
use crate::ui::selection::HudCommand;

fn draw_pill(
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

/// Draws the context panel for a selected Province, including Stronghold HP bar,
/// economy/infrastructure summary, and Road/Port construction actions.
#[allow(clippy::too_many_arguments)]
pub fn draw_province_panel(
    rect: Rect,
    ui: &UiScale,
    map: &MapGrid,
    player: &NationState,
    region_id: RegionId,
    input: UiInput,
    fonts: &FontRegistry,
    theme: &UiTheme,
    commands: &mut Vec<HudCommand>,
) {
    if (region_id as usize) >= map.regions.len() {
        return;
    }
    let reg = map.region(region_id);
    let pad = ui.px(12.0);
    let inner_x = rect.x + pad;
    let inner_w = (rect.w - pad * 2.0).max(ui.px(200.0));
    let is_owned = reg.owner == Some(player.faction);

    // Top row: Province ID + Kind + Owner + Supply badges.
    let header_y = rect.y + ui.px(10.0);
    let header_h = ui.px(26.0);
    let mut cx = inner_x;

    let title = format!("Province R{}", reg.id);
    let title_w = fonts.measure_text(&title, ui.font(16.0)).width + ui.px(14.0);
    draw_ui_text_in_rect(
        &title,
        Rect::new(cx, header_y, title_w, header_h),
        ui.font(16.0),
        theme.text,
        TextAlign::Left,
        Some(fonts),
    );
    cx += title_w + ui.px(4.0);

    let kind_color = match reg.kind {
        RegionKind::Capital => Color::from_rgba(232, 198, 112, 255),
        RegionKind::Mine => Color::from_rgba(242, 198, 66, 255),
        RegionKind::Standard => theme.text_muted,
    };
    let kind_w = fonts.measure_text(reg.kind.name(), ui.font(11.5)).width + ui.px(16.0);
    draw_pill(
        Rect::new(cx, header_y + ui.px(2.0), kind_w, header_h - ui.px(4.0)),
        reg.kind.name(),
        ui.font(11.5),
        kind_color,
        kind_color,
        fonts,
    );
    cx += kind_w + ui.px(6.0);

    let owner_name = reg.owner.map(|f| f.name()).unwrap_or("Neutral");
    let owner_color = accent_color(reg.owner);
    let owner_w = fonts.measure_text(owner_name, ui.font(11.5)).width + ui.px(16.0);
    draw_pill(
        Rect::new(cx, header_y + ui.px(2.0), owner_w, header_h - ui.px(4.0)),
        owner_name,
        ui.font(11.5),
        owner_color,
        owner_color,
        fonts,
    );
    cx += owner_w + ui.px(6.0);

    let (sup_label, sup_color) = if reg.owner.is_none() {
        ("Unclaimed", theme.text_muted)
    } else if reg.supplied {
        ("Supplied", Color::from_rgba(92, 208, 132, 255))
    } else {
        ("Cut Off", Color::from_rgba(255, 130, 72, 255))
    };
    let sup_w = fonts.measure_text(sup_label, ui.font(11.5)).width + ui.px(16.0);
    draw_pill(
        Rect::new(cx, header_y + ui.px(2.0), sup_w, header_h - ui.px(4.0)),
        sup_label,
        ui.font(11.5),
        sup_color,
        sup_color,
        fonts,
    );

    // Split bottom content into Left (Stats + HP bar) and Right (Build buttons).
    let actions_w = ui.px(228.0);
    let info_w = (inner_w - actions_w - ui.px(18.0)).max(ui.px(220.0));

    // Stronghold HP bar.
    let hp_y = header_y + header_h + ui.px(10.0);
    let hp_ratio = if reg.stronghold_max_hp > 0.0 {
        (reg.stronghold_hp / reg.stronghold_max_hp).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let hp_label = if reg.owner.is_some() && reg.stronghold_hp < reg.stronghold_max_hp - 0.5 {
        format!(
            "Stronghold {:.0}/{:.0} (Regen)",
            reg.stronghold_hp, reg.stronghold_max_hp
        )
    } else {
        format!(
            "Stronghold {:.0}/{:.0}",
            reg.stronghold_hp, reg.stronghold_max_hp
        )
    };
    draw_ui_text_in_rect(
        &hp_label,
        Rect::new(inner_x, hp_y, ui.px(200.0), ui.px(18.0)),
        ui.font(12.0),
        theme.text,
        TextAlign::Left,
        Some(fonts),
    );
    let bar_x = inner_x + ui.px(204.0);
    let bar_w = (info_w - ui.px(204.0)).max(ui.px(80.0));
    draw_progress_bar(
        Rect::new(bar_x, hp_y + ui.px(3.0), bar_w, ui.px(12.0)),
        hp_ratio,
        None,
        &theme.progress_bar,
    );

    // Economy line.
    let econ_y = hp_y + ui.px(23.0);
    let econ_text = match reg.kind {
        RegionKind::Capital => {
            if reg.owner.is_some() {
                format!(
                    "Income: +{:.1}g/s Base  |  +{} Pop Cap",
                    BASE_CAPITAL_GOLD_PER_SEC, POP_CAP_PER_REGION
                )
            } else {
                format!("Capital  |  +{:.1}g/s Base", BASE_CAPITAL_GOLD_PER_SEC)
            }
        }
        RegionKind::Mine => {
            if reg.owner.is_some() && reg.supplied {
                let cur = MINE_MAX_GOLD_PER_SEC * reg.mine_ramp;
                format!(
                    "Income: +{:.1}g/s (Ramp {:.0}%)  |  +{} Pop Cap",
                    cur,
                    reg.mine_ramp * 100.0,
                    POP_CAP_PER_REGION
                )
            } else if reg.owner.is_some() {
                format!(
                    "Income: 0.0g/s (Cut Off)  |  +{} Pop Cap",
                    POP_CAP_PER_REGION
                )
            } else {
                format!(
                    "Gold Mine: up to +{:.1}g/s  |  +{} Pop Cap",
                    MINE_MAX_GOLD_PER_SEC, POP_CAP_PER_REGION
                )
            }
        }
        RegionKind::Standard => {
            if reg.owner.is_some() {
                format!("Income: 0.0g/s  |  +{} Pop Cap", POP_CAP_PER_REGION)
            } else {
                format!("Standard Province  |  +{} Pop Cap", POP_CAP_PER_REGION)
            }
        }
    };
    draw_ui_text_in_rect(
        &econ_text,
        Rect::new(inner_x, econ_y, info_w, ui.px(19.0)),
        ui.font(12.5),
        theme.accent,
        TextAlign::Left,
        Some(fonts),
    );

    // Infrastructure line.
    let infra_y = econ_y + ui.px(21.0);
    let has_unbuilt_road = map.has_unbuilt_road(region_id);
    let road_status = if has_unbuilt_road {
        "Unpaved"
    } else {
        "Paved / None"
    };
    let port_status = match reg.port {
        Some(p) if p.built => "Port Built",
        Some(_) => "Port Site",
        None => "Inland",
    };
    let infra_text = format!("Roads: {}   |   Coast: {}", road_status, port_status);
    draw_ui_text_in_rect(
        &infra_text,
        Rect::new(inner_x, infra_y, info_w, ui.px(18.0)),
        ui.font(12.0),
        theme.text_muted,
        TextAlign::Left,
        Some(fonts),
    );

    // Right: Road & Port buttons.
    let btn_x = inner_x + inner_w - actions_w;
    let btn_h = ui.px(32.0);
    let road_queued = player.is_road_queued(region_id);
    let road_buildable = player.alive && map.is_road_buildable(region_id, player.faction);
    let (road_label, road_enabled) = if !is_owned {
        ("Not Owned".to_string(), false)
    } else if road_queued {
        ("Cancel Road".to_string(), player.alive)
    } else if !has_unbuilt_road {
        ("Roads Paved".to_string(), false)
    } else if !reg.supplied {
        ("Needs Supply".to_string(), false)
    } else if player.build_queue.is_empty() && player.gold >= ROAD_BUILD_COST {
        (
            format!("Pave Road ({:.0}g)", ROAD_BUILD_COST),
            road_buildable,
        )
    } else {
        (
            format!("Queue Road ({:.0}g)", ROAD_BUILD_COST),
            road_buildable,
        )
    };
    let road_style = if road_queued {
        &theme.button_primary
    } else {
        &theme.button
    };
    let road_y = if reg.port.is_some() {
        rect.y + ui.px(36.0)
    } else {
        rect.y + (rect.h - btn_h) * 0.5 + ui.px(8.0)
    };
    if draw_button_with_hint(
        Rect::new(btn_x, road_y, actions_w, btn_h),
        &road_label,
        "[B]",
        ui.font(12.5),
        theme.text_muted,
        road_style,
        Some(fonts),
        input,
        road_enabled,
    )
    .clicked
    {
        commands.push(HudCommand::BuildRoad { region_id });
    }

    if let Some(port) = reg.port {
        let port_queued = player.is_port_queued(region_id);
        let port_buildable = player.alive && map.is_port_buildable(region_id, player.faction);
        let (port_label, port_enabled) = if !is_owned {
            ("Port (Not Owned)".to_string(), false)
        } else if port_queued {
            ("Cancel Port".to_string(), player.alive)
        } else if port.built {
            ("Port Built".to_string(), false)
        } else if player.build_queue.is_empty() && player.gold >= PORT_BUILD_COST {
            (
                format!("Build Port ({:.0}g)", PORT_BUILD_COST),
                port_buildable,
            )
        } else {
            (
                format!("Queue Port ({:.0}g)", PORT_BUILD_COST),
                port_buildable,
            )
        };
        let port_style = if port_queued {
            &theme.button_primary
        } else {
            &theme.button
        };
        if draw_button_with_hint(
            Rect::new(btn_x, road_y + btn_h + ui.px(8.0), actions_w, btn_h),
            &port_label,
            "[P]",
            ui.font(12.5),
            theme.text_muted,
            port_style,
            Some(fonts),
            input,
            port_enabled,
        )
        .clicked
        {
            commands.push(HudCommand::BuildPort { region_id });
        }
    }
}
