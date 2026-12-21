# Top-Down Armchair-General Strategy: Technical & Greybox Plan

**Tech Stack:** Rust + `coffeebean` v0.8.0 (`macroquad` + decoupled `SparseSet` ECS + UI + `VirtualScreen` + `SpatialGrid`)  
**Documentation Index:**
* Gameplay rules, economy, Armies (`current / wanted`), counters, and AI: [core-rules.md](core-rules.md)
* Player inputs, HUD interactions, and `InputMapper` bindings: [controls.md](controls.md)

---

## 1. `coffeebean` v0.8.0 Integration Map

Use `coffeebean::toolkit::prelude::*` as the engine foundation instead of re-implementing boilerplate.

| Subsystem | `coffeebean` API | Usage in `war-1` |
| :--- | :--- | :--- |
| **ECS & Identity** | `EntityAllocator`, `EntityId`, `SparseSet<T>`, `DespawnQueue`, `assert_no_leaks` | Decoupled component pools for disjoint borrows (`&mut positions` alongside `&units`). Note exact APIs: `allocator.spawn()` / `despawn()`, `DespawnQueue::push()` / `flush(&mut allocator, \|id\| { ... })`. |
| **Loop & Scenes** | `FixedTimestep::new_60hz()`, `Timer`, `SceneStack<GameCtx>`, `Scene<GameCtx>` | Deterministic 60 Hz simulation ticks (`tick % 10`), `Timer::repeating(1.5..2.0)` for staggered Macro AI, scene separation for title/play/end screens. |
| **RNG** | `SimpleRng` | Deterministic seeded Voronoi placement, Lloyd's relaxation, river/bridge selection, and Mine placement. |
| **Viewport & Camera** | `VirtualScreen::new(1920.0, 1080.0, FilterMode::Nearest)`, `PanZoomCamera` | Matches the 1x world size (`1920 x 1080`). `PanZoomCamera::screen_to_world` maps mouse clicks to regions and supports future 2x to 4x zooming/panning. |
| **Input** | `InputMapper<GameAction>`, `Bind` | Centralized bindings for Armies, `Q`/`W`/`E` (+ `Shift`), `A`, `R`, and Arrow-key camera pan (see [controls.md](controls.md)). |
| **Events** | `EventQueue<GameEvent>` | Double-buffered events (`RegionCaptured`, `SupplyUpdated`, `NationEliminated`) to decouple combat/siege ticks from supply BFS, audio, and radial flood VFX. |
| **Spatial Grids** | `SpatialGrid<EntityId>` | Zero-alloc flat intrusive slab with generation-stamped dedup. Use 1 grid (`12 x 12` cells) for unit separation and `[SpatialGrid<EntityId>; MAX_FACTIONS]` (`4` grids of `20 x 12` at `96 x 96` cell size) for faction-bucketed combat targeting. Only swap to custom CSR arrays if profiling later demands it. |
| **UI & Typography** | `FontRegistry` (prebaked MSDF `NotoSans`), `UiTheme::parchment()` or `obsidian()`, `draw_panel`, `draw_button_with_hint`, `draw_progress_bar`, `draw_hover_nameplate`, `UiFlexLayout`, `UiInput::from_vscreen` | Army tabs, `Sw / Sp / Ar` `current / wanted` strip, `Assign Unassigned` button, Banner count badges (`A1: 18/26`), Gold/Pop/Supply HUD. |
| **VFX / Juice** | `HurtFlash`, `ScreenShake`, `Tween`, `EaseKind` | Stronghold hit flashes, subtle capture shake, animated radial color-flood waves. |

### Toolkit Guardrails
* **Y-down coordinates:** Keep +X right, +Y down everywhere (world space, grids, cameras, flow fields).
* **No monolithic world wrappers:** Keep `SparseSet<T>` pools decoupled inside a plain struct so Rust verifies disjoint borrows without `RefCell` or `unsafe`.
* **Native Rust `enum` FSMs:** Represent unit micro AI states (`Marching`, `Engaging`, `Fighting`, `Retreating`) as plain `enum` components matched directly in update loops.
* **Headless-safe lazy GPU init:** Create the `160 x 90` map `Texture2D` lazily inside `draw_virtual`, never inside `Scene::new()`, so map gen, supply BFS, Army transfer logic, and combat tests run headless without an OpenGL context.

---

## 2. Map Sizing, Procedural Generation & Visual Specs

All dimensions anchor to an invariant world constant **`CELL_SIZE = 12.0` world units**, decoupled from window resolution via `VirtualScreen` and `PanZoomCamera`.

