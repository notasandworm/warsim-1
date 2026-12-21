# Top-Down Armchair-General Strategy — Design & Greybox Plan

**Tech Stack:** Rust + `macroquad` + Custom SparseSet ECS  
**Genre Blend:** *Stick War* (1-resource simplicity & physical miners) × *Company of Heroes* (territory income & supply cutoffs) × *Territorial.io* (map-painting dopamine)  
**Core Fantasy:** Commanding hundreds to thousands of autonomous soldiers across a war-room map—no individual unit micromanagement, pure strategic positioning, composition counters, and economic warfare.

---

## 1. Core Rules & Economy

* **Single Resource (Gold):** Used to train Miners, combat squads, and (on larger maps) forward Barracks.
* **Territory & Mines:** The map is divided into discrete **Regions**. Holding a Mine region grants a small passive Gold trickle, while physical **Miners** walking between the Gold vein and the region's Stronghold multiply that output.
* **Supply Line Cutoffs (*Company of Heroes* rule):** Whenever a region changes hands, run a BFS on the Region Graph from each nation's Capital. Any owned Mine region without an unbroken path back to its Capital **goes dark and stops paying out**.
* **Capturing Regions:** March units into an enemy or neutral region and destroy its Stronghold. Once it falls, the region floods with your nation's color in a fast radial wave.
* **Victory & Anti-Mop-Up:**
  * Nations are slowly bled out by losing mines and territory rather than instant-killed by a lucky Capital snipe.
  * Losing a Capital severely penalizes unit spawn speed.
  * If a nation holds **0 Mines** and drops below **~15% of the map**, it automatically capitulates so late-game cleanup never drags.

---

## 2. Controls & The 60-Second Game Loop

### Controls (Zero Individual Unit Micro)
| Input | Action | Behavior |
| :--- | :--- | :--- |
| **`1`, `2`, `3`** | Select Army Banner | Chooses which army receives orders and newly trained reinforcements. |
| **Right-Click Region** | Move Selected Banner | **Owned Region:** Defend Stronghold/Mine.<br>**Enemy/Neutral Region:** March and Attack. |
| **`Q`, `W`, `E`** | Train Combat Squads | Spawns **Swordsmen / Spearmen / Archers** in small squads (prevents trickle-in deaths) that auto-march to the selected Banner. |
| **`M`** | Train Miner | Auto-walks to the nearest owned Mine with open slots (independent of Banners). |
| **`R`** | Retreat / Garrison | Miners sprint inside Strongholds; selected Banner falls back one region. |

### The Core Loop
1. **Scan (3s):** Read the war-room map—spot an enemy overextending, fighting a third nation, or leaving a supply-link region lightly guarded.
2. **Macro Call (5s):** Spend Gold to counter the incoming enemy composition (e.g., queue Archers into enemy Spearmen) and move your Banners to hold a chokepoint or raid an exposed Mine.
3. **Simulation Payoff (30–45s):** Watch hundreds of units clash across bridges, flank Miners, and push frontlines without box-selecting.
4. **Reward (2s):** A Stronghold falls, the region floods with your color, an enemy Mine flickers dark from a supply cutoff, and your Gold income spikes.

---

## 3. Two-Layer AI Architecture

### Macro AI: Nation Brains (Runs every 1.5–2s, staggered)
Uses lightweight **Utility Scoring** over the Region Graph:
* **Region Scoring:** Scores owned border regions for defense (enemies present, Mine value, Capital, supply chokepoint value) and neighbor regions for offense (neutral Mines, undefended enemy Mines, opportunism bonus if that enemy is fighting someone else, minus a strength penalty).
* **Banner Assignment:** Main Banner takes the highest-priority frontline; secondary Banner raids undefended flanks/Mines.
* **Economy & Counters:** Queues Miners up to ~75% capacity unless under high-priority attack; reads nearby enemy unit ratios to counter-buy.
* **Personalities:** Differentiate nations cheaply with 3 float multipliers: `aggression`, `greed`, and `opportunism`.

### Micro AI: Unit Agents (1,000+ Entities)
* **Combat 4-State Loop:** `Marching` (follow Banner flow field) → `Engaging` (steer to locked enemy) → `Fighting` (attack/kite on cooldown) → `Retreating` (ignore enemies, sprint to Banner).
* **Emergent Formations (No Slot Math):**
  * **Spearmen:** Slower, higher separation weight, anchor forward—naturally form a shield wall.
  * **Swordsmen:** Faster, wider aggro, slight targeting bias toward Archers/Miners—naturally flank.
  * **Archers:** Stop at max range, step back while on cooldown if enemies close in—naturally form a backline firing line.
