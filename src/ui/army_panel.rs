use coffeebean::toolkit::prelude::*;

use crate::balance::{MAX_ARMIES, POP_CAP_SOFT_MAX, SPLIT_MIN_SOLDIERS, TERRAIN_EFFECT_SCALE};
use crate::map::grid::{FactionId, MapGrid, Terrain, TileOverlay, accent_color};
use crate::sim::army::{
    ArmyOrder, ArmyStance, NationState, can_split_army, is_army_actively_reinforcing,
    reinforce_speed_mult,
};
use crate::sim::ecs::UnitPools;
use crate::sim::effects::{StatusKind, format_terrain_effects};
use crate::ui::icons::{IconAtlas, IconId};
use crate::ui::selection::{
    HudCommand, compute_army_breakdown, compute_army_terrain_summary,
};

fn format_order_summary(order: ArmyOrder, physical_region: u16, embarked: bool) -> String {
    match order {
        ArmyOrder::Region(rid) => {
            if embarked {
                format!("Sailing to R{}", rid)
            } else if rid == physical_region {
                format!("Holding R{}", rid)
            } else {
                format!("Marching to R{}", rid)
            }
        }
        ArmyOrder::Intercept {
            target_faction,
            target_army,
        } => format!(
            "Intercept {} Army {}",
            target_faction.name(),
            target_army + 1
        ),
        ArmyOrder::Merge { target_army } => format!("Merging with Army {}", target_army + 1),
    }
}

