use coffeebean::toolkit::prelude::*;

use crate::map::grid::{MapGrid, RegionId};
use crate::sim::ai::MatchOutcome;
use crate::sim::army::NationState;
use crate::sim::ecs::UnitPools;
use crate::ui::army_dock::draw_army_dock;
use crate::ui::army_panel::{draw_enemy_army_panel, draw_friendly_army_panel};
use crate::ui::modal::draw_outcome_modal;
use crate::ui::province_panel::draw_province_panel;
pub use crate::ui::selection::{HudCommand, Selection};
use crate::ui::top_bar::draw_top_bar;

const DOCK_LOGICAL_W: f32 = 220.0;
const CONTEXT_LOGICAL_W: f32 = 760.0;
const DECK_LOGICAL_H: f32 = 116.0;
const DECK_GAP_LOGICAL: f32 = 2.0;

pub struct HudResult {
    pub commands: Vec<HudCommand>,
    pub pointer_over_hud: bool,
}

/// Thin coordinator that composes the native-resolution, `UiScale`-driven HUD:
/// top economy bar, anchored bottom-center command deck (Army dock + context panel),
/// and Victory/Defeat modal overlay.
#[allow(clippy::too_many_arguments)]
pub fn draw_war_room_hud(
    ui: &UiScale,
    seed: u64,
    map: &MapGrid,
    nations: &[NationState],
    pools: &UnitPools,
    player_faction: usize,
    selection: Selection,
    hovered_region: Option<RegionId>,
    hovered_cell: Option<(usize, usize)>,
    outcome: MatchOutcome,
    paused: bool,
    debug_overlay: bool,
    fonts: &FontRegistry,
    theme: &UiTheme,
) -> HudResult {
    let input = UiInput::from_screen();
    let mut commands = Vec::new();
    let blocked = outcome != MatchOutcome::Ongoing;
    let bar_input = input.mask(blocked);

    // 1. Top Bar
    let top_rect = draw_top_bar(
        ui,
        seed,
        map,
        nations,
        player_faction,
        hovered_region,
        hovered_cell,
        paused,
        debug_overlay,
        fonts,
        theme,
    );

    // 2. Anchored Bottom-Center Command Deck
    let player = &nations[player_faction];
    let has_context = selection != Selection::None;
    let raw_logical_w = if has_context {
        DOCK_LOGICAL_W + DECK_GAP_LOGICAL + CONTEXT_LOGICAL_W
    } else {
        DOCK_LOGICAL_W
    };
    let max_logical_w = ((ui.screen_width - ui.px(24.0)) / ui.scale).max(DOCK_LOGICAL_W);
    let total_logical_w = raw_logical_w.min(max_logical_w);
    let deck_rect = ui.rect_at(
        UiAnchor::BottomCenter,
        vec2(0.0, -12.0),
        total_logical_w,
        DECK_LOGICAL_H,
    );
    draw_panel(deck_rect, &theme.panel);

    let dock_w = ui.px(DOCK_LOGICAL_W).min(deck_rect.w);
    let dock_rect = Rect::new(deck_rect.x, deck_rect.y, dock_w, deck_rect.h);
    draw_army_dock(
        dock_rect,
        ui,
        player,
        selection,
        bar_input,
        fonts,
        theme,
        &mut commands,
    );

    if has_context && deck_rect.w > dock_w + ui.px(40.0) {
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
        match selection {
            Selection::None => {}
            Selection::FriendlyArmy(army_idx) => {
                draw_friendly_army_panel(
                    ctx_rect,
                    ui,
                    map,
                    pools,
                    player,
                    army_idx,
                    bar_input,
                    fonts,
                    theme,
                    &mut commands,
                );
            }
            Selection::EnemyArmy { faction, army_idx } => {
                if let Some(enemy) = nations.get(faction.index())
                    && enemy.alive
                {
                    draw_enemy_army_panel(
                        ctx_rect, ui, map, pools, enemy, army_idx, fonts, theme,
                    );
                }
            }
            Selection::Province(region_id) => {
                draw_province_panel(
                    ctx_rect,
                    ui,
                    map,
                    player,
                    region_id,
                    bar_input,
                    fonts,
                    theme,
                    &mut commands,
                );
            }
        }
    }

    let mut pointer_over_hud =
        top_rect.contains(input.mouse_pos) || deck_rect.contains(input.mouse_pos);

    // 3. Victory / Defeat Modal Overlay
    if outcome != MatchOutcome::Ongoing {
        pointer_over_hud = true;
        draw_outcome_modal(ui, outcome, input, fonts, theme, &mut commands);
    }

    HudResult {
        commands,
        pointer_over_hud,
    }
}
