//! Terrain types, tile overlays, and property resolution.
//!
//! Tuning constants are centralized in `crate::balance` and re-exported here
//! for backward-compatible module imports.

pub use crate::balance::{
    BRIDGE_MOVE_SPEED_MULT, BRIDGE_PATH_COST, DEEP_WATER_MOVE_SPEED_MULT, DEEP_WATER_PATH_COST,
    DISEMBARK_DAMAGE_DEALT_MULT, DISEMBARK_DAMAGE_TAKEN_MULT, DISEMBARK_DEBUFF_DURATION,
    DISEMBARK_MOVE_SPEED_MULT, FOREST_DAMAGE_DEALT_MULT, FOREST_DAMAGE_TAKEN_MULT,
    FOREST_MOVE_SPEED_MULT, FOREST_PATH_COST, HILLS_DAMAGE_DEALT_MULT, HILLS_DAMAGE_TAKEN_MULT,
    HILLS_MOVE_SPEED_MULT, HILLS_PATH_COST, IMPASSABLE_MOVE_SPEED_MULT, IMPASSABLE_PATH_COST,
    PLAINS_DAMAGE_DEALT_MULT, PLAINS_DAMAGE_TAKEN_MULT, PLAINS_MOVE_SPEED_MULT, PLAINS_PATH_COST,
    PORT_BUILD_COST, ROAD_BUILD_COST, ROAD_MOVE_SPEED_MULT, ROAD_PATH_COST,
    SHALLOW_WATER_MOVE_SPEED_MULT, SHALLOW_WATER_PATH_COST, WATER_DAMAGE_DEALT_MULT,
    WATER_DAMAGE_TAKEN_MULT,
};

/// Base ground layer stored on every map cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Terrain {
    Plains,
    Forest,
    Hills,
    River,
    Cliff,
    ShallowWater,
    DeepWater,
}

/// Optional infrastructure or structure layer placed on top of base `Terrain`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TileOverlay {
    Road,
    Bridge,
}

/// Resolved gameplay properties for a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainProps {
    pub passable: bool,
    pub path_cost: u32,
    pub move_speed_mult: f32,
    pub damage_dealt_mult: f32,
    pub damage_taken_mult: f32,
}

/// Partial overrides applied by a `TileOverlay` on top of base `Terrain`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayProps {
    pub passable: Option<bool>,
    pub path_cost: Option<u32>,
    pub move_speed_mult: Option<f32>,
    pub damage_dealt_mult: Option<f32>,
    pub damage_taken_mult: Option<f32>,
}

impl Terrain {
    #[inline]
    pub const fn is_water(self) -> bool {
        matches!(self, Terrain::ShallowWater | Terrain::DeepWater)
    }

    pub const fn name(self) -> &'static str {
        match self {
            Terrain::Plains => "Plains",
            Terrain::Forest => "Forest",
            Terrain::Hills => "Hills",
            Terrain::River => "River",
            Terrain::Cliff => "Cliff",
            Terrain::ShallowWater => "Shallow Water",
            Terrain::DeepWater => "Deep Water",
        }
    }

    pub const fn props(self) -> TerrainProps {
        match self {
            Terrain::Plains => TerrainProps {
                passable: true,
                path_cost: PLAINS_PATH_COST,
                move_speed_mult: PLAINS_MOVE_SPEED_MULT,
                damage_dealt_mult: PLAINS_DAMAGE_DEALT_MULT,
                damage_taken_mult: PLAINS_DAMAGE_TAKEN_MULT,
            },
            Terrain::Forest => TerrainProps {
                passable: true,
                path_cost: FOREST_PATH_COST,
                move_speed_mult: FOREST_MOVE_SPEED_MULT,
                damage_dealt_mult: FOREST_DAMAGE_DEALT_MULT,
                damage_taken_mult: FOREST_DAMAGE_TAKEN_MULT,
            },
            Terrain::Hills => TerrainProps {
                passable: true,
                path_cost: HILLS_PATH_COST,
                move_speed_mult: HILLS_MOVE_SPEED_MULT,
                damage_dealt_mult: HILLS_DAMAGE_DEALT_MULT,
                damage_taken_mult: HILLS_DAMAGE_TAKEN_MULT,
            },
            Terrain::ShallowWater => TerrainProps {
                passable: true,
                path_cost: SHALLOW_WATER_PATH_COST,
                move_speed_mult: SHALLOW_WATER_MOVE_SPEED_MULT,
                damage_dealt_mult: WATER_DAMAGE_DEALT_MULT,
                damage_taken_mult: WATER_DAMAGE_TAKEN_MULT,
            },
            Terrain::DeepWater => TerrainProps {
                passable: true,
                path_cost: DEEP_WATER_PATH_COST,
                move_speed_mult: DEEP_WATER_MOVE_SPEED_MULT,
                damage_dealt_mult: WATER_DAMAGE_DEALT_MULT,
                damage_taken_mult: WATER_DAMAGE_TAKEN_MULT,
            },
            Terrain::River | Terrain::Cliff => TerrainProps {
                passable: false,
                path_cost: IMPASSABLE_PATH_COST,
                move_speed_mult: IMPASSABLE_MOVE_SPEED_MULT,
                damage_dealt_mult: 1.0,
                damage_taken_mult: 1.0,
            },
        }
    }
}