* **Banner Leash:** Units that chase enemies too far from their Banner's region drop their target and return to `Marching`.
* **Miners 3-State Loop:** `MoveToMine` → `Harvest` → `ReturnToStronghold`, plus a `Garrison` panic override when enemies enter the region or `R` is pressed.

---

## 4. Map Sizing, Proportions & Visual Readability

All dimensions are anchored to a fixed world constant **`CELL_SIZE = 12.0` world units**, decoupled from screen resolution via `Camera2D`.

### Greybox Map Specs (Default 1× Scale)
* **Grid Dimensions:** `160 × 90` cells (`14,400` cells = `1920 × 1080` world units).
* **Regions:** **16–22 regions** generated via Voronoi + **2–3 passes of Lloyd's Relaxation** (eliminates skinny sliver regions; averages ~20×25 cells per region).
* **Bridges / Chokepoints:** Minimum **`4–5` cells wide (`48–60` world units)** so 8–10 soldiers fight abreast without single-file traffic jams.
* **Map Rendering:** Maintain a single `160 × 90` CPU `Image` uploaded to a `FilterMode::Nearest` `Texture2D` (1 draw call). Darken pixels bordering another region for crisp *Territorial.io* borders.

### Armchair-General Entity Sizing
* **Color Rule:** Keep territory colors **muted/desaturated** (war-room map) and units **high-saturation solid silhouettes** (no 1px outlines that wash out small sprites).
* **Units (Continuous `f32` positions):**
  * **Miners:** `4 × 4` (bright gold/yellow).
  * **Swordsmen:** `5 × 5` squares.
  * **Spearmen:** `8 × 4` wide bars (or `7 × 7` with a bright front shield edge) so heavy frontlines read instantly.
  * **Archers:** `5 × 5` diamonds + bright `1 × 5` **arrow tracer lines** (range: `60–75` world units).
  * **Separation Diameter:** `6–8` world units (leaves breathing room so crowds look granular instead of a muddy blob).
* **Structures:**
  * **Gold Mine:** `2 × 2` cells (`24 × 24`).
  * **Stronghold:** `3 × 3` cells (`36 × 36`).
  * **Capital:** `4 × 4` cells (`48 × 48`).
  * **Banner Pin:** `18 × 24` floating war-room pushpin with unit count badge (`B1: 84`).

---

## 5. Spatial Grids, Pathfinding & Scaling

### Two-Layer Flat CSR Spatial Grids
Both grids use zero-allocation flat Counting-Sort (CSR) arrays rebuilt linearly each frame:

| Grid | Cell Size | Resolution (1×) | Job | Why It Works |
| :--- | :--- | :--- | :--- | :--- |
| **World & Separation Grid** | `12 × 12` | `160 × 90` | Terrain, `region_id`, `owner`, local soft separation | Guarantees finding all `6–8` unit overlaps in a 3×3 check; caps neighbor checks to ~30 even in massive bridge battles. |
| **Combat Target Grid** | `96 × 96` | `20 × 12` | Enemy target acquisition, **bucketed by `FactionId`** | Guarantees `96`-unit search radius (covers Archers + melee aggro) and skips friendly units completely. Run staggered (`tick % 10 == id % 10`). |

### Pathfinding (Zero Per-Unit A\*)
* **Combat Armies:** Per-Banner BFS flow field over the `160 × 90` grid, recomputed only when a Banner moves (~0.15ms in Rust). Add a **`+2` cost penalty** to cells adjacent to walls/water so continuous `f32` units curve cleanly around corners without wall jitter.
* **Miners:** Static per-Mine BFS flow fields computed once at map generation.

### Scaling to Bigger Maps (2×–4×)
Because `CELL_SIZE = 12.0` is invariant, **all unit sizes, ranges, bridge widths, and structure footprints stay identical** on larger maps (e.g., `320 × 180` with 55–80 regions). If you scale up past 1×, add:
1. **Forward Barracks** (upgradable Strongholds) to keep reinforcement walk times snappy.
2. **Corridor-Scoped Flow Fields** (BFS the Region Graph first, then only flood-fill cells along that path).
3. **Strategic Zoom LODs** (swap individual `5×5` soldiers for NATO/strength counters when zoomed far out).

---

## 6. Greybox v0.1 Scope (Minimum Fun Test)
1. `160 × 90` Lloyd-relaxed map (18 regions, 4 nations, 8 Mines, 4-cell bridges).
2. `1` / `2` Banners + Right-Click Region to attack/defend + `Q`/`W`/`E`/`M` hotkeys.
3. Flat CSR `12×12` separation grid + `96×96` faction-bucketed target grid + Banner/Mine flow fields.
4. Basic utility-scoring bot AI for 3 rival nations.
5. **Validation Goal:** Confirm that managing 2 Banners to defend Mines, counter compositions, and cut off enemy supply lines feels tense and intuitive with plain colored rectangles.