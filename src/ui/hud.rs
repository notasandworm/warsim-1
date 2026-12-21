use coffeebean::toolkit::prelude::*;

use crate::map::grid::{MapGrid, RegionId, RegionKind, accent_color};
use crate::sim::ai::MatchOutcome;
use crate::sim::army::NationState;
use crate::sim::ecs::UnitKind;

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
    AdjustWanted {
        army_idx: usize,
        kind: UnitKind,
        delta_squads: i32,
    },
    AssignUnassigned {
        army_idx: usize,
    },
    RetreatArmy {
        army_idx: usize,
    },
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
    selected_army: usize,
    hovered_region: Option<RegionId>,
    outcome: MatchOutcome,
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
        .filter(|r| {
            r.kind == RegionKind::Mine && r.owner == Some(player.faction) && r.supplied
        })
        .count();
    let cutoff_mines = map
        .regions
        .iter()
        .filter(|r| {
            r.kind == RegionKind::Mine && r.owner == Some(player.faction) && !r.supplied
        })
        .count();

    let mine_text = if cutoff_mines > 0 {
        format!("Mines: {} ({} CUT)", active_mines, cutoff_mines)
    } else {
        format!("Mines: {}", active_mines)
    };

    let stats_text = format!(
        "WAR-1  |  Seed {}  |  Gold: {:.0} (+{:.1}/s)  |  Pop: {}/{}  |  {}",
        seed, player.gold, player.last_income_per_sec, player.pop_used, player.pop_cap, mine_text
    );
    draw_ui_text_in_rect(
        &stats_text,
        Rect::new(TOP_BAR_RECT.x + 18.0, TOP_BAR_RECT.y, 760.0, TOP_BAR_RECT.h),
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
        draw_rectangle(rect.x + 8.0, rect.y + 9.0, 12.0, 12.0, if nation.alive { color } else { GRAY });
        draw_ui_text_in_rect(
            &label,
            Rect::new(rect.x + 26.0, rect.y, rect.w - 30.0, rect.h),
            13.0,
            if nation.alive { theme.text } else { theme.text_muted },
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
        format!(
            "R{} ({}) | {} | {} | HP {:.0}/{:.0}",
            reg.id,
            reg.kind.name(),
            owner_str,
            sup_str,
            reg.stronghold_hp,
            reg.stronghold_max_hp
        )
    } else {
        "Right-click region to order Army".to_string()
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
    let army = &player.armies[selected_army];

    // Army 1 / Army 2 tabs
    for a_idx in 0..player.armies.len().min(2) {
        let a = &player.armies[a_idx];
        let tab_rect = Rect::new(
            BOTTOM_BAR_RECT.x + 20.0,
            BOTTOM_BAR_RECT.y + 16.0 + a_idx as f32 * 48.0,
            230.0,
            40.0,
        );
        let label = format!("Army {} ({}/{}) R{}", a_idx + 1, a.current.total(), a.wanted.total(), a.banner_region);
        let hint = format!("[{}]", a_idx + 1);
        let style = if selected_army == a_idx {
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

    // Sw / Sp / Ar current / wanted strip with +/- buttons
    let kinds = [
        (UnitKind::Swordsman, "Sw", "[Q]"),
        (UnitKind::Spearman, "Sp", "[W]"),
        (UnitKind::Archer, "Ar", "[E]"),
    ];
    let mut card_x = BOTTOM_BAR_RECT.x + 280.0;
    for (kind, name, hint) in kinds {
        let card_rect = Rect::new(card_x, BOTTOM_BAR_RECT.y + 16.0, 224.0, 90.0);
        draw_panel(
            card_rect,
            &PanelStyle {
                bg_color: Color::from_rgba(14, 16, 22, 240),
                border_color: theme.panel.border_color,
                border_thickness: 1.0,
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );

        let header = format!("{}  {}", name, hint);
        draw_ui_text_in_rect(
            &header,
            Rect::new(card_rect.x + 12.0, card_rect.y + 6.0, card_rect.w - 24.0, 24.0),
            14.0,
            theme.text_muted,
            TextAlign::Center,
            Some(fonts),
        );

        let cur = army.current.get(kind);
        let want = army.wanted.get(kind);
        let count_text = format!("{} / {}", cur, want);
        draw_ui_text_in_rect(
            &count_text,
            Rect::new(card_rect.x + 56.0, card_rect.y + 38.0, card_rect.w - 112.0, 38.0),
            20.0,
            theme.text,
            TextAlign::CenterXY,
            Some(fonts),
        );

        let minus_rect = Rect::new(card_rect.x + 12.0, card_rect.y + 39.0, 38.0, 36.0);
        let plus_rect = Rect::new(card_rect.x + card_rect.w - 50.0, card_rect.y + 39.0, 38.0, 36.0);
        if draw_button(
            minus_rect,
            "-",
            20.0,
            &theme.button,
            Some(fonts),
            bar_input,
            player.alive && want > 0,
        )
        .clicked
        {
            commands.push(HudCommand::AdjustWanted {
                army_idx: selected_army,
                kind,
                delta_squads: -1,
            });
        }
        if draw_button(
            plus_rect,
            "+",
            20.0,
            &theme.button,
            Some(fonts),
            bar_input,
            player.alive,
        )
        .clicked
        {
            commands.push(HudCommand::AdjustWanted {
                army_idx: selected_army,
                kind,
                delta_squads: 1,
            });
        }

        card_x += 242.0;
    }

    // Action buttons: Assign Unassigned [A] and Retreat [R]
    let reserve_total = player.reserve.total();
    let assign_rect = Rect::new(BOTTOM_BAR_RECT.x + 1020.0, BOTTOM_BAR_RECT.y + 18.0, 396.0, 40.0);
    let assign_label = format!("Assign Unassigned ({})", reserve_total);
    if draw_button_with_hint(
        assign_rect,
        &assign_label,
        "[A]",
        15.0,
        theme.text_muted,
        &theme.button,
        Some(fonts),
        bar_input,
        player.alive && reserve_total > 0,
    )
    .clicked
    {
        commands.push(HudCommand::AssignUnassigned {
            army_idx: selected_army,
        });
    }

    let can_retreat = player.alive && army.banner_region != player.capital_region;
    let retreat_rect = Rect::new(BOTTOM_BAR_RECT.x + 1020.0, BOTTOM_BAR_RECT.y + 66.0, 396.0, 40.0);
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
    {
        commands.push(HudCommand::RetreatArmy {
            army_idx: selected_army,
        });
    }

    let mut pointer_over_hud =
        TOP_BAR_RECT.contains(input.mouse_pos) || BOTTOM_BAR_RECT.contains(input.mouse_pos);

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
