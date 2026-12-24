use coffeebean::toolkit::prelude::*;

use crate::app::{GameAction, GameCtx};
use crate::config::MatchSettings;
use crate::map::r#gen::generate_map_from;
use crate::map::grid::{FactionId, MapGrid, RegionId, accent_color};
use crate::map::render::MapRenderer;
use crate::sim::ai::{MacroAiState, RmbOrderTarget, resolve_rmb_target, update_macro_ai};
use crate::sim::army::{
    ArmyOrder, ArmyStance, MergeOutcome, NationState, init_nations, move_banner_to_world,
    order_intercept, order_merge, resolve_intercept_spot, set_faction_stance, split_army,
    toggle_army_stance,
};
use crate::sim::combat::{CombatWorld, step_combat};
use crate::sim::economy::update_economy;
use crate::sim::ecs::UnitPools;
use crate::sim::events::GameEvent;
use crate::sim::rules::{MatchOutcome, check_eliminations};
use crate::ui::banners::{
    draw_banners, draw_stronghold_bars, draw_units, hit_test_banner_screen, hit_test_unit_army,
    select_army_in_rect,
};
use crate::ui::debug_overlay::draw_debug_overlay;
use crate::ui::hud::{HudCommand, HudOverlay, HudUiState, InspectorTarget, draw_war_room_hud};
use crate::ui::selection::resolve_build_target_region;
use crate::ui::world_labels::draw_world_labels;

const CAMERA_PAN_SPEED: f32 = 540.0;
const CAMERA_OVERSCROLL_X: f32 = 180.0;
const CAMERA_OVERSCROLL_Y: f32 = 220.0;
const HUD_TOP_CLEARANCE_PX: f32 = 56.0;
const HUD_BOTTOM_CLEARANCE_PX: f32 = 148.0;
const DRAG_SELECT_THRESHOLD: f32 = 12.0;
const PLAYER_FACTION: usize = 0;

pub struct PlayScene {
    settings: MatchSettings,
    map: MapGrid,
    renderer: MapRenderer,
    pools: UnitPools,
    nations: Vec<NationState>,
    combat: CombatWorld,
    ai: MacroAiState,
    rng: SimpleRng,
    outcome: MatchOutcome,
    hud_state: HudUiState,
    last_screen_size: Vec2,
    world_mouse: Vec2,
    hovered_region: Option<RegionId>,
    hovered_cell: Option<(usize, usize)>,
    hovered_banner: Option<(FactionId, usize)>,
    hovered_unit_army: Option<(FactionId, usize)>,
    middle_drag_last: Option<Vec2>,
    lmb_drag_start: Option<Vec2>,
    lmb_drag_current: Option<Vec2>,
    pending_supply_rebuild: bool,
    pointer_over_hud: bool,
    paused: bool,
    debug_overlay: bool,
    quit_requested: bool,
}

impl PlayScene {
    pub fn new(seed: u64) -> Self {
        Self::new_with_settings(MatchSettings {
            seed,
            ..Default::default()
        })
    }

    pub fn new_with_settings(settings: MatchSettings) -> Self {
        let map = generate_map_from(&settings);
        let renderer = MapRenderer::new(&map);
        let pools = UnitPools::new();
        let mut nations = init_nations(&map);
        set_faction_stance(&mut nations[PLAYER_FACTION], ArmyStance::Hold);
        let combat = CombatWorld::new(map.world_width(), map.world_height());
        let nation_count = map.nation_count;

        Self {
            settings,
            map,
            renderer,
            pools,
            nations,
            combat,
            ai: MacroAiState::new(
                Some(FactionId(PLAYER_FACTION as u8)),
                nation_count,
                settings.seed,
            ),
            rng: SimpleRng::new(settings.seed.wrapping_mul(31).wrapping_add(7)),
            outcome: MatchOutcome::Ongoing,
            hud_state: HudUiState::new(),
            last_screen_size: Vec2::ZERO,
            world_mouse: Vec2::ZERO,
            hovered_region: None,
            hovered_cell: None,
            hovered_banner: None,
            hovered_unit_army: None,
            middle_drag_last: None,
            lmb_drag_start: None,
            lmb_drag_current: None,
            pending_supply_rebuild: false,
            pointer_over_hud: false,
            paused: false,
            debug_overlay: false,
            quit_requested: false,
        }
    }

