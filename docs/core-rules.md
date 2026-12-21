# Core Rules & Gameplay Mechanics

**Genre Blend:** *Company of Heroes* (territory income & supply cutoffs) x *Territorial.io* (map-painting dopamine) x *Total War* (macro Army Banners)  
**Core Fantasy:** Command hundreds of autonomous soldiers across a war-room map with zero individual unit micromanagement. Focus on strategic positioning, force allocation, and supply cutoffs.

> Related docs: [PLAN.md](PLAN.md) (technical architecture & v0.1 implementation plan), [controls.md](controls.md) (inputs, HUD interactions & `InputMapper` bindings).

---

## 1. Economy & Territory

* **Single Resource (Gold):** Used by your Capital to continuously auto-train Soldiers up to your Population Cap.
* **Regions & Strongholds:** The map is divided into discrete **Regions**. Every region contains a **Stronghold** (each nation's starting Stronghold is its **Capital**).
* **Gold Income:**
  * Your **Capital** provides a small base Gold trickle so a nation can always recover from early raids.
  * Supplied **Mine regions** provide the primary Gold income. After a Mine region is captured, its output ramps up linearly from `0%` to `100%` over **~10 seconds** (rewards holding territory, discourages drive-by flips).
* **Population Cap:**
  * Every owned region increases a nation's combat unit cap: `60 + 20 * owned_regions`, soft-capped around **250 to 300 per nation** (~1,000 to 1,200 total units across 4 nations).
* **Territory Supply Line Cutoffs (*Company of Heroes* rule):**
  * Whenever any region changes ownership, run a BFS on the Region Graph starting from each surviving nation's Capital.
  * Any owned Mine region without an unbroken path of owned regions back to its Capital **goes dark and stops generating Gold** until reconnected.
* **Cut for v0.1 (Miners):**
  * Physical Miner units are intentionally cut for v0.1 to keep the core loop focused on map tactics, supply cutoffs, and territory coloring.
  * *Optional v0.2+ economy sinks:* Upgradable Mines (1-click Tier 1 -> Tier 2 fortification/income boost) or autonomous Supply Convoys moving along the Region Graph.

---

## 2. Capturing Regions & Strongholds

* **Neutral Regions:** Start with an unguarded, low-HP Stronghold so opening expansion is fast and contested.
* **Capture Trigger:** March Soldiers into an enemy or neutral region and destroy its Stronghold. Once it falls, the region floods with your nation's color in a fast radial wave.
* **Post-Capture Stronghold HP:** A newly captured Stronghold resets to **30% HP** and regenerates to **100% HP** over **~20 seconds** while no enemy units are inside the region. This prevents a single stray soldier from instantly flipping it back while still rewarding rapid counterattacks.

---

## 3. Victory & Elimination

* **Capital Capture = Immediate Defeat:** Capturing a nation's Capital eliminates that nation immediately. Its remaining owned regions turn neutral and its remaining units disband/rout.
* **Anti-Mop-Up Capitulation (AI Only):** If an AI nation holds **0 Mines** and drops below **~15% of the map** after opening expansion, it automatically capitulates so late-game cleanup never drags out. The human player is never auto-capitulated while holding their Capital.

---

## 4. Armies, Banners, Force Split & Intercept

* **Armies:** Each nation commands a list of **Armies** stored in `Vec<Army>`. v0.1 starts with **2 Armies (`Army 1`, `Army 2`)** on the 1x map, with the structure ready to unlock `Army 3` on larger maps.
* **Banner Pins:** Each Army is represented on the map by a floating **Banner** pin showing its live unit count (for example `A1: 24`, or `A1: 24 CUT` when unsupplied).
* **Army Highlighting (Minimal):** When an Army is selected, every Soldier linked to that Army shows a subtle 1px cream outline around its square. Unselected friendlies are not dimmed, and no centroid-to-banner line is drawn.
* **Orders (Hybrid Region + Intercept):**
  * **Region Order (Right-Click a Region):**
    * **Owned Region:** Defend the region's Stronghold/Mine.
    * **Enemy / Neutral Region:** March in and attack its Stronghold.
  * **Intercept Order (Right-Click an Enemy Banner Pin or Soldier):**
    * Dynamically follows that enemy Banner's `banner_region` across the map (recomputing the flow field only when the enemy Banner changes regions).
    * Shows a target reticle on the targeted enemy Banner and an `INT` tag on the intercepting Army's HUD tab.
    * If the target nation is eliminated or the target Army has 0 live Soldiers left, the order falls back to holding its current region.
* **Force Split Ratio:**
  * Instead of managing per-unit-type counts, your two Armies share a **Force Split Ratio** (`100/0`, `75/25`, `50/50`, `25/75`, `0/100`).
  * Changing the ratio **immediately reassigns** excess live Soldiers from the over-allocated Army to the other Army (as long as the receiving Army is supplied).
  * Capital auto-training continuously spawns small squads (`4` Soldiers) and routes them to whichever supplied Army is below its target share.
* **Unsupplied Army Penalties:**
  * An Army is **supplied** if its Banner is in an owned supplied region, or in a neutral/enemy region adjacent to at least one owned supplied region. Otherwise, it is **cut off (unsupplied)**.
  * Cut-off Armies suffer **-25% combat damage** (`0.75x` multiplier) and receive **no reinforcements** (neither from Capital auto-training nor from Force Split transfers).
  * New recruits automatically overflow to the other supplied Army. If both Armies are cut off, recruits hold in the Capital **Reserve** until supply is restored.
* **Retreat (`R`):**
  * Moves the selected Army's Banner **one hop along the Region Graph toward the Capital** (preferring an owned region without enemies if tied; no-op if already at the Capital).
  * Cancels any active Intercept order and switches that Army's units into the `Retreating` state so they disengage and sprint back to the new Banner position.

---

## 5. Combat Unit & Micro AI

### Single Universal Unit: Soldier
All combat uses **1 universal melee Soldier** archetype (`45 HP`, `9.0` damage, `50` move speed, `12` attack range, `0.80s` cooldown, `76` aggro radius, `5` Gold per unit). Tactical depth comes from positioning, force split, bridge chokepoints, and supply cutoffs rather than rock-paper-scissors unit counters.

### Micro AI (4-State Native Rust `enum` FSM)
* **`Marching`:** Follow the assigned Army Banner's flow field toward the target region.
* **`Engaging`:** Steer toward a locked enemy target acquired from the faction-bucketed combat target grid.
* **`Fighting`:** Attack on cooldown (applying the `0.75x` penalty if the attacker's Army is cut off from supply).
* **`Retreating`:** Ignore enemies and sprint directly to the Banner (triggered by Retreat `R`).
* **Mid-Map Clashing & Chase Range:** Soldiers engage any enemy within aggro range with a clear line of sight (not blocked by a river/cliff), even when far from their Banner, so armies clash naturally mid-march. Targets drop only if the enemy dies, moves beyond chase range (`140` world units), or crosses behind impassable terrain.

---

## 6. Macro AI (Nation Brains)

Rival nations run lightweight **Utility Scoring** over the Region Graph every **1.55 to 2.00 seconds** (staggered across nations):

* **Region Scoring:**
  * *Defense (owned border regions):* Weighted by enemy presence, Mine value, Capital proximity/value, and supply chokepoint importance.
  * *Offense (neighbor regions):* Weighted by neutral Mines, undefended enemy Mines, and an opportunism bonus if that enemy is fighting a third nation, minus an enemy strength penalty.
* **Army Assignment:** `Army 1` takes the highest-priority frontline region; `Army 2` flanks or raids exposed Mines and supply links.
* **Force Split Adjustment:** Shifts between `100/0` (single-target focus), `75/25` (Capital defense or heavy frontline threat), and `50/50` (balanced two-front push).
* **Personalities:** Differentiate nations cheaply with 3 float multipliers: `aggression`, `greed`, and `opportunism`.

---

## 7. The 60-Second Core Loop

1. **Scan (3s):** Read the war-room map. Spot an enemy overextending, leaving a supply-link region lightly guarded, or sending a raiding Banner toward your Mines.
2. **Macro Call (5s):** Adjust the Force Split (`Q`/`E` or HUD buttons) and right-click regions or enemy Banners to reposition or intercept.
3. **Simulation Payoff (30 to 45s):** Watch hundreds of Soldiers clash across bridges, cut off enemy Armies, and push frontlines without box-selecting.
4. **Reward (2s):** A Stronghold falls, the region floods with your color, an enemy Army flashes `CUT` from a supply cutoff, and your Gold income ramps up.
