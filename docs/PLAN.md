# Bodies of Water, Modular Map Generation & Naval Logistics Plan

This plan defines the architecture and phased implementation for adding true bodies of water (outer coastlines, inland seas, bays, lakes, and straits), a modular archetype-ready map generator, and Ports + Sea Lanes naval logistics to `war-1`, while preserving the core zero-micro macro strategy loop described in [core-rules.md](core-rules.md).

> Related docs: [core-rules.md](core-rules.md) (gameplay rules & mechanics), [controls.md](controls.md) (inputs, HUD interactions & `InputMapper` bindings).

---

## 1. Vision Summary & Locked-In Design Choices

* **Goal:** Replace the fully filled `320x180` rectangle with organic land/water geography and future-ready typed region connectivity so fantasy archetypes, inland seas, islands, and cross-water supply cutoffs all work cleanly without fighting the simulation.
* **Implementation Scope:** Detailed **Phase 1** (Water Foundation + Modular Generator) and **Phase 2** (Ports, Sea Lanes & Twin Continents), with **Phase 3** (Additional Fantasy Archetypes & Connected Rivers) documented as extension points.
* **Default Dev Map Size:** `400x225` cells (`CELL_SIZE = 12.0`, `4800x2700` world, 2.5x of `1920x1080` screen, `min_zoom = 0.4`), made data-driven via `MapConfig`. Keeping ~48 land regions on `400x225` with ~30% to 35% water preserves ~1,200 cells per region and comfortable Stronghold/siege footprints.
* **Starter Archetypes & Dev Cycling:**
  * Keep `Classic` (land-only) as a selectable archetype.
  * Make `InlandSea` the **Phase 1 default** archetype.
  * Add `TwinContinents` in **Phase 2** to stress-test cross-landmass Ports and overseas supply cutoffs.
  * Add dev hotkey `[F6]` (`GameAction::CycleArchetype`) to cycle archetypes and display the active archetype next to `Seed` in the top HUD bar.
* **Voronoi Border Rivers & Cliffs (Phase 1):** Keep existing `River` and `Cliff` barrier edges over land-to-land Voronoi borders in Phase 1. Elevation-driven, coast-draining river networks are deferred to Phase 3.
* **Ports & Sea Lanes (Phase 2):**
  * Pre-generated coastal **Port sites** stored orthogonally on `Region` (independent of `RegionKind`, so coastal Capitals and Mines can also have Ports).
  * **5-cell-wide `SeaLane`** water corridors routed across shared `WaterBodyId`s (matching `BRIDGE_WIDTH_CELLS = 5` to avoid `WALL_ADJACENT_PENALTY` and diagonal corner-cutting jams).
  * Built/activated for **`60g`** on **`[P]`** via a unified FIFO **`BuildOrder` queue** shared with `Pave Road` (`40g`, `[B]`).
  * Building a Port at **either** endpoint opens the Sea Lane as a **two-way passable corridor for all factions**, while **Supply** remains strictly faction-owned (capturing or cutting off the home Port immediately cuts off overseas beachheads).
* **Units at Sea (Phase 2):** Vulnerable Transports (`path_cost = 16`, `move_speed_mult = 0.75`, `damage_taken_mult = 1.40`), rendered as small faction transport boats so opposed landings are risky while head-on crossings still resolve cleanly.
* **Macro AI (Phase 2):** AI nations can queue and build Ports through the unified build queue when holding a supplied unbuilt Port site and seeking cross-water expansion.

---

## 2. Phase 1: Water Foundation & Modular Map Pipeline

### 2.1 `src/map/types_terrain.rs`
* Add `Terrain::ShallowWater` and `Terrain::DeepWater`:
  * Both are impassable in Phase 1 (`passable: false`, `path_cost: IMPASSABLE_PATH_COST`, `move_speed_mult: IMPASSABLE_MOVE_SPEED_MULT`).
  * Update `Terrain::name` and `format_tile_label` to return `"Shallow Water"` and `"Deep Water"`.