    fn sync_camera(&mut self, ctx: &mut GameCtx) {
        let w = self.map.world_width().max(1.0);
        let h = self.map.world_height().max(1.0);
        let screen_w = screen_width().max(1.0);
        let screen_h = screen_height().max(1.0);
        let usable_w = (screen_w - 24.0).max(200.0);
        let usable_h = (screen_h - HUD_TOP_CLEARANCE_PX - HUD_BOTTOM_CLEARANCE_PX).max(200.0);
        let min_zoom = (usable_w / w).min(usable_h / h);
        let bounds = Rect::new(
            -CAMERA_OVERSCROLL_X,
            -CAMERA_OVERSCROLL_Y,
            w + CAMERA_OVERSCROLL_X * 2.0,
            h + CAMERA_OVERSCROLL_Y * 2.0,
        );
        let initial_y =
            h * 0.5 + (HUD_BOTTOM_CLEARANCE_PX - HUD_TOP_CLEARANCE_PX) * 0.5 / min_zoom.max(0.05);
        ctx.camera = PanZoomCamera::new(vec2(w * 0.5, initial_y), min_zoom, bounds)
            .with_zoom_limits(min_zoom, 2.5);
        self.last_screen_size = vec2(screen_w, screen_h);
    }

    fn sync_camera_for_screen(&mut self, ctx: &mut GameCtx, screen_size: Vec2) {
        let w = self.map.world_width().max(1.0);
        let h = self.map.world_height().max(1.0);
        let usable_w = (screen_size.x.max(1.0) - 24.0).max(200.0);
        let usable_h =
            (screen_size.y.max(1.0) - HUD_TOP_CLEARANCE_PX - HUD_BOTTOM_CLEARANCE_PX).max(200.0);
        let min_zoom = (usable_w / w).min(usable_h / h);
        ctx.camera.bounds = Rect::new(
            -CAMERA_OVERSCROLL_X,
            -CAMERA_OVERSCROLL_Y,
            w + CAMERA_OVERSCROLL_X * 2.0,
            h + CAMERA_OVERSCROLL_Y * 2.0,
        );
        ctx.camera.min_zoom = min_zoom;
        ctx.camera.zoom = ctx.camera.zoom.clamp(min_zoom, ctx.camera.max_zoom);
        ctx.camera.clamp_to_bounds();
        self.last_screen_size = screen_size;
    }

    fn rebuild_with_settings(&mut self, settings: MatchSettings, ctx: &mut GameCtx) {
        let keep_debug = self.debug_overlay;
        let keep_collapsed = self.hud_state.nations_collapsed;
        *self = Self::new_with_settings(settings);
        self.debug_overlay = keep_debug;
        self.hud_state.nations_collapsed = keep_collapsed;
        self.sync_camera(ctx);
        ctx.events.clear();
    }

    fn regenerate(&mut self, ctx: &mut GameCtx) {
        let next = MatchSettings {
            seed: self.settings.seed.wrapping_add(1),
            ..self.settings
        };
        self.rebuild_with_settings(next, ctx);
    }

    fn cycle_archetype(&mut self, ctx: &mut GameCtx) {
        let next = MatchSettings {
            archetype: self.settings.archetype.next(),
            ..self.settings
        };
        self.rebuild_with_settings(next, ctx);
    }

    fn cycle_map_size(&mut self, ctx: &mut GameCtx) {
        self.rebuild_with_settings(self.settings.with_size_cycled(), ctx);
    }