fn format_breakdown_text(
    map: &MapGrid,
    pools: &UnitPools,
    faction: FactionId,
    army_idx: usize,
) -> String {
    let b = compute_army_breakdown(map, pools, faction, army_idx);
    format!(
        "{} March  |  {} Fight  |  {} Sea",
        b.marching, b.fighting, b.embarked
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_badge(
    rect: Rect,
    text: &str,
    font_size: f32,
    text_color: Color,
    border_color: Color,
    icon: Option<IconId>,
    icons: Option<&IconAtlas>,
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
    let icon_pad = if let (Some(id), Some(atlas)) = (icon, icons) {
        let sz = (rect.h - 4.0).max(10.0);
        atlas.draw(id, Rect::new(rect.x + 5.0, rect.y + (rect.h - sz) * 0.5, sz, sz), WHITE);
        sz + 5.0
    } else {
        0.0
    };
    draw_ui_text_in_rect(
        text,
        Rect::new(
            rect.x + icon_pad,
            rect.y,
            (rect.w - icon_pad).max(10.0),
            rect.h,
        ),
        font_size,
        text_color,
        TextAlign::Center,
        Some(fonts),
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_terrain_pills(
    map: &MapGrid,
    pools: &UnitPools,
    faction: FactionId,
    army_idx: usize,
    mut pill_x: f32,
    y: f32,
    h: f32,
    max_right: f32,
    ui: &UiScale,
    input: UiInput,
    fonts: &FontRegistry,
    tooltip: &mut Tooltip,
) {
    let summary = compute_army_terrain_summary(map, pools, faction, army_idx);
    let forest_fx = format_terrain_effects(Terrain::Forest, None, TERRAIN_EFFECT_SCALE);
    let hills_fx = format_terrain_effects(Terrain::Hills, None, TERRAIN_EFFECT_SCALE);
    let road_fx =
        format_terrain_effects(Terrain::Plains, Some(TileOverlay::Road), TERRAIN_EFFECT_SCALE);

    let candidates = [
        (
            summary.forest,
            "Forest",
            Color::from_rgba(128, 212, 136, 255),
            forest_fx,
        ),
        (
            summary.hills,
            "Hills",
            Color::from_rgba(228, 198, 124, 255),
            hills_fx,
        ),
        (
            summary.road,
            "Road",
            Color::from_rgba(210, 178, 136, 255),
            road_fx,
        ),
    ];

    for (count, label, col, effects) in candidates {
        if count == 0 || effects.is_empty() {
            continue;
        }
        let pw = fonts.measure_text(label, ui.font(10.5)).width + ui.px(12.0);
        if pill_x + pw > max_right {
            break;
        }
        let p_rect = Rect::new(pill_x, y, pw, h);
        draw_badge(p_rect, label, ui.font(10.5), col, col, None, None, fonts);
        if p_rect.contains(input.mouse_pos) {
            tooltip.show(format!("{label} ({count} soldiers): {effects}."), input);
        }
        pill_x += pw + ui.px(5.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_labeled_icon_button(
    rect: Rect,
    icon: IconId,
    label: &str,
    hint: Option<&str>,
    style: &ButtonStyle,
    enabled: bool,
    input: UiInput,
    ui: &UiScale,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
) -> ButtonResponse {
    if icons.is_none() {
        return if let Some(h) = hint {
            draw_button_with_hint(
                rect,
                label,
                h,
                ui.font(12.5),
                theme.text_muted,
                style,
                Some(fonts),
                input,
                enabled,
            )
        } else {
            draw_button(
                rect,
                label,
                ui.font(12.5),
                style,
                Some(fonts),
                input,
                enabled,
            )
        };
    }

    let resp = ButtonResponse::check(rect, input, enabled);
    let (fill, border, text_color) = if !enabled {
        (
            style.disabled_bg_color,
            style.disabled_border_color,
            style.disabled_text_color,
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

    let pad = ui.px(8.0);
    let sz = ui.px(16.0);
    if let Some(atlas) = icons {
        atlas.draw(
            icon,
            Rect::new(rect.x + pad, rect.y + (rect.h - sz) * 0.5, sz, sz),
            WHITE,
        );
    }
    let text_x = rect.x + pad + sz + ui.px(6.0);
    let hint_w = hint
        .map(|h| fonts.measure_text(h, ui.font(11.5)).width + ui.px(6.0))
        .unwrap_or(0.0);
    draw_ui_text_in_rect(
        label,
        Rect::new(
            text_x,
            rect.y,
            (rect.x + rect.w - pad - hint_w - text_x).max(ui.px(20.0)),
            rect.h,
        ),
        ui.font(12.5),
        text_color,
        TextAlign::Left,
        Some(fonts),
    );
    if let Some(h) = hint {
        draw_ui_text_in_rect(
            h,
            Rect::new(rect.x + rect.w - pad - hint_w, rect.y, hint_w, rect.h),
            ui.font(11.5),
            theme.text_muted,
            TextAlign::Right,
            Some(fonts),
        );
    }
    resp
}

/// Draws the bottom-center context panel for the active friendly Army, featuring a horizontal
/// Unit Card strip (`current / cap`) and Split / Merge / Stance controls.
#[allow(clippy::too_many_arguments)]
pub fn draw_friendly_army_panel(
    rect: Rect,
    ui: &UiScale,
    map: &MapGrid,
    pools: &UnitPools,
    player: &NationState,
    army_idx: usize,
    input: UiInput,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
    tooltip: &mut Tooltip,
    commands: &mut Vec<HudCommand>,
) {
    let Some(army) = player.armies.get(army_idx) else {
        return;
    };

    let pad = ui.px(12.0);
    let inner_x = rect.x + pad;
    let inner_w = (rect.w - pad * 2.0).max(ui.px(200.0));
    let faction_col = accent_color(Some(player.faction));

    // Top row: Header (`Army N (current / cap)`) + Supply/Reinforcement pill + Order.
    let header_y = rect.y + ui.px(8.0);
    let header_h = ui.px(24.0);
    let army_cap = army.card_cap_total();
    let title = format!("Army {} ({}/{})", army_idx + 1, army.current, army_cap);
    let title_w = fonts.measure_text(&title, ui.font(15.5)).width + ui.px(10.0);
    draw_ui_text_in_rect(
        &title,
        Rect::new(inner_x, header_y, title_w, header_h),
        ui.font(15.5),
        faction_col,
        TextAlign::Left,
        Some(fonts),
    );

    let actively_reinforcing = is_army_actively_reinforcing(player, army_idx);
    let tier_plus = match army.reinforce_tier {
        1 => "+",
        2 => "++",
        _ => "+++",
    };
    let (sup_label, sup_color, sup_icon) = if actively_reinforcing {
        let label = if army.reinforce_contested {
            "Reinforce +".to_string()
        } else {
            format!("Reinforce {}", tier_plus)
        };
        let color = if army.reinforce_contested {
            Color::from_rgba(232, 186, 86, 255)
        } else {
            Color::from_rgba(92, 224, 132, 255)
        };
        (label, color, None)
    } else if army.is_starving() {
        (
            "STARVING".to_string(),
            Color::from_rgba(255, 92, 82, 255),
            Some(IconId::Cutoff),
        )
    } else if army.is_mostly_embarked() {
        (
            "AT SEA".to_string(),
            Color::from_rgba(116, 212, 245, 255),
            None,
        )
    } else if army.is_cut_off() {
        (
            format!("CUT OFF ({:.0}s)", army.supply_reserve_sec.ceil()),
            Color::from_rgba(255, 130, 72, 255),
            Some(IconId::Cutoff),
        )
    } else if !army.can_reinforce() {
        let label = if army.physical_region != army.banner_region {
            "Supplied (Marching)".to_string()
        } else {
            "Supplied (Hostile)".to_string()
        };
        (
            label,
            Color::from_rgba(148, 210, 178, 255),
            None,
        )
    } else {
        (
            format!("Supplied {}", tier_plus),
            Color::from_rgba(92, 208, 132, 255),
            None,
        )
    };
    let sup_icon_extra = if sup_icon.is_some() && icons.is_some() {
        ui.px(18.0)
    } else {
        0.0
    };
    let sup_w = fonts.measure_text(&sup_label, ui.font(11.5)).width + ui.px(18.0) + sup_icon_extra;
    let sup_x = inner_x + title_w + ui.px(4.0);
    let sup_rect = Rect::new(sup_x, header_y + ui.px(2.0), sup_w, header_h - ui.px(4.0));
    draw_badge(
        sup_rect,
        &sup_label,
        ui.font(11.5),
        sup_color,
        sup_color,
        sup_icon,
        icons,
        fonts,
    );
    if sup_rect.contains(input.mouse_pos) {
        let straggler_note = if army.starving_soldiers > 0 && !army.is_starving() {
            format!(
                "\nNote: {} distant stragglers are starving out of supply.",
                army.starving_soldiers
            )
        } else {
            String::new()
        };
        let tip = if actively_reinforcing {
            let mult = reinforce_speed_mult(army.reinforce_tier, army.reinforce_contested);
            let reg = map.region(army.banner_region);
            let mut notes = Vec::new();
            if army.reinforce_contested {
                notes.push("Contested non-Capital (rate lowered)");
            } else {
                if reg.road_supplied {
                    notes.push("Connected Road");
                }
                if map.is_local_reinforce_hub(army.banner_region, player.faction) {
                    notes.push("Local Hub");
                }
                if notes.is_empty() {
                    notes.push("Base Supply");
                }
            }
            format!(
                "In-Field Reinforcement ({:.2}x speed): {}.\nTops up wounded Maniples here first, then spawns fresh squads.{}",
                mult,
                notes.join(" + "),
                straggler_note
            )
        } else if army.is_starving() {
            format!(
                "Starving: Supply reserve exhausted ({}).\nReconnect to Capital/Port supply or pull Banner back to owned land.",
                StatusKind::Starving.spec().format_effects()
            )
        } else if army.is_mostly_embarked() {
            let effects = StatusKind::Embarked.spec().format_effects();
            let effects_str = if effects.is_empty() {
                "transport boats at sea".to_string()
            } else {
                effects
            };
            format!(
                "At Sea: Embarked crossing water ({}, {:.0}s supply reserve remaining).\nLand on shore or capture a coastal province to build a Port.{}",
                effects_str, army.supply_reserve_sec, straggler_note
            )
        } else if army.is_cut_off() {
            format!(
                "Cut Off: Out of Capital/Port supply ({}, no reinforcements).\nReconnect before supply reserve runs out to avoid starvation attrition.",
                StatusKind::CutOff.spec().format_effects()
            )
        } else if !army.can_reinforce() {
            if army.physical_region != army.banner_region {
                format!(
                    "Supplied (Marching): Troops at R{} are in supply while marching toward R{}.\nField reinforcements resume when Banner stands on owned supplied land.{}",
                    army.physical_region, army.banner_region, straggler_note
                )
            } else {
                format!(
                    "Supplied (Hostile Territory): 1-hop offensive supply keeps soldiers at 100% combat strength.\nCapture this province or step back to owned supplied land to reinforce.{}",
                    straggler_note
                )
            }
        } else {
            format!(
                "Supplied ({}): Reinforcements paused by Card Cap, Pop Cap, Gold, or Build Queue.{}",
                tier_plus, straggler_note
            )
        };
        tooltip.show(tip, input);
    }

    let order_text = format_order_summary(
        army.order,
        army.physical_region,
        army.is_mostly_embarked(),
    );
    let order_x = sup_x + sup_w + ui.px(10.0);
    let order_w = (inner_x + inner_w - order_x).max(ui.px(70.0));
    draw_ui_text_in_rect(
        &order_text,
        Rect::new(order_x, header_y, order_w, header_h),
        ui.font(12.5),
        theme.text,
        TextAlign::Left,
        Some(fonts),
    );

    // Sub-row: Live unit breakdown + compact active status pills.
    let sub_y = header_y + header_h + ui.px(2.0);
    let sub_h = ui.px(16.0);
    let breakdown = format_breakdown_text(map, pools, player.faction, army_idx);
    let breakdown_w = fonts.measure_text(&breakdown, ui.font(11.5)).width + ui.px(8.0);
    draw_ui_text_in_rect(
        &breakdown,
        Rect::new(inner_x, sub_y, breakdown_w.min(inner_w), sub_h),
        ui.font(11.5),
        theme.text_muted,
        TextAlign::Left,
        Some(fonts),
    );
    let mut pill_x = inner_x + breakdown_w + ui.px(6.0);
    if army.disembarking_soldiers > 0 {
        let label = "Disembarking";
        let pw = fonts.measure_text(label, ui.font(10.5)).width + ui.px(12.0);
        if pill_x + pw <= inner_x + inner_w {
            let p_rect = Rect::new(pill_x, sub_y, pw, sub_h);
            let p_col = Color::from_rgba(120, 215, 245, 255);
            draw_badge(p_rect, label, ui.font(10.5), p_col, p_col, None, None, fonts);
            if p_rect.contains(input.mouse_pos) {
                tooltip.show(
                    format!(
                        "Disembarking ({} soldiers): {}.",
                        army.disembarking_soldiers,
                        StatusKind::Disembarking.spec().format_effects()
                    ),
                    input,
                );
            }
            pill_x += pw + ui.px(5.0);
        }
    }
    if army.starving_soldiers > 0 && !army.is_starving() {
        let label = "Stragglers Starving";
        let pw = fonts.measure_text(label, ui.font(10.5)).width + ui.px(12.0);
        if pill_x + pw <= inner_x + inner_w {
            let p_rect = Rect::new(pill_x, sub_y, pw, sub_h);
            let p_col = Color::from_rgba(255, 92, 82, 255);
            draw_badge(p_rect, label, ui.font(10.5), p_col, p_col, None, None, fonts);
            if p_rect.contains(input.mouse_pos) {
                tooltip.show(
                    format!(
                        "{} distant stragglers are starving out of supply ({}).",
                        army.starving_soldiers,
                        StatusKind::Starving.spec().format_effects()
                    ),
                    input,
                );
            }
            pill_x += pw + ui.px(5.0);
        }
    }
    draw_terrain_pills(
        map,
        pools,
        player.faction,
        army_idx,
        pill_x,
        sub_y,
        sub_h,
        inner_x + inner_w,
        ui,
        input,
        fonts,
        tooltip,
    );

    // Body row: Left = horizontal Unit Card strip, Right = Split/Merge + Stance + Cancel.
    let body_y = sub_y + sub_h + ui.px(4.0);
    let body_h = (rect.y + rect.h - ui.px(10.0) - body_y).max(ui.px(56.0));
    let actions_w = ui.px(184.0).min((inner_w * 0.42).max(ui.px(150.0)));
    let strip_w = (inner_w - actions_w - ui.px(12.0)).max(ui.px(120.0));

    let card_gap = ui.px(8.0);
    let card_w = ui.px(156.0).min(strip_w);
    let mut cx = inner_x;
    for card in &army.cards {
        if cx + card_w > inner_x + strip_w + 1.0 {
            break;
        }
        let card_rect = Rect::new(cx, body_y, card_w, body_h);
        let fill_ratio = if card.cap > 0 {
            (card.current as f32 / card.cap as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (bar_col, card_border) = if army.is_starving() {
            (
                Color::from_rgba(235, 92, 82, 255),
                Color::from_rgba(195, 86, 76, 220),
            )
        } else if army.is_cut_off() {
            (
                Color::from_rgba(245, 148, 76, 255),
                Color::from_rgba(210, 128, 70, 220),
            )
        } else if army.is_mostly_embarked() {
            (
                Color::from_rgba(116, 212, 245, 255),
                Color::from_rgba(92, 178, 210, 220),
            )
        } else if actively_reinforcing {
            (
                Color::from_rgba(92, 224, 132, 255),
                Color::from_rgba(88, 190, 122, 230),
            )
        } else {
            (faction_col, theme.panel.border_color)
        };

        draw_panel(
            card_rect,
            &PanelStyle {
                bg_color: Color::from_rgba(22, 26, 35, 235),
                border_color: card_border,
                border_thickness: 1.5,
                shadow_offset: Vec2::ZERO,
                shadow_color: BLANK,
                decor: FrameDecor::Plain,
            },
        );

        let c_pad = ui.px(8.0);
        let c_inner_x = card_rect.x + c_pad;
        let c_inner_w = (card_rect.w - c_pad * 2.0).max(ui.px(40.0));
        let top_h = ui.px(20.0);
        let icon_sz = ui.px(15.0);
        let mut name_x = c_inner_x;
        if let Some(atlas) = icons {
            atlas.draw(
                IconId::Soldier,
                Rect::new(
                    c_inner_x,
                    card_rect.y + ui.px(5.0) + (top_h - icon_sz) * 0.5,
                    icon_sz,
                    icon_sz,
                ),
                WHITE,
            );
            name_x += icon_sz + ui.px(5.0);
        }
        draw_ui_text_in_rect(
            card.kind.display_name(),
            Rect::new(
                name_x,
                card_rect.y + ui.px(5.0),
                (c_inner_x + c_inner_w - name_x).max(ui.px(30.0)),
                top_h,
            ),
            ui.font(11.5),
            theme.text,
            TextAlign::Left,
            Some(fonts),
        );

        let ratio_str = format!("{} / {}", card.current, card.cap);
        draw_ui_text_in_rect(
            &ratio_str,
            Rect::new(c_inner_x, card_rect.y + ui.px(27.0), c_inner_w, ui.px(22.0)),
            ui.font(15.0),
            theme.accent,
            TextAlign::Left,
            Some(fonts),
        );

        let bar_h = ui.px(7.0);
        let bar_y = card_rect.y + card_rect.h - ui.px(13.0);
        let bar_bg = Rect::new(c_inner_x, bar_y, c_inner_w, bar_h);
        draw_rectangle(
            bar_bg.x,
            bar_bg.y,
            bar_bg.w,
            bar_bg.h,
            Color::from_rgba(12, 14, 20, 235),
        );
        if fill_ratio > 0.0 {
            draw_rectangle(
                bar_bg.x + 1.0,
                bar_bg.y + 1.0,
                ((bar_bg.w - 2.0) * fill_ratio).max(1.0),
                (bar_bg.h - 2.0).max(1.0),
                bar_col,
            );
        }
        draw_rectangle_lines(
            bar_bg.x,
            bar_bg.y,
            bar_bg.w,
            bar_bg.h,
            1.0,
            Color::from_rgba(68, 74, 90, 200),
        );

        if card_rect.contains(input.mouse_pos) {
            tooltip.show(
                TooltipContent::titled(
                    card.kind.display_name(),
                    theme.accent,
                    format!(
                        "{} / {} soldiers (Nation Max: {}).\n{}",
                        card.current, card.cap, POP_CAP_SOFT_MAX, breakdown
                    ),
                ),
                input,
            );
        }

        cx += card_w + card_gap;
    }

    // Right action column (2 stacked rows matching card height).
    let ax = inner_x + inner_w - actions_w;
    let btn_gap_y = ui.px(6.0);
    let row_h = ((body_h - btn_gap_y) * 0.5).max(ui.px(26.0));
    let top_action_rect = Rect::new(ax, body_y, actions_w, row_h);
    let bot_y = body_y + row_h + btn_gap_y;

    let is_intercepting = matches!(army.order, ArmyOrder::Intercept { .. });
    let is_merging = matches!(army.order, ArmyOrder::Merge { .. });

    if player.armies.len() < MAX_ARMIES {
        let splittable = player.alive && can_split_army(player, army_idx, pools);
        let split_resp = draw_button(
            top_action_rect,
            "Split Army",
            ui.font(12.5),
            if splittable {
                &theme.button_primary
            } else {
                &theme.button
            },
            Some(fonts),
            input,
            splittable,
        );
        if split_resp.clicked {
            commands.push(HudCommand::SplitArmy { army_idx });
        }
        if top_action_rect.contains(input.mouse_pos) {
            let reason = if splittable {
                "Divide this Army 50/50 locally into two Banners and select Army 2.\nCap splits evenly between both Armies."
                    .to_string()
            } else {
                format!(
                    "Requires at least {} soldiers across 2 squads to split into a second Army.",
                    SPLIT_MIN_SOLDIERS
                )
            };
            tooltip.show(
                TooltipContent::titled("Split Army", theme.accent, reason),
                input,
            );
        }
    } else {
        let dst_idx = if army_idx == 0 { 1 } else { 0 };
        let same_region = player
            .armies
            .get(dst_idx)
            .is_some_and(|other| other.banner_region == army.banner_region);
        let other_merging = player
            .armies
            .get(dst_idx)
            .is_some_and(|other| matches!(other.order, ArmyOrder::Merge { .. }));
        let merge_enabled = player.alive && same_region && !is_merging && !other_merging;
        let merge_resp = draw_button(
            top_action_rect,
            "Merge Armies",
            ui.font(12.5),
            if merge_enabled {
                &theme.button_primary
            } else {
                &theme.button
            },
            Some(fonts),
            input,
            merge_enabled,
        );
        if merge_resp.clicked {
            commands.push(HudCommand::MergeArmy {
                src_idx: army_idx,
                dst_idx,
            });
        }
        if top_action_rect.contains(input.mouse_pos) {
            let tip = if other_merging {
                "The other Army is already marching here to merge on arrival."
            } else if same_region {
                "Combine both Armies in this region back into 1 Army with full pop cap."
            } else {
                "Both Banners must share a region to merge here.\nTip: right-click the other friendly Banner to march and auto-merge on arrival."
            };
            tooltip.show(
                TooltipContent::titled("Merge Armies", theme.accent, tip),
                input,
            );
        }
    }

    let (stance_icon, stance_label, stance_style, stance_tip) = match army.stance {
        ArmyStance::Hold => (
            IconId::StanceHold,
            "Hold",
            &theme.button,
            "Hold Stance [H]: soldiers guard the Banner perimeter tightly and only engage nearby threats.",
        ),
        ArmyStance::Chase => (
            IconId::StanceChase,
            "Chase",
            &theme.button_primary,
            "Chase Stance [H]: soldiers aggressively pursue nearby enemy troops within a wide leash.",
        ),
    };

    if is_intercepting || is_merging {
        let sub_gap = ui.px(6.0);
        let cancel_w = (actions_w - sub_gap) * 0.46;
        let stance_w = actions_w - sub_gap - cancel_w;
        let cancel_rect = Rect::new(ax, bot_y, cancel_w, row_h);
        let stance_rect = Rect::new(ax + cancel_w + sub_gap, bot_y, stance_w, row_h);

        let (cancel_label, cancel_tip, cancel_cmd) = if is_intercepting {
            (
                "Cancel Int",
                "Cancel Intercept and hold the Banner's current ground.",
                HudCommand::CancelIntercept { army_idx },
            )
        } else {
            (
                "Cancel Mrg",
                "Cancel Merge march and hold the Banner's current ground.",
                HudCommand::CancelMerge { army_idx },
            )
        };
        let cancel_resp = draw_button(
            cancel_rect,
            cancel_label,
            ui.font(11.5),
            &theme.button,
            Some(fonts),
            input,
            player.alive,
        );
        if cancel_resp.clicked {
            commands.push(cancel_cmd);
        }
        if cancel_rect.contains(input.mouse_pos) {
            tooltip.show(cancel_tip, input);
        }

        let stance_resp = draw_labeled_icon_button(
            stance_rect,
            stance_icon,
            stance_label,
            Some("[H]"),
            stance_style,
            player.alive,
            input,
            ui,
            icons,
            fonts,
            theme,
        );
        if stance_resp.clicked {
            commands.push(HudCommand::ToggleStance { army_idx });
        }
        if stance_rect.contains(input.mouse_pos) {
            tooltip.show(
                TooltipContent::titled(format!("Stance: {}", stance_label), theme.accent, stance_tip),
                input,
            );
        }
    } else {
        let stance_rect = Rect::new(ax, bot_y, actions_w, row_h);
        let stance_resp = draw_labeled_icon_button(
            stance_rect,
            stance_icon,
            stance_label,
            Some("[H]"),
            stance_style,
            player.alive,
            input,
            ui,
            icons,
            fonts,
            theme,
        );
        if stance_resp.clicked {
            commands.push(HudCommand::ToggleStance { army_idx });
        }
        if stance_rect.contains(input.mouse_pos) {
            tooltip.show(
                TooltipContent::titled(format!("Stance: {}", stance_label), theme.accent, stance_tip),
                input,
            );
        }
    }
}

/// Draws the bottom-left read-only inspector panel for a selected enemy Army.
/// Secret movement orders and Banner targets are hidden unless `debug_overlay` (`[F3]`) is enabled.
#[allow(clippy::too_many_arguments)]
pub fn draw_enemy_army_panel(
    rect: Rect,
    ui: &UiScale,
    map: &MapGrid,
    pools: &UnitPools,
    enemy: &NationState,
    army_idx: usize,
    debug_overlay: bool,
    input: UiInput,
    icons: Option<&IconAtlas>,
    fonts: &FontRegistry,
    theme: &UiTheme,
    tooltip: &mut Tooltip,
    commands: &mut Vec<HudCommand>,
) {
    let Some(army) = enemy.armies.get(army_idx) else {
        return;
    };

    let pad = ui.px(12.0);
    let inner_x = rect.x + pad;
    let inner_w = (rect.w - pad * 2.0).max(ui.px(180.0));
    let color = accent_color(Some(enemy.faction));

    // Top row: Faction Army header + Supply pill + Close button.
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
        tooltip.show("Close enemy inspector [Esc]", input);
    }

    let title = format!(
        "{} Army {} ({})",
        enemy.faction.name(),
        army_idx + 1,
        army.current
    );
    let title_w = fonts.measure_text(&title, ui.font(15.5)).width + ui.px(10.0);
    draw_ui_text_in_rect(
        &title,
        Rect::new(inner_x, header_y, title_w, header_h),
        ui.font(15.5),
        color,
        TextAlign::Left,
        Some(fonts),
    );

    let (sup_label, sup_color, sup_icon) = if army.is_starving() {
        ("Starving", Color::from_rgba(255, 92, 82, 255), Some(IconId::Cutoff))
    } else if army.is_mostly_embarked() {
        ("At Sea", Color::from_rgba(116, 212, 245, 255), None)
    } else if army.supplied {
        ("Supplied", Color::from_rgba(92, 208, 132, 255), None)
    } else {
        ("Cut Off", Color::from_rgba(255, 130, 72, 255), Some(IconId::Cutoff))
    };
    let sup_extra = if sup_icon.is_some() && icons.is_some() {
        ui.px(16.0)
    } else {
        0.0
    };
    let sup_w = fonts.measure_text(sup_label, ui.font(11.0)).width + ui.px(14.0) + sup_extra;
    let sup_rect = Rect::new(
        inner_x + title_w + ui.px(4.0),
        header_y + ui.px(2.0),
        sup_w,
        header_h - ui.px(4.0),
    );
    if sup_rect.x + sup_rect.w < close_rect.x - ui.px(4.0) {
        draw_badge(
            sup_rect,
            sup_label,
            ui.font(11.0),
            sup_color,
            sup_color,
            sup_icon,
            icons,
            fonts,
        );
    }

    // Middle row: Order & intel tag (orders hidden outside [F3] debug mode).
    let mid_y = header_y + header_h + ui.px(12.0);
    let (order_text, order_color) = if debug_overlay {
        (
            format!(
                "Order: {}   |   Banner R{}",
                format_order_summary(
                    army.order,
                    army.physical_region,
                    army.is_mostly_embarked(),
                ),
                army.banner_region
            ),
            theme.text,
        )
    } else {
        (
            "Orders hidden (enable [F3] debug to reveal)".to_string(),
            theme.text_muted,
        )
    };
    draw_ui_text_in_rect(
        &order_text,
        Rect::new(inner_x, mid_y, inner_w, ui.px(20.0)),
        ui.font(12.5),
        order_color,
        TextAlign::Left,
        Some(fonts),
    );

    // Bottom row: Combat state breakdown + Read-only tag.
    let bot_y = mid_y + ui.px(26.0);
    let tag_w = ui.px(110.0);
    let breakdown = format_breakdown_text(map, pools, enemy.faction, army_idx);
    draw_ui_text_in_rect(
        &breakdown,
        Rect::new(
            inner_x,
            bot_y,
            (inner_w - tag_w - ui.px(8.0)).max(ui.px(80.0)),
            ui.px(20.0),
        ),
        ui.font(12.0),
        theme.text_muted,
        TextAlign::Left,
        Some(fonts),
    );
    draw_ui_text_in_rect(
        "ENEMY INTEL",
        Rect::new(inner_x + inner_w - tag_w, bot_y, tag_w, ui.px(20.0)),
        ui.font(11.0),
        theme.text_muted,
        TextAlign::Right,
        Some(fonts),
    );
    draw_terrain_pills(
        map,
        pools,
        enemy.faction,
        army_idx,
        inner_x,
        bot_y + ui.px(24.0),
        ui.px(16.0),
        inner_x + inner_w,
        ui,
        input,
        fonts,
        tooltip,
    );
}
