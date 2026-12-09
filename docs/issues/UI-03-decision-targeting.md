# UI-03 · 决策态：点技能 → 瞄准 → 确认，确认前不走时间

> **状态**：草案（2026-12-06）
> **优先级**：P0
> **规模**：L
> **依赖**：UI-06（指针路由）；UI-05（范围/合法性预览）依赖本 issue 的 `AimUi`，不要反过来
> **对应反馈**：③ 只有时间暂停时才能点技能；点完不应立刻流动，先选目标或技能本身无需目标

---

## 1. 问题

### 1.1 点技能会立刻解除暂停

窗口版的决策槽逻辑是：

```text
Update:
  任何 PlayerCastIntent / MoveRequest → DecisionSlot 填成 busy
  → collect_slot_pause 看到槽非空 → apply_pause 解除暂停
```

证据：[`player_decision_slot_system`](../../crates/app-sim/src/decision.rs#L49-L100)、[`collect_slot_pause`](../../crates/app-sim/src/flow.rs#L74-L76)。

而键盘/鼠标在按下技能键的**同一帧**就写了 `PlayerCastIntent`（[`input.rs`](../../crates/app-sim/src/input.rs#L273-L277)、[`input.rs`](../../crates/app-sim/src/input.rs#L340-L345)）。所以“点技能”和“时间继续”是同一个事件，没有中间态可选目标。

### 1.2 没有决策点也会施法

`player_cast_intent_system` 只检查冷却/连击/射程，不检查行动槽或决策槽（[`gameplay.rs`](../../crates/app-sim/src/gameplay.rs#L464-L572)）。
`cast_start_system` 只拒绝“已有 action / 冻结 / 冷却 / 反应技 / 超距”（[`cast.rs`](../../crates/combat-rules/src/combat/systems/cast.rs#L41-L110)），同样没有行动槽门槛。

因此：

- HUD 显示 `WAIT 62%` 时，按技能仍然会出手；[`skill_slot_state`](../../crates/app-hud/src/skill_bar.rs#L187-L208) 的注释“此时按了也没用”是错的；
- 敌人正在行动、时间流动时，玩家也可以插技能（只要没有自己的 action）；
- 手动 `Esc` 暂停时，技能键也照常写意图。

### 1.3 目标选择是“自动最近”，不是玩家选择

`player_cast_intent_system` 在锁定目标失效或超距时，会自动回退到射程内最近的敌人（[`gameplay.rs`](../../crates/app-sim/src/gameplay.rs#L513-L534)）。
这意味着玩家点技能后，系统可能替他选了一个他没看的目标；点地面和点敌人也共用同一条“能打就打”的路径。

### 1.4 反应技占主动格且点了没反应

`intercept` 是 `TalentKind::Reaction`，被 `cast_start_system` 明确拒绝（[`cast.rs`](../../crates/combat-rules/src/combat/systems/cast.rs#L86)），但它在每个职业的 `talent_book` 里，HUD 显示 `READY`、有键位（[`player_pyromancer.npc.scn.json`](../../data/npcs/player_pyromancer.npc.scn.json#L26-L44)）。

---

## 2. 目标

1. **技能点击只进入瞄准态**；瞄准期间 `Time<Virtual>` 保持暂停，不填 `DecisionSlot`。
2. 瞄准态明确显示“当前技能、目标、合法/非法原因、如何确认/取消”。
3. 只有确认（左键/`Space`）才写 `PlayerCastIntent`，然后才允许时间继续。
4. 不需要目标的技能（`Targeting::SelfCast`、纯自身增益）点击后直接执行，不再多一步。
5. 单位目标必须由玩家明确选择；不再自动回退最近敌人。
6. `WAIT` / 冷却 / 缺资源 / 连击不足 / 反应技 / 非决策点：**不能进入瞄准**，并给出可见原因。
7. 手动 `Esc` 暂停、反应窗口、弹窗期间不能进入瞄准。

---

## 3. 方案

### 3.1 状态分层：`app-sim` 算，`app-core` 放只读投影

`AimState` 本身需要读 `TalentParts` / `TargetingSpec` / `shape_tiles`，这些是 `app-sim` 已有的领域依赖；**不要把 `AimState` 放进 `app-core`**，否则 `app-core` 要新增 `talent`/`combat-rules` 依赖，HUD/渲染也会间接背上一堆规则类型。

分层建议：

```text
app-sim（内部）：
  AimState { target: Option<AimTarget> }
  AimTarget { slot, talent: Entity, targeting: TargetingSpec, unit, tile }

app-core（只读投影，HUD/渲染都能读）：
  AimUi {
      active: bool,
      slot: usize,
      mode: AimModeUi,          // Unit / Ground / SelfCast / Move
      valid: bool,
      reason: Option<AimBlock>,
      target_unit: Option<Entity>,
      target_tile: Option<TilePos>,
  }
  pub enum AimModeUi { Unit, Ground, SelfCast, Move }
```

- `app-sim` 每帧把内部 `AimState` 投影成 `AimUi`；HUD 读 `AimUi` 显示 `AIM: FIREBALL` / `OUT OF RANGE`，不碰 `TargetingSpec`。
- 渲染需要的覆盖格不在这里重复算：UI-05 由 `app-sim` 一并写入 `AimPreview`（`Vec<TilePos>`），`app-render` 只画。
- `AimBlock` 放 `app-core`（纯 enum + `aim_block_label`），因为它要跨 HUD/输入显示。
- 如果以后 `app-core` 愿意依赖 `talent`，可以把投影合并回 `AimState`；当前按“最小依赖”处理。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AimBlock {
    NotYourTurn,
    GaugeNotReady { percent: u8 },
    Busy,
    Frozen,
    Dead,
    UserPaused,
    Reacting,
    Cooldown { remaining_tenths: u16 },
    NoResource,
    Chain { required: u32, current: u32 },
    OutOfRange { distance: u32, range: u32 },
    NoTarget,
    InvalidTile,
    ReactionOnly,
    UnknownSkill,
}
```

> 不用一串 `bool` 参数；用一个 `ActionGate` 结构体收口（仓库规则：公开签名不用 bool 参数）。

### 3.2 决策门槛：一个纯函数说了算

在 `app-core`（或 `app-sim` 的纯逻辑模块）提供：

```rust
pub struct ActionGate<'a> {
    pub gauge: Option<&'a ActionGauge>,
    pub has_action: bool,
    pub slot: Option<&'a DecisionSlot>,
    pub frozen: bool,
    pub dead: bool,
    pub user_paused: bool,
    pub reacting: bool,
    /// 命中顿帧等其他“非决策”暂停；顿帧期间不接受新行动。
    pub hit_stop: bool,
}

/// 返回 Ok(()) 表示可以开始一次主动行动；Err 是给 UI 的原因。
pub fn check_action_gate(gate: ActionGate<'_>) -> Result<(), AimBlock>;
```

规则：

| 条件 | 结果 |
|---|---|
| `dead` | `Dead` |
| `frozen` | `Frozen` |
| `user_paused` | `UserPaused`（手动 Esc 不算决策点） |
| `reacting` | `Reacting`（反应窗口只认 SPACE） |
| `hit_stop` | `Busy`（顿帧不是决策点） |
| `has_action` | `Busy` |
| `gauge` 存在且未满 | `GaugeNotReady { percent }` |
| `slot` 存在且非空 | `NotYourTurn` |
| 否则 | `Ok(())` |

**headless 兼容**：headless 没有 `DecisionSlot`，`slot = None` 时只看 `gauge` 和 `has_action`；如果连 `ActionGauge` 也没有（最小测试 App），视为允许。这样窗口版严格“轮到你才能动”，无头仍能跑真实管线，只是要遵守行动槽。

### 3.3 消息：把“选技能”和“确认施法”分开

新增/调整：

```rust
/// 玩家选了一门技能（还没有目标，不施法）。
#[derive(Message)]
pub struct ArmSkill { pub slot: usize }

/// 取消当前瞄准。
#[derive(Message)]
pub struct CancelAim;

/// 确认当前瞄准（左键/SPACE）。
#[derive(Message)]
pub struct ConfirmAim;
```

`PlayerCastIntent` 改成显式目标，避免 UI 和脚本共用“自动最近”：

```rust
pub struct PlayerCastIntent {
    pub slot: usize,
    pub target: CastTarget,
}

pub enum CastTarget {
    /// 无头/旧脚本：沿用“锁定目标 → 最近敌人 → 光标格”的回退。
    Auto { at: Option<TilePos> },
    /// UI 明确点了一个单位。
    Unit(Entity),
    /// UI 明确点了一个地面格。
    Ground(TilePos),
    /// 自施法。
    SelfCast,
}
```

`player_cast_intent_system` 的行为：

- `CastTarget::Unit(e)`：只认 `e`；校验存活/敌对/射程；失效直接拒绝并提示，**不回退最近敌人**。
- `CastTarget::Ground(pos)`：只认这个落点；校验射程；地面技能/移动技能都走它。
- `CastTarget::SelfCast`：目标恒为 `actor`。
- `CastTarget::Auto { at }`：保留现有回退逻辑，供 headless/旧测试；新 UI 不再使用。

> 迁移成本：`headless.rs` 里有 20+ 处 `PlayerCastIntent { slot, at }`，统一改成 `CastTarget::Auto { at }`；这是机械替换，不改变脚本行为。

### 3.4 状态机

```text
                 ArmSkill(slot) 且 check_action_gate = Ok
   Idle ───────────────────────────────────────────────► Aiming
     ▲                                                      │
     │  CancelAim / Esc / 右键                              │ 鼠标悬停/点击/SPACE
     │                                                      ▼
     └──────────────────────────────────────────────  Aiming（更新 unit/tile）
                                                            │
                               ConfirmAim 且 validate = Ok  │
                                                            ▼
                                                  写 PlayerCastIntent
                                                  → DecisionSlot 填槽
                                                  → 解除暂停
```

细节：

1. **ArmSkill 校验**：
   - 技能实例不存在 / 参数未就绪 → `UnknownSkill`；
   - `TalentKind::Reaction` → `ReactionOnly`（并提示“SPACE WHEN PROMPTED”，UI-02 会把反应技移出主动栏）；
   - 冷却 / 资源 / 连击 / 门槛 → 对应 `AimBlock`；
   - 通过 → 写 `AimState`，**不写** `PlayerCastIntent`。
2. **SelfCast**：通过校验后直接写 `PlayerCastIntent { target: SelfCast }`，不进入 Aiming；这就是“技能本身不用选择目标”的路径。
3. **Unit 模式**：
   - 进入 Aiming 时若 `Selection.selected` 合法且在射程内，先把它作为当前 `unit`；
   - 鼠标悬停敌人 → 更新 `unit`；
   - 左键点在敌人上 → 若合法，直接 `ConfirmAim`；
   - 左键点地面/空处 → 不确认，显示 `NoTarget`；
   - `Tab` 循环目标，`Space` 确认当前目标（键盘-only 路径）。
4. **Ground 模式**：
   - 鼠标悬停格 → `tile`；左键点地 → 若在射程内则确认；
   - 超距 → `OutOfRange`，留在 Aiming；
   - 点不可落地形 → `InvalidTile`。
5. **Move 模式**（熔岩步等“位移型技能”）：
   - 显示路径/落点预览；左键点地确认；
   - 注意这不是 UI-04 的“点击移动”，而是技能位移。
6. **取消**：
   - 右键 / `Esc` / 再点同一个技能格 → `CancelAim`；
   - 取消后**保持暂停**，回到 `Idle`，不填槽。
7. **反应窗口**：
   - `ReactWindow` 出现时，若有 Aiming → 清空 AimState，回到 Idle，让 `SPACE` 走反应；
   - 反应窗口内 `ArmSkill` 返回 `Reacting`。
8. **模态/手动暂停**：
   - reward/shop/event/meta/result/profile 出现 → 清空 Aiming；
   - 手动 `Esc` 暂停时不能 ArmSkill；`Esc` 在 Aiming 下优先取消，不切换暂停。

### 3.5 系统顺序（Bevy）

现有顺序：

```text
Update:  (Input → Pause).chain()
Pause:   player_decision_slot_system → collect_slot_pause → apply_pause
Fixed:   (Decide → Move) before CastStart
```

建议新增 `AimPlugin`，全部挂在 `AppSet::Input`，并显式排序：

```text
keyboard_intent_system
pointer_aim_system（UI-06 后的版本）
  ↓
aim_input_system（消费 ArmSkill / ConfirmAim / CancelAim）
  ↓
aim_update_system（根据 PointerState 更新 unit/tile/合法性）
  ↓
（AppSet::Pause）player_decision_slot_system
```

关键：**确认时写的 `PlayerCastIntent` 必须在 `player_decision_slot_system` 之前入队**，这样同一帧填槽、同帧解除暂停；否则会多等一帧。
`AimState` 的清理 / `AimUi.reason` 的 1.2s 衰减可以放 `Update` 末尾，不参与规则。
**不要直接调 `Time<Virtual>::pause/unpause`**：暂停仍由 `PauseReasons.pc_slot_empty` + `flow::apply_pause` 单点决定；AimPlugin 只维护“槽是否为空”的间接结果（不填槽）。

### 3.6 HUD 表现

- 技能格进入 pressed/选中态（UI-01）；
- 技能栏上方显示 `AIM: FIREBALL`；
- 屏幕中央偏下显示：
  - `LMB CONFIRM   RMB CANCEL`
  - 非法时替换为原因：`OUT OF RANGE (9/8)` / `NO RES` / `WAIT 62%` / `REACTION ONLY`；
- `YOUR TURN` 文案改为 `YOUR TURN - PICK A SKILL`；进入瞄准后改为 `PICK A TARGET`；
- `AimUi.reason` 显示 1.2s，不刷战斗日志（避免每帧刷屏）。

### 3.7 无头与脚本

- `--headless --stg`：脚本已在每个“槽空”决策点写意图；确认新门槛后仍应通过。
- 默认 headless：没有 `DecisionSlot`，`check_action_gate` 只看 gauge/action；脚本可能因为行动槽未满被拒绝，需要：
  - 在脚本里等 `ActionGauge.ready()` 再写意图（推荐，符合“真实管线”），或
  - 给测试脚本一个显式的 `CastTarget::Auto` 旁路（不推荐，容易掩盖回归）。
- 平衡取样 `--balance` 会受影响；UI-02 裁剪技能后本来就要重跑基线，一起做。

---

## 4. 验收

### 4.1 自动测试（无头 App）

- [ ] `check_action_gate` 纯函数表驱动测试：dead/frozen/user_paused/reacting/hit_stop/has_action/gauge/slot 各一条。
- [ ] `ArmSkill` 在槽空 + 槽满 + 无 action 时：`DecisionSlot` 仍为空，`Time<Virtual>` 仍暂停，**没有** `CastRequest`。
- [ ] `CancelAim`：状态回 Idle，仍暂停，没有消息。
- [ ] `ConfirmAim`（Unit/Ground）：产生 `CastRequest`，`DecisionSlot` 填槽，下一帧解除暂停。
- [ ] 超距确认：不产生 `CastRequest`，`AimUi.reason == OutOfRange`，仍暂停。
- [ ] 两个敌人：点击 B 后确认，`CastRequest.target == B`，不会打最近的 A。
- [ ] `SelfCast`（warcry/rally）：ArmSkill 当帧直接产生 `CastRequest { target: Some(actor) }`，不进入 Aiming。
- [ ] 反应窗口打开：Aiming 被清空；`SPACE` 仍能提交 `ReactChoice`。
- [ ] 手动暂停：ArmSkill 返回 `UserPaused`，不产生消息。
- [ ] `--headless --stg --frames 600`：`paused_frames > 0 && casts_started > 0 && damage_events > 0` 仍成立。

### 4.2 人工

- [ ] 暂停时点技能：时间不动、范围出现、显示 `LMB CONFIRM`；不点确认不会出手。
- [ ] 左键点远处敌人：提示 `OUT OF RANGE`，不扣蓝、不进 CD、仍暂停。
- [ ] 左键点空处（Unit 技能）：提示 `NO TARGET`，不施法。
- [ ] 右键/`Esc` 取消：回到 `YOUR TURN`，时间仍暂停。
- [ ] 点自身增益技能：立即结算并继续（符合“无需选目标”）。
- [ ] 反应窗口出现时，瞄准自动取消，`SPACE` 提示可见。

---

## 5. 风险 / 不做

| 风险 | 缓解 |
|---|---|
| 状态机跨 Update/Fixed 两套时钟 | 所有 Aim 状态迁移只在 Update；Fixed 只消费 `PlayerCastIntent` |
| 与 `DecisionSlot` 互相等待 | 瞄准不填槽；确认才填槽；槽空 → 暂停的链路不改 |
| 旧脚本/旧测试大量改 `PlayerCastIntent` | 加 `CastTarget::Auto` 兼容；机械替换后再逐步删 Auto |
| 玩家习惯“按键即出招” | UI-08 首局引导 + 拒绝 toast；保留 1-0 选技能，但多一步确认 |
| 自动最近被移除后，手柄/键盘玩家难选目标 | `Tab` 循环 + `Space` 确认；`Selection` 初始锁定最近敌人 |

**不做**

- 不做自由瞄准/弹道预测；目标仍是格/单位。
- 不做“施法中改目标”；确认后即锁定。
- 不在本 issue 做范围/形状绘制（UI-05）与路径点（UI-04），只定义状态与合法性。
- 不把 `cast_start_system` 的权威校验搬进 UI；UI 只做预检查，最终仍由 `cast_start_system` 拒绝。
- 确认后目标在下一逻辑帧失效（死亡/位移）时，`cast_start_system` 仍可能拒绝；UI 需要接受“确认 ≠ 必然命中”，并在槽重新变空时回到 `YOUR TURN`，不要卡在 Aiming。