    fn cycle_nation_count(&mut self, ctx: &mut GameCtx) {
        self.rebuild_with_settings(self.settings.with_nations_cycled(), ctx);
    }

    fn apply_hud_commands(&mut self, commands: Vec<HudCommand>, ctx: &mut GameCtx) {
        for cmd in commands {
            match cmd {
                HudCommand::SelectArmy(idx) => {
                    if idx < self.nations[PLAYER_FACTION].armies.len() {
                        self.hud_state.selection.select_army(idx);
                    }
                }
                HudCommand::CloseInspector => {
                    self.hud_state.selection.clear_inspector();
                }
                HudCommand::SplitArmy { army_idx } => {
                    if let Some(new_idx) = split_army(
                        &mut self.nations[PLAYER_FACTION],
                        army_idx,
                        &self.map,
                        &mut self.pools,
                    ) {
                        self.hud_state.selection.select_army(new_idx);
                        let pulse_pos =
                            self.nations[PLAYER_FACTION].armies[new_idx].banner_world;
                        let player_col = accent_color(Some(self.nations[PLAYER_FACTION].faction));
                        self.hud_state.trigger_order_pulse(pulse_pos, player_col);
                    }
                }
                HudCommand::MergeArmy { src_idx, dst_idx } => {
                    match order_merge(
                        &mut self.nations,
                        PLAYER_FACTION,
                        src_idx,
                        dst_idx,
                        &self.map,
                        &mut self.pools,
                    ) {
                        MergeOutcome::MergedImmediate { survivor } => {
                            self.hud_state.selection.select_army(survivor);
                            if let Some(army) = self.nations[PLAYER_FACTION].armies.get(survivor) {
                                self.hud_state.trigger_order_pulse(
                                    army.banner_world,
                                    Color::from_rgba(116, 212, 245, 255),
                                );
                            }
                        }
                        MergeOutcome::MarchingToMerge => {
                            if let Some(army) = self.nations[PLAYER_FACTION].armies.get(dst_idx) {
                                self.hud_state.trigger_order_pulse(
                                    army.banner_world,
                                    Color::from_rgba(116, 212, 245, 255),
                                );
                            }
                        }
                        MergeOutcome::Invalid => {}
                    }
                }
                HudCommand::CancelMerge { army_idx } => {
                    if let Some(army) = self.nations[PLAYER_FACTION].armies.get_mut(army_idx)
                        && matches!(army.order, ArmyOrder::Merge { .. })
                    {
                        army.order = ArmyOrder::Region(army.banner_region);
                        army.flow_dirty = true;
                    }
                }
                HudCommand::ToggleStance { army_idx } => {
                    toggle_army_stance(&mut self.nations[PLAYER_FACTION], army_idx);
                }
                HudCommand::CancelIntercept { army_idx } => {
                    if let Some(army) = self.nations[PLAYER_FACTION].armies.get_mut(army_idx) {
                        if let Some((rid, world, cell)) =
                            resolve_intercept_spot(&self.map, army.banner_world, army.banner_region)
                        {
                            army.banner_region = rid;
                            army.banner_world = world;
                            army.banner_cell = cell;
                        }
                        army.order = ArmyOrder::Region(army.banner_region);
                        army.intercept_repath_timer = 0.0;
                        army.flow_dirty = true;
                    }
                }
                HudCommand::BuildRoad { region_id } => {
                    self.toggle_or_build_road(region_id);
                }
                HudCommand::BuildPort { region_id } => {
                    self.toggle_or_build_port(region_id);
                }
                HudCommand::BuildFort { region_id } => {
                    self.toggle_or_build_fort(region_id);
                }
                HudCommand::CancelFrontBuildOrder => {
                    self.nations[PLAYER_FACTION].cancel_front_build_order();
                }
                HudCommand::PanCameraTo(world_pos) => {
                    ctx.camera.target = world_pos;
                    ctx.camera.clamp_to_bounds();
                }
                HudCommand::ToggleNationsCollapsed => {
                    self.hud_state.nations_collapsed = !self.hud_state.nations_collapsed;
                }
                HudCommand::TogglePause => {
                    self.paused = !self.paused;
                }
                HudCommand::ToggleHelp => {
                    self.hud_state.toggle_help();
                }
                HudCommand::CloseOverlay => {
                    self.hud_state.overlay = HudOverlay::None;
                }
                HudCommand::CycleArchetype => {
                    self.cycle_archetype(ctx);
                    return;
                }
                HudCommand::CycleMapSize => {
                    self.cycle_map_size(ctx);
                    return;
                }
                HudCommand::CycleNationCount => {
                    self.cycle_nation_count(ctx);
                    return;
                }
                HudCommand::NewMatch => {
                    self.regenerate(ctx);
                    return;
                }
                HudCommand::QuitGame => {
                    self.quit_requested = true;
                    return;
                }
            }
        }
    }

