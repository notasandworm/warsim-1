use coffeebean::toolkit::prelude::*;

use crate::app::{GameAction, GameCtx};
use crate::map::r#gen::generate_map;
use crate::map::grid::{MapGrid, RegionId};
use crate::map::render::MapRenderer;
use crate::sim::events::GameEvent;

const CAMERA_PAN_SPEED: f32 = 540.0;

pub struct PlayScene {
    seed: u64,
    map: MapGrid,
    renderer: MapRenderer,
    hovered_region: Option<RegionId>,
    middle_drag_last: Option<Vec2>,
}

impl PlayScene {
    pub fn new(seed: u64) -> Self {
        let map = generate_map(seed);
        let renderer = MapRenderer::new(&map);
        Self {
            seed,
            map,
            renderer,
            hovered_region: None,
            middle_drag_last: None,
        }
    }

    fn regenerate(&mut self, ctx: &mut GameCtx) {
        self.seed = self.seed.wrapping_add(1);
        self.map = generate_map(self.seed);
        self.renderer = MapRenderer::new(&self.map);
        self.hovered_region = None;
        ctx.events.clear();
    }
}

impl Scene<GameCtx> for PlayScene {
    fn update(&mut self, dt: f32, ctx: &mut GameCtx) -> SceneAction<GameCtx> {
        if ctx.input.consume_pressed(GameAction::Quit) {
            return SceneAction::Quit;
        }

        if ctx.input.consume_pressed(GameAction::RegenerateMap) {
            self.regenerate(ctx);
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
        for ev in events {
            if let GameEvent::RegionCaptured {
                region_id,
                old_owner,
                new_owner,
                origin_world,
            } = ev
            {
                self.renderer.trigger_capture_flood(
                    &self.map,
                    region_id,
                    origin_world,
                    old_owner,
                    new_owner,
                );
            }
        }

        self.renderer.update(dt, &self.map);

        SceneAction::None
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
        self.hovered_region = if vscreen.is_mouse_inside() {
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

        // Restore unzoomed virtual-screen space (1920x1080) for crisp HUD chrome.
        vscreen.begin();

        let hud_rect = Rect::new(18.0, 18.0, 440.0, 92.0);
        draw_panel(hud_rect, &ctx.theme.panel);

        let region_line = if let Some(rid) = self.hovered_region {
            let reg = self.map.region(rid);
            let owner_str = reg.owner.map(|f| f.name()).unwrap_or("Neutral");
            let sup_str = if reg.owner.is_some() {
                if reg.supplied { "Supplied" } else { "Cut Off" }
            } else {
                "Unclaimed"
            };
            format!(
                "Region {} ({}) | {} | {}",
                reg.id,
                reg.kind.name(),
                owner_str,
                sup_str
            )
        } else {
            "Hover a region to inspect".to_string()
        };

        let title_text = format!("WAR-1  |  Seed {}", self.seed);
        draw_ui_text_in_rect(
            &title_text,
            Rect::new(hud_rect.x + 14.0, hud_rect.y + 8.0, hud_rect.w - 28.0, 24.0),
            18.0,
            ctx.theme.accent,
            TextAlign::Left,
            Some(&ctx.fonts),
        );
        draw_ui_text_in_rect(
            &region_line,
            Rect::new(hud_rect.x + 14.0, hud_rect.y + 34.0, hud_rect.w - 28.0, 24.0),
            15.0,
            ctx.theme.text,
            TextAlign::Left,
            Some(&ctx.fonts),
        );
        draw_ui_text_in_rect(
            "[F5] New Seed  |  [Arrows/Wheel/MMB] Camera  |  [Esc] Quit",
            Rect::new(hud_rect.x + 14.0, hud_rect.y + 60.0, hud_rect.w - 28.0, 22.0),
            13.0,
            ctx.theme.text_muted,
            TextAlign::Left,
            Some(&ctx.fonts),
        );
    }
}