### Greybox Map Specs (Default 1x Scale)
* **Grid Dimensions:** `160 x 90` cells (`14,400` cells = `1920 x 1080` world units). Static/semi-static cell data (`terrain`, `region_id`, `owner`) lives in a flat `Vec<Cell>`.
* **Regions:** **18 regions** (4 balanced corner Capitals, 8 Mines, 6 neutral/chokepoint regions) generated via seeded **Voronoi + 2 to 3 passes of Lloyd's Relaxation** to prevent skinny slivers.
* **Rivers, Cliffs & Bridges:**
  * Mark **~30% to 40%** of shared region borders as impassable rivers/cliffs (`1 to 2` cells thick).
  * Carve a **5-cell-wide bridge (`60` world units)** at the midpoint of connected borders that cross a river so 8 to 10 soldiers fight abreast without single-file traffic jams.
  * Run a BFS connectivity check after carving to guarantee every region is reachable from every other region.
* **Map Rendering:** Maintain a single `160 x 90` CPU `Image` uploaded to a `FilterMode::Nearest` `Texture2D` (1 draw call). Darken pixels bordering a different `region_id` for crisp *Territorial.io* borders. Animate captures with an expanding radial flood wave.

### Armchair-General Entity Sizing
* **Color Rule:** Keep territory colors **muted/desaturated** (war-room map) and units **high-saturation solid silhouettes** (no 1px outlines that wash out small shapes).
* **Units (Continuous `f32` positions):**
  * **Swordsmen:** `5 x 5` squares.
  * **Spearmen:** `8 x 4` wide bars (or `7 x 7` with a bright front shield edge) so frontlines read immediately.
  * **Archers:** `5 x 5` diamonds + bright `1 x 5` **arrow tracer lines** (range: `60 to 75` world units).
  * **Separation Diameter:** `6 to 8` world units so crowds read as granular formations instead of muddy blobs.
* **Structures:**
  * **Gold Mine:** `2 x 2` cells (`24 x 24`). Darken/dim icon visually when supply is cut off.
  * **Stronghold:** `3 x 3` cells (`36 x 36`) with compact HP bar (`draw_progress_bar`).
  * **Capital:** `4 x 4` cells (`48 x 48`) with distinct crown/border marker.
  * **Banner Pin:** `18 x 24` floating war-room pushpin with `draw_hover_nameplate` count badge (`A1: 18/26`).

---

## 3. Spatial Grids, Pathfinding & Scaling

### Two-Layer Spatial Grids (`coffeebean::SpatialGrid`)
| Grid | Cell Size | Resolution (1x) | Job | Why It Works |
| :--- | :--- | :--- | :--- | :--- |
| **Separation Grid** | `12 x 12` | `160 x 90` | Local soft separation between nearby units | Guarantees finding all `6 to 8` unit overlaps in a 3x3 cell query; caps neighbor checks even in large bridge battles. |
| **Combat Target Grids** | `96 x 96` | `20 x 12` (x4 factions) | Enemy target acquisition, bucketed by `FactionId` | Guarantees `96`-unit search radius (covers Archers + melee aggro) and skips friendly units completely. Run staggered (`tick % 10 == id.index % 10`). |

### Pathfinding (Zero Per-Unit A*)
* **Army Flow Fields:** One BFS flow field per Army over the `160 x 90` grid, recomputed only when that Army's Banner moves (~0.15ms in Rust). Add a **`+2` cost penalty** to cells adjacent to impassable rivers/cliffs so continuous `f32` units curve cleanly around corners without wall jitter.

### Scaling to Bigger Maps (2x to 4x)
Because `CELL_SIZE = 12.0` is invariant, **all unit sizes, ranges, bridge widths, and structure footprints stay identical** on larger maps (for example `320 x 180` with 55 to 80 regions). When scaling past 1x, add:
1. **Forward Barracks** (upgradable Strongholds) to keep reinforcement walk times short.
2. **Corridor-Scoped Flow Fields** (BFS the Region Graph first, then flood-fill only cells along that corridor).
3. **Strategic Zoom LODs** (swap individual `5 x 5` soldiers for NATO/strength counters when zoomed far out).
4. **3rd Army Slot** unlocked in `Vec<Army>`.

---

## 4. Proposed `src/` Module Layout

```text
src/
  main.rs              # Window Conf, VirtualScreen, FixedTimestep, SceneStack loop
  app.rs               # GameCtx, Assets (prebaked MSDF fonts), InputMapper setup
  scenes/
    mod.rs
    play.rs            # PlayScene: wires sim ticks, lazy map Texture2D, HUD draw
  map/
    mod.rs
    grid.rs            # CELL_SIZE, Cell, MapGrid, Region, RegionGraph, Supply BFS
    gen.rs             # Seeded Voronoi + Lloyd relaxation + rivers/bridges + validation
    flow_field.rs      # BFS flow field with wall-adjacency cost penalty
    render.rs          # Lazy CPU Image -> Texture2D upload, border darkening, radial flood
  sim/
    mod.rs
    ecs.rs             # EntityAllocator, decoupled SparseSet component pools, DespawnQueue
    events.rs          # GameEvent & EventQueue wrappers
    army.rs            # Army roster (current/wanted), Reserve, auto-transfer, retreat hop
    economy.rs         # Gold, Mine ramp-up, Pop Cap, Capital auto-training queues
    combat.rs          # SpatialGrids, 4-state Micro AI FSM, 1.4x counters, Stronghold siege/regen
    ai.rs              # Staggered Macro AI utility scoring & personality multipliers
  ui/
    mod.rs
    hud.rs             # War-room bottom/top bars, Army tabs, Sw/Sp/Ar +/- strip, Assign button
    banners.rs         # Banner pushpins, count badges, Stronghold HP bars, arrow tracers
```

