use crate::map::grid::MapArchetype;

pub const MAX_FACTIONS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapSize {
    Small,
    Medium,
    Large,
}

impl MapSize {
    pub const fn name(self) -> &'static str {
        match self {
            MapSize::Small => "Small",
            MapSize::Medium => "Medium",
            MapSize::Large => "Large",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            MapSize::Small => MapSize::Medium,
            MapSize::Medium => MapSize::Large,
            MapSize::Large => MapSize::Small,
        }
    }

    pub const fn grid_dims(self) -> (usize, usize) {
        match self {
            MapSize::Small => (320, 180),  // ideal num of nations: 4
            MapSize::Medium => (400, 225), // ideal num of nations: 7
            MapSize::Large => (566, 318),  // ideal num of nations: 12
        }
    }

    pub const fn region_count(self) -> usize {
        match self {
            MapSize::Small => 48,  // ideal num of nations: 4
            MapSize::Medium => 96, // ideal num of nations: 7
            MapSize::Large => 192, // ideal num of nations: 12
        }
    }

    pub const fn ideal_nations(self) -> usize {
        match self {
            MapSize::Small => 4,  // ideal num of nations: 4
            MapSize::Medium => 7, // ideal num of nations: 7
            MapSize::Large => 12, // ideal num of nations: 12
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MatchSettings {
    pub map_size: MapSize,
    pub nation_count: usize,
    pub archetype: MapArchetype,
    pub seed: u64,
}

impl Default for MatchSettings {
    fn default() -> Self {
        Self {
            map_size: MapSize::Medium,
            nation_count: MapSize::Medium.ideal_nations(),
            archetype: MapArchetype::InlandSea,
            seed: 1337,
        }
    }
}

impl MatchSettings {
    pub fn max_nations(self) -> usize {
        let by_regions = self.map_size.region_count() / 4;
        MAX_FACTIONS.min(by_regions).max(2)
    }

    pub fn with_size_cycled(self) -> Self {
        let next_size = self.map_size.next();
        Self {
            map_size: next_size,
            nation_count: next_size.ideal_nations(),
            ..self
        }
    }

    pub fn with_nations_cycled(self) -> Self {
        let max_n = self.max_nations();
        let next_count = if self.nation_count >= max_n {
            2
        } else {
            self.nation_count.saturating_add(1).max(2)
        };
        Self {
            nation_count: next_count,
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FactionStyle {
    pub name: &'static str,
    pub territory: (u8, u8, u8),
    pub accent: (u8, u8, u8),
}

pub const FACTION_STYLES: [FactionStyle; MAX_FACTIONS] = [
    FactionStyle {
        name: "Azure",
        territory: (86, 118, 148),
        accent: (78, 174, 255),
    },
    FactionStyle {
        name: "Crimson",
        territory: (150, 88, 86),
        accent: (242, 76, 72),
    },
    FactionStyle {
        name: "Emerald",
        territory: (88, 134, 96),
        accent: (76, 218, 112),
    },
    FactionStyle {
        name: "Amber",
        territory: (156, 130, 80),
        accent: (246, 192, 62),
    },
    FactionStyle {
        name: "Violet",
        territory: (120, 96, 150),
        accent: (176, 120, 255),
    },
    FactionStyle {
        name: "Teal",
        territory: (78, 136, 136),
        accent: (64, 216, 208),
    },
    FactionStyle {
        name: "Rose",
        territory: (156, 100, 126),
        accent: (255, 150, 190),
    },
    FactionStyle {
        name: "Slate",
        territory: (110, 116, 128),
        accent: (190, 200, 220),
    },
    FactionStyle {
        name: "Olive",
        territory: (124, 130, 78),
        accent: (196, 214, 84),
    },
    FactionStyle {
        name: "Copper",
        territory: (150, 104, 72),
        accent: (240, 140, 70),
    },
    FactionStyle {
        name: "Indigo",
        territory: (78, 86, 140),
        accent: (110, 120, 255),
    },
    FactionStyle {
        name: "Plum",
        territory: (110, 70, 110),
        accent: (220, 90, 220),
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cycling_size_resets_nation_count_to_ideal() {
        let mut s = MatchSettings {
            map_size: MapSize::Small,
            nation_count: 8,
            archetype: MapArchetype::Classic,
            seed: 42,
        };
        s = s.with_size_cycled();
        assert_eq!(s.map_size, MapSize::Medium);
        assert_eq!(s.nation_count, MapSize::Medium.ideal_nations());

        s = s.with_size_cycled();
        assert_eq!(s.map_size, MapSize::Large);
        assert_eq!(s.nation_count, MapSize::Large.ideal_nations());

        s = s.with_size_cycled();
        assert_eq!(s.map_size, MapSize::Small);
        assert_eq!(s.nation_count, MapSize::Small.ideal_nations());
    }

    #[test]
    fn test_cycling_nations_wraps_at_max_nations() {
        let mut s = MatchSettings {
            map_size: MapSize::Large,
            nation_count: MAX_FACTIONS - 1,
            archetype: MapArchetype::InlandSea,
            seed: 1,
        };
        assert_eq!(s.max_nations(), MAX_FACTIONS);
        assert_eq!(s.max_nations(), (192usize / 4).min(MAX_FACTIONS));

        s = s.with_nations_cycled();
        assert_eq!(s.nation_count, MAX_FACTIONS);

        s = s.with_nations_cycled();
        assert_eq!(s.nation_count, 2);
    }

    #[test]
    fn test_max_nations_respects_region_count_quarter() {
        let s = MatchSettings {
            map_size: MapSize::Small,
            nation_count: 4,
            archetype: MapArchetype::InlandSea,
            seed: 1,
        };
        assert_eq!(
            s.max_nations(),
            (s.map_size.region_count() / 4).min(MAX_FACTIONS)
        );
    }
}
