use coffeebean::toolkit::prelude::EventQueue;

use crate::balance::{
    CAPITULATION_REGION_RATIO, EXPANSION_OVER_NEUTRAL_RATIO, FORT_RAZED_ON_CAPTURE,
    NEUTRAL_STRONGHOLD_HP, PORT_RAZED_ON_CAPTURE,
};
use crate::map::grid::{FactionId, MapGrid, RegionKind};
use crate::sim::army::{NationState, recompute_army_supply};
use crate::sim::ecs::UnitPools;
use crate::sim::events::GameEvent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchOutcome {
    Ongoing,
    Victory(FactionId),
    Defeat,
}

fn eliminate_nation(
    faction: FactionId,
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    events: &mut EventQueue<GameEvent>,
) {
    let fi = faction.index();
    nations[fi].alive = false;
    nations[fi].gold = 0.0;
    nations[fi].last_gross_income_per_sec = 0.0;
    nations[fi].last_upkeep_per_sec = 0.0;
    nations[fi].last_income_per_sec = 0.0;
    nations[fi].pop_used = 0;
    nations[fi].active_build = None;
    nations[fi].build_queue.clear();
    for army in &mut nations[fi].armies {
        army.current = 0;
        for card in &mut army.cards {
            card.current = 0;
        }
    }

    for region in &mut map.regions {
        if region.owner == Some(faction) {
            region.owner = None;
            region.supplied = false;
            if region.kind == RegionKind::Capital {
                region.kind = RegionKind::Standard;
            }
            if FORT_RAZED_ON_CAPTURE {
                region.fort = false;
            }
            if PORT_RAZED_ON_CAPTURE
                && let Some(ref mut port) = region.port
            {
                port.built = false;
            }
            region.mine_ramp = 0.0;
            region.stronghold_max_hp = NEUTRAL_STRONGHOLD_HP;
            region.stronghold_hp = NEUTRAL_STRONGHOLD_HP;
        }
    }

    let doomed: Vec<_> = pools
        .units
        .iter()
        .filter_map(|(id, u)| if u.faction == faction { Some(id) } else { None })
        .collect();
    for id in doomed {
        pools.queue_despawn(id);
    }
    pools.flush_despawns();

    events.send(GameEvent::NationEliminated { faction });
}

