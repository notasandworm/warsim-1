# Core Rules & Gameplay Mechanics

**Genre Blend:** *Company of Heroes* (territory income & supply cutoffs) x *Territorial.io* (map-painting dopamine) x *Total War* (macro Army Banners)  
**Core Fantasy:** Command hundreds of autonomous soldiers across a war-room map with zero individual unit micromanagement. Focus on strategic positioning, force allocation, and supply cutoffs.

> Related docs: [controls.md](controls.md) (inputs, HUD interactions & `InputMapper` bindings).

---

## 1. Economy & Territory

* **Single Resource (Gold):** Matches start with **120 Gold**. Gold funds infrastructure and continuously reinforces Armies directly in the field up to your Population Cap.
* **Regions & Strongholds:** Maps support 3 size presets (`Small`, `Medium`, `Large`) driven by `MatchSettings` in `src/config.rs`, with `1` to `11` AI opponents (`MAX_FACTIONS = 12`, player included). Every region contains a **Stronghold**. Press `[F6]` to cycle map archetypes (`Classic`, `InlandSea`, `TwinContinents`), `[F7]` to cycle map size (resetting nation count to that size's ideal), and `[F8]` to cycle nation count.

| Size Preset | Grid | Regions | Ideal Nations (player included) |
| :--- | :---: | :---: | :---: |
| `Small` | `320x180` | `48` | `4` |
| `Medium` (default) | `400x225` | `96` | `7` |
| `Large` | `566x318` | `192` | `12` |

* **Capitals & Mines:** Each active nation starts with 1 **Capital** spread across eligible landmasses (balanced for `TwinContinents`). Mines scale at **`MINE_RATIO = 0.28`** of total regions (13 on Small, 27 on Medium, 54 on Large).
* **Gold Income & Upkeep:**
  * Your **Capital** provides a base trickle of **3.5 Gold/s** so a nation can always recover from early raids.
  * Supplied **Mine regions** provide up to **5.5 Gold/s** each. After a Mine region is captured, its output ramps up linearly from `0%` to `100%` over **10 seconds** (rewards holding territory, discourages drive-by flips).
  * Each live Soldier costs **0.08 Gold/s** in upkeep, deducted from gross Gold income (Gold floors at `0.0` with no bankruptcy combat penalty).
* **Population Cap:**
  * Every **supplied** owned region increases a nation's combat unit cap: `40 + 10 * supplied_regions`, soft-capped at **280 per nation**. Cut-off regions add **+0** Pop Cap; if a cutoff drops Pop Cap below live soldiers, existing soldiers remain on the field and all new reinforcements halt until casualties bring Pop Used below Pop Cap.
* **Territory Supply Line Cutoffs (*Company of Heroes* rule):**
  * Whenever any region changes ownership or a Port is built, run a BFS on the Region Graph starting from each surviving nation's Capital.
  * Supply traverses land/bridge neighbors (`Land | Bridge`) and **Port-to-Port overseas links** (any two owned, built Ports sharing the same `WaterBodyId`). Raw amphibious beachheads without a built Port remain **Cut Off** (`!supplied`) until a Port is built on both shores.
  * Any owned region without an unbroken path of owned supply links back to its Capital **dims visually**. Cut-off provinces lose their Pop Cap contribution, cut-off Mine regions stop generating Gold until reconnected, cut-off Forts pause their upkeep, cut-off Strongholds stop regenerating and take **1.5x** siege damage, and reconnected regions immediately repaint back to full color (even while another region is playing a capture flood).
* **Cut for v0.1 (Miners):**
  * Physical Miner units are intentionally cut for v0.1 to keep the core loop focused on map tactics, supply cutoffs, and territory coloring.
  * *Optional v0.2+ economy sinks:* Upgradable Mines (1-click Tier 1 -> Tier 2 fortification/income boost) or autonomous Supply Convoys moving along the Region Graph.

---

## 1b. Terrain & Overlays (Prototype)

Every map cell stores a two-layer model: a base `Terrain` and an optional `TileOverlay`. When an overlay is present, it overrides only the properties it specifies (passability, path cost, speed), leaving unspecified combat modifiers from the base terrain intact (for example, a `Road` through a `Forest` keeps the Forest's cover).

All tuning constants live in `src/balance.rs` (re-exported via `src/map/types_terrain.rs`):

| Layer | Type | Passable | Path Cost | Move Speed | Combat Modifier |
| :--- | :--- | :---: | :---: | :---: | :--- |
| Base | `Plains` | Yes | `10` | `1.00x` | None |
| Base | `Forest` | Yes | `14` | `0.75x` | `-20%` damage taken |
| Base | `Hills` | Yes | `13` | `0.80x` | `+20%` damage dealt |
| Base | `ShallowWater` | Yes | `26` | `0.55x` | `0.40x` dmg dealt, `1.60x` dmg taken |
| Base | `DeepWater` | Yes | `36` | `0.50x` | `0.40x` dmg dealt, `1.60x` dmg taken |
| Base | `River` / `Cliff` | No | `MAX` | `0.00x` | Impassable barrier |
| Overlay | `Road` | Inherit | `7` | `1.30x` | Inherit base terrain |
| Overlay | `Bridge` | Yes | `10` | `1.00x` | Inherit base terrain |

* **Free Amphibious Crossings, Decoupled Status Effects & Disembark Debuff:**
  * Armies can cross `ShallowWater` and `DeepWater` freely as transport boats (no Port required to launch an invasion). High water path costs (`26` / `36` vs. `Plains: 10`) naturally prefer land detours around small bays and cross open water when shorter overall.
  * Unit buffs/debuffs live in `src/sim/effects.rs` (`StatusKind`, `StatModifiers`, `StatusSpec`, `UnitTraits`) and are stored per-Maniple in sparse `UnitPools::statuses`. `resolve_unit_modifiers(terrain, traits, statuses)` aggregates terrain, future traits/ancestries, and active statuses with stacking clamps (`0.35x` min move speed, `0.30x` min damage dealt, `1.75x` max damage taken).
  * Crossing water applies `StatusKind::Embarked`, pausing Supply Reserve drain via tunable `EMBARKED_SUPPLY_DRAIN_MULT = 0.0` (`1.0` = full land drain rate).
  * Stepping from water onto land applies a **`2.5s` `Disembarking` status** (suppressed while still `Embarked` on water): **`0.80x` move speed**, **`0.80x` damage dealt**, and **`1.25x` damage taken** while landing.
  * Landing on land inside a **friendly region with a built Port** immediately clears `Disembarking`.
* **Ports (`200 Gold`, `14.0s`, `[P]`), Frontier Forts (`180 Gold`, `28.0s`, `[F]`) & Unified FIFO Build Queue:**
  * Every coastal region receives an orthogonal `PortSite` (independent of `RegionKind`, so Capitals and Mines can also have Ports).
  * A Port can be built on **any owned coastal region, even when unsupplied**, so players can build home and beachhead Ports in either order to establish Port-to-Port overseas Supply across a shared `WaterBodyId`. Captured or abandoned Ports are **razed** (`PORT_RAZED_ON_CAPTURE = true`), leaving the coastal `PortSite` rebuildable.
  * A **Frontier Fort** can be built on any **owned, supplied, non-Capital** region at least **2 regions away** from your Capital or another Fort (max **3** Forts per nation). It raises that province's Stronghold max HP to **300**, grants a **+1 local reinforcement tier** (`++`, or `+++` with Connected Road) inside its province, costs **1.5 Gold/s** in upkeep while supplied (paused if cut off), and is **razed if captured**.
  * `Pave Road` (`40 Gold`, `5.0s`, `[B]`), `Build Port` (`200 Gold`, `14.0s`, `[P]`), and `Build Fort` (`180 Gold`, `28.0s`, `[F]`) share a unified FIFO `BuildOrder` queue. Soldier auto-training pauses 100% while saving Gold for a queued order; once Gold covers the front order, Gold is deducted upfront, its construction timer ticks down, and Soldier auto-training runs at **0.35x** speed (`BUILD_ACTIVE_TRAIN_SPEED_MULT`) until built. Repeating the hotkey or clicking cancel refunds 100% Gold for an active build; orders that lose ownership or become unbuildable are pruned and any paid Gold for an active build is forfeited.
* **Dynamic Region Roads (`40 Gold`, `5.0s`, `[B]`):**
  * **Capitals start with a free Road** (`has_road = true`).
  * Any owned, supplied region without a Road can build one (`40 Gold`, `5.0s`), stamping a center hub and dynamically carving A* `TileOverlay::Road` links directly to **every adjacent land or bridge neighbor that already has a Road**, regardless of faction owner. Building a Road next to your Capital immediately connects the two centers (routing across existing `Bridge` tiles without overwriting them).
  * **Connected Road Supply (`road_supplied`):** Roads connected continuously back to a surviving Capital (including end-to-end across two roaded, built, supplied Ports) grant **+1 local reinforcement tier** (`++`, or `+++` with a Capital, Fort, or built Port) in addition to `+30%` movement speed. If an enemy severs a road chain while an unpaved detour still keeps supply intact, downstream provinces drop from `++`/`+++` back to base `+` while retaining their paved road speed buff.
  * Roads are permanent map infrastructure and stay paved if a province changes hands. When surplus Gold and troops are available (`>= 80g`, `>= 24` soldiers) and no Port or Fort is pending, the Macro AI also extends roads outward from its road network toward Mines, Forts, Ports, and frontlines.
* **Impassable Voronoi Shoreline Barriers:**
  * `River` and `Cliff` barrier edges along Voronoi cell faces remain the gameplay backbone for chokepoints and bridges. Coastal `River` and `Cliff` barriers extend all the way to the shoreline (no dry 1-cell land gap), so armies flanking around a coastal cliff tip must wade/boat through `ShallowWater` and incur both water crossing and `Disembarking` status penalties.
* **Deferred (Future):**
  * **Additional Fantasy Map Archetypes:** `Archipelago`, `Continental`, `LakesAndBays`, and `Fjords` inside `generate_landmask` with tuned `MapConfig` presets.
  * **Connected Elevation-Driven Draining Rivers:** Replace random Voronoi border `River` segments with downhill river chains draining into `WaterBodyId` coastlines.
  * **Expanded Naval & Economy Depth:** Fortify Stronghold (`BuildOrder::Fortify` for coastal/land forts) and Upgrade Mine (`BuildOrder::UpgradeMine` Tier 1 -> Tier 2 income boost).
  * **Fantasy Cartographic / Parchment Map Styling:** Layered over `water_depth`, `coastline_mask`, and `WaterBodyId`.

---

## 2. Capturing Regions & Strongholds

* **Neutral Regions:** Start with an unguarded **60 HP** Stronghold so opening expansion is fast and contested (owned Standard/Mine Strongholds have **150 HP**; Capitals have **450 HP**).
* **Capture Trigger:** March Soldiers within **44px** of an enemy or neutral Stronghold to besiege it (`4.5 DPS` per Soldier, capped at `36.0 DPS`). Once it falls, the region floods with your nation's color in a fast radial wave.
* **Post-Capture Stronghold HP:** A newly captured Stronghold resets to **30% HP** and regenerates to **100% HP** over **20 seconds** while **supplied** and clear of enemy units. Cut-off Strongholds do not regenerate and take **1.5x** siege damage. This prevents a single stray soldier from instantly flipping a supplied province back while still rewarding rapid counterattacks and encirclements.

---

## 3. Victory & Elimination

* **Capital Capture = Immediate Defeat & Downgrade:** Capturing a nation's Capital eliminates that nation immediately. Its remaining owned regions turn neutral (with any abandoned Frontier Forts and Ports razed), its remaining units disband/rout, and the fallen Capital (whether captured or capitulated) downgrades into a regular **Standard** Stronghold (`150 HP`, no extra Capital income or Supply root, Frontier Fort buildable, keeps its paved Road).
* **Anti-Mop-Up Capitulation (AI Only):** If an AI nation holds **0 Mines** and drops below **~15% of the map** after opening expansion, it automatically capitulates so late-game cleanup never drags out. The human player is never auto-capitulated while holding their Capital.

---

## 4. Armies, Unit Cards, Split/Merge & Intercept

* **Single-Army Start & Unit Cards:** Each nation commands a list of **Armies** stored in `Vec<Army>`. Every nation starts with **1 Army (`Army 1`)** anchored at its Capital (`STARTING_ARMIES = 1`, `MAX_ARMIES = 2`), fielding **1 Unit Card** (`Regular Infantry`, `current / cap`, scaling from `50` up to `280` soldiers as you capture territory).
* **Equal Cap Share Across Armies:** When split into **2 Armies**, your nation's Population Cap divides equally across both Armies (`140 / 140` at `280` cap; Army 1 gets any odd `+1`). Each Army strictly stops reinforcing at its own Card Cap (no overflow into the other Army's half when one Army is in hostile or cut-off territory).
* **Split & Merge Armies:**
  * **Split Army (50/50 Locally):** Available in the bottom-center Army Details panel when under `MAX_ARMIES` (`2`) and the active Army has at least **8 soldiers** (`SPLIT_MIN_SOLDIERS`) across at least **2 squads**. Spawns `Army 2` in the same region using live units already there and selects `Army 2`.
  * **Merge Armies:** Click **Merge Armies** when both Banners occupy the same region to combine immediately, or **Right-Click the other friendly Banner** from anywhere to march toward it and auto-merge once soldiers physically arrive in its region (cancellable anytime; cut-off units cannot teleport home).
  * **Wiped Armies:** If one of two fielded Armies is wiped to `0` soldiers, its Banner dissolves immediately so the surviving Army regains full Population Cap (re-indexed to `Army 1`). If your sole remaining Army drops to `0` soldiers while your Capital still stands, its empty Banner relocates back to your Capital to rebuild.
* **Banner Pins & Physical Status UX:** Each Army is represented on the map by a floating **Banner** pin showing its live unit count (for example `1` + pill `24`). Map Banner `CUT` borders, Army dock rows, and Army panel badges (`At Sea`, `Supplied (Marching)`, `Cut Off`, `Starving`, plus `Disembarking` and `Stragglers Starving` inspector pills) reflect the Army's physical live-unit state (`physical_region`, `embarked_soldiers`, `disembarking_soldiers`) rather than flagging `CUT OFF` prematurely from a distant Banner destination.
* **Selection & Highlighting (Minimal):**
  * Select a friendly Army via `1`/`2`, HUD Army dock rows, `Left-Click` on its Banner or Soldier, or `Left-Drag` box selection (prefers an overlapping friendly Banner, otherwise selects the friendly Army with the most Soldiers inside the box).
  * `Left-Click` on an enemy Banner pin or Soldier opens the read-only Enemy Army inspector. Enemy Banner pins stay visible as intel for inspection, and never hijack right-click orders.
  * When an Army is selected, every Soldier linked to that Army shows a subtle 1px cream outline around its square. A subtle dashed order line connects its centroid to its Banner (or target Banner during a Merge march).
* **Orders (Friendly Merge + Stronghold-Priority Move + Live-Unit Intercept):**
  * **Merge Friendly Army (Right-Click Friendly Banner):** Right-clicking the other friendly Banner marches your active Army to track it and auto-merges on physical arrival (or merges immediately if already in the same region).
  * **Move / Attack Stronghold (Right-Click):**
    * Right-clicking within **36px** of any Stronghold, Mine, or Capital center always targets that Stronghold (ignoring any enemy Soldiers or enemy Banner pins positioned on it).
    * Outside Stronghold snap range, right-clicking walkable ground places the selected Army's Banner there (snapping to the nearest passable cell if clicking impassable river/cliff terrain).
    * Cancels any active Intercept or Merge order, immediately resets `Engaging`/`Fighting` units back to `Marching` (clearing chase state), and starts a **2.0s disengage grace window** during which its units ignore aggro scans and obey the new flow field.
  * **Intercept Order (Right-Click Open-Field Enemy Soldiers):**
    * Right-clicking enemy Soldiers outside Stronghold snap range orders an **Intercept** anchored at that clicked enemy cluster.
    * Dynamically tracks the target enemy Army's **live unit cluster nearest to the intercepting Banner** (`140px` cluster radius, `280px` break radius), ignoring distant enemy Banners and distant Capital reinforcement streams.
    * Flow-field rebuilds are throttled (`>= 40px` shift and `0.5s` cooldown). Draws a red target reticle directly on the tracked live cluster and highlights the intercepting Army's nameplate border and `INT` HUD tag.
    * Temporarily uses `Chase` engagement rules while `Intercept` is active, and restores the Army's saved `Hold`/`Chase` stance once cancelled, replaced by a move order, or once the local enemy cluster is wiped/leaves range (falling back to holding the last fought spot).
* **In-Field Reinforcement & Lowest-Fill Routing:**
  * Auto-training reinforces whichever eligible Army (in owned supplied territory with open Card Cap) currently has the lowest fill ratio (`TRAIN_BATCH_SIZE = 4` Soldiers per tick consolidating into `MANIPLE_CAPACITY = 8` Maniples, rendered with a **5x** visual multiplier as ranked `8x5` cohort blocks of `40` visual soldiers — up to `1,400` rendered soldiers at `280` pop cap while halving simulated entity count), **topping up wounded non-fighting Maniples in that region first** before spawning a fresh Maniple. Battered nearby Maniples of the same Card and Army periodically merge (`34px` radius) to keep entity counts bounded.
* **In-Field Reinforcement Tiers (`+` / `++` / `+++`) vs. Offensive Supply:**
  * **Reinforcement (Banner in owned supplied territory only):** Hostile or neutral territory (even 1 hop adjacent) gives **zero reinforcements** until captured or the Banner steps back onto owned supplied land. When an Army is actively reinforcing, a floating green heart badge (`+`, `++`, or `+++`) appears above its Banner:
    * **`+` (`0.60x` speed):** Base owned supplied province.
    * **`++` (`0.85x` speed):** Owned supplied + **Connected Road** OR **Local Hub** (Capital, Frontier Fort, or built Port).
    * **`+++` (`1.15x` speed):** Owned supplied + **Connected Road** AND **Local Hub** (Capitals start roaded at `+++`).
    * **Contested non-Capital provinces:** If enemies are present inside a non-Capital owned province, its tier drops to `+` at `0.50x` speed (Capitals remain exempt at `+++`).
  * **Per-Maniple Offensive Supply & Two-Stage Encirclement:** Each Maniple tracks its own supply (`StatusKind::CutOff` / `StatusKind::Starving`) and **`12.0s` Supply Reserve** based on the region it physically stands in (owned supplied OR **1-hop adjacent** to owned supplied land). Reserve drain pauses at sea while `Embarked` (`EMBARKED_SUPPLY_DRAIN_MULT = 0.0`). Moving a Banner back to home territory lets the Army immediately rebuild there without cancelling the honest starvation of distant trapped stragglers (marked with a crimson outline on the map).
  * **Stage 1 (`Cut Off`, reserve > `0s`):** Maniple deals **-25% combat damage** (`0.75x`) and **-50% siege DPS** (`0.50x`).
  * **Stage 2 (`Starving`, reserve == `0s`):** Maniple suffers **-40% combat damage** (`0.60x`), **-25% move speed** (`0.75x`), **-75% siege DPS** (`0.25x`), and lethal **1.2 HP/s** attrition per live soldier down to `0 HP` (HUD tooltips format active percentages dynamically from `StatusSpec`).
  * When neither Army's Banner is on owned supplied territory (or both are at their Card Cap), reinforcements pause and Gold stays saved in the treasury.
* **Stance Toggle (`Hold` / `Chase`, `[H]`):**
  * Human Armies default to **`Hold`** so marched columns stay on course instead of peeling off mid-march; AI Armies default to **`Chase`** so rival forces actively interdict flanks.
  * **`Hold`:** While marching (> `42px` from Banner), uses tight self-defense (`26px` contact aggro, drops at `30px` with zero off-route chase). Once stationed near the Banner, defends a `56px` perimeter leashed within `64px` of the Banner.
  * **`Chase`:** Uses full `76px` aggro while marching or stationed, bounded by a `2.5s` engage timeout and `110px` engagement-origin leash so units cannot be kited indefinitely.
  * Active `Intercept` temporarily applies `Chase` rules while preserving the Army's saved `Hold`/`Chase` stance, and active `Merge` uses `Hold` so merging columns march directly to link up.

---

## 5. Combat Unit & Micro AI

### Single Universal Unit: Soldier (Simulated as Roman Maniples)
All combat uses **1 universal melee Soldier** archetype (`45 HP`, `9.0` damage per soldier, `50` move speed, `20` maniple attack range, `0.80s` cooldown, `76` max aggro radius, `6` Gold per soldier). Recruits arrive in batches of `4` (`TRAIN_BATCH_SIZE`) and consolidate into **`MANIPLE_CAPACITY = 8`** simulated **Roman Maniple** entities (`18.5px` separation diameter, `34px` merge radius, `5x` visual density as `8x5` cohort blocks) whose damage, siege power, upkeep, pop count, and visual rank size scale with live soldier HP. Tactical depth comes from positioning, force split, bridge chokepoints, Frontier Forts, and supply cutoffs rather than rock-paper-scissors unit counters.

### Micro AI (3-State Native Rust `enum` FSM in `src/sim/ai/micro.rs`)
* **`Marching`:** Follow the assigned Army Banner's flow field toward the target cell (skipping aggro scans while the Army's `2.0s` move-order disengage timer is active).
* **`Engaging`:** Steer toward a locked enemy target acquired from the faction-bucketed combat target grid, governed by the Army's effective stance (`Hold` vs. `Chase`).
* **`Fighting`:** Attack on cooldown (resolving combat damage and speed modifiers uniformly through `resolve_unit_modifiers` across terrain, traits, and active statuses, triggering a brief `0.09s` white hit flash on the target).
* **Stance-Aware Clashing & Bounded Chase:** Targets drop if the enemy dies, crosses behind impassable terrain, moves outside stance/chase bounds (`30px` for `Hold` marching, `64px` from Banner for `Hold` defending, `96px` chase distance, or `2.5s` / `110px` origin leash in `Chase`).

