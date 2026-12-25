use coffeebean::toolkit::prelude::*;

use crate::map::stamps::TerrainStampAtlas;
use crate::sim::events::GameEvent;
use crate::ui::icons::IconAtlas;

pub const SCREEN_WIDTH: f32 = 1920.0;
pub const SCREEN_HEIGHT: f32 = 1080.0;
pub const WORLD_WIDTH: f32 = 4800.0;
pub const WORLD_HEIGHT: f32 = 2700.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GameAction {
    SelectArmy1,
    SelectArmy2,
    SelectOnMap,
    OrderBanner,
    ToggleStance,
    BuildRoad,
    BuildPort,
    BuildFort,
    CamLeft,
    CamRight,
    CamUp,
    CamDown,
    RegenerateMap,
    CycleArchetype,
    CycleMapSize,
    CycleNationCount,
    TogglePause,
    ToggleHelp,
    ToggleDebugOverlay,
    ToggleFullscreen,
    CancelOrMenu,
}

pub fn build_default_input_mapper() -> InputMapper<GameAction> {
    let mut input = InputMapper::new();
    input.bind(GameAction::SelectArmy1, KeyCode::Key1);
    input.bind(GameAction::SelectArmy2, KeyCode::Key2);
    input.bind(GameAction::SelectOnMap, MouseButton::Left);
    input.bind(GameAction::OrderBanner, MouseButton::Right);
    input.bind(GameAction::ToggleStance, KeyCode::H);
    input.bind(GameAction::BuildRoad, KeyCode::B);
    input.bind(GameAction::BuildPort, KeyCode::P);
    input.bind(GameAction::BuildFort, KeyCode::F);
    // Arrow keys keep camera pan separate from army hotkeys.
    input.bind(GameAction::CamLeft, KeyCode::Left);
    input.bind(GameAction::CamRight, KeyCode::Right);
    input.bind(GameAction::CamUp, KeyCode::Up);
    input.bind(GameAction::CamDown, KeyCode::Down);
    input.bind(GameAction::RegenerateMap, KeyCode::F5);
    input.bind(GameAction::CycleArchetype, KeyCode::F6);
    input.bind(GameAction::CycleMapSize, KeyCode::F7);
    input.bind(GameAction::CycleNationCount, KeyCode::F8);
    input.bind(GameAction::TogglePause, KeyCode::Space);
    input.bind(GameAction::ToggleHelp, KeyCode::F1);
    input.bind(GameAction::ToggleDebugOverlay, KeyCode::F3);
    input.bind(GameAction::ToggleFullscreen, KeyCode::F11);
    input.bind(GameAction::CancelOrMenu, KeyCode::Escape);
    input
}

pub struct GameCtx {
    pub input: InputMapper<GameAction>,
    pub events: EventQueue<GameEvent>,
    pub fonts: FontRegistry,
    pub theme: UiTheme,
    pub icons: Option<IconAtlas>,
    pub terrain_stamps: Option<TerrainStampAtlas>,
    pub camera: PanZoomCamera,
    pub fullscreen: bool,
}

impl GameCtx {
    pub fn new() -> Self {
        let regular_png = include_bytes!("../../coffeebean/assets/fonts/NotoSans-Regular.msdf.png");
        let regular_json =
            include_bytes!("../../coffeebean/assets/fonts/NotoSans-Regular.msdf.json");
        let bold_png = include_bytes!("../../coffeebean/assets/fonts/NotoSans-Bold.msdf.png");
        let bold_json = include_bytes!("../../coffeebean/assets/fonts/NotoSans-Bold.msdf.json");

        let msdf_regular = FontRegistry::load_msdf_prebaked(regular_png, regular_json);
        let msdf_bold = FontRegistry::load_msdf_prebaked(bold_png, bold_json);

        if let Some(ref regular) = msdf_regular {
            set_primary_msdf_font(regular.clone());
        }

        let fonts = FontRegistry::new()
            .with_msdf_body(msdf_regular)
            .with_msdf_title(msdf_bold, 28.0);

        let bounds = Rect::new(0.0, 0.0, WORLD_WIDTH, WORLD_HEIGHT);
        let camera = PanZoomCamera::new(vec2(WORLD_WIDTH * 0.5, WORLD_HEIGHT * 0.5), 0.4, bounds)
            .with_zoom_limits(0.4, 2.5);

        Self {
            input: build_default_input_mapper(),
            events: EventQueue::new(),
            fonts,
            theme: UiTheme::obsidian(),
            icons: Some(IconAtlas::load_embedded()),
            terrain_stamps: Some(TerrainStampAtlas::load_embedded()),
            camera,
            fullscreen: false,
        }
    }

    #[allow(dead_code)]
    pub fn new_headless() -> Self {
        let bounds = Rect::new(0.0, 0.0, WORLD_WIDTH, WORLD_HEIGHT);
        let camera = PanZoomCamera::new(vec2(WORLD_WIDTH * 0.5, WORLD_HEIGHT * 0.5), 0.4, bounds)
            .with_zoom_limits(0.4, 2.5);

        Self {
            input: build_default_input_mapper(),
            events: EventQueue::new(),
            fonts: FontRegistry::new(),
            theme: UiTheme::obsidian(),
            icons: None,
            terrain_stamps: None,
            camera,
            fullscreen: false,
        }
    }
}
