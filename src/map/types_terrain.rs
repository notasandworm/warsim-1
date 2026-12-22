//! Single source of truth for base terrain types, tile overlays, and tuning constants.
//!
//! Gameplay model:
//! - Every map cell has a base `Terrain` and an optional `TileOverlay`.
//! - `effective_props` starts from the base `Terrain` and overrides individual fields
//!   wherever the `TileOverlay` specifies `Some(...)`.
//! - This lets a `Road` through a `Forest` override speed/path cost while preserving
//!   the Forest's defensive cover, and lets a `Bridge` override passability over a `River`.

// --- Base Terrain Tuning Constants ---

pub const PLAINS_PATH_COST: u32 = 10;
pub const PLAINS_MOVE_SPEED_MULT: f32 = 1.0;
pub const PLAINS_DAMAGE_DEALT_MULT: f32 = 1.0;
pub const PLAINS_DAMAGE_TAKEN_MULT: f32 = 1.0;

pub const FOREST_PATH_COST: u32 = 14;
pub const FOREST_MOVE_SPEED_MULT: f32 = 0.75;
pub const FOREST_DAMAGE_DEALT_MULT: f32 = 1.0;
pub const FOREST_DAMAGE_TAKEN_MULT: f32 = 0.80;

pub const HILLS_PATH_COST: u32 = 13;
pub const HILLS_MOVE_SPEED_MULT: f32 = 0.80;
pub const HILLS_DAMAGE_DEALT_MULT: f32 = 1.20;
pub const HILLS_DAMAGE_TAKEN_MULT: f32 = 1.0;

pub const IMPASSABLE_PATH_COST: u32 = u32::MAX;
pub const IMPASSABLE_MOVE_SPEED_MULT: f32 = 0.0;

// --- Tile Overlay Tuning Constants ---

pub const ROAD_PATH_COST: u32 = 7;
pub const ROAD_MOVE_SPEED_MULT: f32 = 1.30;
pub const ROAD_BUILD_COST: f32 = 40.0;

pub const BRIDGE_PATH_COST: u32 = 10;
pub const BRIDGE_MOVE_SPEED_MULT: f32 = 1.0;

// --- Naval & Disembark Tuning Constants ---

pub const PORT_BUILD_COST: f32 = 60.0;
pub const SHALLOW_WATER_PATH_COST: u32 = 26;
pub const SHALLOW_WATER_MOVE_SPEED_MULT: f32 = 0.55;
pub const DEEP_WATER_PATH_COST: u32 = 36;
pub const DEEP_WATER_MOVE_SPEED_MULT: f32 = 0.50;
pub const WATER_DAMAGE_DEALT_MULT: f32 = 0.40;
pub const WATER_DAMAGE_TAKEN_MULT: f32 = 1.60;

pub const DISEMBARK_DEBUFF_DURATION: f32 = 3.5;
pub const DISEMBARK_MOVE_SPEED_MULT: f32 = 0.75;
pub const DISEMBARK_DAMAGE_DEALT_MULT: f32 = 0.75;
pub const DISEMBARK_DAMAGE_TAKEN_MULT: f32 = 1.35;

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