---

## 6. Macro AI (Nation Brains in `src/sim/ai/`)

AI behavior is consolidated in `src/sim/ai/` (`macro_ai.rs`, `orders.rs`, `micro.rs`), with match elimination/capitulation rules separated into `src/sim/rules.rs`. Rival nations run a lightweight **4-state Macro AI (`AiState`: `Expand`, `Attack`, `Defend`, `Regroup`)** paired with **Utility Scoring** over the Region Graph every **1.55 to 2.00 seconds** (staggered across nations; active state shown as `EXP` / `ATK` / `DEF` / `REG` in `[F3]` debug tags):

* **Macro `AiState` Priorities:**
  * `Defend`: Triggered when the Capital, an owned Mine/Fort, or sufficient homeland territory is threatened (`AI_DEFEND_TRIGGER_ENEMIES`). Boosts defensive weights (`1.35x`) and merges back into 1 concentrated Army if the Capital is threatened.
  * `Expand`: Active whenever adjacent neutral land regions remain on the current landmass; splits into 2 Armies once reaching `24` soldiers (`AI_MIN_SPLIT_SOLDIERS`) when two distinct targets are available.
  * `Regroup`: Entered only when battered below `20%` pop cap (min `20` soldiers) facing a stronger defended enemy border with no open neutrals. Merges back into 1 Army, rallies at the safest supplied Fort, border, or Capital, and exits back to `Attack` once rebuilt to `35%` pop cap (min `36` soldiers).
  * `Attack`: Default offensive state once neutral expansion ends and strength is healthy.
