# UI-06 · UI 指针命中隔离与新鼠标语义

> **状态**：草案（2026-12-06）
> **优先级**：P0（UI-01/03/04/05 的前置）
> **规模**：M
> **依赖**：无
> **对应反馈**：③ 点技能/选目标、④ 点击移动、⑤ 范围提示的共同前置

---

## 1. 问题

当前鼠标系统只读按键，不读“指针下面是不是 UI”：

```text
pointer_aim_system:
  光标 → world_to_tile → CursorTile
  左键 just_pressed  → PlayerCastIntent { slot: 1, at: 光标格 }
  右键 just_pressed  → PlayerCastIntent { slot: 0, at: 光标格 }
```

证据：[`input.rs`](../../crates/app-sim/src/input.rs#L318-L346)。

直接后果：

- 点底部技能格、暂停遮罩、奖励/商店面板时，**同一次左键也会被翻译成“对光标后面的地面施放 2 号技能”**；
- 右键永远是对 1 号技能施法，没有“取消/清除目标”的语义；
- `CursorTile` 在指针位于 HUD 上时仍然是某个世界格，渲染层以后要做范围/路径预览时会画到面板下面；
- HUD 目前只有 `Hovered`（[`HudSkillSlot`](../../crates/app-hud/src/skill_bar.rs#L72-L74)），没有统一的“指针被 UI 捕获”状态。

用户反馈里的“点击技能 / 点击地点 / 选目标”全都要求先有一个**可信的指针路由**，否则每加一个功能都会多一条穿透路径。

---

## 2. 目标

1. 指针在 UI 上时，**世界输入完全关闭**：不移动、不施法、不选目标。
2. 指针在世界里时，按当前模式（空闲 / 瞄准 / 反应 / 弹窗 / 手动暂停）路由到唯一动作。
3. 左键不再硬编码“放 2 号技能”，右键不再硬编码“放 1 号技能”。
4. 为后续 issue 提供共享状态：光标格、悬停单位、是否在 UI 上、当前指针模式。
5. 无头模式不依赖窗口/UI，仍能直接写意图消息。

---

## 3. 方案

### 3.1 共享状态上移到 `app-core`

`app-sim` 的 `CursorTile` 只有 `app-sim` 能读；而 `app-render`/`app-hud` 不能依赖 `app-sim`（分层约束）。建议在 `app-core` 新增：

```rust
/// 指针当前指向哪里（表现层共享；规则层只读）。
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct PointerState {
    /// 指针下的世界格；在 UI 上/窗口外为 None。
    pub tile: Option<TilePos>,
    /// 指针下的敌对单位（点击选择/瞄准高亮用）。
    pub hovered_unit: Option<Entity>,
    /// 指针是否被 UI 捕获。
    pub over_ui: bool,
    /// 当前交互模式（见下）。
    pub mode: PointerMode,
}

/// 互斥的指针模式；不要用多个 bool 叠。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PointerMode {
    #[default]
    Idle,          // 世界：可点地面移动/点敌人选择
    Aiming,        // 技能已选，等目标/确认
    Reaction,      // 反应窗口：只认 SPACE
    Modal,         // 奖励/商店/事件/结算/档案面板
    UserPause,     // 手动 Esc 暂停：不进行世界操作
}
```

- `CursorTile` 可以保留为 `app-sim` 内部别名，或直接删除、统一读 `PointerState`；迁移期保留一个只读镜像，避免一次改太多。
- `app-render` 的范围/路径预览、`app-hud` 的 tooltip 都读 `app-core::PointerState`。

### 3.2 UI 捕获：一个资源，别每个系统各自判断

1. 给所有可交互/需要挡指针的 UI 节点加 `Interaction::default()`（可点击的再加 `Button`）：
   - 技能格、奖励/商店/事件行、暂停/结算按钮、档案面板、tooltip 外框；
   - 弹窗的整块底板（防止点到面板之间的空隙穿透）。
2. 一个系统在 `Update` 的 UI 之后、`AppSet::Input` 之前更新：

```text
ui_capture = any(Interaction != None)
PointerState.over_ui = ui_capture || modal_active
PointerState.tile = if over_ui { None } else { screen_to_tile(cursor) }
```

3. `pointer_aim_system` 删掉左右键施法；改为读 `PointerState` + `PointerMode`，只写“意图消息”，不直接写 `PlayerCastIntent`。
4. 模态优先级：`Modal` > `Reaction` > `Aiming` > `UserPause` > `Idle`。任何更高的模式出现时，低模式的动作不执行。

> 如果 Bevy 0.20 的 picking 用 `Hovered` 而不是 `Interaction`，二选一；关键是**只有一个捕获来源**。不要同时用 `Hovered` 和 `Interaction` 判断，否则 tooltip 与按钮会打架。

### 3.3 新鼠标语义（空闲模式）

| 输入 | 行为 |
|---|---|
| 左键点**敌人** | 设置 `Selection.selected`（点谁选谁；不用先 Tab） |
| 左键点**可走地面** | 提交移动（见 UI-04；悬停已显示路径） |
| 左键点**不可走格/墙/水** | 不移动；显示红色拒绝（见 UI-04/UI-05） |
| 左键点空白 | 清除 `Selection`（或保持，二选一，建议清除） |
| 右键 | 清除 `Selection` / 取消当前瞄准（在 `Aiming` 下等于取消） |
| `Tab` | 循环选择敌人（从最近开始，不是只选最近） |
| `Esc` | 有瞄准 → 取消瞄准；无瞄准 → 手动暂停/恢复 |
| UI 上的左键 | 只给 UI；世界不收到任何消息 |

**拖拽阈值**：按下到抬起移动超过 6 px 或超过 0.3s 视为拖拽，不提交点击，避免“想拖窗口却走了一步”。Bevy 0.20 若没有内置 click 判定，用 `ButtonInput<MouseButton>` + 按下位置自己算。

### 3.4 瞄准/反应/弹窗模式

- `Aiming`：左键 = 确认目标（合法才提交）；右键/`Esc` = 取消；点另一个技能格 = 切换瞄准（由 UI-03 定义）。
- `Reaction`：左键/右键不产生世界动作；`SPACE` 仍走现有 `ReactChoice`。
- `Modal`：所有世界输入关闭；弹窗自己的 `1-5/SPACE/点击` 继续由 UI 处理。
- `UserPause`：所有世界输入关闭；`Esc` 恢复；`P` 可开档案（只读）。

### 3.5 光标反馈

Kenney 提供了 `cursorGauntlet_*` / `cursorSword_*` / `cursorHand_*`。建议：

- 移动模式：`cursorGauntlet_blue`；
- 攻击/瞄准模式：`cursorSword_silver`；
- UI 悬停：`cursorHand_blue`；
- 非法目标：`CursorIcon::NotAllowed` 或红色 X 世界标记。

实现优先级：

1. 若 Bevy 0.20 支持 `CursorIcon::Custom(Handle<Image>)`，直接换系统光标；
2. 不支持时，用 `CursorIcon::Pointer/Crosshair/NotAllowed` 三态兜底；
3. 世界内再画一个小标记（Kenney 光标图或白色菱形）保证等距视角下能看清指向哪一格。

### 3.6 无头兼容

- `InputPlugin` 在无 `ButtonInput` 时本来就跳过（[`keyboard_intent_system`](../../crates/app-sim/src/input.rs#L124-L141) 用 `Option<Res<...>>` 守卫）。
- `PointerState` 在 headless 里保持默认（`tile: None`）；脚本继续直接写 `MoveRequest` / `PlayerCastIntent`。
- 不要因为“没有指针”就把 `PointerMode` 设为 `Modal`，否则 headless 会误判。

---

## 4. 验收

### 4.1 自动

- [ ] 纯函数 `route_pointer(mode, over_ui, click, tile, hovered_unit) -> Option<PointerAction>` 单测：
  - `over_ui = true` 时任何模式都返回 `None`；
  - `Modal`/`Reaction`/`UserPause` 下左键不产生移动/施法；
  - `Aiming` 下左键只产生 `Confirm`，右键只产生 `Cancel`；
  - `Idle` 下点敌人 = `Select`，点地面 = `Move`。
- [ ] 无头 smoke：不装窗口/指针时，原有 `PlayerCastIntent` 脚本仍工作。
- [ ] 插件 smoke：HUD + 输入装上后 `app.update()` 两次无 panic（UI 查询冲突在首帧暴露）。

### 4.2 人工

- [ ] 点技能格、奖励行、商店行、暂停遮罩、档案面板：**不产生** `MoveRequest` / `PlayerCastIntent`（日志/测试断言）。
- [ ] 点敌人：选中目标；点地面：不施法（移动由 UI-04 接手）。
- [ ] 指针从世界移到 HUD：`CursorTile`/`PointerState.tile` 立刻变 `None`，预览消失。
- [ ] 右键在瞄准态取消、在空闲态清目标；`Esc` 在瞄准态取消、在空闲态暂停。
- [ ] 拖拽 8 px 不触发移动。
- [ ] 光标在三种模式下有可见区别；非法目标有红色/禁用反馈。

---

## 5. 风险 / 不做

| 风险 | 缓解 |
|---|---|
| `Interaction` 和 `Hovered` 两套悬停打架 | 统一用一个来源；技能 tooltip 改读同一来源 |
| 面板底板没挡指针，点空隙仍穿透 | 给弹窗整块底板加 `Interaction`；截图/测试覆盖 |
| 拖拽阈值影响点击手感 | 先 6 px / 0.3s，试玩调；只对世界点击生效 |
| 自定义光标在部分平台不支持 | 先 `CursorIcon` 三态兜底，世界标记保底 |
| 无头测试依赖 `CursorTile` | 共享状态默认 `None`，脚本直接写消息，不读指针 |

**不做**

- 不做右键菜单、拖拽施法、框选。
- 不做手柄/触屏指针。
- 不在本 issue 实现瞄准逻辑本身（UI-03）与路径计算（UI-04），只定义路由和状态。
