use coffeebean::toolkit::prelude::{
    DespawnQueue, EntityAllocator, EntityId, SparseSet, Vec2,
};

use crate::map::grid::FactionId;
use crate::sim::effects::{StatusKind, UnitStatuses};

pub use crate::balance::{
    MANIPLE_CAPACITY, SOLDIER_AGGRO_RADIUS, SOLDIER_ATTACK_COOLDOWN, SOLDIER_ATTACK_DAMAGE,
    SOLDIER_ATTACK_RANGE, SOLDIER_COST, SOLDIER_MAX_HP, SOLDIER_MOVE_SPEED,
    SUPPLY_RESERVE_MAX_SEC, TRAIN_BATCH_SIZE,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombatState {
    Marching,
    Engaging(EntityId),
    Fighting(EntityId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmyLink {
    Army { army: usize, card: usize },
}

impl ArmyLink {
    #[inline]
    pub const fn army_card(army: usize, card: usize) -> Self {
        Self::Army { army, card }
    }

    #[inline]
    pub const fn army_idx(self) -> usize {
        match self {
            Self::Army { army, .. } => army,
        }
    }

    #[inline]
    pub const fn card_idx(self) -> usize {
        match self {
            Self::Army { card, .. } => card,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    pub faction: FactionId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Health {
    pub hp: f32,
    pub max_hp: f32,
}

#[inline]
pub fn alive_soldiers_from_hp(hp: f32) -> u16 {
    if hp <= 0.0 {
        0
    } else {
        (hp / SOLDIER_MAX_HP).ceil() as u16
    }
}

/// Decoupled `SparseSet<T>` component pools for disjoint Rust borrows without `RefCell`.
pub struct UnitPools {
    pub allocator: EntityAllocator,
    pub despawns: DespawnQueue,
    pub positions: SparseSet<Vec2>,
    pub velocities: SparseSet<Vec2>,
    pub facings: SparseSet<Vec2>,
    pub units: SparseSet<Unit>,
    pub health: SparseSet<Health>,
    pub combat_states: SparseSet<CombatState>,
    pub army_links: SparseSet<ArmyLink>,
    pub attack_timers: SparseSet<f32>,
    pub hit_flashes: SparseSet<f32>,
    /// Active buffs and debuffs per entity (only inserted while at least one status is active).
    pub statuses: SparseSet<UnitStatuses>,
    /// World position where an active `Engaging` chase began, used to bound detour distance.
    pub engage_origins: SparseSet<Vec2>,
    /// Elapsed seconds spent `Engaging` without reaching melee range.
    pub engage_timers: SparseSet<f32>,
    /// Per-Maniple supply state (owned supplied or 1-hop adjacent to owned supplied).
    pub unit_supplied: SparseSet<bool>,
    /// Per-Maniple remaining supply reserve seconds before lethal starvation attrition begins.
    pub supply_reserves: SparseSet<f32>,
}

impl UnitPools {
    pub fn new() -> Self {
        Self {
            allocator: EntityAllocator::default(),
            despawns: DespawnQueue::default(),
            positions: SparseSet::new(),
            velocities: SparseSet::new(),
            facings: SparseSet::new(),
            units: SparseSet::new(),
            health: SparseSet::new(),
            combat_states: SparseSet::new(),
            army_links: SparseSet::new(),
            attack_timers: SparseSet::new(),
            hit_flashes: SparseSet::new(),
            statuses: SparseSet::new(),
            engage_origins: SparseSet::new(),
            engage_timers: SparseSet::new(),
            unit_supplied: SparseSet::new(),
            supply_reserves: SparseSet::new(),
        }
    }

    #[inline]
    pub fn alive_soldiers(&self, id: EntityId) -> u16 {
        self.health
            .get(id)
            .map_or(0, |h| alive_soldiers_from_hp(h.hp))
    }

    #[inline]
    pub fn is_unit_supplied(&self, id: EntityId) -> bool {
        self.unit_supplied.get(id).copied().unwrap_or(true)
    }

    #[inline]
    pub fn unit_supply_reserve(&self, id: EntityId) -> f32 {
        self.supply_reserves
            .get(id)
            .copied()
            .unwrap_or(SUPPLY_RESERVE_MAX_SEC)
    }

    #[inline]
    pub fn is_unit_starving(&self, id: EntityId) -> bool {
        !self.is_unit_supplied(id) && self.unit_supply_reserve(id) <= 0.0
    }

    #[inline]
    pub fn has_status(&self, id: EntityId, kind: StatusKind) -> bool {
        self.statuses.get(id).is_some_and(|st| st.has(kind))
    }

    #[inline]
    pub fn is_unit_disembarking(&self, id: EntityId) -> bool {
        self.statuses
            .get(id)
            .is_some_and(|st| !st.has(StatusKind::Embarked) && st.has(StatusKind::Disembarking))
    }

    pub fn set_condition_status(&mut self, id: EntityId, kind: StatusKind, active: bool) {
        if active {
            if let Some(st) = self.statuses.get_mut(id) {
                st.set_condition(kind, true);
            } else {
                let mut st = UnitStatuses::default();
                st.set_condition(kind, true);
                self.statuses.insert(id, st);
            }
        } else if let Some(st) = self.statuses.get_mut(id) {
            st.set_condition(kind, false);
            if st.is_empty() {
                self.statuses.remove(id);
            }
        }
    }

    pub fn set_timed_status(&mut self, id: EntityId, kind: StatusKind, duration_sec: f32) {
        if duration_sec <= 0.0 {
            self.clear_status(id, kind);
            return;
        }
        if let Some(st) = self.statuses.get_mut(id) {
            st.set_timed(kind, duration_sec);
        } else {
            let mut st = UnitStatuses::default();
            st.set_timed(kind, duration_sec);
            self.statuses.insert(id, st);
        }
    }

    pub fn clear_status(&mut self, id: EntityId, kind: StatusKind) {
        if let Some(st) = self.statuses.get_mut(id) {
            st.clear(kind);
            if st.is_empty() {
                self.statuses.remove(id);
            }
        }
    }

    pub fn merge_statuses_into(&mut self, dst: EntityId, src: EntityId) {
        let Some(src_statuses) = self.statuses.get(src).copied() else {
            return;
        };
        if src_statuses.is_empty() {
            return;
        }
        if let Some(dst_statuses) = self.statuses.get_mut(dst) {
            dst_statuses.merge_with(&src_statuses);
        } else {
            self.statuses.insert(dst, src_statuses);
        }
    }

    /// Spawns a Roman Maniple simulation entity representing `soldiers` individual soldiers.
    pub fn spawn_maniple(
        &mut self,
        faction: FactionId,
        pos: Vec2,
        army_link: ArmyLink,
        soldiers: u16,
    ) -> EntityId {
        let soldiers = soldiers.max(1);
        let capacity = MANIPLE_CAPACITY.max(soldiers);
        let id = self.allocator.spawn();
        self.positions.insert(id, pos);
        self.velocities.insert(id, Vec2::ZERO);
        self.facings.insert(id, Vec2::new(1.0, 0.0));
        self.units.insert(id, Unit { faction });
        self.health.insert(
            id,
            Health {
                hp: soldiers as f32 * SOLDIER_MAX_HP,
                max_hp: capacity as f32 * SOLDIER_MAX_HP,
            },
        );
        self.combat_states.insert(id, CombatState::Marching);
        self.army_links.insert(id, army_link);
        self.attack_timers.insert(id, 0.0);
        self.hit_flashes.insert(id, 0.0);
        self.unit_supplied.insert(id, true);
        self.supply_reserves.insert(id, SUPPLY_RESERVE_MAX_SEC);
        id
    }

    #[cfg(test)]
    pub fn spawn_unit(&mut self, faction: FactionId, pos: Vec2, army_link: ArmyLink) -> EntityId {
        let id = self.allocator.spawn();
        self.positions.insert(id, pos);
        self.velocities.insert(id, Vec2::ZERO);
        self.facings.insert(id, Vec2::new(1.0, 0.0));
        self.units.insert(id, Unit { faction });
        self.health.insert(
            id,
            Health {
                hp: SOLDIER_MAX_HP,
                max_hp: SOLDIER_MAX_HP,
            },
        );
        self.combat_states.insert(id, CombatState::Marching);
        self.army_links.insert(id, army_link);
        self.attack_timers.insert(id, 0.0);
        self.hit_flashes.insert(id, 0.0);
        self.unit_supplied.insert(id, true);
        self.supply_reserves.insert(id, SUPPLY_RESERVE_MAX_SEC);
        id
    }

    pub fn queue_despawn(&mut self, id: EntityId) {
        self.despawns.push(id);
    }

    pub fn flush_despawns(&mut self) {
        let positions = &mut self.positions;
        let velocities = &mut self.velocities;
        let facings = &mut self.facings;
        let units = &mut self.units;
        let health = &mut self.health;
        let combat_states = &mut self.combat_states;
        let army_links = &mut self.army_links;
        let attack_timers = &mut self.attack_timers;
        let hit_flashes = &mut self.hit_flashes;
        let statuses = &mut self.statuses;
        let engage_origins = &mut self.engage_origins;
        let engage_timers = &mut self.engage_timers;
        let unit_supplied = &mut self.unit_supplied;
        let supply_reserves = &mut self.supply_reserves;

        self.despawns.flush(&mut self.allocator, |id| {
            positions.remove(id);
            velocities.remove(id);
            facings.remove(id);
            units.remove(id);
            health.remove(id);
            combat_states.remove(id);
            army_links.remove(id);
            attack_timers.remove(id);
            hit_flashes.remove(id);
            statuses.remove(id);
            engage_origins.remove(id);
            engage_timers.remove(id);
            unit_supplied.remove(id);
            supply_reserves.remove(id);
        });
    }

    #[cfg(test)]
    pub fn audit_no_leaks(&self) {
        use coffeebean::toolkit::prelude::assert_no_leaks;
        assert_no_leaks(&self.allocator, &self.positions, "positions");
        assert_no_leaks(&self.allocator, &self.velocities, "velocities");
        assert_no_leaks(&self.allocator, &self.facings, "facings");
        assert_no_leaks(&self.allocator, &self.units, "units");
        assert_no_leaks(&self.allocator, &self.health, "health");
        assert_no_leaks(&self.allocator, &self.combat_states, "combat_states");
        assert_no_leaks(&self.allocator, &self.army_links, "army_links");
        assert_no_leaks(&self.allocator, &self.attack_timers, "attack_timers");
        assert_no_leaks(&self.allocator, &self.hit_flashes, "hit_flashes");
        assert_no_leaks(&self.allocator, &self.statuses, "statuses");
        assert_no_leaks(&self.allocator, &self.engage_origins, "engage_origins");
        assert_no_leaks(&self.allocator, &self.engage_timers, "engage_timers");
        assert_no_leaks(&self.allocator, &self.unit_supplied, "unit_supplied");
        assert_no_leaks(&self.allocator, &self.supply_reserves, "supply_reserves");
    }
}

impl Default for UnitPools {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coffeebean::toolkit::prelude::vec2;

    #[test]
    fn test_ecs_despawn_no_leaks() {
        let mut pools = UnitPools::new();
        let a = pools.spawn_unit(FactionId(0), vec2(10.0, 10.0), ArmyLink::army_card(0, 0));
        let b = pools.spawn_unit(FactionId(0), vec2(20.0, 10.0), ArmyLink::army_card(1, 0));
        let c = pools.spawn_unit(FactionId(1), vec2(30.0, 10.0), ArmyLink::army_card(0, 0));

        assert_eq!(pools.units.len(), 3);
        pools.queue_despawn(a);
        pools.queue_despawn(b);
        pools.queue_despawn(a); // duplicate despawn should be safe
        pools.flush_despawns();

        assert_eq!(pools.units.len(), 1);
        assert!(pools.allocator.is_alive(c));
        assert!(!pools.allocator.is_alive(a));
        assert!(!pools.allocator.is_alive(b));
        pools.audit_no_leaks();
    }
}