* **Region Scoring, Force Ratio & Supply-Cutoff Pressure:**
  * *Defense (owned border regions):* Weighted by enemy presence, Mine/Fort value, Capital proximity/value, and border priority (unthreatened interior Capitals are skipped).
  * *Offense (neighbor regions):* Evaluates neutral Mines, enemy targets by **force ratio** (comparing available nation force against local defenders so strong empires punch through defended borders instead of camping at home), an opportunism bonus if that enemy is fighting a third nation, and a **supply-cutoff bonus** (up to `+28.0`) when capturing an enemy chokepoint severs enemy supply lines.
* **Land-First Amphibious Operations FSM, Naval Detection & Starving Recall:**
  * Prefers `land_neighbors` on the current landmass and blocks overseas amphibious targets while land expansion remains. Once only overseas targets remain, stages at the safest coastal shore/Port until reaching at least `32` soldiers (`AI_AMPHIBIOUS_MIN_SOLDIERS`) before launching.
  * Tracks an `AmphibiousOp` commitment FSM (`Staging -> Assaulting -> SecuringPort`) per `AiBrain`: commits unified force through capture and beachhead Port construction (suppressing premature starving-recall and reinforce pullbacks while prioritizing the beachhead Port), and aborts back to `staging_region` with a **`10.0s` cooldown** (`AI_AMPHIBIOUS_ABORT_COOLDOWN_SEC`) if the homeland Capital is threatened, force drops below `12` soldiers (`AI_AMPHIBIOUS_ABORT_MIN_SOLDIERS`) or `35%` of launch strength (`AI_AMPHIBIOUS_ABORT_SURVIVOR_RATIO`) against defenders, or defenders outnumber `> 2.0x` (`AI_AMPHIBIOUS_ABORT_OUTNUMBER_RATIO`).
  * **Naval Surprise Window:** Defending Macro AI only detects enemy embarked fleets once within **`AI_NAVAL_DETECT_RADIUS` (`220px`, ~18 cells)** of the target shore or Banner.
  * Non-amphibious starving AI Armies drop target commitment hysteresis and recall to safety unless finishing a low-HP (`<= 35%`) Stronghold capture.
