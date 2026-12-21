use coffeebean::toolkit::prelude::Vec2;

use crate::map::grid::{FactionId, RegionId};

/// Decoupled simulation events processed via `EventQueue<GameEvent>`.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GameEvent {
    RegionCaptured {
        region_id: RegionId,
        old_owner: Option<FactionId>,
        new_owner: FactionId,
        origin_world: Vec2,
    },
    SupplyUpdated,
    NationEliminated {
        faction: FactionId,
    },
}