---

## 5. Phased Implementation Plan (v0.1 Greybox)

Each phase ends with something runnable or verified by headless unit tests (`cargo test`).

### Phase 1: Foundation & App Shell
* Wire `coffeebean` `VirtualScreen(1920 x 1080)`, `FixedTimestep::new_60hz()`, `SceneStack<GameCtx>`, `InputMapper<GameAction>`, and `EventQueue<GameEvent>`.
* Load prebaked `NotoSans` MSDF fonts from `coffeebean/assets/fonts/` into `FontRegistry` with `UiTheme::parchment()` or `obsidian()`.
* **Exit check:** Empty play scene compiles, opens at 1280x720 scaled cleanly from 1920x1080, and exits cleanly.

### Phase 2: Procedural Map, Region Graph & Map Renderer
* Implement `map/grid.rs` (`160 x 90` flat `Vec<Cell>`, `Region`, adjacency graph) and `map/gen.rs` (seeded Voronoi + 2 to 3 Lloyd passes, 18 regions, 4 corner Capitals, 8 Mines, river/cliff borders, 5-cell bridges, BFS connectivity check).
* Implement `map/render.rs` with lazy `Texture2D` creation, darkened region borders, and radial color-flood animation triggered by `RegionCaptured`.
* **Exit check:** Headless test verifies every generated map seed has 18 regions, 4 Capitals, 8 Mines, and 100% region reachability. Visually inspect generated maps with colored regions and river bridges.

### Phase 3: ECS, Economy, Supply BFS & Army `Current / Wanted` System
* Define decoupled `SparseSet<T>` pools (`positions`, `velocities`, `units`, `combat_states`, `health`, `army_links`, etc.) and `DespawnQueue` cleanup helper.
* Implement Supply BFS (rooted at each surviving Capital), Mine 10s income ramp-up, Population Cap (`60 + 20 * owned_regions`), and Army `current / wanted` logic (auto-transfer excess to deficit Armies, fallback to Reserve, `Assign All Unassigned`, Capital auto-training of squads).
* **Exit check:** Headless tests covering Supply BFS cutoff/reconnection, Mine ramp-up, excess-unit auto-transfer vs. Reserve fallback, and `assert_no_leaks` after despawns.

### Phase 4: Flow Fields, `SpatialGrid`s & Unit Micro AI
* Implement `map/flow_field.rs` (`+2` adjacent-wall penalty), recomputed only on Banner move.
* Wire the `12 x 12` separation `SpatialGrid<EntityId>` and `[SpatialGrid<EntityId>; 4]` `96 x 96` faction-bucketed target grids (staggered `tick % 10 == id.index % 10`).
* Implement the 4-state Combat FSM (`Marching`, `Engaging`, `Fighting`, `Retreating`), Banner leash, `~1.4x` rock-paper-scissors counters, Archer kiting + arrow tracers, Stronghold siege/capture (30% reset + 20s regen), and `R` retreat one hop toward Capital.
* **Exit check:** Spawn opposing Armies on a generated map and verify bridge combat flows smoothly without single-file jams or corner jitter; headless test verifies 1.4x counter bonus and Stronghold capture/regen transitions.

### Phase 5: Macro AI & Win/Loss Conditions
* Implement staggered (`Timer::repeating(1.5..2.0)`) utility-scoring Macro AI for 3 rival nations (`aggression`, `greed`, `opportunism`): score defense/offense regions, place `Army 1` and `Army 2`, adjust `wanted` composition ratios to counter nearby threats.
* Implement `NationEliminated` handling: Capital capture = immediate defeat (regions turn neutral, units disband/rout); anti-mop-up rule (0 Mines and `< 15%` map = capitulation).
* **Exit check:** Run a 4-AI skirmish to verify nations expand, clash, cut supply lines, and trigger elimination cleanly without stalling.

### Phase 6: War-Room HUD, Controls & Verification
* Build `ui/hud.rs` (Army `1`/`2` tabs, `Sw / Sp / Ar` `current / wanted` strip with `+` / `-`, `Assign Unassigned` button, Gold, income rate, Pop Cap, active/cut-off Mine count) and `ui/banners.rs` (`A1: 18/26` badges, Stronghold HP bars, arrow tracers, darkened cut-off Mine indicator).
* Enforce HUD input masking so right-clicks on UI panels never issue Banner move orders.
* **Validation Goal:** Confirm that managing 2 Armies via `current / wanted` templates to defend Mines, counter compositions, and cut off enemy supply lines feels tense and intuitive with plain colored shapes.
