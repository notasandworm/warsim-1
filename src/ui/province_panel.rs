use coffeebean::toolkit::prelude::*;

use crate::balance::{
    BUILD_ACTIVE_TRAIN_SPEED_MULT, FORT_BUILD_COST, FORT_BUILD_TIME_SEC, FORT_MAX_PER_NATION,
    FORT_MIN_HOP_DISTANCE, FORT_STRONGHOLD_MAX_HP, FORT_UPKEEP_PER_SEC, PORT_BUILD_TIME_SEC,
    ROAD_BUILD_TIME_SEC,
};
use crate::map::grid::{
    MapGrid, PORT_BUILD_COST, ROAD_BUILD_COST, RegionId, RegionKind, accent_color,
};
use crate::sim::army::{NationState, is_region_contested, reinforce_speed_mult};
use crate::sim::economy::{BASE_CAPITAL_GOLD_PER_SEC, MINE_MAX_GOLD_PER_SEC, POP_CAP_PER_REGION};
use crate::sim::ecs::UnitPools;
use crate::ui::icons::{IconAtlas, IconId};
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

#[allow(clippy::too_many_arguments)]
fn draw_action_icon_button(
    rect: Rect,
    icon: IconId,
    label: &str,
    hint: &str,
    style: &ButtonStyle,
    enabled: bool,
    input: UiInput,
    ui: &UiScale,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
) -> ButtonResponse {
    let resp = ButtonResponse::check(rect, input, enabled);
    let (fill, border, text_color) = if !enabled {
        (
            style.disabled_bg_color,
            style.disabled_border_color,
            Color::from_rgba(166, 170, 182, 230),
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

    let pad_x = ui.px(8.0);
    let icon_sz = ui.px(18.0);
    let mut text_x = rect.x + pad_x;
    if let Some(atlas) = icons {
        let tint = if enabled {
            WHITE
        } else {
            Color::new(0.76, 0.76, 0.76, 0.74)
        };
        atlas.draw(
            icon,
            Rect::new(text_x, rect.y + (rect.h - icon_sz) * 0.5, icon_sz, icon_sz),
            tint,
        );
        text_x += icon_sz + ui.px(6.0);
    }

    let hint_w = fonts.measure_text(hint, ui.font(11.0)).width + ui.px(6.0);
    let label_w = (rect.x + rect.w - pad_x - hint_w - text_x).max(ui.px(24.0));
    draw_ui_text_in_rect(
        label,
        Rect::new(text_x, rect.y, label_w, rect.h),
        ui.font(12.0),
        text_color,
        TextAlign::Left,
        Some(fonts),
    );
    draw_ui_text_in_rect(
        hint,
        Rect::new(rect.x + rect.w - pad_x - hint_w, rect.y, hint_w, rect.h),
        ui.font(11.0),
        if enabled {
            theme.text_muted
        } else {
            Color::from_rgba(136, 140, 152, 210)
        },
        TextAlign::Right,
        Some(fonts),
    );

    resp
}

/// Draws the bottom-left inspector panel for a selected Province, including Stronghold HP bar,
/// economy/infrastructure summary, and vertically stacked Road/Port/Fort icon actions.
#[allow(clippy::too_many_arguments)]
pub fn draw_province_panel(
    rect: Rect,
    ui: &UiScale,
    map: &MapGrid,
    pools: &UnitPools,
    player: &NationState,
    region_id: RegionId,
    input: UiInput,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
    tooltip: &mut Tooltip,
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

    // Top row: Province ID + Kind + Owner + Supply badges + Close button.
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
        tooltip.show("Close province panel [Esc]", input);
    }

    let mut cx = inner_x;
    let title = format!("R{}", reg.id);
    let title_w = fonts.measure_text(&title, ui.font(15.5)).width + ui.px(10.0);
    draw_ui_text_in_rect(
        &title,
        Rect::new(cx, header_y, title_w, header_h),
        ui.font(15.5),
        theme.text,
        TextAlign::Left,
        Some(fonts),
    );
    cx += title_w + ui.px(2.0);

    let kind_color = match reg.kind {
        RegionKind::Capital => Color::from_rgba(232, 198, 112, 255),
        RegionKind::Mine => Color::from_rgba(242, 198, 66, 255),
        RegionKind::Standard => theme.text_muted,
    };
    let kind_w = fonts.measure_text(reg.kind.name(), ui.font(11.0)).width + ui.px(14.0);
    draw_pill(
        Rect::new(cx, header_y + ui.px(2.0), kind_w, header_h - ui.px(4.0)),
        reg.kind.name(),
        ui.font(11.0),
        kind_color,
        kind_color,
        fonts,
    );
    cx += kind_w + ui.px(5.0);

    let owner_name = reg.owner.map(|f| f.name()).unwrap_or("Neutral");
    let owner_color = accent_color(reg.owner);
    let owner_w = fonts.measure_text(owner_name, ui.font(11.0)).width + ui.px(14.0);
    draw_pill(
        Rect::new(cx, header_y + ui.px(2.0), owner_w, header_h - ui.px(4.0)),
        owner_name,
        ui.font(11.0),
        owner_color,
        owner_color,
        fonts,
    );
    cx += owner_w + ui.px(5.0);

    let (sup_label, sup_color, is_cutoff) = if reg.owner.is_none() {
        ("Unclaimed", theme.text_muted, false)
    } else if reg.supplied {
        ("Supplied", Color::from_rgba(92, 208, 132, 255), false)
    } else {
        ("Cut Off", Color::from_rgba(255, 130, 72, 255), true)
    };
    let sup_w = fonts.measure_text(sup_label, ui.font(11.0)).width + ui.px(14.0);
    let sup_rect = Rect::new(cx, header_y + ui.px(2.0), sup_w, header_h - ui.px(4.0));
    if sup_rect.x + sup_rect.w < close_rect.x - ui.px(4.0) {
        draw_pill(sup_rect, sup_label, ui.font(11.0), sup_color, sup_color, fonts);
        if is_cutoff && sup_rect.contains(input.mouse_pos) {
            tooltip.show(
                "+0 Pop Cap while Cut Off from Capital supply (land or Port).\nMines yield 0g/s, Fort upkeep pauses, Stronghold regen stops, and Stronghold takes 1.5x siege damage.",
                input,
            );
        }
    }

    // Split bottom content into Left (Stats + HP bar) and Right (Vertical Road/Port buttons).
    let actions_w = ui.px(136.0).min(inner_w * 0.36);
    let info_w = (inner_w - actions_w - ui.px(12.0)).max(ui.px(140.0));
    let body_y = header_y + header_h + ui.px(10.0);

    // Stronghold HP bar.
    let hp_ratio = if reg.stronghold_max_hp > 0.0 {
        (reg.stronghold_hp / reg.stronghold_max_hp).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let hp_label =
        if reg.owner.is_some() && reg.supplied && reg.stronghold_hp < reg.stronghold_max_hp - 0.5 {
            format!(
                "HP {:.0}/{:.0} (Regen)",
                reg.stronghold_hp, reg.stronghold_max_hp
            )
        } else {
            format!("HP {:.0}/{:.0}", reg.stronghold_hp, reg.stronghold_max_hp)
        };
    let hp_text_w = ui.px(116.0).min(info_w * 0.55);
    draw_ui_text_in_rect(
        &hp_label,
        Rect::new(inner_x, body_y, hp_text_w, ui.px(18.0)),
        ui.font(11.5),
        theme.text,
        TextAlign::Left,
        Some(fonts),
    );
    let bar_x = inner_x + hp_text_w + ui.px(4.0);
    let bar_w = (info_w - hp_text_w - ui.px(4.0)).max(ui.px(48.0));
    draw_progress_bar(
        Rect::new(bar_x, body_y + ui.px(3.0), bar_w, ui.px(11.0)),
        hp_ratio,
        None,
        &theme.progress_bar,
    );

    // Economy line.
    let econ_y = body_y + ui.px(25.0);
    let econ_text = match reg.kind {
        RegionKind::Capital => {
            if reg.owner.is_some() {
                format!(
                    "+{:.1}g/s Base  |  +{} Pop",
                    BASE_CAPITAL_GOLD_PER_SEC, POP_CAP_PER_REGION
                )
            } else {
                format!("+{:.1}g/s Base", BASE_CAPITAL_GOLD_PER_SEC)
            }
        }
        RegionKind::Mine => {
            if reg.owner.is_some() && reg.supplied {
                let cur = MINE_MAX_GOLD_PER_SEC * reg.mine_ramp;
                format!(
                    "+{:.1}g/s ({:.0}%)  |  +{} Pop",
                    cur,
                    reg.mine_ramp * 100.0,
                    POP_CAP_PER_REGION
                )
            } else if reg.owner.is_some() {
                "0.0g/s (Cut)  |  +0 Pop".to_string()
            } else {
                format!("Up to +{:.1}g/s  |  +{} Pop", MINE_MAX_GOLD_PER_SEC, POP_CAP_PER_REGION)
            }
        }
        RegionKind::Standard => {
            if reg.owner.is_some() && reg.supplied {
                format!("+0.0g/s  |  +{} Pop", POP_CAP_PER_REGION)
            } else if reg.owner.is_some() {
                "+0.0g/s (Cut)  |  +0 Pop".to_string()
            } else {
                format!("Standard  |  +{} Pop", POP_CAP_PER_REGION)
            }
        }
    };
    let gold_icon_sz = ui.px(15.0);
    let econ_text_x = if let Some(atlas) = icons {
        atlas.draw(
            IconId::Gold,
            Rect::new(inner_x, econ_y + ui.px(2.0), gold_icon_sz, gold_icon_sz),
            WHITE,
        );
        inner_x + gold_icon_sz + ui.px(5.0)
    } else {
        inner_x
    };
    draw_ui_text_in_rect(
        &econ_text,
        Rect::new(
            econ_text_x,
            econ_y,
            (inner_x + info_w - econ_text_x).max(ui.px(60.0)),
            ui.px(19.0),
        ),
        ui.font(12.0),
        theme.accent,
        TextAlign::Left,
        Some(fonts),
    );

    // Infrastructure line.
    let infra_y = econ_y + ui.px(23.0);
    let has_unbuilt_road = map.has_unbuilt_road(region_id);
    let road_status = if !reg.has_road {
        "Unpaved"
    } else if is_owned && reg.supplied {
        if reg.road_supplied {
            "Connected"
        } else {
            "Paved (Cut)"
        }
    } else {
        "Paved"
    };
    let port_status = match reg.port {
        Some(p) if p.built => "Port Built",
        Some(_) => "Port Site",
        None => "Inland",
    };
    let fort_status = if reg.fort { "  |  Fort" } else { "" };
    let infra_text = format!("Roads: {}  |  {}{}", road_status, port_status, fort_status);
    draw_ui_text_in_rect(
        &infra_text,
        Rect::new(inner_x, infra_y, info_w, ui.px(18.0)),
        ui.font(11.5),
        theme.text_muted,
        TextAlign::Left,
        Some(fonts),
    );

    if is_owned && reg.supplied {
        let contested = is_region_contested(map, pools, player.faction, region_id);
        let tier = map.region_reinforce_tier(region_id, player.faction, contested);
        let plus = match tier {
            1 => "+",
            2 => "++",
            _ => "+++",
        };
        let mut bonuses: Vec<&'static str> = Vec::new();
        if contested && reg.kind != RegionKind::Capital {
            bonuses.push("Contested");
        } else {
            if reg.road_supplied {
                bonuses.push("Road");
            }
            if reg.kind == RegionKind::Capital {
                bonuses.push("Capital");
            } else if reg.fort {
                bonuses.push("Fort");
            } else if reg.port.is_some_and(|p| p.built) {
                bonuses.push("Port");
            }
        }
        let mult = reinforce_speed_mult(tier, contested && reg.kind != RegionKind::Capital);
        let reinforce_text = if bonuses.is_empty() {
            format!("Reinforce: {} ({:.2}x)", plus, mult)
        } else {
            format!("Reinforce: {} ({}, {:.2}x)", plus, bonuses.join(", "), mult)
        };
        let reinforce_rect = Rect::new(inner_x, infra_y + ui.px(21.0), info_w, ui.px(18.0));
        let reinforce_color = if contested && reg.kind != RegionKind::Capital {
            Color::from_rgba(232, 186, 86, 255)
        } else {
            Color::from_rgba(92, 224, 132, 255)
        };
        draw_ui_text_in_rect(
            &reinforce_text,
            reinforce_rect,
            ui.font(11.5),
            reinforce_color,
            TextAlign::Left,
            Some(fonts),
        );
        if reinforce_rect.contains(input.mouse_pos) {
            tooltip.show(
                "Field Reinforcement Rate:\n+ Base supplied province\n++ Connected Road OR Local Hub (Capital/Fort/Port)\n+++ Connected Road AND Local Hub\nEnemies inside a non-Capital province drop rate to contested +.",
                input,
            );
        }
    }

    // Right column: vertically stacked Road, Port, and Fort icon buttons.
    let btn_x = inner_x + inner_w - actions_w;
    let btn_h = ui.px(28.0);
    let btn_gap = ui.px(5.0);

    let road_queued = player.is_road_queued(region_id);
    let road_buildable = player.alive && map.is_road_buildable(region_id, player.faction);
    let (road_label, road_enabled, road_tip) = if !is_owned {
        (
            "Road".to_string(),
            false,
            "Capture this province to pave roads.".to_string(),
        )
    } else if road_queued {
        (
            "Cancel".to_string(),
            player.alive,
            "Road queued. Click or press [B] to cancel.".to_string(),
        )
    } else if !has_unbuilt_road {
        (
            "Paved".to_string(),
            false,
            "Roads in this province are already paved.".to_string(),
        )
    } else if !reg.supplied {
        (
            "No Supply".to_string(),
            false,
            "Requires a supplied province connected to your Capital.".to_string(),
        )
    } else if !player.has_pending_builds() && player.gold >= ROAD_BUILD_COST {
        let train_note = if BUILD_ACTIVE_TRAIN_SPEED_MULT <= 0.0 {
            "Pauses soldier auto-training until completed."
        } else {
            "Slows soldier auto-training while building."
        };
        (
            format!("{:.0}g", ROAD_BUILD_COST),
            road_buildable,
            format!(
                "Build a road in R{} and connect directly to adjacent roaded provinces ({:.0}g, {:.0}s). {}",
                reg.id, ROAD_BUILD_COST, ROAD_BUILD_TIME_SEC, train_note
            ),
        )
    } else {
        (
            format!("Q {:.0}g", ROAD_BUILD_COST),
            road_buildable,
            format!(
                "Queue Road on R{} to connect adjacent roaded provinces ({:.0}g, {:.0}s). Pauses training while saving Gold; slows training while building.",
                reg.id, ROAD_BUILD_COST, ROAD_BUILD_TIME_SEC
            ),
        )
    };
    let road_style = if road_queued {
        &theme.button_primary
    } else {
        &theme.button
    };
    let road_rect = Rect::new(btn_x, body_y, actions_w, btn_h);
    let road_resp = draw_action_icon_button(
        road_rect,
        IconId::Road,
        &road_label,
        "[B]",
        road_style,
        road_enabled,
        input,
        ui,
        icons,
        fonts,
        theme,
    );
    if road_resp.clicked {
        commands.push(HudCommand::BuildRoad { region_id });
    }
    if road_rect.contains(input.mouse_pos) {
        tooltip.show(TooltipContent::titled("Pave Road", theme.accent, road_tip), input);
    }

    let port_rect = Rect::new(btn_x, body_y + btn_h + btn_gap, actions_w, btn_h);
    let (port_label, port_enabled, port_queued, port_tip) = match reg.port {
        None => (
            "Inland".to_string(),
            false,
            false,
            "Inland province: Ports can only be built on coastal provinces with a port site."
                .to_string(),
        ),
        Some(port) => {
            let queued = player.is_port_queued(region_id);
            let buildable = player.alive && map.is_port_buildable(region_id, player.faction);
            if !is_owned {
                (
                    "Port".to_string(),
                    false,
                    false,
                    "Capture this coastal province to build a Port.".to_string(),
                )
            } else if queued {
                (
                    "Cancel".to_string(),
                    player.alive,
                    true,
                    "Port queued. Click or press [P] to cancel.".to_string(),
                )
            } else if port.built {
                (
                    "Built".to_string(),
                    false,
                    false,
                    "Port built: enables overseas supply and removes landing debuff.".to_string(),
                )
            } else if !player.has_pending_builds() && player.gold >= PORT_BUILD_COST {
                let train_note = if BUILD_ACTIVE_TRAIN_SPEED_MULT <= 0.0 {
                    "Pauses soldier auto-training until completed."
                } else {
                    "Slows soldier auto-training while building."
                };
                (
                    format!("{:.0}g", PORT_BUILD_COST),
                    buildable,
                    false,
                    format!(
                        "Build Port on R{} ({:.0}g, {:.0}s): links overseas supply and clears landing debuff. {}",
                        reg.id, PORT_BUILD_COST, PORT_BUILD_TIME_SEC, train_note
                    ),
                )
            } else {
                (
                    format!("Q {:.0}g", PORT_BUILD_COST),
                    buildable,
                    false,
                    format!(
                        "Queue Port on R{} ({:.0}g, {:.0}s). Pauses training while saving Gold; slows training while building.",
                        reg.id, PORT_BUILD_COST, PORT_BUILD_TIME_SEC
                    ),
                )
            }
        }
    };
    let port_style = if port_queued {
        &theme.button_primary
    } else {
        &theme.button
    };
    let port_resp = draw_action_icon_button(
        port_rect,
        IconId::Port,
        &port_label,
        "[P]",
        port_style,
        port_enabled,
        input,
        ui,
        icons,
        fonts,
        theme,
    );
    if port_resp.clicked {
        commands.push(HudCommand::BuildPort { region_id });
    }
    if port_rect.contains(input.mouse_pos) {
        tooltip.show(TooltipContent::titled("Build Port", theme.accent, port_tip), input);
    }

    let fort_rect = Rect::new(btn_x, body_y + (btn_h + btn_gap) * 2.0, actions_w, btn_h);
    let fort_queued = player.is_fort_queued(region_id);
    let fort_buildable = player.alive && map.is_fort_buildable(region_id, player.faction);
    let (fort_label, fort_enabled, fort_tip) = if !is_owned {
        (
            "Fort".to_string(),
            false,
            "Capture this province to build a Frontier Fort.".to_string(),
        )
    } else if fort_queued {
        (
            "Cancel".to_string(),
            player.alive,
            "Fort queued. Click or press [F] to cancel.".to_string(),
        )
    } else if reg.kind == RegionKind::Capital {
        (
            "Capital".to_string(),
            false,
            "Your Capital already serves as a primary reinforcement hub.".to_string(),
        )
    } else if reg.fort {
        let upkeep_note = if reg.supplied {
            format!("{:.1}g/s upkeep", FORT_UPKEEP_PER_SEC)
        } else {
            "upkeep paused while Cut Off".to_string()
        };
        (
            "Built".to_string(),
            false,
            format!(
                "Frontier Fort built ({}): grants +1 local reinforcement tier and {:.0} Stronghold HP.",
                upkeep_note, FORT_STRONGHOLD_MAX_HP
            ),
        )
    } else if !reg.supplied {
        (
            "No Supply".to_string(),
            false,
            "Requires a supplied province connected to your Capital or a linked Port.".to_string(),
        )
    } else if map.owned_fort_count(player.faction) >= FORT_MAX_PER_NATION {
        (
            "Max Forts".to_string(),
            false,
            format!(
                "Maximum of {} Frontier Forts per nation reached.",
                FORT_MAX_PER_NATION
            ),
        )
    } else if map.is_fort_too_close_to_hub(region_id, player.faction) {
        (
            "Too Close".to_string(),
            false,
            format!(
                "Too close to your Capital or another Fort (must be at least {} regions away).",
                FORT_MIN_HOP_DISTANCE
            ),
        )
    } else if !player.has_pending_builds() && player.gold >= FORT_BUILD_COST {
        let train_note = if BUILD_ACTIVE_TRAIN_SPEED_MULT <= 0.0 {
            "Pauses soldier auto-training until completed."
        } else {
            "Slows soldier auto-training while building."
        };
        (
            format!("{:.0}g", FORT_BUILD_COST),
            fort_buildable,
            format!(
                "Build Frontier Fort on R{} ({:.0}g, {:.0}s, {:.1}g/s upkeep): +1 local reinforcement tier & {:.0} Stronghold HP. Razed if captured. {}",
                reg.id,
                FORT_BUILD_COST,
                FORT_BUILD_TIME_SEC,
                FORT_UPKEEP_PER_SEC,
                FORT_STRONGHOLD_MAX_HP,
                train_note
            ),
        )
    } else {
        (
            format!("Q {:.0}g", FORT_BUILD_COST),
            fort_buildable,
            format!(
                "Queue Frontier Fort on R{} ({:.0}g, {:.0}s, {:.1}g/s upkeep). Pauses training while saving Gold; slows training while building.",
                reg.id, FORT_BUILD_COST, FORT_BUILD_TIME_SEC, FORT_UPKEEP_PER_SEC
            ),
        )
    };
    let fort_style = if fort_queued {
        &theme.button_primary
    } else {
        &theme.button
    };
    let fort_resp = draw_action_icon_button(
        fort_rect,
        IconId::StanceHold,
        &fort_label,
        "[F]",
        fort_style,
        fort_enabled,
        input,
        ui,
        icons,
        fonts,
        theme,
    );
    if fort_resp.clicked {
        commands.push(HudCommand::BuildFort { region_id });
    }
    if fort_rect.contains(input.mouse_pos) {
        tooltip.show(TooltipContent::titled("Build Fort", theme.accent, fort_tip), input);
    }
}
