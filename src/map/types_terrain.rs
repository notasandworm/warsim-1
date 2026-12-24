//! Terrain types, tile overlays, and property resolution.
//!
//! Tuning constants are centralized in `crate::balance` and re-exported here
//! for backward-compatible module imports.

pub use crate::balance::{
    BRIDGE_MOVE_SPEED_MULT, BRIDGE_PATH_COST, DEEP_WATER_MOVE_SPEED_MULT, DEEP_WATER_PATH_COST,
    DISEMBARK_DEBUFF_DURATION, FOREST_DAMAGE_DEALT_MULT, FOREST_DAMAGE_TAKEN_MULT,
    FOREST_MOVE_SPEED_MULT, FOREST_PATH_COST, HILLS_DAMAGE_DEALT_MULT, HILLS_DAMAGE_TAKEN_MULT,
    HILLS_MOVE_SPEED_MULT, HILLS_PATH_COST, IMPASSABLE_MOVE_SPEED_MULT, IMPASSABLE_PATH_COST,
    PLAINS_DAMAGE_DEALT_MULT, PLAINS_DAMAGE_TAKEN_MULT, PLAINS_MOVE_SPEED_MULT, PLAINS_PATH_COST,
    PORT_BUILD_COST, ROAD_BUILD_COST, ROAD_MOVE_SPEED_MULT, ROAD_PATH_COST,
    SHALLOW_WATER_MOVE_SPEED_MULT, SHALLOW_WATER_PATH_COST, TERRAIN_EFFECT_SCALE,
    WATER_DAMAGE_DEALT_MULT, WATER_DAMAGE_TAKEN_MULT,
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

/// Resolves terrain + overlay properties with natural land terrain (`Forest`, `Hills`)
/// deviations around neutral `1.0` scaled by `scale`.
/// Roads/Bridges keep their own speed and path costs; Water and Cliffs/Rivers stay unchanged.
pub fn effective_props_with_scale(
    terrain: Terrain,
    overlay: Option<TileOverlay>,
    scale: f32,
) -> TerrainProps {
    let scale = scale.max(0.0);
    let mut props = effective_props(terrain, overlay);
    if matches!(terrain, Terrain::Forest | Terrain::Hills) {
        props.damage_dealt_mult = (1.0 + (props.damage_dealt_mult - 1.0) * scale).max(0.0);
        props.damage_taken_mult = (1.0 + (props.damage_taken_mult - 1.0) * scale).max(0.0);
        if overlay.is_none() {
            props.move_speed_mult = (1.0 + (props.move_speed_mult - 1.0) * scale).max(0.05);
            let base_cost = props.path_cost as f32;
            let plains = PLAINS_PATH_COST as f32;
            props.path_cost = (plains + (base_cost - plains) * scale).round().max(1.0) as u32;
        }
    }
    props
}

/// Resolves terrain + overlay properties using the global `TERRAIN_EFFECT_SCALE`.
#[allow(dead_code)]
#[inline]
pub fn effective_props_scaled(terrain: Terrain, overlay: Option<TileOverlay>) -> TerrainProps {
    effective_props_with_scale(terrain, overlay, TERRAIN_EFFECT_SCALE)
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

    #[test]
    fn test_effective_props_with_scale_behavior() {
        // At 0.0, natural Forest & Hills become neutral while keeping passability.
        let forest_zero = effective_props_with_scale(Terrain::Forest, None, 0.0);
        assert_eq!(forest_zero.path_cost, PLAINS_PATH_COST);
        assert!((forest_zero.move_speed_mult - 1.0).abs() < 1e-6);
        assert!((forest_zero.damage_dealt_mult - 1.0).abs() < 1e-6);
        assert!((forest_zero.damage_taken_mult - 1.0).abs() < 1e-6);

        let hills_zero = effective_props_with_scale(Terrain::Hills, None, 0.0);
        assert_eq!(hills_zero.path_cost, PLAINS_PATH_COST);
        assert!((hills_zero.damage_dealt_mult - 1.0).abs() < 1e-6);

        // Road on Forest still keeps full Road speed/cost while Forest cover scales to 0.
        let forest_road_zero =
            effective_props_with_scale(Terrain::Forest, Some(TileOverlay::Road), 0.0);
        assert_eq!(forest_road_zero.path_cost, ROAD_PATH_COST);
        assert!((forest_road_zero.move_speed_mult - ROAD_MOVE_SPEED_MULT).abs() < 1e-6);
        assert!((forest_road_zero.damage_taken_mult - 1.0).abs() < 1e-6);

        // At 1.5, Forest cover and Hills attack bonus amplify proportionally.
        let forest_high = effective_props_with_scale(Terrain::Forest, None, 1.5);
        assert!((forest_high.damage_taken_mult - 0.70).abs() < 1e-6);
        assert!((forest_high.move_speed_mult - 0.625).abs() < 1e-6);

        let hills_high = effective_props_with_scale(Terrain::Hills, None, 1.5);
        assert!((hills_high.damage_dealt_mult - 1.30).abs() < 1e-6);

        // Water and Cliff/River remain unaffected by terrain scale.
        let water_zero = effective_props_with_scale(Terrain::DeepWater, None, 0.0);
        assert!((water_zero.damage_dealt_mult - WATER_DAMAGE_DEALT_MULT).abs() < 1e-6);
        assert!((water_zero.damage_taken_mult - WATER_DAMAGE_TAKEN_MULT).abs() < 1e-6);
        assert!(!effective_props_with_scale(Terrain::Cliff, None, 0.0).passable);
        assert!(!effective_props_with_scale(Terrain::River, None, 1.5).passable);
    }
}
