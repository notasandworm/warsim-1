# Controls & Input Bindings

**Design Philosophy:** Zero individual unit micromanagement. Box-selecting on the map selects a whole friendly **Army** (never individual soldiers), and right-click orders always apply to an **Army**, **Banner**, or **Region**.

> Related docs: [core-rules.md](core-rules.md) (gameplay rules & mechanics).

---

## 1. Player Controls

| Input | Action | Behavior |
| :--- | :--- | :--- |
| **`1`, `2`** *(or `Left-Click` / `Left-Drag` own Banner or Soldiers)* | Select Friendly Army | Selects which Army receives Banner move/intercept orders and Retreat, opens the Army context panel, and outlines its Soldiers with a subtle 1px cream border. Drag-box prefers a friendly Banner inside the box, otherwise selects the Army with the most Soldiers inside it. |
| **`Left-Click` Enemy Banner/Soldier or Province** | Inspect Enemy Army / Province | Clicking an enemy Banner or Soldier opens the read-only Enemy Army inspector. Clicking any land Province opens the Province inspector (HP, economy, infrastructure, and Road/Port buttons). Clicking water or empty space clears selection. |
| **`Right-Click` on Map** | Move Selected Banner / Clear Selection | When a friendly Army is selected, moves its Banner to any walkable point on the map (snapping to a Stronghold/Mine/Capital center within 36px, or the nearest passable cell if clicking impassable terrain), cancels Intercept, and briefly disengages units from combat. When inspecting a Province or enemy Army, clears selection. |
| **`Right-Click` on Enemy Banner or Soldier** | Intercept Enemy Army | Dynamically follows that enemy Banner's region across the map until canceled, retreated, or the enemy Army is wiped out. |
| **`Q`, `E`** *(or Army panel Force Split buttons)* | Shift Force Split Ratio | Steps the Army 1 / Army 2 Force Split across `100/0`, `75/25`, `50/50`, `25/75`, `0/100`. **`Q`** shifts weight toward Army 1; **`E`** shifts weight toward Army 2. |
| **`R`** | Retreat Army | Moves the selected Army's Banner up to two hops toward your Capital along the Region Graph, cancels Intercept, and sets its units to `Retreating`. |
| **`B`** *(or Province panel `Pave Road` button)* | Pave / Queue Road | Targets the selected Province first, then the hovered Province, then the selected Army's region. Paves all unbuilt road blueprints touching that owned, supplied region for `40 Gold`. Queues it (pausing Soldier auto-training until `40g`) if funds are short or another order is queued; pressing again on a queued region cancels it. |
| **`P`** *(or Province panel `Build Port` button)* | Build / Queue Port | Targets the selected Province first, then the hovered Province, then the selected Army's region. Builds a Port on that owned coastal region (even when unsupplied) for `60 Gold`, linking Port-to-Port overseas Supply across a shared water body and clearing the disembark debuff for friendly landings. Shares the FIFO build queue with Roads; pressing again cancels. |
| **`Left-Click` HUD** | Army Dock & Context Deck | Switch friendly Armies via the persistent Army dock; use the context panel for Force Split, `Cancel Int`, `Retreat Army`, `Pave Road`, or `Build Port`. |
| **Mouse Wheel / Middle-Drag / Arrow Keys** | Camera Pan & Zoom | Controls `PanZoomCamera` zoom and panning across the war-room map. |
| **`F5`** | Regenerate Map | Starts a new match with the next deterministic map seed. |
| **`F6`** | Cycle Archetype (Dev) | Cycles between `Inland Sea`, `Twin Continents`, and `Classic` map archetypes while keeping the current seed, size, and nation count. |
| **`F7`** | Cycle Map Size (Dev) | Cycles between `Small` (`320x180`, 48 regions), `Medium` (`400x225`, 96 regions), and `Large` (`566x318`, 192 regions), resetting nation count to that size's ideal. |
| **`F8`** | Cycle Nation Count (Dev) | Cycles total nations (player included) from `2` up to `min(12, region_count / 4)`. |
| **`F11`** | Toggle Fullscreen | Switches between windowed (`1600x900` resizable, high-DPI) and fullscreen mode. |
| **`Space`** | Pause / Resume (Dev) | Freezes/resumes fixed simulation ticks while keeping camera pan/zoom and `[F3]` active. |
| **`F3`** | Debug Overlay (Dev) | Toggles world-space overlay showing unbuilt road blueprints, enemy Army target arrows, and enemy Order/State labels. |
| **`Esc`** | Quit | Closes the game. |