* Reserve Phase 2 tuning constants alongside existing constants so gameplay tuning stays in a single source of truth:
  * `PORT_BUILD_COST: f32 = 60.0`
  * `SEA_LANE_WIDTH_CELLS: usize = 5`
  * `SEA_LANE_PATH_COST: u32 = 16`
  * `SEA_LANE_MOVE_SPEED_MULT: f32 = 0.75`
  * `SEA_LANE_DAMAGE_TAKEN_MULT: f32 = 1.40`

### 2.2 `src/map/grid.rs`
* Add `MapArchetype`:
  * `Classic` (land-only baseline)
  * `InlandSea` (Phase 1 default: outer ocean margins + large central inland sea)
  * `TwinContinents` (added in Phase 2)
* Add `MapConfig`:
  * `width: usize`
  * `height: usize`
  * `target_regions: usize`
  * `mine_count: usize`
  * `archetype: MapArchetype`
  * `min_island_cells: usize`
* Update `Cell`:
  * Change `region_id: RegionId` to `region_id: Option<RegionId>` (`None` for water cells, `Some(id)` for land cells).
  * `MapGrid::region_at_world` already returns `Option<RegionId>`, so hover logic, economy, pop cap, and capitulation math naturally ignore water cells.
* Add connected component metadata types:
  * `pub type LandmassId = u16;`
  * `pub type WaterBodyId = u16;`
  * `Landmass { id: LandmassId, cell_count: usize, region_ids: Vec<RegionId> }`
  * `WaterBody { id: WaterBodyId, cell_count: usize, touches_map_edge: bool }`
* Add `MapGrid` fields and world-dimension helpers:
  * `archetype: MapArchetype`
  * `water_body_ids: Vec<Option<WaterBodyId>>`
  * `water_depth: Vec<u8>`
  * `water_bodies: Vec<WaterBody>`
  * `landmasses: Vec<Landmass>`
  * `pub fn world_width(&self) -> f32` (`self.width as f32 * CELL_SIZE`)
  * `pub fn world_height(&self) -> f32` (`self.height as f32 * CELL_SIZE`)
* Replace the overloaded flat `Region.neighbors: Vec<RegionId>` with **typed connections**:
  * `ConnectionKind { Land, Bridge }` (extended in Phase 2 with `SeaLane(SeaLaneId)`).
  * `RegionConnection { neighbor: RegionId, kind: ConnectionKind }`.
  * Store `connections: Vec<RegionConnection>` on `Region` and expose explicit query helpers so every subsystem uses the exact graph it intends:
    * `land_neighbors(&self, rid: RegionId) -> impl Iterator<Item = RegionId>` (`Land | Bridge`): used by road blueprint spanning trees and land-only rules.
    * `navigable_neighbors(&self, rid: RegionId) -> impl Iterator<Item = RegionId>` (`Land | Bridge` + active `SeaLane`): used by Macro AI expansion, border detection, Retreat hops, and reachability.
    * `supply_neighbors(&self, rid: RegionId) -> impl Iterator<Item = RegionId>` (`Land | Bridge` + active `SeaLane`): used by `recompute_supply` and `is_army_supplied` (ownership checks guarantee supply only flows across friendly territory and friendly Ports).
* Add coastal metadata on `Region`:
  * `landmass_id: LandmassId`
  * `is_coastal: bool`
  * `coastal_water_bodies: Vec<WaterBodyId>`
* Add `MapGrid::nearest_banner_cell(&self, world_pos: Vec2) -> Option<(usize, usize)>`:
  * Requires `cell.is_passable() && cell.region_id.is_some()` (searching up to 8 cells away).
  * Ensures Army Banners always anchor on walkable land regions and can never be placed on water or Sea Lane cells.

### 2.3 `src/map/gen.rs` (Modular Landmask-First Pipeline)
Introduce `generate_map_with(seed: u64, archetype: MapArchetype) -> MapGrid` and make `generate_map(seed)` delegate to `MapArchetype::InlandSea`. Structure generation into discrete deterministic stages:

1. **`generate_landmask(config, rng)`**
   * `Classic`: all cells marked land (supports `320x180` or `400x225` via `MapConfig`).
   * `InlandSea` (`400x225`): deterministic layered value noise combined with an outer coastline falloff and a central elliptical inland sea mask, targeting ~30% to 35% water total.
