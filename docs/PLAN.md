# Bodies of Water, Modular Map Generation & Naval Logistics Plan

This plan defines the architecture and phased implementation for adding true bodies of water (outer coastlines, inland seas, bays, lakes, and straits), a modular archetype-ready map generator, and Ports + Sea Lanes naval logistics to `war-1`, while preserving the core zero-micro macro strategy loop described in [core-rules.md](core-rules.md).

> Related docs: [core-rules.md](core-rules.md) (gameplay rules & mechanics), [controls.md](controls.md) (inputs, HUD interactions & `InputMapper` bindings).

---

## 1. Vision Summary & Locked-In Design Choices

* **Goal:** Replace the fully filled `320x180` rectangle with organic land/water geography and future-ready typed region connectivity so fantasy archetypes, inland seas, islands, and cross-water supply cutoffs all work cleanly without fighting the simulation.
* **Implementation Scope:** Detailed **Phase 1** (Water Foundation + Modular Generator, completed in `7d05831`), **Phase 2A** (Initial Twin Continents & Unified Build Queue, completed in `5a0090e`), and **Phase 2B** (Free Amphibious Crossings, Sparse-Set Disembark Debuff & Port-to-Port Supply refactor), with **Phase 3** (Additional Fantasy Archetypes & Connected Rivers) documented as extension points.
* **Default Dev Map Size:** `400x225` cells (`CELL_SIZE = 12.0`, `4800x2700` world, 2.5x of `1920x1080` screen, `min_zoom = 0.4`), made data-driven via `MapConfig`. Keeping ~48 land regions on `400x225` with ~30% to 35% water preserves ~1,200 cells per region and comfortable Stronghold/siege footprints.
* **Starter Archetypes & Dev Cycling:**
  * Keep `Classic` (land-only) as a selectable archetype.
  * Make `InlandSea` the **Phase 1 default** archetype.
  * Add `TwinContinents` in **Phase 2** to stress-test cross-landmass amphibious invasions, Ports, and overseas supply cutoffs.
  * Add dev hotkey `[F6]` (`GameAction::CycleArchetype`) to cycle archetypes and display the active archetype next to `Seed` in the top HUD bar.
* **Voronoi Border Rivers & Cliffs (Phase 1):** Keep existing `River` and `Cliff` barrier edges over land-to-land Voronoi borders in Phase 1. Elevation-driven, coast-draining river networks are deferred to Phase 3.
* **Free Amphibious Crossings (No Rigid Sea Lanes, Phase 2B):** `ShallowWater` and `DeepWater` are passable with high `path_cost` (`26` / `36`) so `FlowField` armies naturally march around small bays by land while freely launching amphibious crossings across oceans when ordered.
* **Ports as Logistics & Supply Hubs (Phase 2B):**
  * Every coastal region gets a shoreline `PortSite` cell at map gen (orthogonal to `RegionKind`, so coastal Capitals and Mines can also have Ports).
  * Ports cost **`60g`** on **`[P]`** via the unified FIFO **`BuildOrder` queue** shared with `Pave Road` (`40g`, `[B]`).
  * Ports can be built in **any owned coastal region (even unsupplied)** so players can build home and beachhead Ports in either order.
* **Port-to-Port Overseas Supply (Phase 2B):** Supply crosses water **only** between two owned, built Ports sharing the same `WaterBodyId`. Raw amphibious beachheads start `Cut Off` (unsupplied) until a Port is built or captured on that landmass and paired with a supplied home Port.
* **Friendly Port Landing Bonus (Phase 2B):** Stepping from water onto a friendly region with a built Port skips/clears the post-landing `disembark_debuff`, while raw beaches and hostile landings suffer the full debuff.
* **Units at Sea & Sparse-Set Disembark Debuff (Phase 2B):** Embarked units render as faction transport boats on any water cell (`ShallowWater`: `0.55x` speed; `DeepWater`: `0.50x` speed; both `0.40x` damage dealt, `1.60x` damage taken). A sparse-set `disembark_debuff: SparseSet<f32>` (`3.5s`) in `UnitPools` tracks only crossing and recently-landed units (`0.75x` speed, `0.75x` damage dealt, `1.35x` damage taken on land).
* **Macro AI (Phase 2B):** Land-first expansion with opportunistic amphibious invasions across shared `WaterBodyId`s when land targets dry up or an enemy coast is weak/undefended, plus Port queueing on both shores to establish overseas Supply.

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

