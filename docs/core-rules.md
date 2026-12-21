# Core Rules & Gameplay Mechanics

**Genre Blend:** *Company of Heroes* (territory income & supply cutoffs) x *Territorial.io* (map-painting dopamine) x *Total War* (macro Army Banners)  
**Core Fantasy:** Command hundreds of autonomous soldiers across a war-room map with zero individual unit micromanagement. Focus on strategic positioning, force allocation, and supply cutoffs.

> Related docs: [controls.md](controls.md) (inputs, HUD interactions & `InputMapper` bindings).

---

## 1. Economy & Territory

* **Single Resource (Gold):** Matches start with **120 Gold**. Gold is used by your Capital to continuously auto-train Soldiers up to your Population Cap.
* **Regions & Strongholds:** The 2x war-room map (`320x180` cells, `3840x2160` world) is divided into **48 discrete Regions**, including **4 Capitals** and **20 Mines**. Every region contains a **Stronghold**.
* **Gold Income:**
  * Your **Capital** provides a base trickle of **3.5 Gold/s** so a nation can always recover from early raids.
  * Supplied **Mine regions** provide up to **8.0 Gold/s** each. After a Mine region is captured, its output ramps up linearly from `0%` to `100%` over **10 seconds** (rewards holding territory, discourages drive-by flips).
* **Population Cap:**
  * Every owned region increases a nation's combat unit cap: `60 + 20 * owned_regions`, soft-capped at **280 per nation** (~1,120 total units across 4 nations).
* **Territory Supply Line Cutoffs (*Company of Heroes* rule):**
  * Whenever any region changes ownership, run a BFS on the Region Graph starting from each surviving nation's Capital.
  * Any owned region without an unbroken path of owned regions back to its Capital **dims visually**. Cut-off Mine regions stop generating Gold until reconnected, and reconnected regions immediately repaint back to full color (even while another region is playing a capture flood).
* **Cut for v0.1 (Miners):**
  * Physical Miner units are intentionally cut for v0.1 to keep the core loop focused on map tactics, supply cutoffs, and territory coloring.
  * *Optional v0.2+ economy sinks:* Upgradable Mines (1-click Tier 1 -> Tier 2 fortification/income boost) or autonomous Supply Convoys moving along the Region Graph.

---

## 1b. Terrain & Overlays (Prototype)