2. **`label_components_and_depth(map, min_island_cells)`**
   * Run 4-neighbor connected components over land cells.
   * Sink micro-islands smaller than `min_island_cells` (e.g. `< 500` cells) into water so tiny specks never eat Voronoi sites.
   * Label surviving `landmasses` (`LandmassId`) and water components `water_bodies` (`WaterBodyId`, tracking `touches_map_edge`).
   * Run a multi-source BFS from all land cells outward into water to compute `water_depth`:
     * `depth 1..=2` becomes `Terrain::ShallowWater`.
     * `depth >= 3` becomes `Terrain::DeepWater`.
3. **`allocate_sites_and_geodesic_voronoi(map, config, rng)`**
   * Allocate `target_regions` (~48 on `400x225`) proportionally across surviving landmasses (minimum 1 site per landmass).
   * Run Lloyd relaxation strictly constrained to each site's own `LandmassId` so centroids never drift across water onto another island.
   * Assign `Cell::region_id = Some(id)` using **multi-source BFS over land cells** (not Euclidean `nearest_site`). This guarantees every region is 100% 4-connected and wraps naturally around bays and peninsulas instead of jumping across water.
4. **`compute_inland_centers(map)`**
   * Inside each region, run a multi-source BFS inward from water cells and inter-region borders.
   * Pick the cell with maximum inward distance (approximate pole of inaccessibility) as `center_cell`. This keeps Strongholds, `STRONGHOLD_CLEAR_PAD`, and Capital spawn rings safely inland even for crescent-shaped coastal regions.
5. **`assign_capitals_and_mines(map, config, rng)`**
   * Score corner Capital candidates by corner proximity plus landmass size and 2-hop land reachability so no faction spawns trapped on a tiny peninsula.
   * Assign 1 nearest unassigned region per Capital as a Mine, then place remaining Mines using spread scoring.
6. **`carve_land_barriers_and_bridges(map, rng)`**
   * Apply existing Voronoi border `River` and `Cliff` barriers strictly on land-to-land borders, skipping cells near Stronghold centers or adjacent to water.
   * Carve 5-cell-wide bridges and verify connectivity within each `LandmassId`.
7. **`build_typed_connections(map)` and `build_road_network(map, rng)`**
   * Populate `RegionConnection` edges (`Land` and `Bridge`) from passable land-to-land borders.
   * Build the road blueprint spanning tree using `land_neighbors` only so roads never attempt to route across water.
8. **Finalize:** Stamp `Forest` and `Hills` blobs on land cells only, call `recompute_supply()`, and call `recompute_wall_adj()`.

### 2.4 `src/map/flow_field.rs` & `src/sim/combat.rs`
* Add per-cell reachability tracking to `FlowField` (e.g. `reachable: Vec<bool>` derived from `dist[idx] != u32::MAX`, plus `pub fn is_reachable_world(&self, map: &MapGrid, pos: Vec2) -> bool`).
* Fix the unreachable-target beach-ramming bug in `combat.rs`:
  * Currently, when `flow_dir` is zero, steering falls back to `to_anchor.normalize_or_zero()`.
  * Update `Marching` and `Retreating` so they only use the straight-line fallback when the unit is already in a reachable cell near the target (`flow_field.is_reachable_world(...)`). If the target is unreachable, units hold position instead of endlessly rubbing against the shoreline.
* Change `CombatWorld::new()` to `CombatWorld::new(world_width: f32, world_height: f32)` so `sep_grid` and `target_grids` match `map.world_width()` and `map.world_height()`.

### 2.5 `src/map/render.rs`
* Split the existing `border_mask` into:
  * `region_border_mask`: land cell adjacent to a land cell of a different `RegionId`.
  * `coastline_mask`: land cell adjacent to a water cell (`region_id == None`).
* Add war-room bathymetry shading for water cells using `map.water_depth`:
  * Depth `1..=2`: pale coastal shallows / foam tint.
  * Depth `3..=5`: mid coastal blue.
  * Depth `6+`: deep muted war-room slate/navy.