    fn road_target_region(&self) -> Option<RegionId> {
        let player = &self.nations[PLAYER_FACTION];
        resolve_build_target_region(
            self.hud_state.selection,
            self.hovered_region,
            player,
            |rid| self.map.is_road_buildable(rid, player.faction),
        )
    }

    fn port_target_region(&self) -> Option<RegionId> {
        let player = &self.nations[PLAYER_FACTION];
        resolve_build_target_region(
            self.hud_state.selection,
            self.hovered_region,
            player,
            |rid| self.map.is_port_buildable(rid, player.faction),
        )
    }

    fn fort_target_region(&self) -> Option<RegionId> {
        let player = &self.nations[PLAYER_FACTION];
        resolve_build_target_region(
            self.hud_state.selection,
            self.hovered_region,
            player,
            |rid| self.map.is_fort_buildable(rid, player.faction),
        )
    }

    fn toggle_or_build_road(&mut self, region_id: RegionId) -> bool {
        let player = &mut self.nations[PLAYER_FACTION];
        if !player.alive {
            return false;
        }
        if player.is_road_queued(region_id) {
            player.toggle_road_queue(region_id);
            return true;
        }
        if !self.map.is_road_buildable(region_id, player.faction) {
            return false;
        }
        player.toggle_road_queue(region_id)
    }

    fn toggle_or_build_port(&mut self, region_id: RegionId) -> bool {
        let player = &mut self.nations[PLAYER_FACTION];
        if !player.alive {
            return false;
        }
        if player.is_port_queued(region_id) {
            player.toggle_port_queue(region_id);
            return true;
        }
        if !self.map.is_port_buildable(region_id, player.faction) {
            return false;
        }
        player.toggle_port_queue(region_id)
    }

    fn toggle_or_build_fort(&mut self, region_id: RegionId) -> bool {
        let player = &mut self.nations[PLAYER_FACTION];
        if !player.alive {
            return false;
        }
        if player.is_fort_queued(region_id) {
            player.toggle_fort_queue(region_id);
            return true;
        }
        if !self.map.is_fort_buildable(region_id, player.faction) {
            return false;
        }
        player.toggle_fort_queue(region_id)
    }
}

impl Scene<GameCtx> for PlayScene {
    fn on_enter(&mut self, ctx: &mut GameCtx) {
        self.sync_camera(ctx);
    }

