mod app;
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
        window_width: 1280,
        window_height: 720,
        window_resizable: true,
        ..Default::default()
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    let vscreen = VirtualScreen::new(SCREEN_WIDTH, SCREEN_HEIGHT, FilterMode::Nearest);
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

        vscreen.begin();
        scenes.draw_virtual(&vscreen, &mut ctx);
        vscreen.end(Color::from_rgba(12, 13, 16, 255));

        scenes.draw_screen(&vscreen, &mut ctx);
        next_frame().await;
    }
}