* Render `coastline_mask` land cells with a crisp shoreline edge distinct from internal region border darkening so continents, bays, and lakes read immediately.
* Collect `region_cells` only for cells with `Some(rid)`, so radial capture flood waves naturally stop at the shoreline.

### 2.6 `src/app.rs`, `src/scenes/play.rs`, `src/sim/army.rs`, `src/ui/hud.rs`
* Derive `PanZoomCamera` bounds and `min_zoom` from `map.world_width()` and `map.world_height()` (`min_zoom = 0.4` for `400x225` so the full `4800x2700` map fits on `1920x1080`). Rebuild camera bounds and `CombatWorld` whenever regenerating or switching archetypes.
* Add `GameAction::CycleArchetype` bound to `KeyCode::F6` in `src/app.rs`, and display the active archetype name next to `Seed` in the top HUD bar (`src/ui/hud.rs`).
* Update the HUD top-right hover readout (`src/ui/hud.rs`) so when `hovered_region` is `None` and `hovered_cell` is `Some((cx, cy))`, it displays the water terrain label (`Shallow Water`, `Deep Water`, or `Sea Lane`).
* Update `move_banner_to_world` (`src/sim/army.rs`) to call `map.nearest_banner_cell(world_pos)` and cleanly reject clicks far out in deep water (returning `None`, no-op) instead of snapping to water or panicking.

---

## 3. Phase 2: Ports, Sea Lanes & Twin Continents

### 3.1 `src/map/types_terrain.rs`
* Add `TileOverlay::SeaLane` using the reserved Phase 2 constants:
  * `passable: Some(true)`
  * `path_cost: Some(SEA_LANE_PATH_COST)` (`16`)
  * `move_speed_mult: Some(SEA_LANE_MOVE_SPEED_MULT)` (`0.75`)
  * `damage_taken_mult: Some(SEA_LANE_DAMAGE_TAKEN_MULT)` (`1.40`)
* Update `format_tile_label` so `SeaLane` renders cleanly as `"Sea Lane"`.

### 3.2 `src/map/grid.rs`
* Add orthogonal Port metadata on `Region` (independent of `RegionKind`, so Capitals and Mines can also host Ports):
  * `PortSite { cell: (usize, usize), world: Vec2, water_body_id: WaterBodyId, built: bool }`
  * `Region::port: Option<PortSite>`
* Add Sea Lane structures on `MapGrid`:
  * `pub type SeaLaneId = u16;`
  * `SeaLaneSegment { id: SeaLaneId, a: RegionId, b: RegionId, water_body_id: WaterBodyId, centerline: Vec<(usize, usize)>, cells: Vec<(usize, usize)>, active: bool }`
  * `MapGrid::sea_lanes: Vec<SeaLaneSegment>`
* Extend `ConnectionKind` with `SeaLane(SeaLaneId)`.
  * `navigable_neighbors` and `supply_neighbors` include a `SeaLane(id)` connection only when `map.sea_lanes[id].active == true`.
  * `land_neighbors` continues to exclude `SeaLane`.
* Add Port query and activation helpers:
  * `is_port_buildable(&self, region_id: RegionId, faction: FactionId) -> bool` (owned by `faction`, `supplied`, has `Some(port)` with `!port.built`).
  * `build_port_for_region(&mut self, region_id: RegionId) -> usize`: marks `port.built = true`, activates every `SeaLaneSegment` touching `region_id`, stamps `TileOverlay::SeaLane` on every water cell in the segment's 5-cell-wide corridor, calls `recompute_wall_adj()`, and calls `recompute_supply()`.

### 3.3 `src/map/gen.rs`
* Add `MapArchetype::TwinContinents`:
  * Two balanced landmasses separated by a winding central sea channel (`400x225` cells, 2 Capitals per continent, balanced region and Mine counts).
* Add `place_ports_and_sea_lanes(map, rng)` stage:
  * Select well-spaced coastal Port sites facing the same `WaterBodyId` (across the central sea on `InlandSea`, and across the dividing sea on `TwinContinents`).
  * Route each `SeaLaneSegment` centerline using 8-neighbor A* over water cells (preferring deeper open water away from unrelated shorelines), then expand the corridor to `SEA_LANE_WIDTH_CELLS = 5` cells wide.
  * Guarantee every landmass has at least one Sea Lane blueprint connecting it to another landmass (on `TwinContinents`, target at least 2 to 3 crossing lanes so players have flanking choices).
  * Register `ConnectionKind::SeaLane(id)` on both endpoint regions (initially inactive until either endpoint builds its Port for `60g`).

