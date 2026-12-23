use coffeebean::toolkit::prelude::*;

use crate::config::MatchSettings;
use crate::map::grid::{MapGrid, RegionId, format_tile_label};
use crate::sim::army::NationState;
use crate::sim::ecs::UnitPools;
use crate::sim::rules::MatchOutcome;
use crate::ui::army_dock::draw_army_dock;
use crate::ui::army_panel::{draw_enemy_army_panel, draw_friendly_army_panel};
use crate::ui::icons::IconAtlas;
use crate::ui::modal::{draw_controls_modal, draw_outcome_modal, draw_pause_menu_modal};
use crate::ui::nations_panel::draw_nations_panel;
use crate::ui::province_panel::draw_province_panel;
pub use crate::ui::selection::{HudCommand, HudOverlay, HudUiState, InspectorTarget};
use crate::ui::top_bar::draw_top_bar;

const DOCK_LOGICAL_W: f32 = 244.0;
const ARMY_DETAILS_LOGICAL_W: f32 = 540.0;
const DECK_LOGICAL_H: f32 = 122.0;
const DECK_GAP_LOGICAL: f32 = 2.0;

const INSPECTOR_LOGICAL_W: f32 = 430.0;
const INSPECTOR_LOGICAL_H: f32 = 154.0;

pub struct HudResult {
    pub commands: Vec<HudCommand>,
    pub pointer_over_hud: bool,
}

fn draw_hover_readout_chip(
    ui: &UiScale,
    map: &MapGrid,
    hovered_region: Option<RegionId>,
    hovered_cell: Option<(usize, usize)>,
    fonts: &FontRegistry,
    theme: &UiTheme,
) -> Option<Rect> {
    let tile_label = hovered_cell.map(|(cx, cy)| {
        let c = map.cell(cx, cy);
        format_tile_label(c.terrain, c.overlay)
    });
    let hover_text = match (hovered_region, tile_label) {
        (Some(rid), Some(tile)) => format!("R{} | {}", rid, tile),
        (Some(rid), None) => format!("R{}", rid),
        (None, Some(tile)) => tile,
        (None, None) => return None,
    };

    let w = (fonts.measure_text(&hover_text, ui.font(12.5)).width + ui.px(20.0))
        .max(ui.px(88.0));
    let h = ui.px(28.0);
    let rect = Rect::new(
        ui.screen_width - ui.px(12.0) - w,
        ui.screen_height - ui.px(12.0) - h,
        w,
        h,
    );
    draw_panel(
        rect,
        &PanelStyle {
            bg_color: Color::from_rgba(17, 19, 26, 232),
            border_color: Color::new(
                theme.panel.border_color.r,
                theme.panel.border_color.g,
                theme.panel.border_color.b,
                0.7,
            ),
            border_thickness: 1.0,
            shadow_offset: Vec2::ZERO,
            shadow_color: BLANK,
            decor: FrameDecor::Plain,
        },
    );
    draw_ui_text_in_rect(
        &hover_text,
        rect,
        ui.font(12.5),
        theme.text_muted,
        TextAlign::Center,
        Some(fonts),
    );
    Some(rect)
}