/// Checks Capital-capture defeat and AI-only anti-mop-up capitulation rules.
/// Returns `Some(winner)` when only 1 nation remains alive.
pub fn check_eliminations(
    map: &mut MapGrid,
    nations: &mut [NationState],
    pools: &mut UnitPools,
    events: &mut EventQueue<GameEvent>,
    human_faction: Option<FactionId>,
) -> Option<FactionId> {
    let total_regions = map.regions.len().max(1);
    let mut any_eliminated = false;

    // Pass 1: Capital-capture defeats.
    for fi in 0..nations.len() {
        if !nations[fi].alive {
            continue;
        }
        let faction = nations[fi].faction;
        if map.region(nations[fi].capital_region).owner != Some(faction) {
            eliminate_nation(faction, map, nations, pools, events);
            any_eliminated = true;
        }
    }

    // Pass 2: AI-only anti-mop-up capitulation, stopping whenever <= 1 nation survives
    // and refreshing neutral ratio after any elimination so a winner never capitulates.
    let mut alive_count = nations.iter().filter(|n| n.alive).count();
    for fi in 0..nations.len() {
        if alive_count <= 1 {
            break;
        }
        if !nations[fi].alive {
            continue;
        }
        let faction = nations[fi].faction;
        if human_faction == Some(faction) {
            continue;
        }

        let neutral_count = map.regions.iter().filter(|r| r.owner.is_none()).count();
        let expansion_over =
            (neutral_count as f32) <= (total_regions as f32) * EXPANSION_OVER_NEUTRAL_RATIO;
        if !expansion_over {
            break;
        }

        let owned_regions = map
            .regions
            .iter()
            .filter(|r| r.owner == Some(faction))
            .count();
        let owned_mines = map
            .regions
            .iter()
            .filter(|r| r.owner == Some(faction) && r.kind == RegionKind::Mine)
            .count();
        if owned_mines == 0
            && (owned_regions as f32 / total_regions as f32) < CAPITULATION_REGION_RATIO
        {
            eliminate_nation(faction, map, nations, pools, events);
            any_eliminated = true;
            alive_count -= 1;
        }
    }

    if any_eliminated {
        map.recompute_supply();
        recompute_army_supply(map, nations, pools);
        events.send(GameEvent::SupplyUpdated);
    }

    let alive: Vec<FactionId> = nations
        .iter()
        .filter(|n| n.alive)
        .map(|n| n.faction)
        .collect();
    if alive.len() == 1 {
        Some(alive[0])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::r#gen::generate_map;
    use crate::sim::army::init_nations;
    use crate::sim::ecs::ArmyLink;
    use coffeebean::toolkit::prelude::vec2;

    #[test]
    fn test_capital_capture_eliminates_nation_and_clears_units() {
        let mut map = generate_map(42);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut events = EventQueue::new();

        let f1_cap = nations[1].capital_region;
        let extra = map.regions.iter().find(|r| r.owner.is_none()).unwrap().id;
        map.region_mut(extra).owner = Some(FactionId(1));

        pools.spawn_unit(FactionId(1), vec2(40.0, 40.0), ArmyLink::army_card(0, 0));
        pools.spawn_unit(FactionId(1), vec2(46.0, 40.0), ArmyLink::army_card(1, 0));

        // Capture Faction 1's Capital.
        map.region_mut(f1_cap).owner = Some(FactionId(0));
        check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);

        assert!(!nations[1].alive);
        assert_eq!(
            map.region(extra).owner,
            None,
            "remaining regions must turn neutral"
        );
        assert_eq!(
            pools.units.len(),
            0,
            "eliminated nation units must be cleared"
        );
        pools.audit_no_leaks();

        events.flip();
        assert!(events.iter().any(|e| matches!(
            e,
            GameEvent::NationEliminated {
                faction: FactionId(1)
            }
        )));
    }

    #[test]
    fn test_anti_mop_up_capitulation_triggers_after_expansion() {
        let mut map = generate_map(55);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut events = EventQueue::new();

        // Assign nearly all regions so expansion_over is true, leaving Faction 2 with only 1 Capital (0 Mines, <15%).
        let f2_cap = nations[2].capital_region;
        for r in &mut map.regions {
            if r.id != f2_cap && r.owner.is_none() {
                r.owner = Some(FactionId(0));
            }
        }
        assert!(map.region(f2_cap).owner == Some(FactionId(2)));

        check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);
        assert!(
            !nations[2].alive,
            "nation with 0 mines and <15% map should capitulate"
        );
    }

    #[test]
    fn test_human_player_never_auto_capitulates_while_holding_capital() {
        let mut map = generate_map(55);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut events = EventQueue::new();

        // Give nearly all neutral regions to Faction 1 so expansion_over is true,
        // leaving Faction 0 (human) and Faction 2 (AI) with only their Capitals (0 Mines, <15% map).
        let f0_cap = nations[0].capital_region;
        let f2_cap = nations[2].capital_region;
        for r in &mut map.regions {
            if r.id != f0_cap && r.id != f2_cap && r.owner.is_none() {
                r.owner = Some(FactionId(1));
            }
        }

        check_eliminations(
            &mut map,
            &mut nations,
            &mut pools,
            &mut events,
            Some(FactionId(0)),
        );
        assert!(
            nations[0].alive,
            "human player must not auto-capitulate while holding their capital"
        );
        assert!(
            !nations[2].alive,
            "AI nation with 0 mines and <15% map should still capitulate"
        );
    }

    #[test]
    fn test_capitulation_downgrades_capital_and_razes_abandoned_ports() {
        let mut map = generate_map(55);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut events = EventQueue::new();

        let f2_cap = nations[2].capital_region;
        let port_rid = map
            .regions
            .iter()
            .find(|r| r.id != f2_cap && r.kind != RegionKind::Capital && r.kind != RegionKind::Mine && r.port.is_some())
            .expect("map has a coastal non-mine non-capital port region")
            .id;
        map.region_mut(port_rid).owner = Some(FactionId(2));
        assert_eq!(map.build_port_for_region(port_rid), 1);
        assert!(map.region(port_rid).port.unwrap().built);

        for r in &mut map.regions {
            if r.id != f2_cap && r.id != port_rid && r.owner.is_none() {
                r.owner = Some(FactionId(0));
            }
        }

        check_eliminations(
            &mut map,
            &mut nations,
            &mut pools,
            &mut events,
            Some(FactionId(0)),
        );
        assert!(!nations[2].alive);
        assert_eq!(map.region(f2_cap).owner, None);
        assert_eq!(
            map.region(f2_cap).kind,
            RegionKind::Standard,
            "abandoned capital of capitulated nation must downgrade to Standard"
        );
        let abandoned_port = map
            .region(port_rid)
            .port
            .expect("coastal PortSite must persist");
        assert_eq!(
            abandoned_port.built,
            !PORT_RAZED_ON_CAPTURE,
            "abandoned built port must be razed when PORT_RAZED_ON_CAPTURE is enabled"
        );
        pools.audit_no_leaks();
    }

    #[test]
    fn test_check_eliminations_does_not_capitulate_winner_on_same_tick() {
        let mut map = generate_map(55);
        let mut nations = init_nations(&map);
        let mut pools = UnitPools::new();
        let mut events = EventQueue::new();

        // Keep only Faction 1 and Faction 2 alive, with Faction 1 owning almost the whole map
        // (and Faction 2's Capital about to fall -> wait: Faction 1 loses its Capital to Faction 2
        // on the same tick Faction 2 owns <15% and 0 Mines).
        for n in &mut nations {
            if n.faction != FactionId(1) && n.faction != FactionId(2) {
                n.alive = false;
            }
        }
        let f1_cap = nations[1].capital_region;
        let f2_cap = nations[2].capital_region;
        for r in &mut map.regions {
            if r.id != f1_cap && r.id != f2_cap {
                r.owner = Some(FactionId(1));
            }
        }
        // Faction 2 captures Faction 1's Capital (downgraded or owned by F2, 0 mines, <15% map).
        map.region_mut(f1_cap).owner = Some(FactionId(2));

        let winner = check_eliminations(&mut map, &mut nations, &mut pools, &mut events, None);
        assert_eq!(winner, Some(FactionId(2)));
        assert!(!nations[1].alive);
        assert!(
            nations[2].alive,
            "last surviving nation must win and never capitulate"
        );
    }
}