    fn update(&mut self, dt: f32, ctx: &mut GameCtx) -> SceneAction<GameCtx> {
        if self.quit_requested {
            return SceneAction::Quit;
        }

        if ctx.input.consume_pressed(GameAction::CancelOrMenu) {
            self.hud_state.handle_escape();
        }
        if ctx.input.consume_pressed(GameAction::ToggleHelp) {
            self.hud_state.toggle_help();
        }

        if ctx.input.consume_pressed(GameAction::RegenerateMap) {
            self.regenerate(ctx);
            return SceneAction::None;
        }

        if ctx.input.consume_pressed(GameAction::CycleArchetype) {
            self.cycle_archetype(ctx);
            return SceneAction::None;
        }

        if ctx.input.consume_pressed(GameAction::CycleMapSize) {
            self.cycle_map_size(ctx);
            return SceneAction::None;
        }

        if ctx.input.consume_pressed(GameAction::CycleNationCount) {
            self.cycle_nation_count(ctx);
            return SceneAction::None;
        }

        if ctx.input.consume_pressed(GameAction::TogglePause) {
            self.paused = !self.paused;
        }
        if ctx.input.consume_pressed(GameAction::ToggleDebugOverlay) {
            self.debug_overlay = !self.debug_overlay;
        }
        if ctx.input.consume_pressed(GameAction::ToggleFullscreen) {
            ctx.fullscreen = !ctx.fullscreen;
            set_fullscreen(ctx.fullscreen);
        }

        self.hud_state.update(dt);
        self.hud_state.validate_selection(&self.nations, PLAYER_FACTION);

        let gameplay_active = self.outcome == MatchOutcome::Ongoing
            && self.nations[PLAYER_FACTION].alive
            && self.hud_state.overlay == HudOverlay::None;

        if gameplay_active {
            if ctx.input.consume_pressed(GameAction::SelectArmy1) {
                self.hud_state.selection.select_army(0);
            }
            if ctx.input.consume_pressed(GameAction::SelectArmy2)
                && self.nations[PLAYER_FACTION].armies.len() > 1
            {
                self.hud_state.selection.select_army(1);
            }

            let army_idx = self.hud_state.selection.active_army;
            if ctx.input.consume_pressed(GameAction::ToggleStance)
                && army_idx < self.nations[PLAYER_FACTION].armies.len()
            {
                toggle_army_stance(&mut self.nations[PLAYER_FACTION], army_idx);
            }

            if ctx.input.consume_pressed(GameAction::BuildRoad)
                && let Some(region_id) = self.road_target_region()
            {
                self.toggle_or_build_road(region_id);
            }

            if ctx.input.consume_pressed(GameAction::BuildPort)
                && let Some(region_id) = self.port_target_region()
            {
                self.toggle_or_build_port(region_id);
            }

            if ctx.input.consume_pressed(GameAction::BuildFort)
                && let Some(region_id) = self.fort_target_region()
            {
                self.toggle_or_build_fort(region_id);
            }

            if ctx.input.consume_pressed(GameAction::OrderBanner)
                && !self.pointer_over_hud
                && army_idx < self.nations[PLAYER_FACTION].armies.len()
            {
                match resolve_rmb_target(
                    &self.map,
                    self.world_mouse,
                    PLAYER_FACTION,
                    army_idx,
                    self.hovered_banner,
                    self.hovered_unit_army,
                ) {
                    RmbOrderTarget::MergeFriendly { target_army } => {
                        match order_merge(
                            &mut self.nations,
                            PLAYER_FACTION,
                            army_idx,
                            target_army,
                            &self.map,
                            &mut self.pools,
                        ) {
                            MergeOutcome::MergedImmediate { survivor } => {
                                self.hud_state.selection.select_army(survivor);
                                if let Some(army) = self.nations[PLAYER_FACTION].armies.get(survivor)
                                {
                                    self.hud_state.trigger_order_pulse(
                                        army.banner_world,
                                        Color::from_rgba(116, 212, 245, 255),
                                    );
                                }
                            }
                            MergeOutcome::MarchingToMerge => {
                                if let Some(army) =
                                    self.nations[PLAYER_FACTION].armies.get(target_army)
                                {
                                    self.hud_state.trigger_order_pulse(
                                        army.banner_world,
                                        Color::from_rgba(116, 212, 245, 255),
                                    );
                                }
                            }
                            MergeOutcome::Invalid => {}
                        }
                    }
                    RmbOrderTarget::InterceptEnemy {
                        target_faction,
                        target_army,
                        click_world,
                    } => {
                        if order_intercept(
                            &mut self.nations[PLAYER_FACTION],
                            army_idx,
                            target_faction,
                            target_army,
                            click_world,
                            &self.map,
                        )
                        .is_some()
                        {
                            let pulse_pos =
                                self.nations[PLAYER_FACTION].armies[army_idx].banner_world;
                            self.hud_state
                                .trigger_order_pulse(pulse_pos, Color::from_rgba(255, 110, 70, 255));
                        }
                    }
                    RmbOrderTarget::Stronghold(_) | RmbOrderTarget::WorldPoint(_) => {
                        if move_banner_to_world(
                            &mut self.nations[PLAYER_FACTION],
                            army_idx,
                            self.world_mouse,
                            &self.map,
                            &mut self.pools,
                        )
                        .is_some()
                        {
                            let pulse_pos =
                                self.nations[PLAYER_FACTION].armies[army_idx].banner_world;
                            let player_col =
                                accent_color(Some(self.nations[PLAYER_FACTION].faction));
                            self.hud_state.trigger_order_pulse(pulse_pos, player_col);
                        }
                    }
                }
            }
        }

        // Camera pan via Arrow keys.
        let pan_dir = ctx.input.axis_2d(
            GameAction::CamLeft,
            GameAction::CamRight,
            GameAction::CamUp,
            GameAction::CamDown,
        );
        if pan_dir != Vec2::ZERO {
            ctx.camera.pan(-pan_dir * CAMERA_PAN_SPEED * dt);
        }

        // Process queued simulation events.
        ctx.events.flip();
        let events: Vec<GameEvent> = ctx.events.drain().collect();
        let mut supply_changed = false;
        for ev in events {
            match ev {
                GameEvent::RegionCaptured {
                    region_id,
                    old_owner,
                    new_owner,
                    origin_world,
                } => {
                    self.renderer.trigger_capture_flood(
                        &self.map,
                        region_id,
                        origin_world,
                        old_owner,
                        new_owner,
                    );
                }
                GameEvent::SupplyUpdated => {
                    supply_changed = true;
                }
                GameEvent::NationEliminated { faction } => {
                    if faction.index() == PLAYER_FACTION {
                        self.outcome = MatchOutcome::Defeat;
                    }
                    supply_changed = true;
                }
            }
        }
        if supply_changed {
            self.renderer.rebuild_non_flooding(&self.map);
            if self.renderer.active_flood_count() > 0 {
                self.pending_supply_rebuild = true;
            }
        }

        self.renderer.update(dt, &self.map);
        if self.pending_supply_rebuild && self.renderer.active_flood_count() == 0 {
            self.renderer.rebuild_full(&self.map);
            self.pending_supply_rebuild = false;
        }

        SceneAction::None
    }

