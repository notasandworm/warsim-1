use coffeebean::toolkit::prelude::*;

use crate::map::grid::{MapGrid, accent_color};
use crate::sim::army::NationState;
use crate::ui::icons::{IconAtlas, IconId};
use crate::ui::selection::HudCommand;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NationStanding {
    pub faction_idx: usize,
    pub alive: bool,
    pub region_count: usize,
    pub capital_world: Vec2,
}

/// Computes sorted nation standings: alive nations first, then by owned province count
/// descending, with deterministic faction-index tie breaking.
pub fn sorted_nation_standings(map: &MapGrid, nations: &[NationState]) -> Vec<NationStanding> {
    let mut region_counts = vec![0usize; nations.len()];
    for r in &map.regions {
        if let Some(owner) = r.owner
            && owner.index() < nations.len()
        {
            region_counts[owner.index()] += 1;
        }
    }

    let mut standings: Vec<NationStanding> = nations
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let cap_world = map
                .regions
                .get(n.capital_region as usize)
                .map_or(Vec2::ZERO, |r| r.center_world);
            NationStanding {
                faction_idx: i,
                alive: n.alive,
                region_count: region_counts[i],
                capital_world: cap_world,
            }
        })
        .collect();

    standings.sort_by(|a, b| {
        b.alive
            .cmp(&a.alive)
            .then_with(|| b.region_count.cmp(&a.region_count))
            .then_with(|| a.faction_idx.cmp(&b.faction_idx))
    });
    standings
}