### 3.4 Unified Build Queue, Controls & Economy (`src/sim/economy.rs`, `src/sim/army.rs`, `src/app.rs`, `src/scenes/play.rs`, `src/ui/hud.rs`)
* Replace `NationState::road_queue: VecDeque<RegionId>` with a unified FIFO queue:
  * `pub enum BuildOrder { Road(RegionId), Port(RegionId) }`
  * `pub build_queue: VecDeque<BuildOrder>`
  * Preserves existing queue behavior: pauses Soldier auto-training until the front order reaches its Gold cost (`40g` for Road, `60g` for Port), executes orders in FIFO order, and automatically prunes orders that lose ownership, supply, or buildability.
* Add `GameAction::BuildPort` bound to `KeyCode::P` in `src/app.rs`.
* Add `HudCommand::BuildPort { region_id }` and a Port build/queue/cancel button (`[P]`) + queue status pill in `src/ui/hud.rs`.
* In `src/scenes/play.rs`, when a Port finishes building (immediately or via queue), mark all Army flow fields dirty, recompute supply, and trigger a `MapRenderer` rebuild so the active Sea Lane appears immediately.

### 3.5 `src/sim/ai.rs`
* Switch border detection, expansion candidate scoring, and retreat distance BFS to use `navigable_neighbors`.
* Fix invisible mid-sea invasion armies: when tallying `units_in_region`, if `map.region_at_world(pos)` is `None` (unit is crossing a Sea Lane), attribute the unit to its Army's `banner_region` so defending Macro AI detects incoming naval threats.
* Teach Macro AI to queue `BuildOrder::Port(rid)` when it holds a supplied unbuilt Port site and either has excess Gold or has few/no attractive land expansion targets left on its current landmass.

### 3.6 Visuals (`src/map/render.rs`, `src/ui/banners.rs`, `src/ui/debug_overlay.rs`)
* `src/map/render.rs`:
  * Render active `SeaLane` water corridors with subtle shipping-lane styling distinct from raw water.
  * Draw Port structures at `port.cell` (unbuilt dock outline vs. built faction harbor icon).
* `src/ui/banners.rs`:
  * In `draw_units`, check whether a soldier stands on a `TileOverlay::SeaLane` cell; if so, draw a compact transport boat silhouette in faction accent color so embarked armies read clearly at a glance.
* `src/ui/debug_overlay.rs`:
  * Render unbuilt `SeaLaneSegment` blueprints as dashed water tracks alongside unbuilt road blueprints in `[F3]`.

---

## 4. Phase 3: Future Extension Points (Design Notes Only)

Now that `MapConfig`, `MapArchetype`, `LandmassId`, `WaterBodyId`, `water_depth`, orthogonal `PortSite`, typed `RegionConnection`s, and the unified `BuildOrder` queue are in place, later features plug in without simulation rewrites:

* **Additional Fantasy Archetypes:** Add `Archipelago`, `Continental`, `LakesAndBays`, and `Fjords` directly inside `generate_landmask` with tuned `MapConfig` presets.
* **Connected Draining Rivers:** Replace random land-to-land Voronoi border `River` segments with elevation-driven river chains tracing Voronoi edges downhill until they drain into a `WaterBodyId` coastline.
* **Expanded Naval & Economy Depth:** Optional shallow-water amphibious embarkation, coastal forts (`BuildOrder::Fortify`), Mine upgrades (`BuildOrder::UpgradeMine`), and fantasy parchment map styling layered over `water_depth`, `coastline_mask`, and `WaterBodyId`.

---

## 5. Adversarial Pitfalls & Invariants Checklist