    fn fixed_update(&mut self, fixed_dt: f32, ctx: &mut GameCtx) {
        if self.hud_state.is_sim_paused(self.paused) || self.outcome != MatchOutcome::Ongoing {
            return;
        }

        let any_built = update_economy(
            fixed_dt,
            &mut self.map,
            &mut self.nations,
            &mut self.pools,
            &mut self.rng,
        );
        if any_built {
            self.renderer.rebuild_non_flooding(&self.map);
            if self.renderer.active_flood_count() > 0 {
                self.pending_supply_rebuild = true;
            }
        }
        step_combat(
            fixed_dt,
            &mut self.map,
            &mut self.nations,
            &mut self.pools,
            &mut self.combat,
            &mut ctx.events,
        );

        if let Some(winner) = check_eliminations(
            &mut self.map,
            &mut self.nations,
            &mut self.pools,
            &mut ctx.events,
            Some(FactionId(PLAYER_FACTION as u8)),
        ) {
            self.outcome = if winner.index() == PLAYER_FACTION {
                MatchOutcome::Victory(winner)
            } else {
                MatchOutcome::Defeat
            };
        } else if !self.nations[PLAYER_FACTION].alive {
            self.outcome = MatchOutcome::Defeat;
        }
        if self.outcome != MatchOutcome::Ongoing {
            self.hud_state
                .validate_selection(&self.nations, PLAYER_FACTION);
            return;
        }

        update_macro_ai(
            fixed_dt,
            &self.map,
            &mut self.nations,
            &mut self.pools,
            &mut self.ai,
        );
        self.hud_state
            .validate_selection(&self.nations, PLAYER_FACTION);
    }

