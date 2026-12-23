# Controls & Input Bindings

**Design Philosophy:** Zero individual unit micromanagement. Box-selecting on the map selects a whole friendly **Army** (never individual soldiers), and right-click orders always apply to the active **Army**, **Banner**, or **Region**.

> Related docs: [core-rules.md](core-rules.md) (gameplay rules & mechanics).

---

## 1. Player Controls

| Input | Action | Behavior |
| :--- | :--- | :--- |
| **`1`, `2`** *(or `Left-Click` / `Left-Drag` own Banner or Soldiers)* | Switch Active Friendly Army | Selects which Army stays active in the bottom-center deck (`Army 1` or `Army 2`), receives right-click orders and stance toggles, and outlines its Soldiers with a 1px cream border. Drag-box prefers a friendly Banner inside the box, otherwise selects the Army with the most Soldiers inside it. |
| **`Left-Click` Province or Enemy Soldiers** | Open Bottom-Left Inspector | Opens the Province card (HP, economy, infrastructure, vertical Road/Port buttons) or observable Enemy Army Intel card (troop count, supply, combat breakdown; enemy Banners & movement orders stay hidden unless `[F3]` Debug Overlay is active) at bottom-left without deselecting your active Army at bottom-center. Clicking water, empty space, or `x` closes the inspector. |
| **`Right-Click` on Map / Stronghold** | Move Active Army Banner | Clicking within 36px of any Stronghold/Mine/Capital center snaps the active Army Banner to that Stronghold (even if enemy Soldiers or Banners are on it). Elsewhere on walkable ground, moves the Banner there, cancels Intercept, and triggers a 2.0s combat disengage window with an expanding order pulse. |
| **`Right-Click` Open-Field Enemy Soldiers** | Intercept Enemy Cluster | Outside Stronghold snap range, right-clicking enemy Soldiers tracks that enemy Army's nearest live unit cluster (ignoring distant enemy Banners and Capital recruits) using temporary Chase rules until cancelled or moved. |
| **`Q`, `E`** *(or Army panel Force Split buttons)* | Shift Force Split Ratio | Steps the Army 1 / Army 2 Force Split across `100/0`, `75/25`, `50/50`, `25/75`, `0/100`. **`Q`** shifts weight toward Army 1; **`E`** shifts weight toward Army 2. |
| **`H`** *(or Army panel Stance button)* | Toggle Army Stance | Toggles the active friendly Army between **`Hold`** (default; tight march self-defense and Banner perimeter leash) and **`Chase`** (wide aggro with bounded pursuit leash). |
| **`B`** *(or Province panel `Road` button)* | Pave / Queue Road | Targets the inspected Province first, then the hovered Province, then the active Army's region. Paves a road hub in that owned, supplied region for `40 Gold` and automatically connects it to all adjacent roaded provinces (Capitals start with a free Road). Queues it if funds are short or another order is queued; pressing again cancels. |
| **`P`** *(or Province panel `Port` button)* | Build / Queue Port | Targets the inspected Province first, then the hovered Province, then the active Army's region. Builds a Port on that owned coastal region (even when unsupplied) for `150 Gold`, linking Port-to-Port overseas Supply across a shared water body and clearing the disembark debuff. Shares the FIFO build queue with Roads and Forts; pressing again cancels. |
| **`F`** *(or Province panel `Fort` button)* | Build / Queue Fort | Targets the inspected Province first, then the hovered Province, then the active Army's region. Builds a Frontier Fort (`180 Gold`, `28.0s`, `1.5 Gold/s` upkeep, max `3`, min `2` hops from Capital/other Forts) on that owned, supplied non-Capital region, raising Stronghold HP to `300` and acting as a forward reinforcement spawn hub (razed if captured). Shares the FIFO build queue; pressing again cancels. |
| **`Left-Click` HUD** | Top Bar, Nations, Inspector & Army Deck | Click the Top Bar Pause button or `QUEUE` pill to pause or cancel the front build order; click `? [F1]` for Controls; click any alive row in the right-side Nations standings to center the camera on that nation's Capital (or `v`/`<` to collapse). |
| **Mouse Wheel / Middle-Drag / Arrow Keys** | Camera Pan & Zoom | Controls `PanZoomCamera` zoom and panning across the war-room map. |
| **`F1`** | Toggle Controls & Guide | Opens or closes the two-column Controls & War Room Guide overlay. |
| **`F5`** | Regenerate Map | Starts a new match with the next deterministic map seed. |
| **`F6`** | Cycle Archetype (Dev) | Cycles between `Inland Sea`, `Twin Continents`, and `Classic` map archetypes while keeping the current seed, size, and nation count. |
| **`F7`** | Cycle Map Size (Dev) | Cycles between `Small` (`320x180`, 48 regions), `Medium` (`400x225`, 96 regions), and `Large` (`566x318`, 192 regions), resetting nation count to that size's ideal. |
| **`F8`** | Cycle Nation Count (Dev) | Cycles total nations (player included) from `2` up to `min(12, region_count / 4)`. |
| **`F11`** | Toggle Fullscreen | Switches between windowed (`1600x900` resizable, high-DPI) and fullscreen mode. |
| **`Space`** | Pause / Resume | Freezes/resumes fixed simulation ticks while keeping camera pan/zoom and `[F3]` active. |
| **`F3`** | Debug Overlay (Dev) | Toggles world-space overlay showing enemy Army Banners & target arrows and enemy Order/State labels. |
| **`Esc`** | Layered Cancel / Pause Menu | Closes overlays in order: `[F1]` Controls overlay -> Pause menu -> bottom-left Inspector -> opens Pause & Match Settings menu (with `Resume`, `Controls`, map settings, `New Map`, and `Quit Game`). |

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
    ToggleStance,
    BuildRoad,
    BuildPort,
    BuildFort,
    CamLeft,
    CamRight,
    CamUp,
    CamDown,
    RegenerateMap,
    CycleArchetype,
    CycleMapSize,
    CycleNationCount,
    TogglePause,
    ToggleHelp,
    ToggleDebugOverlay,
    ToggleFullscreen,
    CancelOrMenu,
}
```

### Default Bindings

| `GameAction` | Default `Bind` | Notes |
| :--- | :--- | :--- |
| `SelectArmy1` / `SelectArmy2` | `Bind::Key(KeyCode::Key1)` / `Bind::Key(KeyCode::Key2)` | Switches active friendly Army (`Army 1` / `Army 2`). |
| `SelectOnMap` | `Bind::Mouse(MouseButton::Left)` | Clicks or drag-boxes friendly Armies, or opens the bottom-left inspector for Provinces / Enemy Armies. |
| `OrderBanner` | `Bind::Mouse(MouseButton::Right)` | Prioritizes Strongholds within 36px; otherwise intercepts open-field enemy Soldiers or moves the active Army Banner with an expanding confirmation pulse. |
| `ShiftSplitA1` | `Bind::Key(KeyCode::Q)` | Steps Force Split toward Army 1. |
| `ShiftSplitA2` | `Bind::Key(KeyCode::E)` | Steps Force Split toward Army 2. |
| `ToggleStance` | `Bind::Key(KeyCode::H)` | Toggles the active Army between `Hold` and `Chase` stance. |
| `BuildRoad` | `Bind::Key(KeyCode::B)` | Paves, queues (pausing auto-training), or cancels road paving on the target owned, supplied region. |
| `BuildPort` | `Bind::Key(KeyCode::P)` | Builds, queues (pausing auto-training), or cancels a coastal Port site on the target owned coastal region (even when unsupplied). |
| `BuildFort` | `Bind::Key(KeyCode::F)` | Builds, queues (pausing/slowing auto-training), or cancels a Frontier Fort on the target owned, supplied non-Capital region. |
| `CamLeft / Right / Up / Down` | Arrow keys | Keeps camera pan separate from Army hotkeys. |
| `RegenerateMap` | `Bind::Key(KeyCode::F5)` | Generates a fresh map seed. |
| `CycleArchetype` | `Bind::Key(KeyCode::F6)` | Cycles map archetype (`Inland Sea` / `Twin Continents` / `Classic`) keeping the current seed. |
| `CycleMapSize` | `Bind::Key(KeyCode::F7)` | Cycles map size (`Small` / `Medium` / `Large`) and resets nation count to the preset's ideal. |
| `CycleNationCount` | `Bind::Key(KeyCode::F8)` | Cycles total nations between `2` and `min(12, region_count / 4)`. |
| `TogglePause` | `Bind::Key(KeyCode::Space)` | Pauses/resumes simulation updates. |
| `ToggleHelp` | `Bind::Key(KeyCode::F1)` | Toggles the Controls & War Room Guide overlay. |
| `ToggleDebugOverlay` | `Bind::Key(KeyCode::F3)` | Toggles the debug overlay (`src/ui/debug_overlay.rs`). |
| `ToggleFullscreen` | `Bind::Key(KeyCode::F11)` | Toggles fullscreen mode. |
| `CancelOrMenu` | `Bind::Key(KeyCode::Escape)` | Peels active overlays / inspector, then toggles the Pause & Match Settings menu. |

### UI Input Masking

Use `UiInput::from_screen()` and `UiScale::from_screen(1.0)` for all native screen-space `coffeebean::toolkit::ui` widgets (`top_bar`, `nations_panel`, `province_panel`, `army_dock`, `army_panel`, `modal`). Track whether the pointer hovers any HUD panel each frame, and ignore map `SelectOnMap` and `OrderBanner` clicks when the cursor is over the HUD or a modal overlay is open so clicks never bleed through onto regions or Banners behind panels.
