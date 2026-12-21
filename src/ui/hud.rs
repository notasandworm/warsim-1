use coffeebean::toolkit::prelude::*;

use crate::map::grid::{
    MapGrid, PORT_BUILD_COST, ROAD_BUILD_COST, RegionId, RegionKind, accent_color,
    format_tile_label,
};
use crate::sim::ai::MatchOutcome;
use crate::sim::army::{ArmyOrder, BuildOrder, NationState, SPLIT_PRESETS};

pub const TOP_BAR_RECT: Rect = Rect {
    x: 16.0,
    y: 12.0,
    w: 1888.0,
    h: 52.0,
};

pub const BOTTOM_BAR_RECT: Rect = Rect {
    x: 240.0,
    y: 944.0,
    w: 1440.0,
    h: 122.0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudCommand {
    SelectArmy(usize),
    SetForceSplit(u8),
    RetreatArmy { army_idx: usize },
    BuildRoad { region_id: RegionId },
    BuildPort { region_id: RegionId },
    NewMatch,
}

pub struct HudResult {
    pub commands: Vec<HudCommand>,
    pub pointer_over_hud: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_war_room_hud(
    vscreen: &VirtualScreen,
    seed: u64,
    map: &MapGrid,
    nations: &[NationState],
    player_faction: usize,
    selected_army: Option<usize>,
    hovered_region: Option<RegionId>,
    hovered_cell: Option<(usize, usize)>,
    road_target_region: Option<RegionId>,
    port_target_region: Option<RegionId>,
    outcome: MatchOutcome,
    paused: bool,
    debug_overlay: bool,
    fonts: &FontRegistry,
    theme: &UiTheme,
) -> HudResult {
    let input = UiInput::from_vscreen(vscreen);
    let mut commands = Vec::new();
    let blocked = outcome != MatchOutcome::Ongoing;
    let bar_input = input.mask(blocked);

    // 1. Top Economy & Nation Scoreboard Bar
    draw_panel(TOP_BAR_RECT, &theme.panel);
    let player = &nations[player_faction];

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

    let mine_text = if cutoff_mines > 0 {
        format!("Mines: {} ({} CUT)", active_mines, cutoff_mines)
    } else {
        format!("Mines: {}", active_mines)
    };

    let stats_text = format!(
        "WAR-1  |  Seed {} ({})  |  Gold: {:.0} (+{:.1}/s)  |  Pop: {}/{}  |  {}",
        seed,
        map.archetype.name(),
        player.gold,
        player.last_income_per_sec,
        player.pop_used,
        player.pop_cap,
        mine_text
    );
    draw_ui_text_in_rect(
        &stats_text,
        Rect::new(TOP_BAR_RECT.x + 18.0, TOP_BAR_RECT.y, 780.0, TOP_BAR_RECT.h),
        16.0,
        theme.accent,
        TextAlign::Left,
        Some(fonts),
    );

    // Compact 4-nation status badges in center-right.
    let mut badge_x = TOP_BAR_RECT.x + 810.0;
    for nation in nations {
        let count = map
            .regions
            .iter()
            .filter(|r| r.owner == Some(nation.faction))
            .count();
        let color = accent_color(Some(nation.faction));
        let label = if nation.alive {
            format!("{} {}", nation.faction.name(), count)
        } else {
            format!("{} OUT", nation.faction.name())
        };
        let rect = Rect::new(badge_x, TOP_BAR_RECT.y + 11.0, 126.0, 30.0);
        draw_panel(
            rect,
            &PanelStyle {
                bg_color: Color::from_rgba(16, 18, 24, 235),
                border_color: if nation.alive {
                    color
                } else {
                    Color::from_rgba(80, 78, 74, 200)
                },
                border_thickness: 1.5,
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );
        draw_rectangle(
            rect.x + 8.0,
            rect.y + 9.0,
            12.0,
            12.0,
            if nation.alive { color } else { GRAY },
        );
        draw_ui_text_in_rect(
            &label,
            Rect::new(rect.x + 26.0, rect.y, rect.w - 30.0, rect.h),
            13.0,
            if nation.alive {
                theme.text
            } else {
                theme.text_muted
            },
            TextAlign::Left,
            Some(fonts),
        );
        badge_x += 136.0;
    }

    // Hovered region summary on far right.
    let hover_text = if let Some(rid) = hovered_region {
        let reg = map.region(rid);
        let owner_str = reg.owner.map(|f| f.name()).unwrap_or("Neutral");
        let sup_str = if reg.owner.is_some() {
            if reg.supplied { "Supplied" } else { "Cut Off" }
        } else {
            "Unclaimed"
        };
        let tile_str = hovered_cell
            .map(|(cx, cy)| {
                let c = map.cell(cx, cy);
                format!(" | {}", format_tile_label(c.terrain, c.overlay))
            })
            .unwrap_or_default();
        let port_str = match reg.port {
            Some(p) if p.built => " | Port",
            Some(_) => " | Port Site",
            None => "",
        };
        format!(
            "R{} ({}) | {} | {}{}{} | HP {:.0}/{:.0}",
            reg.id,
            reg.kind.name(),
            owner_str,
            sup_str,
            port_str,
            tile_str,
            reg.stronghold_hp,
            reg.stronghold_max_hp
        )
    } else if let Some((cx, cy)) = hovered_cell {
        let c = map.cell(cx, cy);
        format_tile_label(c.terrain, c.overlay)
    } else {
        "Right-click region or enemy banner".to_string()
    };
    draw_ui_text_in_rect(
        &hover_text,
        Rect::new(TOP_BAR_RECT.x + 1370.0, TOP_BAR_RECT.y, 496.0, TOP_BAR_RECT.h),
        14.0,
        theme.text,
        TextAlign::Right,
        Some(fonts),
    );

    // 2. Bottom Army Command Bar
    draw_panel(BOTTOM_BAR_RECT, &theme.panel);

    // Left: Army 1 / Army 2 tabs
    for a_idx in 0..player.armies.len().min(2) {
        let a = &player.armies[a_idx];
        let tab_rect = Rect::new(
            BOTTOM_BAR_RECT.x + 20.0,
            BOTTOM_BAR_RECT.y + 16.0 + a_idx as f32 * 48.0,
            290.0,
            40.0,
        );
        let mut status = String::new();
        if !a.supplied {
            status.push_str(" CUT");
        }
        if matches!(a.order, ArmyOrder::Intercept { .. }) {
            status.push_str(" INT");
        }
        let label = format!(
            "Army {} ({}) R{}{}",
            a_idx + 1,
            a.current,
            a.banner_region,
            status
        );
        let hint = format!("[{}]", a_idx + 1);
        let style = if selected_army == Some(a_idx) {
            &theme.button_primary
        } else {
            &theme.button
        };
        if draw_button_with_hint(
            tab_rect,
            &label,
            &hint,
            14.0,
            theme.text_muted,
            style,
            Some(fonts),
            bar_input,
            player.alive,
        )
        .clicked
        {
            commands.push(HudCommand::SelectArmy(a_idx));
        }
    }

    // Center: Force Split Ratio presets (A1 / A2)
    let split_area_x = BOTTOM_BAR_RECT.x + 340.0;
    let split_header = if player.reserve > 0 {
        format!(
            "Force Split (A1 / A2)  [Q / E]   |   Reserve: {}",
            player.reserve
        )
    } else {
        "Force Split (A1 / A2)  [Q / E]".to_string()
    };
    draw_ui_text_in_rect(
        &split_header,
        Rect::new(split_area_x, BOTTOM_BAR_RECT.y + 14.0, 680.0, 26.0),
        14.0,
        theme.text_muted,
        TextAlign::Center,
        Some(fonts),
    );

    let mut btn_x = split_area_x;
    let btn_w = 126.0;
    let btn_gap = 12.0;
    for &pct in &SPLIT_PRESETS {
        let btn_rect = Rect::new(btn_x, BOTTOM_BAR_RECT.y + 48.0, btn_w, 50.0);
        let label = format!("{}/{}", pct, 100 - pct);
        let is_active = player.split_a1_pct == pct;
        let style = if is_active {
            &theme.button_primary
        } else {
            &theme.button
        };
        if draw_button(
            btn_rect,
            &label,
            16.0,
            style,
            Some(fonts),
            bar_input,
            player.alive,
        )
        .clicked
        {
            commands.push(HudCommand::SetForceSplit(pct));
        }
        btn_x += btn_w + btn_gap;
    }

    // Right: Pave Road [B], Build Port [P], and Retreat Army [R]
    let can_build_road = player.alive && road_target_region.is_some();
    let is_road_target_queued = road_target_region.is_some_and(|rid| player.is_road_queued(rid));
    let road_label = if let Some(rid) = road_target_region {
        if is_road_target_queued {
            format!("Cancel R{}", rid)
        } else if player.build_queue.is_empty() && player.gold >= ROAD_BUILD_COST {
            format!("Road R{} ({:.0}g)", rid, ROAD_BUILD_COST)
        } else {
            format!("Q Road R{}", rid)
        }
    } else {
        format!("Road ({:.0}g)", ROAD_BUILD_COST)
    };
    let road_style = if is_road_target_queued {
        &theme.button_primary
    } else {
        &theme.button
    };
    let road_rect = Rect::new(BOTTOM_BAR_RECT.x + 1060.0, BOTTOM_BAR_RECT.y + 16.0, 174.0, 40.0);
    if draw_button_with_hint(
        road_rect,
        &road_label,
        "[B]",
        14.0,
        theme.text_muted,
        road_style,
        Some(fonts),
        bar_input,
        can_build_road,
    )
    .clicked
        && let Some(region_id) = road_target_region
    {
        commands.push(HudCommand::BuildRoad { region_id });
    }

    let can_build_port = player.alive && port_target_region.is_some();
    let is_port_target_queued = port_target_region.is_some_and(|rid| player.is_port_queued(rid));
    let port_label = if let Some(rid) = port_target_region {
        if is_port_target_queued {
            format!("Cancel R{}", rid)
        } else if player.build_queue.is_empty() && player.gold >= PORT_BUILD_COST {
            format!("Port R{} ({:.0}g)", rid, PORT_BUILD_COST)
        } else {
            format!("Q Port R{}", rid)
        }
    } else {
        format!("Port ({:.0}g)", PORT_BUILD_COST)
    };
    let port_style = if is_port_target_queued {
        &theme.button_primary
    } else {
        &theme.button
    };
    let port_rect = Rect::new(BOTTOM_BAR_RECT.x + 1242.0, BOTTOM_BAR_RECT.y + 16.0, 174.0, 40.0);
    if draw_button_with_hint(
        port_rect,
        &port_label,
        "[P]",
        14.0,
        theme.text_muted,
        port_style,
        Some(fonts),
        bar_input,
        can_build_port,
    )
    .clicked
        && let Some(region_id) = port_target_region
    {
        commands.push(HudCommand::BuildPort { region_id });
    }

    let can_retreat = player.alive
        && selected_army
            .is_some_and(|idx| player.armies[idx].banner_region != player.capital_region);
    let retreat_rect = Rect::new(BOTTOM_BAR_RECT.x + 1060.0, BOTTOM_BAR_RECT.y + 64.0, 356.0, 40.0);
    if draw_button_with_hint(
        retreat_rect,
        "Retreat Army",
        "[R]",
        15.0,
        theme.text_muted,
        &theme.button_danger,
        Some(fonts),
        bar_input,
        can_retreat,
    )
    .clicked
        && let Some(army_idx) = selected_army
    {
        commands.push(HudCommand::RetreatArmy { army_idx });
    }

    let mut pointer_over_hud =
        TOP_BAR_RECT.contains(input.mouse_pos) || BOTTOM_BAR_RECT.contains(input.mouse_pos);

    // Compact dev status badges below the top bar when paused or debug overlay is active.
    let mut pill_x = TOP_BAR_RECT.x;
    let pill_y = TOP_BAR_RECT.y + TOP_BAR_RECT.h + 8.0;
    if paused {
        let rect = Rect::new(pill_x, pill_y, 152.0, 28.0);
        draw_panel(
            rect,
            &PanelStyle {
                bg_color: Color::from_rgba(28, 22, 12, 235),
                border_color: Color::from_rgba(246, 192, 62, 255),
                border_thickness: 1.5,
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );
        draw_ui_text_in_rect(
            "PAUSED [Space]",
            rect,
            13.0,
            Color::from_rgba(246, 210, 100, 255),
            TextAlign::Center,
            Some(fonts),
        );
        pill_x += rect.w + 8.0;
    }
    if debug_overlay {
        let rect = Rect::new(pill_x, pill_y, 120.0, 28.0);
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
            13.0,
            Color::from_rgba(150, 230, 245, 255),
            TextAlign::Center,
            Some(fonts),
        );
        pill_x += rect.w + 8.0;
    }
    if let Some(&front) = player.build_queue.front() {
        let kind_str = match front {
            BuildOrder::Road(_) => "Road",
            BuildOrder::Port(_) => "Port",
        };
        let label = if player.build_queue.len() > 1 {
            format!(
                "BUILD QUEUE: {} R{} ({:.0}/{:.0}g) [+{}]",
                kind_str,
                front.region_id(),
                player.gold,
                front.cost(),
                player.build_queue.len() - 1
            )
        } else {
            format!(
                "BUILD QUEUE: {} R{} ({:.0}/{:.0}g)",
                kind_str,
                front.region_id(),
                player.gold,
                front.cost()
            )
        };
        let rect = Rect::new(pill_x, pill_y, 296.0, 28.0);
        draw_panel(
            rect,
            &PanelStyle {
                bg_color: Color::from_rgba(24, 20, 14, 235),
                border_color: Color::from_rgba(186, 152, 92, 255),
                border_thickness: 1.5,
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );
        draw_ui_text_in_rect(
            &label,
            rect,
            13.0,
            Color::from_rgba(235, 210, 150, 255),
            TextAlign::Center,
            Some(fonts),
        );
    }

    // 3. Victory / Defeat Modal Overlay
    if outcome != MatchOutcome::Ongoing {
        let canvas = vec2(vscreen.width, vscreen.height);
        draw_modal_scrim(canvas, 0.58);
        pointer_over_hud = true;

        let modal_rect = Rect::new(canvas.x * 0.5 - 240.0, canvas.y * 0.5 - 120.0, 480.0, 240.0);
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
            Rect::new(modal_rect.x + 24.0, modal_rect.y + 30.0, modal_rect.w - 48.0, 48.0),
            36.0,
            title_color,
            TextAlign::Center,
            Some(fonts),
        );
        draw_ui_text_in_rect(
            &subtitle,
            Rect::new(modal_rect.x + 24.0, modal_rect.y + 88.0, modal_rect.w - 48.0, 32.0),
            17.0,
            theme.text,
            TextAlign::Center,
            Some(fonts),
        );

        let btn_rect = Rect::new(modal_rect.x + 120.0, modal_rect.y + 150.0, 240.0, 48.0);
        if draw_button_with_hint(
            btn_rect,
            "New Map",
            "[F5]",
            16.0,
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

    HudResult {
        commands,
        pointer_over_hud,
    }
}