    fn draw_screen(&mut self, _vscreen: &VirtualScreen, ctx: &mut GameCtx) {
        let screen_size = vec2(screen_width().max(1.0), screen_height().max(1.0));
        if (screen_size - self.last_screen_size).length_squared() > 0.5 {
            self.sync_camera_for_screen(ctx, screen_size);
        }

        let (mx, my) = mouse_position();
        let mouse_screen = vec2(mx, my);
        let mouse_inside = mx >= 0.0 && mx <= screen_size.x && my >= 0.0 && my <= screen_size.y;

        // Camera zoom at cursor via mouse wheel.
        let wheel_y = mouse_wheel().1;
        if wheel_y.abs() > f32::EPSILON && mouse_inside && self.hud_state.overlay == HudOverlay::None {
            let factor = if wheel_y > 0.0 { 1.15 } else { 1.0 / 1.15 };
            ctx.camera.zoom_at_cursor(mouse_screen, factor, screen_size);
        }

        // Middle-mouse drag camera pan.
        if is_mouse_button_down(MouseButton::Middle) {
            if let Some(last) = self.middle_drag_last {
                ctx.camera.pan(mouse_screen - last);
            }
            self.middle_drag_last = Some(mouse_screen);
        } else {
            self.middle_drag_last = None;
        }

        let ui = UiScale::from_screen(1.0);
        let world_mouse = ctx.camera.screen_to_world(mouse_screen, screen_size);
        self.world_mouse = world_mouse;
        if mouse_inside && !self.pointer_over_hud {
            self.hovered_cell = self.map.world_to_cell(world_mouse);
            self.hovered_region = self
                .hovered_cell
                .and_then(|(cx, cy)| self.map.cell(cx, cy).region_id);
            self.hovered_banner = hit_test_banner_screen(
                &ctx.camera,
                screen_size,
                &ui,
                &self.nations,
                PLAYER_FACTION,
                self.debug_overlay,
                mouse_screen,
            );
            self.hovered_unit_army =
                hit_test_unit_army(&self.pools, &self.nations, world_mouse, 18.0);
        } else {
            self.hovered_cell = None;
            self.hovered_region = None;
            self.hovered_banner = None;
            self.hovered_unit_army = None;
        }

        // LMB click or drag-box selection.
        let selection_active = self.outcome == MatchOutcome::Ongoing
            && self.nations[PLAYER_FACTION].alive
            && self.hud_state.overlay == HudOverlay::None;
        if selection_active {
            if ctx.input.consume_pressed(GameAction::SelectOnMap)
                && mouse_inside
                && !self.pointer_over_hud
            {
                self.lmb_drag_start = Some(world_mouse);
                self.lmb_drag_current = Some(world_mouse);
            }
            if is_mouse_button_down(MouseButton::Left) && self.lmb_drag_start.is_some() {
                self.lmb_drag_current = Some(world_mouse);
            }
            if is_mouse_button_released(MouseButton::Left)
                && let Some(start) = self.lmb_drag_start.take()
            {
                let end = self.lmb_drag_current.take().unwrap_or(world_mouse);
                if start.distance(end) >= DRAG_SELECT_THRESHOLD {
                    let rect = Rect::new(
                        start.x.min(end.x),
                        start.y.min(end.y),
                        (end.x - start.x).abs(),
                        (end.y - start.y).abs(),
                    );
                    if let Some(idx) =
                        select_army_in_rect(&self.pools, &self.nations, PLAYER_FACTION, rect)
                    {
                        self.hud_state.selection.select_army(idx);
                    } else {
                        self.hud_state.selection.clear_inspector();
                    }
                } else if !self.pointer_over_hud {
                    let clicked = self.hovered_banner.or(self.hovered_unit_army);
                    if let Some((faction, army_idx)) = clicked {
                        if faction.index() == PLAYER_FACTION
                            && army_idx < self.nations[PLAYER_FACTION].armies.len()
                        {
                            self.hud_state.selection.select_army(army_idx);
                        } else {
                            self.hud_state.selection.inspector = InspectorTarget::EnemyArmy {
                                faction,
                                army_idx,
                            };
                        }
                    } else if let Some(rid) = self.hovered_region {
                        self.hud_state.selection.inspector = InspectorTarget::Province(rid);
                    } else {
                        self.hud_state.selection.clear_inspector();
                    }
                }
            }
        } else {
            self.lmb_drag_start = None;
            self.lmb_drag_current = None;
        }

        // 1. World pass directly to the native swapchain (Y-down camera).
        let world_cam = ctx.camera.to_screen_camera2d(screen_size);
        set_camera(&world_cam);

        clear_background(Color::from_rgba(22, 24, 28, 255));
        self.renderer.draw(&self.map);
        MapRenderer::draw_structures(
            &self.map,
            self.hovered_region,
            self.hud_state.selection.province(),
            ctx.camera.zoom,
            ui.scale,
            ctx.icons.as_ref(),
        );
        draw_units(
            &self.map,
            &self.pools,
            PLAYER_FACTION,
            Some(self.hud_state.selection.active_army),
        );
        draw_stronghold_bars(&self.map, &ctx.theme);
        draw_banners(
            &self.nations,
            &self.pools,
            PLAYER_FACTION,
            self.hud_state.selection,
            self.hud_state.order_pulse.as_ref(),
            self.debug_overlay,
            ctx.icons.as_ref(),
        );
        if self.debug_overlay {
            draw_debug_overlay(&self.nations, &self.pools, PLAYER_FACTION);
        }

        if let (Some(start), Some(curr)) = (self.lmb_drag_start, self.lmb_drag_current)
            && start.distance(curr) >= DRAG_SELECT_THRESHOLD
        {
            let rect = Rect::new(
                start.x.min(curr.x),
                start.y.min(curr.y),
                (curr.x - start.x).abs(),
                (curr.y - start.y).abs(),
            );
            let thickness = 2.0 / ctx.camera.zoom.max(0.5);
            draw_rectangle(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                Color::from_rgba(255, 250, 220, 36),
            );
            draw_rectangle_lines(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                thickness,
                Color::from_rgba(255, 250, 220, 220),
            );
        }

        // 2. Native screen-space pass for crisp projected labels and UiScale-driven HUD.
        set_default_camera();
        draw_world_labels(
            &ctx.camera,
            screen_size,
            &ui,
            &self.map,
            &self.nations,
            &self.pools,
            PLAYER_FACTION,
            self.hud_state.selection,
            self.hovered_region,
            self.debug_overlay,
            ctx.icons.as_ref(),
            &ctx.fonts,
            &ctx.theme,
        );

        let hud = draw_war_room_hud(
            &ui,
            &self.settings,
            &self.map,
            &self.nations,
            &self.pools,
            PLAYER_FACTION,
            &self.hud_state,
            self.hovered_region,
            self.hovered_cell,
            self.outcome,
            self.paused,
            self.debug_overlay,
            ctx.icons.as_ref(),
            &ctx.fonts,
            &ctx.theme,
        );
        self.pointer_over_hud = hud.pointer_over_hud;
        self.apply_hud_commands(hud.commands, ctx);
    }
}