/// Draws the vertical Nations standings panel anchored below the top bar on the right edge.
/// Returns its bounding rectangle for HUD input masking.
#[allow(clippy::too_many_arguments)]
pub fn draw_nations_panel(
    ui: &UiScale,
    top_rect: Rect,
    map: &MapGrid,
    nations: &[NationState],
    player_faction: usize,
    collapsed: bool,
    input: UiInput,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
    tooltip: &mut Tooltip,
    commands: &mut Vec<HudCommand>,
) -> Rect {
    let standings = sorted_nation_standings(map, nations);
    let alive_count = standings.iter().filter(|s| s.alive).count();

    let panel_w = ui.px(214.0).min(ui.screen_width - ui.px(24.0));
    let header_h = ui.px(30.0);
    let row_h = ui.px(25.0);
    let row_gap = ui.px(3.0);
    let body_pad = ui.px(8.0);

    let panel_h = if collapsed {
        header_h + ui.px(4.0)
    } else {
        let rows_h = standings.len() as f32 * row_h
            + standings.len().saturating_sub(1) as f32 * row_gap;
        header_h + body_pad + rows_h + ui.px(8.0)
    };

    let panel_x = top_rect.x + top_rect.w - panel_w;
    let panel_y = top_rect.y + top_rect.h + ui.px(10.0);
    let panel_rect = Rect::new(panel_x, panel_y, panel_w, panel_h);
    draw_panel(panel_rect, &theme.panel);

    // Header row with collapse toggle.
    let header_rect = Rect::new(panel_x, panel_y, panel_w, header_h);
    let title = format!("NATIONS ({}/{})", alive_count, standings.len());
    draw_ui_text_in_rect(
        &title,
        Rect::new(
            header_rect.x + ui.px(12.0),
            header_rect.y + ui.px(2.0),
            header_rect.w - ui.px(46.0),
            header_rect.h,
        ),
        ui.font(12.0),
        theme.accent,
        TextAlign::Left,
        Some(fonts),
    );

    let toggle_size = ui.px(22.0);
    let toggle_rect = Rect::new(
        header_rect.x + header_rect.w - toggle_size - ui.px(11.0),
        header_rect.y + (header_h - toggle_size) * 0.5 + ui.px(2.0),
        toggle_size,
        toggle_size,
    );
    let toggle_label = if collapsed { "<" } else { "v" };
    let toggle_resp = draw_button(
        toggle_rect,
        toggle_label,
        ui.font(12.0),
        &theme.button,
        Some(fonts),
        input,
        true,
    );
    if toggle_resp.clicked {
        commands.push(HudCommand::ToggleNationsCollapsed);
    }
    if toggle_resp.hovered {
        tooltip.show(
            if collapsed {
                "Expand nation standings"
            } else {
                "Collapse nation standings"
            },
            input,
        );
    }

    if collapsed {
        return panel_rect;
    }

    draw_line(
        panel_x + ui.px(10.0),
        panel_y + header_h,
        panel_x + panel_w - ui.px(10.0),
        panel_y + header_h,
        1.0,
        Color::new(theme.panel.border_color.r, theme.panel.border_color.g, theme.panel.border_color.b, 0.45),
    );

    let mut ry = panel_y + header_h + ui.px(6.0);
    let row_x = panel_x + ui.px(8.0);
    let row_w = panel_w - ui.px(16.0);

    for standing in &standings {
        let nation = &nations[standing.faction_idx];
        let is_player = standing.faction_idx == player_faction;
        let color = accent_color(Some(nation.faction));
        let row_rect = Rect::new(row_x, ry, row_w, row_h);
        let resp = ButtonResponse::check(row_rect, input, standing.alive);

        let bg = if !standing.alive {
            Color::from_rgba(14, 15, 20, 175)
        } else if resp.pressed {
            theme.button.pressed_color
        } else if resp.hovered {
            theme.button.hover_color
        } else if is_player {
            Color::from_rgba(44, 38, 24, 225)
        } else {
            Color::from_rgba(18, 20, 27, 220)
        };
        let border = if !standing.alive {
            Color::from_rgba(68, 66, 64, 140)
        } else if is_player {
            theme.accent
        } else if resp.hovered {
            color
        } else {
            Color::new(color.r, color.g, color.b, 0.6)
        };

        draw_panel(
            row_rect,
            &PanelStyle {
                bg_color: bg,
                border_color: border,
                border_thickness: if is_player { 1.5 } else { 1.0 },
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );

        let icon_size = ui.px(14.0);
        let icon_rect = Rect::new(
            row_rect.x + ui.px(7.0),
            row_rect.y + (row_rect.h - icon_size) * 0.5,
            icon_size,
            icon_size,
        );
        if standing.alive {
            let swatch = ui.px(10.0);
            draw_rectangle(
                row_rect.x + ui.px(8.0),
                row_rect.y + (row_rect.h - swatch) * 0.5,
                swatch,
                swatch,
                color,
            );
            if is_player && let Some(atlas) = icons {
                atlas.draw(
                    IconId::Crown,
                    Rect::new(
                        row_rect.x + ui.px(22.0),
                        row_rect.y + (row_rect.h - icon_size) * 0.5,
                        icon_size,
                        icon_size,
                    ),
                    WHITE,
                );
            }
        } else if let Some(atlas) = icons {
            atlas.draw(IconId::Skull, icon_rect, Color::from_rgba(155, 155, 155, 190));
        } else {
            draw_ui_text_in_rect(
                "X",
                icon_rect,
                ui.font(11.0),
                theme.text_muted,
                TextAlign::Center,
                Some(fonts),
            );
        }

        let name_x = if standing.alive && is_player && icons.is_some() {
            row_rect.x + ui.px(40.0)
        } else {
            row_rect.x + ui.px(26.0)
        };
        let count_w = ui.px(42.0);
        let name_text = if is_player {
            format!("{} (You)", nation.faction.name())
        } else {
            nation.faction.name().to_string()
        };
        let text_color = if standing.alive {
            theme.text
        } else {
            theme.text_muted
        };
        draw_ui_text_in_rect(
            &name_text,
            Rect::new(
                name_x,
                row_rect.y,
                (row_rect.x + row_rect.w - count_w - name_x).max(ui.px(40.0)),
                row_rect.h,
            ),
            ui.font(12.5),
            text_color,
            TextAlign::Left,
            Some(fonts),
        );

        let right_text = if standing.alive {
            format!("{}", standing.region_count)
        } else {
            "OUT".to_string()
        };
        draw_ui_text_in_rect(
            &right_text,
            Rect::new(
                row_rect.x + row_rect.w - count_w - ui.px(6.0),
                row_rect.y,
                count_w,
                row_rect.h,
            ),
            ui.font(12.0),
            if standing.alive {
                theme.accent
            } else {
                theme.text_muted
            },
            TextAlign::Right,
            Some(fonts),
        );

        if resp.clicked {
            commands.push(HudCommand::PanCameraTo(standing.capital_world));
        }
        if resp.hovered {
            tooltip.show(
                TooltipContent::titled(
                    nation.faction.name(),
                    color,
                    format!(
                        "{} provinces owned.\nClick to center camera on capital.",
                        standing.region_count
                    ),
                ),
                input,
            );
        }

        ry += row_h + row_gap;
    }

    panel_rect
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::grid::FactionId;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::init_nations;

    #[test]
    fn test_sorted_nation_standings_ranks_alive_by_regions_and_eliminated_last() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);

        // Give faction 2 extra neutral regions so it leads, and eliminate faction 1 even if it had more.
        let neutrals: Vec<u16> = map
            .regions
            .iter()
            .filter(|r| r.owner.is_none())
            .map(|r| r.id)
            .take(5)
            .collect();
        for &rid in &neutrals[0..3] {
            map.region_mut(rid).owner = Some(FactionId(2));
        }
        for &rid in &neutrals[3..5] {
            map.region_mut(rid).owner = Some(FactionId(1));
        }
        nations[1].alive = false;

        let standings = sorted_nation_standings(&map, &nations);
        assert_eq!(standings[0].faction_idx, 2);
        assert!(standings[0].alive);
        assert_eq!(standings.last().unwrap().faction_idx, 1);
        assert!(!standings.last().unwrap().alive);
    }
}
