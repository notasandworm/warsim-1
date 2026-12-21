# Core Rules & Gameplay Mechanics

**Genre Blend:** *Company of Heroes* (territory income & supply cutoffs) x *Territorial.io* (map-painting dopamine) x *Total War* / *Stellaris* (Army `current / wanted` templates)  
**Core Fantasy:** Command hundreds to thousands of autonomous soldiers across a war-room map with zero individual unit micromanagement. Focus on strategic positioning, composition counters, and economic warfare.

> Related docs: [PLAN.md](PLAN.md) (technical architecture & v0.1 implementation plan), [controls.md](controls.md) (inputs, HUD interactions & `InputMapper` bindings).

---

## 1. Economy & Territory

* **Single Resource (Gold):** Used to automatically reinforce combat squads for Armies that are below their `wanted` template count.
* **Regions & Strongholds:** The map is divided into discrete **Regions**. Every region contains a **Stronghold** (each nation's starting Stronghold is its **Capital**).
* **Gold Income:**
  * Your **Capital** provides a small base Gold trickle so a nation can always recover from early raids.
  * Supplied **Mine regions** provide the primary Gold income. After a Mine region is captured, its output ramps up linearly from `0%` to `100%` over **~10 seconds** (rewards holding territory, discourages drive-by flips).
* **Population Cap:**
  * Every owned region increases a nation's combat unit cap: `60 + 20 * owned_regions`, soft-capped around **250 to 300 per nation** (~1,000 to 1,200 total units across 4 nations).
* **Supply Line Cutoffs (*Company of Heroes* rule):**
  * Whenever any region changes ownership, run a BFS on the Region Graph starting from each surviving nation's Capital.
  * Any owned Mine region without an unbroken path of owned regions back to its Capital **goes dark and stops generating Gold** until reconnected.
* **Cut for v0.1 (Miners):**
  * Physical Miner units are intentionally cut for v0.1 to keep the core loop focused on map tactics, Army composition, and territory coloring.
  * *Optional v0.2+ economy sinks:* Upgradable Mines (1-click Tier 1 -> Tier 2 fortification/income boost) or autonomous Supply Convoys moving along the Region Graph.

---

## 2. Capturing Regions & Strongholds

* **Neutral Regions:** Start with an unguarded, low-HP Stronghold so opening expansion is fast and contested.
* **Capture Trigger:** March combat units into an enemy or neutral region and destroy its Stronghold. Once it falls, the region floods with your nation's color in a fast radial wave.
* **Post-Capture Stronghold HP:** A newly captured Stronghold resets to **30% HP** and regenerates to **100% HP** over **~20 seconds** while no enemy units are inside the region. This prevents a single stray soldier from instantly flipping it back while still rewarding rapid counterattacks.

---

## 3. Victory & Elimination

* **Capital Capture = Immediate Defeat:** Capturing a nation's Capital eliminates that nation immediately. Its remaining owned regions turn neutral and its remaining units disband/rout.
* **Anti-Mop-Up Capitulation:** If a nation holds **0 Mines** and drops below **~15% of the map**, it automatically capitulates so late-game cleanup never drags out.

---

## 4. Armies, Banners & `Current / Wanted` Rosters

* **Armies:** Each nation commands a list of **Armies** stored in `Vec<Army>`. v0.1 starts with **2 Armies (`Army 1`, `Army 2`)** on the 1x map, with the structure ready to unlock `Army 3` on larger maps.
* **Banner Pins:** Each Army is represented on the map by a floating **Banner** pin showing its live roster status (for example `A1: 18/26`). Moving an Army moves its Banner to a target region.
  * **Owned Region:** Defend the region's Stronghold/Mine.
  * **Enemy / Neutral Region:** March in and attack its Stronghold.
* **`Current / Wanted` Template:** Each Army tracks `current / wanted` counts for **Swordsmen**, **Spearmen**, and **Archers**.
* **Auto-Reinforce Behavior:**
  * Whenever an Army has `current < wanted` for a unit type, and the nation has sufficient **Gold** and open **Population Cap**, the **Capital** automatically spends Gold to train a small squad (prevents trickle-in deaths) and marches it to that Army's Banner.
* **Excess Units & Reserve:**
  * Lowering an Army's `wanted` count below its `current` count automatically **transfers excess units to another Army** that has an open deficit (`current < wanted`) for that same unit type.
  * If no other Army needs them, excess units return to the **Reserve** (an unassigned pool garrisoning the Capital).
* **Assign All Unassigned:**
  * Immediately pulls all Reserve units into the selected Army, raising that Army's `wanted` counts to match if needed.
* **Retreat (`R`):**
  * Moves the selected Army's Banner **one hop along the Region Graph toward the Capital** (preferring an owned region without enemies if tied; no-op if already at the Capital).
  * Switches that Army's units into the `Retreating` state so they disengage and sprint back to the new Banner position.

---

## 5. Combat Units, Counters & Micro AI

### Unit Archetypes & Counters
Counters combine **emergent positioning** (no rigid slot math) with a **~1.4x bonus damage multiplier** so matchups stay legible in dense bridge battles:

| Unit | Role & Emergent Behavior | Counter Bonus (~1.4x) |
| :--- | :--- | :--- |
| **Spearmen** | Slower speed, higher separation weight, anchors forward to form a natural shield wall. | Strong vs. **Swordsmen** |
| **Swordsmen** | Faster speed, wider aggro radius, slight targeting bias toward Archers to naturally flank. | Strong vs. **Archers** |
| **Archers** | Stops at max range (`60` to `75` world units), steps back while on cooldown if enemies close in to form a natural backline firing line. | Strong vs. **Spearmen** |

### Micro AI (4-State Native Rust `enum` FSM)
* **`Marching`:** Follow the assigned Army Banner's flow field toward the target region.
* **`Engaging`:** Steer toward a locked enemy target acquired from the faction-bucketed combat target grid.
* **`Fighting`:** Attack on cooldown (Archers step back / kite between shots if enemies close in).
* **`Retreating`:** Ignore enemies and sprint directly to the Banner (triggered by Retreat `R`).
* **Banner Leash:** Units that chase enemies too far from their Banner's region drop their target and return to `Marching`.

---

## 6. Macro AI (Nation Brains)

Rival nations run lightweight **Utility Scoring** over the Region Graph every **1.5 to 2.0 seconds** (staggered across nations):

* **Region Scoring:**
  * *Defense (owned border regions):* Weighted by enemy presence, Mine value, Capital proximity/value, and supply chokepoint importance.
  * *Offense (neighbor regions):* Weighted by neutral Mines, undefended enemy Mines, and an opportunism bonus if that enemy is fighting a third nation, minus an enemy strength penalty.
* **Army Assignment:** `Army 1` takes the highest-priority frontline region; `Army 2` flanks or raids exposed Mines and supply links.
* **Composition Countering:** Reads nearby enemy unit ratios and adjusts each Army's `wanted` counts (`Sw / Sp / Ar`) to counter them.
* **Personalities:** Differentiate nations cheaply with 3 float multipliers: `aggression`, `greed`, and `opportunism`.

---

## 7. The 60-Second Core Loop

1. **Scan (3s):** Read the war-room map. Spot an enemy overextending, fighting a third nation, or leaving a supply-link region lightly guarded.
2. **Macro Call (5s):** Adjust Army `wanted` templates to counter incoming threats and right-click regions to reposition your Banners onto chokepoints or exposed Mines.
3. **Simulation Payoff (30 to 45s):** Watch hundreds of units clash across bridges, flank backlines, and push frontlines without box-selecting.
4. **Reward (2s):** A Stronghold falls, the region floods with your color, an enemy Mine flickers dark from a supply cutoff, and your Gold income ramps up.