## 3. Phase 2: Naval Logistics & Free Amphibious Crossings

### 3.1 Phase 2A Completed Baseline (`5a0090e`)
Phase 1 (`7d05831`) and the initial Phase 2A implementation (`5a0090e`) are committed on `feat/bodies-of-water`. They delivered:
* `MapArchetype::TwinContinents` (`400x225`, two balanced continents, 2 Capitals each).
* Orthogonal `PortSite` on `Region`.
* Unified FIFO `BuildOrder { Road(RegionId), Port(RegionId) }` queue (`40g` / `60g`) with `[P]` hotkey and side-by-side Road/Port HUD buttons.
* Mid-sea unit attribution to Army `banner_region` in `src/sim/ai.rs`.
* Harbor icons and transport boat silhouettes in `src/map/render.rs` and `src/ui/banners.rs`.

The rigid pre-routed `SeaLane` corridors from Phase 2A proved too restrictive. **Phase 2B** below replaces them with free amphibious crossings, a sparse-set post-landing `disembark_debuff`, and Port-to-Port overseas Supply.

### 3.2 Phase 2B Refactor: Free Amphibious Crossings, Disembark Debuff & Port-to-Port Supply

#### `src/map/types_terrain.rs`
* Make `Terrain::ShallowWater` and `Terrain::DeepWater` passable for free amphibious crossings:
  * `Terrain::ShallowWater`: `passable: true`, `path_cost: 26`, `move_speed_mult: 0.55`, `damage_dealt_mult: 0.40`, `damage_taken_mult: 1.60`.
  * `Terrain::DeepWater`: `passable: true`, `path_cost: 36`, `move_speed_mult: 0.50`, `damage_dealt_mult: 0.40`, `damage_taken_mult: 1.60`.
* Add post-landing disembark debuff tuning constants:
  * `DISEMBARK_DEBUFF_DURATION: f32 = 3.5`
  * `DISEMBARK_MOVE_SPEED_MULT: f32 = 0.75`
  * `DISEMBARK_DAMAGE_DEALT_MULT: f32 = 0.75`
  * `DISEMBARK_DAMAGE_TAKEN_MULT: f32 = 1.35`
* Remove `TileOverlay::SeaLane` and all `SEA_LANE_*` constants (`SEA_LANE_WIDTH_CELLS`, `SEA_LANE_PATH_COST`, `SEA_LANE_MOVE_SPEED_MULT`, `SEA_LANE_DAMAGE_TAKEN_MULT`).
* Keep `PORT_BUILD_COST: f32 = 60.0`.
* Update `format_tile_label` to remove the `SeaLane` arm.

#### `src/map/grid.rs`
* Remove `SeaLaneId`, `SeaLaneSegment`, `MapGrid::sea_lanes`, and `ConnectionKind::SeaLane`.
* Keep `PortSite { cell: (usize, usize), world: Vec2, water_body_id: WaterBodyId, built: bool }` orthogonally on `Region::port: Option<PortSite>`.
* Update `is_port_buildable(&self, region_id: RegionId, faction: FactionId) -> bool`:
  * Returns `true` for any owned coastal region with `Some(port)` and `!port.built`, **even when `!region.supplied`**, so players can build home and beachhead Ports in either order.
* Update `build_port_for_region(&mut self, region_id: RegionId)`:
  * Marks `port.built = true` and calls `recompute_supply()` (no `TileOverlay::SeaLane` stamping or `recompute_wall_adj()` needed).
* Update `supply_neighbors` / `recompute_supply`:
  * When a region is owned by `faction` and has a built `PortSite`, it connects Supply to every other region owned by `faction` that has a built `PortSite` sharing the same `WaterBodyId`.
  * Raw amphibious beachheads without a built Port remain `!supplied` (`Cut Off`).
* Keep `land_neighbors` strictly land-only (`Land | Bridge`). Keep `nearest_banner_cell` rejecting water cells so Army Banners always anchor on land regions.

#### `src/map/gen.rs`
* Replace `place_ports_and_sea_lanes` A* corridor routing with `assign_coastal_port_sites(map)`:
  * For every region with `is_coastal == true`, pick a clean shoreline dock cell facing its primary `WaterBodyId` and store `Region::port = Some(PortSite { ..., built: false })`.
  * No `SeaLaneSegment` generation or A* routing needed.

