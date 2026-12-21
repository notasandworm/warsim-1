# Controls & Input Bindings

**Design Philosophy:** Zero individual unit micromanagement. You never box-select soldiers or right-click targets for individual squads. All interaction happens at the **Army** and **Region** level.

> Related docs: [PLAN.md](PLAN.md) (technical architecture & v0.1 implementation plan), [core-rules.md](core-rules.md) (gameplay rules & mechanics).

---

## 1. Player Controls

| Input | Action | Behavior |
| :--- | :--- | :--- |
| **`1`, `2`** *(`3` on larger maps)* | Select Army | Selects which Army receives Banner move orders, `wanted` template edits, Retreat, and Reserve assignments. |
| **`Right-Click` on Region** | Move Selected Banner | **Owned Region:** Defend Stronghold / Mine.<br>**Enemy / Neutral Region:** March and Attack. |
| **`Q`, `W`, `E`** | Increase `Wanted` (+1 Squad) | Increments `wanted` by 1 squad for **Swordsmen (`Q`)**, **Spearmen (`W`)**, or **Archers (`E`)** on the selected Army. Capital auto-reinforces when Gold and Population Cap allow. |
| **`Shift + Q / W / E`** | Decrease `Wanted` (-1 Squad) | Decrements `wanted` by 1 squad on the selected Army. Excess units auto-transfer to another Army with an open deficit, or return to Reserve at the Capital. |
| **`A`** *(or HUD button)* | Assign All Unassigned | Immediately assigns all Reserve units at the Capital to the selected Army (raising `wanted` to match if needed). |
| **`R`** | Retreat Army | Moves the selected Army's Banner one hop toward your Capital along the Region Graph and sets its units to `Retreating`. |
| **`Left-Click` HUD** | Roster & Army UI | Select Army tabs, click `+` / `-` buttons on the `Sw / Sp / Ar` `current / wanted` strip, or click `Assign Unassigned`. |
| **Mouse Wheel / Middle-Drag / `WASD` or Arrows** | Camera Pan & Zoom *(optional at 1x, required at 2x+)* | Controls `PanZoomCamera` zoom and panning across the war-room map. |

*Note: Physical Miners are cut for v0.1, so there is no `M` hotkey.*

---

## 2. `coffeebean` InputMapper Architecture

Bind discrete keys and mouse buttons through `coffeebean::toolkit::InputMapper<GameAction>` so remapping stays centralized:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GameAction {
    SelectArmy1,
    SelectArmy2,
    // SelectArmy3, // unlocked on larger maps
    OrderBanner,
    SwordsmanDelta,
    SpearmanDelta,
    ArcherDelta,
    ShiftModifier,
    AssignUnassigned,
    RetreatArmy,
    CamLeft,
    CamRight,
    CamUp,
    CamDown,
}
```

### Default Bindings

| `GameAction` | Default `Bind` | Notes |
| :--- | :--- | :--- |
| `SelectArmy1` / `SelectArmy2` | `Bind::Key(KeyCode::Key1)` / `Bind::Key(KeyCode::Key2)` | Switches active Army index. |
| `OrderBanner` | `Bind::Mouse(MouseButton::Right)` | Converted via `PanZoomCamera::screen_to_world` to resolve target `region_id`. |
| `SwordsmanDelta` | `Bind::Key(KeyCode::Q)` | `+1` squad normally, `-1` squad while `ShiftModifier` is down. |
| `SpearmanDelta` | `Bind::Key(KeyCode::W)` | `+1` squad normally, `-1` squad while `ShiftModifier` is down. |
| `ArcherDelta` | `Bind::Key(KeyCode::E)` | `+1` squad normally, `-1` squad while `ShiftModifier` is down. |
| `ShiftModifier` | `Bind::Key(KeyCode::LeftShift)`, `Bind::Key(KeyCode::RightShift)` | Checked with `is_down()`. |
| `AssignUnassigned` | `Bind::Key(KeyCode::A)` | Also triggered by the HUD button. |
| `RetreatArmy` | `Bind::Key(KeyCode::R)` | One hop toward Capital. |
| `CamLeft / Right / Up / Down` | Arrow keys *(and `WASD` only if unbound or shifted later)* | Avoid conflicting with `A` (`AssignUnassigned`) and `W` (`SpearmanDelta`) while using default 1x layout. |

*Important conflict note:* Because `W` is `SpearmanDelta` and `A` is `AssignUnassigned`, bind camera pan to **Arrow keys** and **Middle-Mouse drag** at default settings so hotkeys never fight camera controls.

### UI Input Masking

Use `UiInput::from_vscreen(&vscreen)` for all `coffeebean::toolkit::ui` widgets (Army tabs, `+` / `-` buttons, `Assign Unassigned`). Track whether the pointer hovers any HUD panel each frame, and ignore map `OrderBanner` right-clicks when the cursor is over the HUD so clicks never bleed through onto regions behind panels.
