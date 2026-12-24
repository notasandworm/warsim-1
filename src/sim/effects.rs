//! Decoupled Buff/Debuff status registry and unified unit stat modifier resolution.

use crate::balance::{
    DISEMBARK_DAMAGE_DEALT_MULT, DISEMBARK_DAMAGE_TAKEN_MULT, DISEMBARK_MOVE_SPEED_MULT,
    EMBARKED_SUPPLY_DRAIN_MULT, MAX_DAMAGE_TAKEN_MULT, MIN_DAMAGE_DEALT_MULT,
    MIN_DAMAGE_TAKEN_MULT, MIN_MOVE_SPEED_MULT, STARVING_ATTRITION_HP_PER_SEC,
    STARVING_DAMAGE_MULTIPLIER, STARVING_MOVE_SPEED_MULT, STARVING_SIEGE_MULTIPLIER,
    TERRAIN_EFFECT_SCALE, UNSUPPLIED_DAMAGE_MULTIPLIER, UNSUPPLIED_SIEGE_MULTIPLIER,
};
use crate::map::types_terrain::{Terrain, TileOverlay, effective_props_with_scale};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum StatusKind {
    Embarked = 0,
    Disembarking = 1,
    CutOff = 2,
    Starving = 3,
}

impl StatusKind {
    pub const COUNT: usize = 4;
    pub const ALL: [StatusKind; Self::COUNT] = [
        StatusKind::Embarked,
        StatusKind::Disembarking,
        StatusKind::CutOff,
        StatusKind::Starving,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn is_timed(self) -> bool {
        matches!(self, StatusKind::Disembarking)
    }

    #[inline]
    pub const fn spec(self) -> StatusSpec {
        match self {
            StatusKind::Embarked => StatusSpec {
                name: "Embarked",
                is_buff: false,
                modifiers: StatModifiers {
                    supply_drain_mult: EMBARKED_SUPPLY_DRAIN_MULT,
                    ..StatModifiers::NEUTRAL
                },
            },
            StatusKind::Disembarking => StatusSpec {
                name: "Disembarking",
                is_buff: false,
                modifiers: StatModifiers {
                    move_speed_mult: DISEMBARK_MOVE_SPEED_MULT,
                    damage_dealt_mult: DISEMBARK_DAMAGE_DEALT_MULT,
                    damage_taken_mult: DISEMBARK_DAMAGE_TAKEN_MULT,
                    ..StatModifiers::NEUTRAL
                },
            },
            StatusKind::CutOff => StatusSpec {
                name: "Cut Off",
                is_buff: false,
                modifiers: StatModifiers {
                    damage_dealt_mult: UNSUPPLIED_DAMAGE_MULTIPLIER,
                    siege_dps_mult: UNSUPPLIED_SIEGE_MULTIPLIER,
                    ..StatModifiers::NEUTRAL
                },
            },
            StatusKind::Starving => StatusSpec {
                name: "Starving",
                is_buff: false,
                modifiers: StatModifiers {
                    move_speed_mult: STARVING_MOVE_SPEED_MULT,
                    damage_dealt_mult: STARVING_DAMAGE_MULTIPLIER,
                    siege_dps_mult: STARVING_SIEGE_MULTIPLIER,
                    hp_per_sec: -STARVING_ATTRITION_HP_PER_SEC,
                    ..StatModifiers::NEUTRAL
                },
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatModifiers {
    pub move_speed_mult: f32,
    pub damage_dealt_mult: f32,
    pub damage_taken_mult: f32,
    pub siege_dps_mult: f32,
    pub hp_per_sec: f32,
    pub supply_drain_mult: f32,
}

impl StatModifiers {
    pub const NEUTRAL: Self = Self {
        move_speed_mult: 1.0,
        damage_dealt_mult: 1.0,
        damage_taken_mult: 1.0,
        siege_dps_mult: 1.0,
        hp_per_sec: 0.0,
        supply_drain_mult: 1.0,
    };

    #[inline]
    pub const fn combine(self, other: Self) -> Self {
        Self {
            move_speed_mult: self.move_speed_mult * other.move_speed_mult,
            damage_dealt_mult: self.damage_dealt_mult * other.damage_dealt_mult,
            damage_taken_mult: self.damage_taken_mult * other.damage_taken_mult,
            siege_dps_mult: self.siege_dps_mult * other.siege_dps_mult,
            hp_per_sec: self.hp_per_sec + other.hp_per_sec,
            supply_drain_mult: self.supply_drain_mult * other.supply_drain_mult,
        }
    }

    /// Formats non-neutral modifiers into a concise comma-separated summary for tooltips and HUD readouts.
    pub fn format_effects(&self) -> String {
        let mut parts = Vec::new();
        if (self.damage_dealt_mult - 1.0).abs() > 1e-3 {
            let pct = (self.damage_dealt_mult - 1.0) * 100.0;
            parts.push(format!("{pct:+.0}% combat"));
        }
        if (self.damage_taken_mult - 1.0).abs() > 1e-3 {
            let pct = (self.damage_taken_mult - 1.0) * 100.0;
            parts.push(format!("{pct:+.0}% dmg taken"));
        }
        if (self.move_speed_mult - 1.0).abs() > 1e-3 {
            let pct = (self.move_speed_mult - 1.0) * 100.0;
            parts.push(format!("{pct:+.0}% speed"));
        }
        if (self.siege_dps_mult - 1.0).abs() > 1e-3 {
            let pct = (self.siege_dps_mult - 1.0) * 100.0;
            parts.push(format!("{pct:+.0}% siege"));
        }
        if self.hp_per_sec.abs() > 1e-3 {
            parts.push(format!("{:+.1} HP/s", self.hp_per_sec));
        }
        if (self.supply_drain_mult - 1.0).abs() > 1e-3 {
            if self.supply_drain_mult <= 1e-3 {
                parts.push("supply paused".to_string());
            } else {
                parts.push(format!("{:.0}% supply drain", self.supply_drain_mult * 100.0));
            }
        }
        parts.join(", ")
    }
}

impl Default for StatModifiers {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusSpec {
    pub name: &'static str,
    pub is_buff: bool,
    pub modifiers: StatModifiers,
}

impl StatusSpec {
    /// Formats non-neutral stat modifiers into a concise comma-separated summary for tooltips.
    pub fn format_effects(&self) -> String {
        self.modifiers.format_effects()
    }
}

/// Extension hook for future unit ancestries or inherent traits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UnitTraits {
    pub modifiers: StatModifiers,
}

/// Zero-allocation per-entity container of active condition and timed statuses.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UnitStatuses {
    active_mask: u8,
    timers: [f32; StatusKind::COUNT],
}

impl UnitStatuses {
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.active_mask == 0
    }

    #[inline]
    pub const fn has(&self, kind: StatusKind) -> bool {
        (self.active_mask & (1u8 << kind.index())) != 0
    }

    #[cfg(test)]
    #[inline]
    pub const fn remaining(&self, kind: StatusKind) -> Option<f32> {
        if self.has(kind) && kind.is_timed() {
            Some(self.timers[kind.index()])
        } else {
            None
        }
    }

    #[inline]
    pub fn set_condition(&mut self, kind: StatusKind, active: bool) {
        let bit = 1u8 << kind.index();
        if active {
            self.active_mask |= bit;
        } else {
            self.active_mask &= !bit;
            self.timers[kind.index()] = 0.0;
        }
    }

    /// Sets or extends a timed status (keeps the longer remaining duration).
    #[inline]
    pub fn apply_timed(&mut self, kind: StatusKind, duration_sec: f32) {
        if duration_sec <= 0.0 {
            return;
        }
        let idx = kind.index();
        let bit = 1u8 << idx;
        self.active_mask |= bit;
        if self.timers[idx] < duration_sec {
            self.timers[idx] = duration_sec;
        }
    }

    /// Sets or overwrites a timed status's remaining duration.
    #[inline]
    pub fn set_timed(&mut self, kind: StatusKind, duration_sec: f32) {
        if duration_sec <= 0.0 {
            self.clear(kind);
            return;
        }
        let idx = kind.index();
        self.active_mask |= 1u8 << idx;
        self.timers[idx] = duration_sec;
    }

    #[inline]
    pub fn clear(&mut self, kind: StatusKind) {
        self.active_mask &= !(1u8 << kind.index());
        self.timers[kind.index()] = 0.0;
    }

    pub fn tick_timed(&mut self, dt: f32) {
        for kind in StatusKind::ALL {
            if !kind.is_timed() || !self.has(kind) {
                continue;
            }
            let idx = kind.index();
            self.timers[idx] -= dt;
            if self.timers[idx] <= 0.0 {
                self.clear(kind);
            }
        }
    }

    pub fn merge_with(&mut self, other: &UnitStatuses) {
        for kind in StatusKind::ALL {
            if !other.has(kind) {
                continue;
            }
            if kind.is_timed() {
                self.apply_timed(kind, other.timers[kind.index()]);
            } else {
                self.set_condition(kind, true);
            }
        }
    }

    pub fn active_kinds(&self) -> impl Iterator<Item = StatusKind> + '_ {
        StatusKind::ALL
            .into_iter()
            .filter(move |&kind| self.has(kind))
    }
}

/// Computes terrain + overlay modifiers for a single Maniple at the given `terrain_scale`.
pub fn terrain_modifiers(
    terrain: Terrain,
    overlay: Option<TileOverlay>,
    terrain_scale: f32,
) -> StatModifiers {
    let props = effective_props_with_scale(terrain, overlay, terrain_scale);
    StatModifiers {
        move_speed_mult: props.move_speed_mult,
        damage_dealt_mult: props.damage_dealt_mult,
        damage_taken_mult: props.damage_taken_mult,
        siege_dps_mult: 1.0,
        hp_per_sec: 0.0,
        supply_drain_mult: 1.0,
    }
}

/// Formats active terrain/overlay modifiers for HUD tooltips and hover chips.
pub fn format_terrain_effects(
    terrain: Terrain,
    overlay: Option<TileOverlay>,
    terrain_scale: f32,
) -> String {
    let props = effective_props_with_scale(terrain, overlay, terrain_scale);
    if !props.passable {
        return "Impassable".to_string();
    }
    terrain_modifiers(terrain, overlay, terrain_scale).format_effects()
}

/// Resolves effective unit modifiers from cell terrain/overlay, inherent traits, and active statuses
/// using the global `TERRAIN_EFFECT_SCALE`.
pub fn resolve_unit_modifiers(
    terrain: Terrain,
    overlay: Option<TileOverlay>,
    traits: UnitTraits,
    statuses: Option<&UnitStatuses>,
) -> StatModifiers {
    resolve_unit_modifiers_with_scale(terrain, overlay, TERRAIN_EFFECT_SCALE, traits, statuses)
}

/// Resolves effective unit modifiers with an explicit `terrain_scale` (for playtest tuning & tests).
pub fn resolve_unit_modifiers_with_scale(
    terrain: Terrain,
    overlay: Option<TileOverlay>,
    terrain_scale: f32,
    traits: UnitTraits,
    statuses: Option<&UnitStatuses>,
) -> StatModifiers {
    let base_terrain = terrain_modifiers(terrain, overlay, terrain_scale);
    let mut resolved = base_terrain.combine(traits.modifiers);

    if let Some(st) = statuses {
        let embarked = st.has(StatusKind::Embarked);
        for kind in st.active_kinds() {
            if embarked && kind == StatusKind::Disembarking {
                continue;
            }
            resolved = resolved.combine(kind.spec().modifiers);
        }
    }

    if base_terrain.move_speed_mult > 0.0 {
        resolved.move_speed_mult = resolved.move_speed_mult.max(MIN_MOVE_SPEED_MULT);
    }
    resolved.damage_dealt_mult = resolved.damage_dealt_mult.max(MIN_DAMAGE_DEALT_MULT);
    resolved.damage_taken_mult = resolved
        .damage_taken_mult
        .clamp(MIN_DAMAGE_TAKEN_MULT, MAX_DAMAGE_TAKEN_MULT);
    resolved.siege_dps_mult = resolved.siege_dps_mult.max(0.0);
    resolved.supply_drain_mult = resolved.supply_drain_mult.max(0.0);
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_unit_modifiers_clamps_stacked_debuffs_and_suppresses_disembark_at_sea() {
        let mut statuses = UnitStatuses::default();
        statuses.set_condition(StatusKind::Embarked, true);
        statuses.set_timed(StatusKind::Disembarking, 2.5);
        statuses.set_condition(StatusKind::Starving, true);

        let water_mods = resolve_unit_modifiers_with_scale(
            Terrain::DeepWater,
            None,
            1.0,
            UnitTraits::default(),
            Some(&statuses),
        );
        assert!(
            (water_mods.supply_drain_mult - EMBARKED_SUPPLY_DRAIN_MULT).abs() < 1e-6,
            "embarked status should govern water supply drain multiplier"
        );
        // DeepWater (0.50) * Starving (0.75) = 0.375 (>= MIN_MOVE_SPEED_MULT 0.35),
        // without Disembarking (0.80) double-stacking while at sea.
        assert!((water_mods.move_speed_mult - 0.50 * STARVING_MOVE_SPEED_MULT).abs() < 1e-5);
        // DeepWater (0.40) * Starving (0.60) = 0.24 -> clamped at MIN_DAMAGE_DEALT_MULT (0.30).
        assert!((water_mods.damage_dealt_mult - MIN_DAMAGE_DEALT_MULT).abs() < 1e-6);
        assert!((water_mods.damage_taken_mult - 1.60).abs() < 1e-6);

        // On Forest land with Disembarking + Starving, multipliers stack cleanly within clamps.
        statuses.set_condition(StatusKind::Embarked, false);
        let land_mods = resolve_unit_modifiers_with_scale(
            Terrain::Forest,
            None,
            1.0,
            UnitTraits::default(),
            Some(&statuses),
        );
        assert!(land_mods.move_speed_mult >= MIN_MOVE_SPEED_MULT);
        assert!(land_mods.damage_dealt_mult >= MIN_DAMAGE_DEALT_MULT);
        assert!((land_mods.damage_taken_mult - 0.80 * DISEMBARK_DAMAGE_TAKEN_MULT).abs() < 1e-5);
        assert!((land_mods.hp_per_sec + STARVING_ATTRITION_HP_PER_SEC).abs() < 1e-5);
    }

    #[test]
    fn test_resolve_unit_modifiers_terrain_scale_and_safety_floor() {
        let forest_zero = resolve_unit_modifiers_with_scale(
            Terrain::Forest,
            None,
            0.0,
            UnitTraits::default(),
            None,
        );
        assert!((forest_zero.move_speed_mult - 1.0).abs() < 1e-6);
        assert!((forest_zero.damage_taken_mult - 1.0).abs() < 1e-6);

        let hills_high = resolve_unit_modifiers_with_scale(
            Terrain::Hills,
            None,
            1.5,
            UnitTraits::default(),
            None,
        );
        assert!((hills_high.damage_dealt_mult - 1.30).abs() < 1e-6);

        // Extreme scale must not push Forest damage_taken_mult below MIN_DAMAGE_TAKEN_MULT.
        let forest_extreme = resolve_unit_modifiers_with_scale(
            Terrain::Forest,
            None,
            4.0,
            UnitTraits::default(),
            None,
        );
        assert!((forest_extreme.damage_taken_mult - MIN_DAMAGE_TAKEN_MULT).abs() < 1e-6);
    }

    #[test]
    fn test_format_terrain_effects_matches_scale_and_impassable() {
        assert_eq!(format_terrain_effects(Terrain::Plains, None, 1.0), "");
        assert_eq!(format_terrain_effects(Terrain::Forest, None, 0.0), "");
        let forest_text = format_terrain_effects(Terrain::Forest, None, 1.0);
        assert!(forest_text.contains("-20% dmg taken"));
        assert!(forest_text.contains("-25% speed"));

        let hills_text = format_terrain_effects(Terrain::Hills, None, 1.0);
        assert!(hills_text.contains("+20% combat"));
        assert!(hills_text.contains("-20% speed"));

        let road_forest_zero =
            format_terrain_effects(Terrain::Forest, Some(TileOverlay::Road), 0.0);
        assert_eq!(road_forest_zero, "+30% speed");

        assert_eq!(
            format_terrain_effects(Terrain::Cliff, None, 1.0),
            "Impassable"
        );
    }

    #[test]
    fn test_unit_statuses_timed_expiry_and_merge_with() {
        let mut a = UnitStatuses::default();
        a.set_timed(StatusKind::Disembarking, 1.0);
        a.set_condition(StatusKind::CutOff, true);

        let mut b = UnitStatuses::default();
        b.set_timed(StatusKind::Disembarking, 2.2);
        b.set_condition(StatusKind::Starving, true);

        a.merge_with(&b);
        assert!(a.has(StatusKind::CutOff));
        assert!(a.has(StatusKind::Starving));
        assert_eq!(a.remaining(StatusKind::Disembarking), Some(2.2));

        a.tick_timed(2.3);
        assert!(!a.has(StatusKind::Disembarking));
        assert_eq!(a.remaining(StatusKind::Disembarking), None);
        assert!(a.has(StatusKind::CutOff));
        assert!(a.has(StatusKind::Starving));
    }

    #[test]
    fn test_status_spec_format_effects_reflects_balance_constants() {
        let starving_text = StatusKind::Starving.spec().format_effects();
        assert!(starving_text.contains("-40% combat"));
        assert!(starving_text.contains("-25% speed"));
        assert!(starving_text.contains("-75% siege"));
        assert!(starving_text.contains("-1.2 HP/s"));

        let cutoff_text = StatusKind::CutOff.spec().format_effects();
        assert!(cutoff_text.contains("-25% combat"));
        assert!(cutoff_text.contains("-50% siege"));
    }
}