#### `src/sim/ecs.rs`
* Add `pub disembark_debuff: SparseSet<f32>` to `UnitPools` (remaining seconds of post-landing debuff).
* Do **not** insert into `disembark_debuff` in `spawn_unit()` so idle/land units pay zero iteration cost.
* Call `disembark_debuff.remove(id)` inside `flush_despawns()` and verify it in `audit_no_leaks()`.

#### `src/sim/combat.rs`
* Track water-to-land transitions and apply `disembark_debuff`:
  * While a unit stands on `ShallowWater` or `DeepWater`, insert/refresh `pools.disembark_debuff` with `DISEMBARK_DEBUFF_DURATION` (so stepping off water onto land starts the full `3.5s` countdown with zero extra `was_in_water` component).
  * When a unit steps onto a **land** cell inside a **friendly region with a built Port**, immediately remove its entry from `pools.disembark_debuff` (friendly Port landing bonus).
  * Tick down and remove expired entries each frame by iterating **only** `pools.disembark_debuff` (O(crossing + landing units)).
  * When a unit is on land and has an entry in `pools.disembark_debuff`, multiply its `move_speed` by `DISEMBARK_MOVE_SPEED_MULT` (`0.75`), `damage_dealt` by `DISEMBARK_DAMAGE_DEALT_MULT` (`0.75`), and `damage_taken` by `DISEMBARK_DAMAGE_TAKEN_MULT` (`1.35`).
* On water, `effective_props_world` already applies `ShallowWater` / `DeepWater` speed and combat multipliers automatically.

#### `src/sim/ai.rs`
* Use **land-first expansion** via `land_neighbors` for primary target selection and retreat hops.
* When no attractive land targets remain on the current landmass, or when an enemy coastal region across a shared `WaterBodyId` is weak/undefended, score overseas coastal regions across shared `WaterBodyId`s for opportunistic amphibious invasions.
* Keep mid-sea unit attribution to Army `banner_region` when `map.region_at_world(pos)` is `None`.
* Queue `BuildOrder::Port(rid)` on both shores (home and beachhead) when the AI owns coastal regions across a shared `WaterBodyId` to establish Port-to-Port overseas Supply.

#### `src/map/render.rs`, `src/ui/banners.rs`, `src/ui/debug_overlay.rs`, `src/ui/hud.rs`
* `src/map/render.rs`:
  * Remove `TileOverlay::SeaLane` rendering.
  * Render built Port harbor icons prominently at `port.cell`.
  * Render unbuilt dock indicators subtly (or only on hover/selection) so placing a `PortSite` on every coastal region does not clutter the map.
* `src/ui/banners.rs`:
  * In `draw_units`, draw a compact faction transport boat silhouette for any unit standing on `ShallowWater` or `DeepWater` (instead of checking `TileOverlay::SeaLane`).
  * Optionally draw a subtle wet/disembark indicator for units currently present in `pools.disembark_debuff` on land.
* `src/ui/debug_overlay.rs`:
  * Remove `[F3]` dashed `SeaLaneSegment` blueprint rendering.
* `src/ui/hud.rs`:
  * Update hover text and Port build/queue button text to reflect that any owned coastal region can build a Port (even when unsupplied) for `60g` to establish Port-to-Port Supply and skip the disembark debuff.

### 3.3 Shoreline Barrier Polish
* In `src/map/gen.rs`:
  * Extend `River` and `Cliff` barrier edges all the way to the shoreline in `carve_land_barriers_and_bridges` (removing the `!is_adjacent_to_water` exclusion while keeping Stronghold clearance).
  * In `find_coastal_port_cell`, prefer coastal cells that are not 8-adjacent to barriers (falling back to any non-barrier shoreline cell if needed) and remove the 3x3 clearing pass so `PortSite` placement never punches a dry gap in a coastal cliff tip.
  * Armies attempting to flank around a coastal cliff tip must now wade/boat through `ShallowWater`, automatically incurring water crossing penalties and the `3.5s` `disembark_debuff`.

---

## 4. Phase 3: Deferred Future Extension Points