| Pitfall Found | Architectural Guardrail |
| :--- | :--- |
| Flat `Region.neighbors` conflated supply, AI, Retreat, and Roads | Replaced with typed `RegionConnection` + `land_neighbors`, `navigable_neighbors`, `supply_neighbors` |
| Narrow 1-cell Sea Lanes choke `FlowField` (`WALL_ADJACENT_PENALTY` & diagonal corner-cut block) | All Sea Lanes are `SEA_LANE_WIDTH_CELLS = 5` wide (matching `BRIDGE_WIDTH_CELLS`) |
| Faction-locked water walls break global `is_passable()` in `slide_move` & `has_clear_path` | Active Sea Lanes are two-way passable to all factions; Supply remains strictly faction-owned |
| Unreachable `FlowField` cells caused blind straight-line beach ramming in `combat.rs` | `FlowField` tracks per-cell reachability; units hold position instead of steering blindly into water |
| Fixed `REGION_COUNT = 48` on `320x180` cramps regions when water is 35% to 50% | Default dev map expanded to `400x225` (`4800x2700`), driven by `MapConfig` |
| `RegionKind::Port` prevents coastal Capitals or Mines from having Ports | `Region::port: Option<PortSite>` is orthogonal to `RegionKind` |
| `move_banner_to_world` could drop Banners onto `region_id == None` Sea Lanes | Dedicated `nearest_banner_cell` requires `is_passable() && region_id.is_some()` |
| Geometric centroids land in water for crescent coastal regions | `compute_inland_centers` uses inward BFS (approximate pole of inaccessibility) |
| Units crossing Sea Lanes (`region_at_world == None`) are invisible to Macro AI | Macro AI attributes sea-transit units to their Army's `banner_region` |
| Capture floods or border darkening bleed onto water pixels | Split `region_border_mask` vs. `coastline_mask`; `region_cells` contains only `Some(rid)` |

---

## 6. Verification & Behavioral Testing Strategy

All tests focus on real invariants, state transitions, and edge cases (no tautological constant/label assertions).

### Phase 1 Tests
* **Determinism & Archetype Coverage:** Same `(seed, archetype)` produces identical cells, water bodies, landmasses, regions, and connections across `Classic` and `InlandSea`; different seeds differ.
* **Partition Invariant:** Every land cell has `region_id == Some(rid)` and is passable (unless `River`/`Cliff` barrier); every water cell has `region_id == None`, a valid `water_body_id`, and `water_depth >= 1`.
* **Contiguity Invariant:** Every region's cells form a single 4-connected component (geodesic Voronoi never jumps across bays or straits).
* **Inland Stronghold Placement:** Every region's `center_cell` is passable land, belongs to that region, and lies strictly inside its landmass (not adjacent to water unless region is ultra-thin).
* **Connectivity:** All land regions on `Classic` and `InlandSea` are reachable via `land_neighbors` + passable cells.
* **FlowField Unreachable Guard:** On a synthetic two-island map, `FlowField::is_reachable_world` returns `false` on the disconnected island, and a simulated soldier stops at the shore instead of ramming indefinitely toward the other island.
* **Banner Placement Safety:** `nearest_banner_cell` never returns a water cell and returns `None` when clicking deep water beyond the snap radius.

### Phase 2 Tests
* **Port Activation & Cross-Water Pathing:** On `TwinContinents`, building a Port at either endpoint of a Sea Lane activates a 5-cell-wide passable `TileOverlay::SeaLane` corridor and allows an Army following a `FlowField` to march from Continent A to Continent B.
* **Overseas Supply Cutoff:** Capturing the home Port region immediately flips overseas regions and beachhead Armies to `!supplied` (and reconnecting restores supply).
* **Unified `BuildOrder` FIFO Queue:** Queueing `Road(r1)` (`40g`) and `Port(r2)` (`60g`) pauses Soldier auto-training, spends Gold in strict FIFO order, marks flow fields dirty, and prunes lost/unsupplied orders without spending Gold.
* **Sea Lane Combat Modifiers:** A soldier standing on a `TileOverlay::SeaLane` cell moves at `0.75x` speed and takes `1.40x` damage compared to `Plains`.
* **4-AI Skirmish on `TwinContinents`:** Headless multi-second skirmish builds Ports, crosses Sea Lanes, captures territory, maintains finite unit positions, and passes `pools.audit_no_leaks()`.