impl TileOverlay {
    #[allow(dead_code)]
    pub const fn name(self) -> &'static str {
        match self {
            TileOverlay::Road => "Road",
            TileOverlay::Bridge => "Bridge",
        }
    }

    pub const fn props(self) -> OverlayProps {
        match self {
            TileOverlay::Road => OverlayProps {
                passable: None,
                path_cost: Some(ROAD_PATH_COST),
                move_speed_mult: Some(ROAD_MOVE_SPEED_MULT),
                damage_dealt_mult: None,
                damage_taken_mult: None,
            },
            TileOverlay::Bridge => OverlayProps {
                passable: Some(true),
                path_cost: Some(BRIDGE_PATH_COST),
                move_speed_mult: Some(BRIDGE_MOVE_SPEED_MULT),
                damage_dealt_mult: None,
                damage_taken_mult: None,
            },
        }
    }
}

/// Combines base `Terrain` properties with optional `TileOverlay` overrides.
pub const fn effective_props(terrain: Terrain, overlay: Option<TileOverlay>) -> TerrainProps {
    let base = terrain.props();
    let Some(ov) = overlay else {
        return base;
    };
    let o = ov.props();
    TerrainProps {
        passable: match o.passable {
            Some(v) => v,
            None => base.passable,
        },
        path_cost: match o.path_cost {
            Some(v) => v,
            None => base.path_cost,
        },
        move_speed_mult: match o.move_speed_mult {
            Some(v) => v,
            None => base.move_speed_mult,
        },
        damage_dealt_mult: match o.damage_dealt_mult {
            Some(v) => v,
            None => base.damage_dealt_mult,
        },
        damage_taken_mult: match o.damage_taken_mult {
            Some(v) => v,
            None => base.damage_taken_mult,
        },
    }
}

/// Human-readable label for a cell's terrain and overlay layers.
pub fn format_tile_label(terrain: Terrain, overlay: Option<TileOverlay>) -> String {
    match overlay {
        Some(TileOverlay::Bridge) => "Bridge".to_string(),
        Some(TileOverlay::Road) => {
            if terrain == Terrain::Plains {
                "Road".to_string()
            } else {
                format!("{} + Road", terrain.name())
            }
        }
        None => terrain.name().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bridge_overrides_river_passability() {
        let raw_river = effective_props(Terrain::River, None);
        assert!(!raw_river.passable);

        let bridged = effective_props(Terrain::River, Some(TileOverlay::Bridge));
        assert!(bridged.passable);
        assert_eq!(bridged.path_cost, BRIDGE_PATH_COST);
        assert_eq!(bridged.move_speed_mult, BRIDGE_MOVE_SPEED_MULT);
    }

    #[test]
    fn test_road_through_forest_keeps_forest_cover() {
        let props = effective_props(Terrain::Forest, Some(TileOverlay::Road));
        assert!(props.passable);
        assert_eq!(props.path_cost, ROAD_PATH_COST);
        assert_eq!(props.move_speed_mult, ROAD_MOVE_SPEED_MULT);
        assert_eq!(props.damage_taken_mult, FOREST_DAMAGE_TAKEN_MULT);
        assert_eq!(props.damage_dealt_mult, FOREST_DAMAGE_DEALT_MULT);
    }

    #[test]
    fn test_hills_damage_bonus() {
        let props = effective_props(Terrain::Hills, None);
        assert!(props.damage_dealt_mult > 1.0);
        assert!(props.move_speed_mult < 1.0);
    }

    #[test]
    fn test_format_tile_label_combinations() {
        assert_eq!(format_tile_label(Terrain::Plains, None), "Plains");
        assert_eq!(
            format_tile_label(Terrain::Plains, Some(TileOverlay::Road)),
            "Road"
        );
        assert_eq!(
            format_tile_label(Terrain::Forest, Some(TileOverlay::Road)),
            "Forest + Road"
        );
        assert_eq!(
            format_tile_label(Terrain::River, Some(TileOverlay::Bridge)),
            "Bridge"
        );
    }
}
