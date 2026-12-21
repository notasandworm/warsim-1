use coffeebean::toolkit::prelude::*;

use crate::app::{GameAction, GameCtx};
use crate::map::r#gen::generate_map;
use crate::map::grid::{MapGrid, RegionId, accent_color};
use crate::map::render::MapRenderer;
use crate::sim::army::{
    NationState, adjust_wanted, assign_all_unassigned, init_nations, move_banner, recount_rosters,
    retreat_army,
};
use crate::sim::combat::{CombatWorld, step_combat};
use crate::sim::economy::update_economy;
use crate::sim::ecs::{UnitKind, UnitPools};
use crate::sim::events::GameEvent;

const CAMERA_PAN_SPEED: f32 = 540.0;
const PLAYER_FACTION: usize = 0;
const HUD_RECT: Rect = Rect {
    x: 18.0,
    y: 18.0,
    w: 500.0,
    h: 146.0,
};

pub struct PlayScene {
    seed: u64,
    map: MapGrid,
    renderer: MapRenderer,
    pools: UnitPools,
    nations: Vec<NationState>,
    combat: CombatWorld,
    rng: SimpleRng,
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
            rng: SimpleRng::new(seed.wrapping_mul(31).wrapping_add(7)),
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

    fn draw_units(&self) {
        for (id, unit) in self.pools.units.iter() {
            let Some(&pos) = self.pools.positions.get(id) else {
                continue;
            };
            let color = accent_color(Some(unit.faction));
            match unit.kind {
                UnitKind::Swordsman => {
                    draw_rectangle(pos.x - 2.5, pos.y - 2.5, 5.0, 5.0, color);
                }
                UnitKind::Spearman => {
                    draw_rectangle(pos.x - 4.0, pos.y - 2.0, 8.0, 4.0, color);
                }
                UnitKind::Archer => {
                    let top = vec2(pos.x, pos.y - 3.0);
                    let right = vec2(pos.x + 3.0, pos.y);
                    let bottom = vec2(pos.x, pos.y + 3.0);
                    let left = vec2(pos.x - 3.0, pos.y);
                    draw_triangle(top, right, bottom, color);
                    draw_triangle(top, bottom, left, color);
                }
            }
        }

        for tracer in &self.combat.tracers {
            let fc = accent_color(Some(tracer.faction));
            let color = Color::new(
                (fc.r + 1.0) * 0.5,
                (fc.g + 1.0) * 0.5,
                (fc.b + 0.85) * 0.5,
                0.9,
            );
            draw_line(
                tracer.start.x,
                tracer.start.y,
                tracer.end.x,
                tracer.end.y,
                1.2,
                color,
            );
        }
    }

    fn draw_stronghold_bars(&self, ctx: &GameCtx) {
        for region in &self.map.regions {
            if region.stronghold_hp >= region.stronghold_max_hp - 0.5 {
                continue;
            }
            let ratio = (region.stronghold_hp / region.stronghold_max_hp).clamp(0.0, 1.0);
            let bar_rect = Rect::new(
                region.center_world.x - 22.0,
                region.center_world.y - 34.0,
                44.0,
                6.0,
            );
            draw_progress_bar(bar_rect, ratio, None, &ctx.theme.progress_bar);
        }
    }

    fn draw_banners(&self, ctx: &GameCtx) {
        for nation in &self.nations {
            if !nation.alive {
                continue;
            }
            let color = accent_color(Some(nation.faction));
            for army in &nation.armies {
                // Hide empty enemy armies for cleaner map sightlines.
                if nation.faction.index() != PLAYER_FACTION
                    && army.current.total() == 0
                    && army.wanted.total() == 0
                {
                    continue;
                }

                let is_selected =
                    nation.faction.index() == PLAYER_FACTION && army.id == self.selected_army;
                let offset_x = if army.id == 0 { -18.0 } else { 18.0 };
                let pin_pos = army.banner_world + vec2(offset_x, -26.0);

                // Pushpin stem + flag head.
                draw_line(
                    pin_pos.x,
                    pin_pos.y + 12.0,
                    pin_pos.x,
                    pin_pos.y - 12.0,
                    2.0,
                    Color::from_rgba(24, 22, 20, 235),
                );
                draw_rectangle(pin_pos.x - 9.0, pin_pos.y - 12.0, 18.0, 12.0, color);
                if is_selected {
                    draw_rectangle_lines(
                        pin_pos.x - 10.5,
                        pin_pos.y - 13.5,
                        21.0,
                        15.0,
                        2.0,
                        Color::from_rgba(255, 250, 210, 255),
                    );
                }

                let badge = format!(
                    "A{}: {}/{}",
                    army.id + 1,
                    army.current.total(),
                    army.wanted.total()
                );
                draw_hover_nameplate(
                    &badge,
                    vec2(pin_pos.x, pin_pos.y - 16.0),
                    0.0,
                    &ctx.fonts,
                    12.0,
                    ctx.theme.text,
                    color,
                );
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

        // Army selection hotkeys.
        if ctx.input.consume_pressed(GameAction::SelectArmy1) {
            self.selected_army = 0;
        }
        if ctx.input.consume_pressed(GameAction::SelectArmy2) {
            self.selected_army = 1;
        }

        // Army template edits (Q/W/E + Shift).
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

        // Banner move order (Right-click on map, masked by HUD panel).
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
                GameEvent::NationEliminated { .. } => {}
            }
        }
        if need_full_rebuild && self.renderer.active_flood_count() == 0 {
            self.renderer.rebuild_full(&self.map);
        }

        self.renderer.update(dt, &self.map);

        SceneAction::None
    }

