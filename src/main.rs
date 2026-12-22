mod app;
mod balance;
mod config;
mod map;
mod scenes;
mod sim;
mod ui;

use coffeebean::toolkit::prelude::*;

use crate::app::{GameCtx, SCREEN_HEIGHT, SCREEN_WIDTH};
use crate::scenes::play::PlayScene;

fn window_conf() -> Conf {
    Conf {
        window_title: "war-1".to_string(),
        window_width: 1600,
        window_height: 900,
        window_resizable: true,
        high_dpi: true,
        ..Default::default()
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    let vscreen = VirtualScreen::new_bounds(SCREEN_WIDTH, SCREEN_HEIGHT);
    let mut timestep = FixedTimestep::new_60hz();
    let mut ctx = GameCtx::new();
    let mut scenes = SceneStack::with_scene(Box::new(PlayScene::new(1337)), &mut ctx);

    loop {
        let dt = get_frame_time();
        ctx.input.update();

        if !scenes.update(dt, &mut ctx) {
            break;
        }

        timestep.accumulate(dt);
        while timestep.step() {
            scenes.fixed_update(timestep.fixed_dt, &mut ctx);
        }

        set_default_camera();
        clear_background(Color::from_rgba(12, 13, 16, 255));
        scenes.draw_screen(&vscreen, &mut ctx);
        next_frame().await;
    }
}
