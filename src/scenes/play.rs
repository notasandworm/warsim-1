use coffeebean::toolkit::prelude::*;

use crate::app::{GameAction, GameCtx};
use crate::map::r#gen::generate_map;
use crate::map::grid::{FactionId, MapGrid, RegionId};
use crate::map::render::MapRenderer;
use crate::sim::ai::{MacroAiState, MatchOutcome, check_eliminations, update_macro_ai};
use crate::sim::army::{
    NationState, adjust_wanted, assign_all_unassigned, init_nations, move_banner, recount_rosters,
    retreat_army,
};
use crate::sim::combat::{CombatWorld, step_combat};
use crate::sim::economy::update_economy;
use crate::sim::ecs::{UnitKind, UnitPools};
use crate::sim::events::GameEvent;
use crate::ui::banners::{draw_banners, draw_stronghold_bars, draw_units};
use crate::ui::hud::{HudCommand, draw_war_room_hud};

const CAMERA_PAN_SPEED: f32 = 540.0;
const PLAYER_FACTION: usize = 0;

pub struct PlayScene {
    seed: u64,
    map: MapGrid,
    renderer: MapRenderer,
    pools: UnitPools,
    nations: Vec<NationState>,
    combat: CombatWorld,
    ai: MacroAiState,
    rng: SimpleRng,
    outcome: MatchOutcome,
    selected_army: usize,
    hovered_region: Option<RegionId>,
    middle_drag_last: Option<Vec2>,
    pointer_over_hud: bool,
}

impl PlayScene {
    pub fn new(seed: u64) -> Self {
        let map = generate_map(seed);
        let renderer = MapRenderer::new(&map);
        let pools = UnitPools::new();
        let mut nations = init_nations(&map);

        // Give the player a starting template on Army 1 so squads train immediately.
        nations[PLAYER_FACTION].armies[0]
            .wanted
            .set(UnitKind::Swordsman, 8);
        nations[PLAYER_FACTION].armies[0]
            .wanted
            .set(UnitKind::Spearman, 8);
        nations[PLAYER_FACTION].armies[0]
            .wanted
            .set(UnitKind::Archer, 4);

        Self {
            seed,
            map,
            renderer,
            pools,
            nations,
            combat: CombatWorld::new(),
            ai: MacroAiState::new(Some(FactionId(PLAYER_FACTION as u8))),
            rng: SimpleRng::new(seed.wrapping_mul(31).wrapping_add(7)),
            outcome: MatchOutcome::Ongoing,
            selected_army: 0,
            hovered_region: None,
            middle_drag_last: None,
            pointer_over_hud: false,
        }
    }

    fn regenerate(&mut self, ctx: &mut GameCtx) {
        self.seed = self.seed.wrapping_add(1);
        *self = Self::new(self.seed);
        ctx.events.clear();
    }

    fn apply_hud_commands(&mut self, commands: Vec<HudCommand>, ctx: &mut GameCtx) {
        for cmd in commands {
            match cmd {
                HudCommand::SelectArmy(idx) => {
                    if idx < self.nations[PLAYER_FACTION].armies.len() {
                        self.selected_army = idx;
                    }
                }
                HudCommand::AdjustWanted {
                    army_idx,
                    kind,
                    delta_squads,
                } => {
                    adjust_wanted(
                        &mut self.nations[PLAYER_FACTION],
                        army_idx,
                        kind,
                        delta_squads,
                        &mut self.pools,
                    );
                }
                HudCommand::AssignUnassigned { army_idx } => {
                    assign_all_unassigned(
                        &mut self.nations[PLAYER_FACTION],
                        army_idx,
                        &mut self.pools,
                    );
                }
                HudCommand::RetreatArmy { army_idx } => {
                    retreat_army(
                        &mut self.nations[PLAYER_FACTION],
                        army_idx,
                        &self.map,
                        &mut self.pools,
                    );
                }
                HudCommand::NewMatch => {
                    self.regenerate(ctx);
                    return;
                }
            }
        }
    }
}