* **Target Stability & Siege Commitment:** Preserves existing Army-to-target matching (with distance tie-breaking) so `Army 1` and `Army 2` never swap back and forth between equal targets. Supplied, non-starving targets receive a **`+14.0`** commitment hysteresis bonus, plus **`+16.0`** when the target Stronghold is below **95% HP**.
* **Outnumbered Regrouping (Unit-Position-Aware):** Evaluates each AI Army's dominant live unit region; if a small force (`< 6` units) is heavily outnumbered (`> 2x`) away from its Capital, moves its Banner to the safest adjacent owned region (or Capital) with the standard `2.0s` disengage window.
* **Opening Muster & Per-Army Reinforce Cycle:** With only its starting Capital, AI holds until reaching `20` soldiers (`AI_OPENING_MUSTER_SOLDIERS`) before expanding. Once expanded (`>= 2` regions), a battered Army dropping below `50%` Card Cap (`AI_REINFORCE_ENTER_RATIO`) with spare Gold pulls back to its best uncontested owned hub until rebuilt to `85%` (`AI_REINFORCE_EXIT_RATIO`), staggering cycles during `Expand` so the other Army keeps pushing.
* **Frontier Forts & Ports:** AI automatically queues `BuildOrder::Port` on both shores for overseas supply, and queues `BuildOrder::Fort` when pushing far from its Capital/Forts (`>= 3` hops) with spare Gold (`>= 180g`).
* **Personalities:** Differentiate nations cheaply with 3 float multipliers: `aggression`, `greed`, and `opportunism`.

---

## 7. The 60-Second Core Loop

1. **Scan (3s):** Read the war-room map. Spot an enemy overextending, leaving a supply-link region lightly guarded, or sending a raiding Banner toward your Mines.
2. **Macro Call (5s):** Split into 2 Armies or merge back together, toggle stance, and right-click regions or enemy Banners to push or intercept.
3. **Simulation Payoff (30 to 45s):** Watch hundreds of Soldiers clash across bridges, cut off enemy Armies, and push frontlines without micromanaging individual soldiers.
4. **Reward (2s):** A Stronghold falls, the region floods with your color, an enemy Army flashes `CUT` from a supply cutoff, and your Gold income ramps up.
