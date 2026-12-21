use coffeebean::toolkit::prelude::{
    DespawnQueue, EntityAllocator, EntityId, SparseSet, Vec2, assert_no_leaks,
};

use crate::map::grid::FactionId;

pub const SQUAD_SIZE: u16 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnitKind {
    Swordsman,
    Spearman,
    Archer,
}

impl UnitKind {
    pub const ALL: [UnitKind; 3] = [UnitKind::Swordsman, UnitKind::Spearman, UnitKind::Archer];

    #[inline]
    pub fn index(self) -> usize {
        match self {
            UnitKind::Swordsman => 0,
            UnitKind::Spearman => 1,
            UnitKind::Archer => 2,
        }
    }

    #[inline]
    pub fn squad_size(self) -> u16 {
        SQUAD_SIZE
    }

    #[inline]
    pub fn cost_per_unit(self) -> f32 {
        match self {
            UnitKind::Swordsman => 5.0,
            UnitKind::Spearman => 5.0,
            UnitKind::Archer => 6.0,
        }
    }

    #[inline]
    pub fn max_hp(self) -> f32 {
        match self {
            UnitKind::Swordsman => 42.0,
            UnitKind::Spearman => 52.0,
            UnitKind::Archer => 28.0,
        }
    }

    #[inline]
    pub fn move_speed(self) -> f32 {
        match self {
            UnitKind::Swordsman => 54.0,
            UnitKind::Spearman => 42.0,
            UnitKind::Archer => 48.0,
        }
    }

    #[inline]
    pub fn attack_damage(self) -> f32 {
        match self {
            UnitKind::Swordsman => 9.0,
            UnitKind::Spearman => 8.0,
            UnitKind::Archer => 7.0,
        }
    }

    #[inline]
    pub fn attack_range(self) -> f32 {
        match self {
            UnitKind::Swordsman => 11.0,
            UnitKind::Spearman => 13.0,
            UnitKind::Archer => 68.0,
        }
    }

    #[inline]
    pub fn attack_cooldown(self) -> f32 {
        match self {
            UnitKind::Swordsman => 0.75,
            UnitKind::Spearman => 0.85,
            UnitKind::Archer => 1.15,
        }
    }

    #[inline]
    pub fn aggro_radius(self) -> f32 {
        match self {
            UnitKind::Swordsman => 84.0,
            UnitKind::Spearman => 64.0,
            UnitKind::Archer => 80.0,
        }
    }

    #[inline]
    pub fn separation_weight(self) -> f32 {
        match self {
            UnitKind::Swordsman => 1.0,
            UnitKind::Spearman => 1.35,
            UnitKind::Archer => 0.9,
        }
    }

    /// Rock-paper-scissors counter multiplier:
    /// Spearmen > Swordsmen > Archers > Spearmen (~1.4x bonus).
    #[inline]
    pub fn counter_multiplier(self, defender: UnitKind) -> f32 {
        match (self, defender) {
            (UnitKind::Spearman, UnitKind::Swordsman)
            | (UnitKind::Swordsman, UnitKind::Archer)
            | (UnitKind::Archer, UnitKind::Spearman) => 1.4,
            _ => 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombatState {
    Marching,
    Engaging(EntityId),
    Fighting(EntityId),
    Retreating,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmyLink {
    Reserve,
    Army(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    pub faction: FactionId,
    pub kind: UnitKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Health {
    pub hp: f32,
    pub max_hp: f32,
}

/// Decoupled `SparseSet<T>` component pools for disjoint Rust borrows without `RefCell`.
pub struct UnitPools {
    pub allocator: EntityAllocator,
    pub despawns: DespawnQueue,
    pub positions: SparseSet<Vec2>,
    pub velocities: SparseSet<Vec2>,
    pub units: SparseSet<Unit>,
    pub health: SparseSet<Health>,
    pub combat_states: SparseSet<CombatState>,
    pub army_links: SparseSet<ArmyLink>,
    pub attack_timers: SparseSet<f32>,
}

impl UnitPools {
    pub fn new() -> Self {
        Self {
            allocator: EntityAllocator::default(),
            despawns: DespawnQueue::default(),
            positions: SparseSet::new(),
            velocities: SparseSet::new(),
            units: SparseSet::new(),
            health: SparseSet::new(),
            combat_states: SparseSet::new(),
            army_links: SparseSet::new(),
            attack_timers: SparseSet::new(),
        }
    }

    pub fn spawn_unit(
        &mut self,
        faction: FactionId,
        kind: UnitKind,
        pos: Vec2,
        army_link: ArmyLink,
    ) -> EntityId {
        let id = self.allocator.spawn();
        let max_hp = kind.max_hp();
        self.positions.insert(id, pos);
        self.velocities.insert(id, Vec2::ZERO);
        self.units.insert(id, Unit { faction, kind });
        self.health.insert(id, Health { hp: max_hp, max_hp });
        self.combat_states.insert(id, CombatState::Marching);
        self.army_links.insert(id, army_link);
        self.attack_timers.insert(id, 0.0);
        id
    }

    pub fn queue_despawn(&mut self, id: EntityId) {
        self.despawns.push(id);
    }

    pub fn flush_despawns(&mut self) {
        let positions = &mut self.positions;
        let velocities = &mut self.velocities;
        let units = &mut self.units;
        let health = &mut self.health;
        let combat_states = &mut self.combat_states;
        let army_links = &mut self.army_links;
        let attack_timers = &mut self.attack_timers;

        self.despawns.flush(&mut self.allocator, |id| {
            positions.remove(id);
            velocities.remove(id);
            units.remove(id);
            health.remove(id);
            combat_states.remove(id);
            army_links.remove(id);
            attack_timers.remove(id);
        });
    }

    #[allow(dead_code)]
    pub fn audit_no_leaks(&self) {
        assert_no_leaks(&self.allocator, &self.positions, "positions");
        assert_no_leaks(&self.allocator, &self.velocities, "velocities");
        assert_no_leaks(&self.allocator, &self.units, "units");
        assert_no_leaks(&self.allocator, &self.health, "health");
        assert_no_leaks(&self.allocator, &self.combat_states, "combat_states");
        assert_no_leaks(&self.allocator, &self.army_links, "army_links");
        assert_no_leaks(&self.allocator, &self.attack_timers, "attack_timers");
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
        let a = pools.spawn_unit(FactionId(0), UnitKind::Swordsman, vec2(10.0, 10.0), ArmyLink::Army(0));
        let b = pools.spawn_unit(FactionId(0), UnitKind::Spearman, vec2(20.0, 10.0), ArmyLink::Reserve);
        let c = pools.spawn_unit(FactionId(1), UnitKind::Archer, vec2(30.0, 10.0), ArmyLink::Army(0));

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