Every map cell stores a two-layer model: a base `Terrain` and an optional `TileOverlay`. When an overlay is present, it overrides only the properties it specifies (passability, path cost, speed), leaving unspecified combat modifiers from the base terrain intact (for example, a `Road` through a `Forest` keeps the Forest's cover).

All tuning constants live in `src/map/types_terrain.rs`:

| Layer | Type | Passable | Path Cost | Move Speed | Combat Modifier |
| :--- | :--- | :---: | :---: | :---: | :--- |
| Base | `Plains` | Yes | `10` | `1.00x` | None |
| Base | `Forest` | Yes | `14` | `0.75x` | `-20%` damage taken |
| Base | `Hills` | Yes | `13` | `0.80x` | `+20%` damage dealt |
| Base | `River` / `Cliff` | No | `MAX` | `0.00x` | Impassable barrier |
| Overlay | `Road` | Inherit | `7` | `1.30x` | Inherit base terrain |
| Overlay | `Bridge` | Yes | `10` | `1.00x` | Inherit base terrain |

* **Road Blueprints & 1-Click `Pave Road` (`40 Gold`, `[B]`):**
  * Maps generate a 1-cell-wide road blueprint network along 8-neighbor A* paths connecting Capitals, Mines, and Bridges. At match start, only blueprint cells strictly inside Capital regions begin paved; neighboring regions stay unpaved until claimed and paved individually.
  * Paving a region only stamps `TileOverlay::Road` on blueprint cells inside that region (stopping cleanly at the border, and granting road speed/pathing bonuses only on paved cells). Unbuilt blueprint cells are hidden in normal gameplay and viewable via the `[F3]` debug overlay.
  * While a road is queued, Soldier auto-training pauses so Gold accumulates to `40g`, then the queued road paves automatically, flow fields refresh, and auto-training resumes. Pressing `[B]` again on a queued region cancels it. Queued regions that lose ownership, supply, or unbuilt blueprints are pruned automatically.
* **Impassable Voronoi Barriers:**
  * `River` and `Cliff` barrier edges along Voronoi cell faces remain the gameplay backbone for chokepoints and bridges. In the future fantasy map renderer, `River` edges can be styled as winding rivers and `Cliff` edges as mountain/cliff ridges without changing Region Graph or supply logic.
* **Deferred for v0.2+ (Option B):**
  * **Fortify Stronghold** (upgrading Stronghold HP / adding a defensive `Fort` overlay) and **Upgrade Mine** (Tier 1 -> Tier 2 income boost) are intentionally deferred while `Pave Road` serves as the first Gold sink.

---

## 2. Capturing Regions & Strongholds

* **Neutral Regions:** Start with an unguarded **60 HP** Stronghold so opening expansion is fast and contested (owned Standard/Mine Strongholds have **100 HP**; Capitals have **200 HP**).
* **Capture Trigger:** March Soldiers within **44px** of an enemy or neutral Stronghold to besiege it (`4.5 DPS` per Soldier, capped at `36.0 DPS`). Once it falls, the region floods with your nation's color in a fast radial wave.
* **Post-Capture Stronghold HP:** A newly captured Stronghold resets to **30% HP** and regenerates to **100% HP** over **20 seconds** while no enemy units are inside the region. This prevents a single stray soldier from instantly flipping it back while still rewarding rapid counterattacks.

---

## 3. Victory & Elimination

* **Capital Capture = Immediate Defeat:** Capturing a nation's Capital eliminates that nation immediately. Its remaining owned regions turn neutral and its remaining units disband/rout.
* **Anti-Mop-Up Capitulation (AI Only):** If an AI nation holds **0 Mines** and drops below **~15% of the map** after opening expansion, it automatically capitulates so late-game cleanup never drags out. The human player is never auto-capitulated while holding their Capital.

---

## 4. Armies, Banners, Force Split & Intercept

* **Armies:** Each nation commands a list of **Armies** stored in `Vec<Army>`. The current 2x map starts with **2 Armies (`Army 1`, `Army 2`)**, with the structure ready to unlock `Army 3` on larger maps.
* **Banner Pins:** Each Army is represented on the map by a floating **Banner** pin showing its live unit count (for example `A1: 24`, or `A1: 24 CUT` when unsupplied).
* **Selection & Highlighting (Minimal):**
  * Select a friendly Army via `1`/`2`, HUD Army tabs, `Left-Click` on its Banner or Soldier, or `Left-Drag` box selection (prefers an overlapping friendly Banner, otherwise selects the friendly Army with the most Soldiers inside the box).
  * `Left-Click` on clear ground or `Left-Drag` an empty box deselects the active Army (ignoring RMB orders and disabling `Retreat Army [R]` until re-selected).
  * When an Army is selected, every Soldier linked to that Army shows a subtle 1px cream outline around its square. Unselected friendlies are not dimmed, and no centroid-to-banner line is drawn.
* **Orders (Hybrid Free Move + Intercept):**
  * **Move Order (Right-Click Any Walkable Point):**
    * Places the selected Army's Banner at the clicked walkable point, snapping cleanly to a Stronghold/Mine/Capital center if within **36px**, or snapping to the nearest passable cell (within 8 cells) if clicking impassable river/cliff terrain.
    * Cancels any active Intercept order, immediately resets `Engaging`/`Fighting` units back to `Marching`, and starts a **1.5s disengage grace window** during which its units ignore aggro scans and obey the new flow field.
  * **Intercept Order (Right-Click an Enemy Banner Pin or Soldier):**
    * Dynamically follows that enemy Banner's `banner_cell` and `banner_world` across the map (recomputing the flow field only when the target moves) and clears any active disengage timer.
    * Shows a target reticle on the targeted enemy Banner and an `INT` tag on the intercepting Army's HUD tab.
    * If the target nation is eliminated or the target Army has 0 live Soldiers left, the order falls back to holding its current region.
* **Force Split Ratio:**
  * Instead of managing per-unit-type counts, your two Armies share a **Force Split Ratio** (`100/0`, `75/25`, `50/50`, `25/75`, `0/100`).
  * Matches start at **`100/0`** so all initial recruits reinforce Army 1 and march directly to its rally point instead of idling at the Capital. Deploying the idle second Army out of the Capital automatically switches a `100/0` or `0/100` split to **`50/50`**.
  * Changing the ratio **immediately reassigns** excess live Soldiers from the over-allocated Army to the other Army (as long as the receiving Army is supplied).
  * Capital auto-training continuously spawns small squads (`4` Soldiers every `0.45s`) and routes them to whichever supplied Army is below its target share.
* **Unsupplied Army Penalties:**
  * An Army is **supplied** if its Banner is in an owned supplied region, or in a neutral/enemy region adjacent to at least one owned supplied region. Otherwise, it is **cut off (unsupplied)**.
  * Cut-off Armies suffer **-25% combat damage** (`0.75x` multiplier) and receive **no reinforcements** (neither from Capital auto-training nor from Force Split transfers).
  * Under mixed splits (`75/25`, `50/50`, `25/75`), new recruits overflow to the other supplied Army. Under `100/0` or `0/100` when the sole active Army is cut off (or when both Armies are cut off), recruits hold in the Capital **Reserve** and drain back automatically when supply is restored.
* **Retreat (`R`):**
  * Moves the selected Army's Banner **one hop along the Region Graph toward the Capital** (preferring an owned region without enemies if tied; no-op if already at the Capital).
  * Cancels any active Intercept order and switches that Army's units into the `Retreating` state so they disengage and sprint back to the new Banner position at **1.25x** move speed.
* **Deferred (Depleted Army Alert):**
  * Add a UI-directed blinking Army HUD card when a deployed Army is wiped out or severely depleted, rather than auto-recalling its Banner, so players keep full control over forward rally points.

---

## 5. Combat Unit & Micro AI

### Single Universal Unit: Soldier
All combat uses **1 universal melee Soldier** archetype (`45 HP`, `9.0` damage, `50` move speed, `12` attack range, `0.80s` cooldown, `76` aggro radius, `5` Gold per unit). Tactical depth comes from positioning, force split, bridge chokepoints, and supply cutoffs rather than rock-paper-scissors unit counters.

### Micro AI (4-State Native Rust `enum` FSM)
* **`Marching`:** Follow the assigned Army Banner's flow field toward the target cell (skipping aggro scans while the Army's `1.5s` move-order disengage timer is active).
* **`Engaging`:** Steer toward a locked enemy target acquired from the faction-bucketed combat target grid.
* **`Fighting`:** Attack on cooldown (applying the `0.75x` penalty if the attacker's Army is cut off from supply, triggering a brief `0.09s` white hit flash on the target).
* **`Retreating`:** Ignore enemies and sprint directly to the Banner at `1.25x` speed (triggered by Retreat `R`).
* **Mid-Map Clashing & Chase Range:** Soldiers engage any enemy within aggro range with a clear line of sight (not blocked by a river/cliff), even when far from their Banner, so armies clash naturally mid-march. Targets drop if the enemy dies, moves beyond chase range (`96` world units), or crosses behind impassable terrain.

---

## 6. Macro AI (Nation Brains)

Rival nations run lightweight **Utility Scoring** over the Region Graph every **1.55 to 2.00 seconds** (staggered across nations):

* **Region Scoring:**
  * *Defense (owned border regions):* Weighted by enemy presence, Mine value, Capital proximity/value, and supply chokepoint importance.
  * *Offense (neighbor regions):* Weighted by neutral Mines, undefended enemy Mines, and an opportunism bonus if that enemy is fighting a third nation, minus an enemy strength penalty.
* **Target Stability & Siege Commitment:** Preserves existing Army-to-target matching (with distance tie-breaking) so `Army 1` and `Army 2` never swap back and forth between equal targets. Current targets receive a **`+14.0`** commitment hysteresis bonus, plus **`+16.0`** when the target Stronghold is below **95% HP**, so armies finish active sieges instead of oscillating.
* **Army Assignment:** `Army 1` and `Army 2` take the top two distinct frontline/raid targets without swapping assignments unnecessarily.
* **Force Split Adjustment:** Shifts between `100/0` (single-target focus), `75/25` (Capital defense or heavy frontline threat), and `50/50` (balanced two-front push).
* **Personalities:** Differentiate nations cheaply with 3 float multipliers: `aggression`, `greed`, and `opportunism`.
* **Deferred (AI Threat Alert):** Alert and recall AI armies when enemy forces are visibly marching or massing toward owned territory (especially the Capital), rather than allowing armies to head away toward distant targets while the homeland is threatened.

---

## 7. The 60-Second Core Loop

1. **Scan (3s):** Read the war-room map. Spot an enemy overextending, leaving a supply-link region lightly guarded, or sending a raiding Banner toward your Mines.
2. **Macro Call (5s):** Adjust the Force Split (`Q`/`E` or HUD buttons) and right-click regions or enemy Banners to reposition or intercept.
3. **Simulation Payoff (30 to 45s):** Watch hundreds of Soldiers clash across bridges, cut off enemy Armies, and push frontlines without micromanaging individual soldiers.
4. **Reward (2s):** A Stronghold falls, the region floods with your color, an enemy Army flashes `CUT` from a supply cutoff, and your Gold income ramps up.