Phase 3 is intentionally deferred. The completed bodies-of-water foundation ends at Phase 2B plus the Shoreline Barrier Polish above. All deferred Phase 3 items are now tracked in `docs/core-rules.md` under **Deferred (Phase 3 / Future)**.

---

## 5. Adversarial Pitfalls & Invariants Checklist

| Pitfall Found | Architectural Guardrail |
| :--- | :--- |
| Flat `Region.neighbors` conflated supply, AI, Retreat, and Roads | Replaced with typed `RegionConnection` + `land_neighbors`, `navigable_neighbors`, `supply_neighbors` |
| Rigid pre-routed `SeaLane` corridors felt artificial and fragile across archetypes | Replaced with free amphibious crossings over `ShallowWater` (`path_cost: 26`) / `DeepWater` (`path_cost: 36`) |
| Armies swimming across tiny bays instead of marching around by land | High water `path_cost` (`26` / `36` vs. `Plains: 10`, `Forest: 14`) makes `FlowField` prefer land detours and cross water only when shorter overall |
| Raw beachheads having free Supply removes strategic value from Ports | Supply crosses water only between two owned, built Ports sharing a `WaterBodyId`; raw beachheads start `Cut Off` |
| Requiring supply to build a Port deadlocks building a beachhead Port | `is_port_buildable` allows building a Port in any owned coastal region (even unsupplied) so home and beachhead Ports can be built in either order |
| Inspecting every unit every tick for post-landing debuffs wastes work | Sparse-set `disembark_debuff: SparseSet<f32>` in `UnitPools` is only inserted for crossing/recently-landed units and removed on expiry or despawn |
| Unbuilt Port icons on every coastal region clutter the map | Show built Port icons prominently; keep unbuilt dock indicators subtle or hover/selection-only |
| Fixed `REGION_COUNT = 48` on `320x180` cramps regions when water is 35% to 50% | Default dev map expanded to `400x225` (`4800x2700`), driven by `MapConfig` |
| `RegionKind::Port` prevents coastal Capitals or Mines from having Ports | `Region::port: Option<PortSite>` is orthogonal to `RegionKind` |
| `move_banner_to_world` could drop Banners onto `region_id == None` water cells | Dedicated `nearest_banner_cell` requires `is_passable() && region_id.is_some()` |
| Geometric centroids land in water for crescent coastal regions | `compute_inland_centers` uses inward BFS (approximate pole of inaccessibility) |
| Units crossing open water (`region_at_world == None`) are invisible to Macro AI | Macro AI attributes sea-transit units to their Army's `banner_region` |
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

### Phase 2B Tests
* **Path-Cost Land Preference & Free Ocean Crossing:** A `FlowField` routes around a small bay via land (because `Plains: 10` beats `ShallowWater: 26`), yet routes freely across open water from Continent A to Continent B on `TwinContinents` without requiring a Port first.
* **Beachhead Supply Cutoff & Port-to-Port Supply:** Capturing a region on Continent B without built Ports leaves it `!supplied` (`Cut Off`). Building a Port on both shores (tested in either order: beachhead first or home first) flips overseas regions and Armies to `supplied == true`. Losing either Port immediately cuts off overseas Supply again.
* **Sparse-Set `disembark_debuff` Lifecycle:** Stepping from water onto a raw beach inserts `disembark_debuff` (`3.5s`), applies `0.75x` speed, `0.75x` damage dealt, and `1.35x` damage taken on land, expires and removes the entry from the `SparseSet` after `3.5s`, skips/clears immediately when landing in a friendly region with a built Port, and cleans up cleanly on despawn (`pools.audit_no_leaks()`).
* **Naval Combat Modifiers:** Units standing on `ShallowWater` / `DeepWater` move slower (`0.55x` / `0.50x`), deal `0.40x` damage, and take `1.60x` damage compared to `Plains`.
* **Unified `BuildOrder` FIFO Queue:** Queueing `Road(r1)` (`40g`) and `Port(r2)` (`60g`, including on an unsupplied coastal region) pauses Soldier auto-training, spends Gold in strict FIFO order, marks flow fields dirty, and prunes lost/unbuildable orders without spending Gold.
* **4-AI Skirmish on `TwinContinents`:** Headless multi-second skirmish launches amphibious landings across open water, builds Ports to link Supply, captures territory, maintains finite unit positions, and passes `pools.audit_no_leaks()`.