*Note: Physical Miners and per-unit-type controls are cut, so there are no `M`, `W`, `A`, or `Shift` roster hotkeys.*

---

## 2. `coffeebean` InputMapper Architecture

Bind discrete keys and mouse buttons through `coffeebean::toolkit::InputMapper<GameAction>` so remapping stays centralized:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GameAction {
    SelectArmy1,
    SelectArmy2,
    SelectOnMap,
    OrderBanner,
    ShiftSplitA1,
    ShiftSplitA2,
    RetreatArmy,
    BuildRoad,
    BuildPort,
    CamLeft,
    CamRight,
    CamUp,
    CamDown,
    RegenerateMap,
    CycleArchetype,
    CycleMapSize,
    CycleNationCount,
    TogglePause,
    ToggleDebugOverlay,
    ToggleFullscreen,
    Quit,
}
```

### Default Bindings

| `GameAction` | Default `Bind` | Notes |
| :--- | :--- | :--- |
| `SelectArmy1` / `SelectArmy2` | `Bind::Key(KeyCode::Key1)` / `Bind::Key(KeyCode::Key2)` | Switches active Army index. |
| `SelectOnMap` | `Bind::Mouse(MouseButton::Left)` | Selects a friendly Army on click (Banner pin or Soldier) or drag-box (prefers Banner, otherwise majority Soldiers inside the box). Clicking clear ground or dragging an empty box deselects. |
| `OrderBanner` | `Bind::Mouse(MouseButton::Right)` | Hits an enemy Banner or Soldier for `Intercept`, otherwise moves the selected Army to the clicked walkable point (36px Stronghold snap, nearest passable cell fallback) with a 1.5s combat disengage window. |
| `ShiftSplitA1` | `Bind::Key(KeyCode::Q)` | Steps Force Split toward Army 1. |
| `ShiftSplitA2` | `Bind::Key(KeyCode::E)` | Steps Force Split toward Army 2. |
| `RetreatArmy` | `Bind::Key(KeyCode::R)` | Up to two hops toward Capital; cancels Intercept. |
| `BuildRoad` | `Bind::Key(KeyCode::B)` | Paves, queues (pausing auto-training), or cancels road paving on the target owned, supplied region. |
| `BuildPort` | `Bind::Key(KeyCode::P)` | Builds, queues (pausing auto-training), or cancels a coastal Port site on the target owned coastal region (even when unsupplied). |
| `CamLeft / Right / Up / Down` | Arrow keys | Keeps camera pan separate from Army hotkeys. |
| `RegenerateMap` | `Bind::Key(KeyCode::F5)` | Generates a fresh map seed. |
| `CycleArchetype` | `Bind::Key(KeyCode::F6)` | Cycles map archetype (`Inland Sea` / `Twin Continents` / `Classic`) keeping the current seed. |
| `CycleMapSize` | `Bind::Key(KeyCode::F7)` | Cycles map size (`Small` / `Medium` / `Large`) and resets nation count to the preset's ideal. |
| `CycleNationCount` | `Bind::Key(KeyCode::F8)` | Cycles total nations between `2` and `min(12, region_count / 4)`. |
| `TogglePause` | `Bind::Key(KeyCode::Space)` | Pauses/resumes simulation updates. |
| `ToggleDebugOverlay` | `Bind::Key(KeyCode::F3)` | Toggles the debug overlay (`src/ui/debug_overlay.rs`). |
| `ToggleFullscreen` | `Bind::Key(KeyCode::F11)` | Toggles fullscreen mode. |
| `Quit` | `Bind::Key(KeyCode::Escape)` | Exits the game. |

### UI Input Masking

Use `UiInput::from_screen()` and `UiScale::from_screen(1.0)` for all native screen-space `coffeebean::toolkit::ui` widgets (`top_bar`, `army_dock`, `army_panel`, `province_panel`, `modal`). Track whether the pointer hovers any HUD panel each frame, and ignore map `SelectOnMap` and `OrderBanner` clicks when the cursor is over the HUD so clicks never bleed through onto regions or Banners behind panels.