/// Composes the native-resolution, `UiScale`-driven HUD:
/// top economy bar, right-side nation standings, bottom-left inspector (Province / Enemy Army),
/// bottom-center active Army deck, bottom-right hover readout, tooltips, and modal overlays.
#[allow(clippy::too_many_arguments)]
pub fn draw_war_room_hud(
    ui: &UiScale,
    settings: &MatchSettings,
    map: &MapGrid,
    nations: &[NationState],
    pools: &UnitPools,
    player_faction: usize,
    hud_state: &HudUiState,
    hovered_region: Option<RegionId>,
    hovered_cell: Option<(usize, usize)>,
    outcome: MatchOutcome,
    manual_paused: bool,
    debug_overlay: bool,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
) -> HudResult {
    let input = UiInput::from_screen();
    let mut commands = Vec::new();
    let modal_open = outcome != MatchOutcome::Ongoing || hud_state.overlay != HudOverlay::None;
    let hud_input = input.mask(modal_open);
    let sim_paused = hud_state.is_sim_paused(manual_paused);

    let mut tooltip_style = theme.tooltip;
    tooltip_style.font_size = ui.font(12.5);
    let mut tooltip = Tooltip::new()
        .with_style(tooltip_style)
        .with_max_width(ui.px(290.0));

    let player = &nations[player_faction];

    // 1. Top Economy & Match Bar
    let top_rect = draw_top_bar(
        ui,
        settings.seed,
        map,
        player,
        sim_paused,
        hud_state.overlay == HudOverlay::ControlsHelp,
        debug_overlay,
        hud_input,
        icons,
        fonts,
        theme,
        &mut tooltip,
        &mut commands,
    );

    // 2. Right-Side Vertical Nations Standings
    let nations_rect = draw_nations_panel(
        ui,
        top_rect,
        map,
        nations,
        player_faction,
        hud_state.nations_collapsed,
        hud_input,
        icons,
        fonts,
        theme,
        &mut tooltip,
        &mut commands,
    );

    // 3. Bottom-Left Inspector (Province or Enemy Army)
    let margin_px = ui.px(12.0);
    let gap_px = ui.px(12.0);
    let has_inspector = match hud_state.selection.inspector {
        InspectorTarget::None => false,
        InspectorTarget::Province(rid) => (rid as usize) < map.regions.len(),
        InspectorTarget::EnemyArmy { faction, army_idx } => nations
            .get(faction.index())
            .is_some_and(|n| n.alive && army_idx < n.armies.len()),
    };

    let mut inspector_rect: Option<Rect> = None;
    if has_inspector {
        let max_insp_w = (ui.screen_width * 0.36).max(ui.px(320.0));
        let insp_w = ui.px(INSPECTOR_LOGICAL_W).min(max_insp_w);
        let insp_h = ui.px(INSPECTOR_LOGICAL_H);
        let rect = Rect::new(
            margin_px,
            ui.screen_height - margin_px - insp_h,
            insp_w,
            insp_h,
        );
        draw_panel(rect, &theme.panel);
        match hud_state.selection.inspector {
            InspectorTarget::None => {}
            InspectorTarget::Province(region_id) => {
                draw_province_panel(
                    rect,
                    ui,
                    map,
                    pools,
                    player,
                    region_id,
                    hud_input,
                    icons,
                    fonts,
                    theme,
                    &mut tooltip,
                    &mut commands,
                );
            }
            InspectorTarget::EnemyArmy { faction, army_idx } => {
                if let Some(enemy) = nations.get(faction.index()) {
                    draw_enemy_army_panel(
                        rect,
                        ui,
                        map,
                        pools,
                        enemy,
                        army_idx,
                        debug_overlay,
                        hud_input,
                        icons,
                        fonts,
                        theme,
                        &mut tooltip,
                        &mut commands,
                    );
                }
            }
        }
        inspector_rect = Some(rect);
    }

    // 4. Bottom-Center Active Army Command Deck (shifts cleanly right if viewport is narrow)
    let raw_deck_w = ui.px(DOCK_LOGICAL_W + DECK_GAP_LOGICAL + ARMY_DETAILS_LOGICAL_W);
    let deck_h = ui.px(DECK_LOGICAL_H);
    let min_x = inspector_rect
        .map(|r| r.x + r.w + gap_px)
        .unwrap_or(margin_px);
    let avail_w = (ui.screen_width - margin_px - min_x).max(ui.px(DOCK_LOGICAL_W));
    let deck_w = raw_deck_w.min(avail_w);
    let centered_x = (ui.screen_width - deck_w) * 0.5;
    let deck_x = centered_x.max(min_x).min((ui.screen_width - margin_px - deck_w).max(margin_px));
    let deck_rect = Rect::new(
        deck_x,
        ui.screen_height - margin_px - deck_h,
        deck_w,
        deck_h,
    );
    draw_panel(deck_rect, &theme.panel);

    let dock_w = ui.px(DOCK_LOGICAL_W).min(deck_rect.w * 0.42);
    let dock_rect = Rect::new(deck_rect.x, deck_rect.y, dock_w, deck_rect.h);
    draw_army_dock(
        dock_rect,
        ui,
        player,
        hud_state.selection,
        hud_input,
        icons,
        fonts,
        theme,
        &mut tooltip,
        &mut commands,
    );

    if deck_rect.w > dock_w + ui.px(60.0) {
        let sep_x = dock_rect.x + dock_rect.w;
        draw_line(
            sep_x,
            deck_rect.y + ui.px(12.0),
            sep_x,
            deck_rect.y + deck_rect.h - ui.px(12.0),
            1.0,
            theme.panel.border_color,
        );
        let ctx_rect = Rect::new(
            sep_x + ui.px(DECK_GAP_LOGICAL),
            deck_rect.y,
            deck_rect.w - dock_w - ui.px(DECK_GAP_LOGICAL),
            deck_rect.h,
        );
        draw_friendly_army_panel(
            ctx_rect,
            ui,
            map,
            pools,
            player,
            hud_state.selection.active_army,
            hud_input,
            icons,
            fonts,
            theme,
            &mut tooltip,
            &mut commands,
        );
    }

    // 5. Bottom-Right Hover Readout Chip (only if clear of the deck)
    let hover_chip_rect = if !modal_open {
        let candidate = draw_hover_readout_chip(
            ui,
            map,
            hovered_region,
            hovered_cell,
            fonts,
            theme,
        );
        candidate.filter(|r| !r.overlaps(&deck_rect))
    } else {
        None
    };

    let mut pointer_over_hud = top_rect.contains(input.mouse_pos)
        || nations_rect.contains(input.mouse_pos)
        || deck_rect.contains(input.mouse_pos)
        || inspector_rect.is_some_and(|r| r.contains(input.mouse_pos))
        || hover_chip_rect.is_some_and(|r| r.contains(input.mouse_pos));

    // 6. Deferred Tooltips (drawn beneath modals, above HUD panels)
    if !modal_open {
        tooltip.draw(fonts, vec2(ui.screen_width, ui.screen_height));
    }

    // 7. Modal Overlays (Match Outcome > Controls Help > Pause Menu)
    if outcome != MatchOutcome::Ongoing {
        pointer_over_hud = true;
        draw_outcome_modal(ui, outcome, input, fonts, theme, &mut commands);
    } else {
        match hud_state.overlay {
            HudOverlay::None => {}
            HudOverlay::ControlsHelp => {
                pointer_over_hud = true;
                draw_controls_modal(ui, input, fonts, theme, &mut commands);
            }
            HudOverlay::PauseMenu => {
                pointer_over_hud = true;
                draw_pause_menu_modal(ui, settings, input, fonts, theme, &mut commands);
            }
        }
    }

    HudResult {
        commands,
        pointer_over_hud,
    }
}