    fn fixed_update(&mut self, fixed_dt: f32, ctx: &mut GameCtx) {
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
    }

    fn draw_virtual(&mut self, vscreen: &VirtualScreen, ctx: &mut GameCtx) {
        let canvas_size = vec2(vscreen.width, vscreen.height);
        let mouse_vscreen = vscreen.mouse_position();
        self.pointer_over_hud = HUD_RECT.contains(mouse_vscreen);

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
        self.draw_units();
        self.draw_stronghold_bars(ctx);
        self.draw_banners(ctx);

        // Restore unzoomed virtual-screen space (1920x1080) for crisp HUD chrome.
        vscreen.begin();
        draw_panel(HUD_RECT, &ctx.theme.panel);

        let player = &self.nations[PLAYER_FACTION];
        let army = &player.armies[self.selected_army];

        let title_text = format!(
            "WAR-1 | Seed {} | Gold: {:.0} (+{:.1}/s) | Pop: {}/{}",
            self.seed, player.gold, player.last_income_per_sec, player.pop_used, player.pop_cap
        );
        let army_text = format!(
            "Army {} (R{}) | Sw {}/{}  Sp {}/{}  Ar {}/{} | Reserve {}",
            army.id + 1,
            army.banner_region,
            army.current.get(UnitKind::Swordsman),
            army.wanted.get(UnitKind::Swordsman),
            army.current.get(UnitKind::Spearman),
            army.wanted.get(UnitKind::Spearman),
            army.current.get(UnitKind::Archer),
            army.wanted.get(UnitKind::Archer),
            player.reserve.total()
        );
        let region_line = if let Some(rid) = self.hovered_region {
            let reg = self.map.region(rid);
            let owner_str = reg.owner.map(|f| f.name()).unwrap_or("Neutral");
            let sup_str = if reg.owner.is_some() {
                if reg.supplied { "Supplied" } else { "Cut Off" }
            } else {
                "Unclaimed"
            };
            format!(
                "Hover R{} ({}) | {} | {} | HP {:.0}/{:.0}",
                reg.id,
                reg.kind.name(),
                owner_str,
                sup_str,
                reg.stronghold_hp,
                reg.stronghold_max_hp
            )
        } else {
            "Right-click a region to march selected Army".to_string()
        };
        let hint_line = "[1/2] Army | [Q/W/E (+Shift)] Sw/Sp/Ar | [A] Assign | [R] Retreat | [F5] Seed";

        draw_ui_text_in_rect(
            &title_text,
            Rect::new(HUD_RECT.x + 14.0, HUD_RECT.y + 10.0, HUD_RECT.w - 28.0, 24.0),
            16.0,
            ctx.theme.accent,
            TextAlign::Left,
            Some(&ctx.fonts),
        );
        draw_ui_text_in_rect(
            &army_text,
            Rect::new(HUD_RECT.x + 14.0, HUD_RECT.y + 42.0, HUD_RECT.w - 28.0, 24.0),
            15.0,
            ctx.theme.text,
            TextAlign::Left,
            Some(&ctx.fonts),
        );
        draw_ui_text_in_rect(
            &region_line,
            Rect::new(HUD_RECT.x + 14.0, HUD_RECT.y + 74.0, HUD_RECT.w - 28.0, 24.0),
            14.0,
            ctx.theme.text,
            TextAlign::Left,
            Some(&ctx.fonts),
        );
        draw_ui_text_in_rect(
            hint_line,
            Rect::new(HUD_RECT.x + 14.0, HUD_RECT.y + 108.0, HUD_RECT.w - 28.0, 22.0),
            12.0,
            ctx.theme.text_muted,
            TextAlign::Left,
            Some(&ctx.fonts),
        );
    }
}