impl Scene<GameCtx> for PlayScene {
    fn update(&mut self, dt: f32, ctx: &mut GameCtx) -> SceneAction<GameCtx> {
        if ctx.input.consume_pressed(GameAction::Quit) {
            return SceneAction::Quit;
        }

        if ctx.input.consume_pressed(GameAction::RegenerateMap) {
            self.regenerate(ctx);
            return SceneAction::None;
        }

        if self.outcome == MatchOutcome::Ongoing && self.nations[PLAYER_FACTION].alive {
            if ctx.input.consume_pressed(GameAction::SelectArmy1) {
                self.selected_army = 0;
            }
            if ctx.input.consume_pressed(GameAction::SelectArmy2) {
                self.selected_army = 1;
            }

            let shift = ctx.input.is_down(GameAction::ShiftModifier);
            let delta = if shift { -1 } else { 1 };
            if ctx.input.consume_pressed(GameAction::SwordsmanDelta) {
                adjust_wanted(
                    &mut self.nations[PLAYER_FACTION],
                    self.selected_army,
                    UnitKind::Swordsman,
                    delta,
                    &mut self.pools,
                );
            }
            if ctx.input.consume_pressed(GameAction::SpearmanDelta) {
                adjust_wanted(
                    &mut self.nations[PLAYER_FACTION],
                    self.selected_army,
                    UnitKind::Spearman,
                    delta,
                    &mut self.pools,
                );
            }
            if ctx.input.consume_pressed(GameAction::ArcherDelta) {
                adjust_wanted(
                    &mut self.nations[PLAYER_FACTION],
                    self.selected_army,
                    UnitKind::Archer,
                    delta,
                    &mut self.pools,
                );
            }

            if ctx.input.consume_pressed(GameAction::AssignUnassigned) {
                assign_all_unassigned(
                    &mut self.nations[PLAYER_FACTION],
                    self.selected_army,
                    &mut self.pools,
                );
            }

            if ctx.input.consume_pressed(GameAction::RetreatArmy) {
                retreat_army(
                    &mut self.nations[PLAYER_FACTION],
                    self.selected_army,
                    &self.map,
                    &mut self.pools,
                );
            }

            if ctx.input.consume_pressed(GameAction::OrderBanner) && !self.pointer_over_hud {
                if let Some(target_region) = self.hovered_region {
                    move_banner(
                        &mut self.nations[PLAYER_FACTION],
                        self.selected_army,
                        target_region,
                        &self.map,
                    );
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
        let mut need_full_rebuild = false;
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
                    need_full_rebuild = true;
                }
                GameEvent::NationEliminated { faction } => {
                    if faction.index() == PLAYER_FACTION {
                        self.outcome = MatchOutcome::Defeat;
                    }
                    need_full_rebuild = true;
                }
            }
        }
        if need_full_rebuild && self.renderer.active_flood_count() == 0 {
            self.renderer.rebuild_full(&self.map);
        }

        self.renderer.update(dt, &self.map);

        SceneAction::None
    }

    fn fixed_update(&mut self, fixed_dt: f32, ctx: &mut GameCtx) {
        if self.outcome != MatchOutcome::Ongoing {
            return;
        }

        recount_rosters(&mut self.nations, &self.pools);
        update_economy(
            fixed_dt,
            &mut self.map,
            &mut self.nations,
            &mut self.pools,
            &mut self.rng,
        );
        step_combat(
            fixed_dt,
            &mut self.map,
            &mut self.nations,
            &mut self.pools,
            &mut self.combat,
            &mut ctx.events,
        );
        update_macro_ai(
            fixed_dt,
            &self.map,
            &mut self.nations,
            &mut self.pools,
            &mut self.ai,
        );

        if let Some(winner) = check_eliminations(
            &mut self.map,
            &mut self.nations,
            &mut self.pools,
            &mut ctx.events,
        ) {
            self.outcome = if winner.index() == PLAYER_FACTION {
                MatchOutcome::Victory(winner)
            } else {
                MatchOutcome::Defeat
            };
        } else if !self.nations[PLAYER_FACTION].alive {
            self.outcome = MatchOutcome::Defeat;
        }
    }

    fn draw_virtual(&mut self, vscreen: &VirtualScreen, ctx: &mut GameCtx) {
        let canvas_size = vec2(vscreen.width, vscreen.height);
        let mouse_vscreen = vscreen.mouse_position();

        // Camera zoom at cursor via mouse wheel.
        let wheel_y = mouse_wheel().1;
        if wheel_y.abs() > f32::EPSILON && vscreen.is_mouse_inside() {
            let factor = if wheel_y > 0.0 { 1.15 } else { 1.0 / 1.15 };
            ctx.camera.zoom_at_cursor(mouse_vscreen, factor, canvas_size);
        }

        // Middle-mouse drag camera pan.
        if is_mouse_button_down(MouseButton::Middle) {
            if let Some(last) = self.middle_drag_last {
                ctx.camera.pan(mouse_vscreen - last);
            }
            self.middle_drag_last = Some(mouse_vscreen);
        } else {
            self.middle_drag_last = None;
        }

        let world_mouse = ctx.camera.screen_to_world(mouse_vscreen, canvas_size);
        self.hovered_region = if vscreen.is_mouse_inside() && !self.pointer_over_hud {
            self.map.region_at_world(world_mouse)
        } else {
            None
        };

        // Draw world using PanZoomCamera while preserving VirtualScreen's render target.
        let mut world_cam = ctx.camera.to_camera2d(canvas_size);
        world_cam.render_target = vscreen.camera.render_target.clone();
        set_camera(&world_cam);

        clear_background(Color::from_rgba(22, 24, 28, 255));
        self.renderer.draw(&self.map);
        MapRenderer::draw_structures(&self.map, self.hovered_region, &ctx.fonts);
        draw_units(&self.pools, &self.combat.tracers);
        draw_stronghold_bars(&self.map, &ctx.theme);
        draw_banners(
            &self.nations,
            PLAYER_FACTION,
            self.selected_army,
            &ctx.fonts,
            &ctx.theme,
        );

        // Restore unzoomed virtual-screen space (1920x1080) for crisp HUD chrome.
        vscreen.begin();
        let hud = draw_war_room_hud(
            vscreen,
            self.seed,
            &self.map,
            &self.nations,
            PLAYER_FACTION,
            self.selected_army,
            self.hovered_region,
            self.outcome,
            &ctx.fonts,
            &ctx.theme,
        );
        self.pointer_over_hud = hud.pointer_over_hud;
        self.apply_hud_commands(hud.commands, ctx);
    }
}
