# UI-04 · 点击地面移动 + 白色点状路径预览

> **状态**：草案（2026-12-06）
> **优先级**：P1
> **规模**：L
> **依赖**：UI-06（点击路由/UI 捕获）、UI-03（决策点门槛）
> **对应反馈**：④ 点击地点表示移动；最好有辅助，移动轨迹用白色点

---

## 1. 问题

当前移动只有键盘：

- `WASD` 按住，每 0.15s 走一格；四方向，对角线收敛到主轴（[`input.rs`](../../crates/app-sim/src/input.rs#L279-L310)）；
- 鼠标左键不是移动，而是“对光标格施放 2 号技能”（[`input.rs`](../../crates/app-sim/src/input.rs#L340-L345)）；
- `MoveRequest { actor, dir }` 只表达“下一格往哪走”（[`gameplay.rs`](../../crates/app-sim/src/gameplay.rs#L59-L64)）；
- 没有路径查找：`spawn_move_actions` 只校验目标格是否可走/占用，然后立即位移一格（[`move_action.rs`](../../crates/app-sim/src/move_action.rs#L47-L141)）；
- `voxel::generator` 里有一个私有 BFS（[`generator.rs`](../../crates/voxel/src/generator.rs#L598-L638)），但只用于生成地图连通区，不能拿来给玩家寻路；
- 没有“鼠标悬停显示可走路线”的表现。

用户要的是“点哪里走哪里”，并且有可读的辅助线（白色点）。这需要**寻路 + 路径预览 + 路径执行**三件事，不能只把左键改成 `MoveRequest`。

---

## 2. 目标

1. 左键点可走地面 → 角色沿最短 4 邻路径走过去。
2. 鼠标悬停时先显示白色点状路径（提交前就能判断远近/是否绕路）。
3. 点到不可走格/边界/占用格 → 不移动，红色提示 + 原因。
4. 点到敌人 → 选择目标，不移动（与 UI-06 一致）。
5. 路径执行期间：
   - 角色保持移动 action，`DecisionSlot` 不自作主张解除暂停；
   - 走到终点或路径被挡时停止，回到决策点；
   - 新的移动点击/WASD/技能瞄准可以取消旧路径（按 UI-03 规则）。
6. 与 WASD 共存：WASD 仍是调试/键盘备用，不删除。

---

## 3. 方案

### 3.1 寻路放在 `spatial`（机制层）

新增 `spatial::path`：

```rust
/// 4 邻 BFS 最短路径（与 `spawn_move_actions` 的对角线收敛语义一致）。
///
/// 返回不含 `start`、含 `goal` 的格子序列；无路/超限返回 None。
pub fn find_path_4(
    start: TilePos,
    goal: TilePos,
    max_steps: u32,
    can_enter: impl Fn(TilePos) -> bool,
) -> Option<Vec<TilePos>>;
```

要点：

- **4 邻**，不要 8 邻：`spawn_move_actions` 会把对角线收敛成主轴（[`move_action.rs`](../../crates/app-sim/src/move_action.rs#L79-L87)），8 邻路径会在执行时“拐弯”，预览与实走不一致。
- 邻居顺序固定（例如 N/E/S/W），保证同输入同路径（测试/回放友好）。
- `can_enter(start)` 不要求；`can_enter(goal)` 必须为真，否则直接 `None`。
- 限制 `max_steps`（建议 64）与 `max_visited`（建议 4096），防止大地图/意外输入卡帧。
- 纯机制，不 import `voxel`/`combat`；调用方把 `VoxelWorld::is_walkable` + 占用格组合成 `can_enter`。

单测：

- 直线、L 形、绕障碍、无路、目标被占、起点=终点（返回空 Vec 或 None，二选一并写清）、负坐标、确定性（同输入同输出）。

### 3.2 新意图：`MoveToRequest`

在 `app-sim::gameplay` 增加：

```rust
#[derive(Message, Debug, Clone, Copy)]
pub struct MoveToRequest {
    pub actor: Entity,
    pub target: TilePos,
}
```

- UI 点击地面时写它；headless 也可用（比连续发 `MoveRequest` 更直观）。
- `MoveRequest` 保留给 WASD/AI/路径执行器逐格推进。
- 收到 `MoveToRequest` 后：
  1. 用 `ArenaBounds` + `VoxelWorld::is_walkable` + 其他单位 `Footprint` 构造 `can_enter`；
  2. `find_path_4`；
  3. 失败 → `PathPreview.reason` + HUD/日志提示；成功 → 写 `MovePlan`（组件或资源）。
- 行动门槛（UI-03）：只有 `check_action_gate` 通过才接受新路径；正在同一条移动 action 内则允许续步。
- **决策槽同步**：`player_decision_slot_system` 现在只读 `MoveRequest` / `PlayerCastIntent`（[`decision.rs`](../../crates/app-sim/src/decision.rs#L57-L58)）。提交 `MoveToRequest` 的同一帧必须让它也把槽填成 busy，否则槽空 → 暂停 → `FixedUpdate` 不跑 → 路径永远不开始。二选一：
  - `decision.rs` 增加 `MessageReader<MoveToRequest>`；
  - 或 `MoveToRequest` 先落成 `PathFollow`，并由系统写一条首格 `MoveRequest`（同时填槽）。推荐前者，语义更直接。

### 3.3 路径执行

建议给玩家挂一个组件（AI 以后也能复用）：

```rust
#[derive(Component, Debug, Clone)]
pub struct PathFollow {
    pub path: Vec<TilePos>, // 不含起点
    pub next: usize,
    /// 下次允许走下一格的逻辑时刻（用 `Time<Fixed>` 绝对时刻，避免累加误差）。
    pub next_step_at: Duration,
}
```

- `advance_path_follow` 放在 `FixedUpdate` 的 `AppSet::Move` 里、`spawn_move_actions` 之前：
  - 到点或路径空 → 移除组件；
  - 当前 action 不存在且行动槽未满 → 停/等（应回到决策点，不应在时间流动中偷偷走）；
  - 到了 `next_step_at` → 对下一格写 `MoveRequest`（方向 = 下一格 - 当前格，主轴）；
  - 写成功后 `next += 1`，`next_step_at = now + MOVE_STEP_INTERVAL`（建议 0.15s，小于 `MOVE_ACTION_SECS = 0.25`，保证移动 action 不被提前回收）。
- 复用现有 `spawn_move_actions`：它负责边界/体素/占用/冻结/action 复用（[`move_action.rs`](../../crates/app-sim/src/move_action.rs#L71-L140)），不要另写一份位移校验。
- 被挡：
  - `spawn_move_actions` 静默拒绝时，`advance_path_follow` 需要感知“这一格没动”；比较 `Footprint.origin` 是否等于预期格；
  - 若没动 → 重算一次路径（最多 1 次）；仍无路 → 移除 `PathFollow`，写 `PATH BLOCKED`；
  - 不要无限重试。
- 取消：
  - 新的 `MoveToRequest` → 覆盖旧路径；
  - WASD `MoveRequest` → 清 `PathFollow`，走手动移动；
  - 进入 Aiming / 反应窗口 / 模态 / 死亡 / 换幕 → 清 `PathFollow`；
  - 手动 `Esc` 暂停 → 暂停时 `Time<Fixed>` 不走，路径自然冻结；恢复继续，不取消。

> 为什么不用“每格一个独立 action 实体”：现有 `spawn_move_actions` 会在同一条移动 action 上刷新 deadline（[`move_action.rs`](../../crates/app-sim/src/move_action.rs#L108-L132)），连续移动复用同一实体，正好适合路径执行；不要为每格新建实体，否则 `DecisionSlot` 会在两步之间闪回暂停。

### 3.4 路径预览（白色点）

新增 `app-core` 共享资源（`app-render` 只读）：

```rust
#[derive(Resource, Debug, Default, Clone)]
pub struct PathPreview {
    pub tiles: Vec<TilePos>,
    pub target: Option<TilePos>,
    pub reason: Option<PathBlock>,
}

pub enum PathBlock {
    NoPath,
    OutOfBounds,
    Blocked,
    TooFar,
    NotWalkable,
}
```

- `app-sim` 在 `Update` 的 `AppSet::Input` 之后计算：
  - 仅 `PointerMode::Idle`、`over_ui == false`、有 `PointerState.tile` 时计算；
  - 光标格/玩家格/占用集合变化时才重算（缓存 `last_tile`/`last_origin`/`blocked_hash`）；
  - 路径长度上限 64；超过 → `TooFar`，不画长路径。
- `app-render` 新增 `move_preview` 模块：
  - 每个路径格画一个白色小菱形（用 [`VisualAssets::diamond`](../../crates/app-visuals/src/lib.rs#L460-L461) 和 `Sprite`，不是屏幕圆）；
  - 尺寸约 `TILE * 0.18`，颜色 `srgba(1,1,1, 0.85)`，越靠近终点 alpha 略低（0.35–0.9）；
  - 终点加一个稍大的白色脉冲环/菱形；
  - 非法时：终点画红色 X（Kenney `iconCross` 或程序化），路径不画或画成红色虚线；
  - z：地面之上、单位之下（例如 `-0.7`，参考危险格 `DANGER_Z = -1.0`，[`danger.rs`](../../crates/app-render/src/danger.rs#L28-L32)）；
  - 路径执行中保留剩余格的点，走过一格就移除一个（或按 `PathFollow.next` 只画剩余）。
- 白色点不要用 `Gizmos::circle_2d` 直接画：等距投影下是屏幕圆，不像地面格；用菱形 sprite 或 `ellipse_2d`（现有工具）都可以，但推荐菱形，和危险格同一套。

### 3.5 点击与悬停的优先级

| 指针下 | 左键行为 |
|---|---|
| UI | UI 处理；世界不接收（UI-06） |
| 敌人 | 选择目标；不移动 |
| 可走地面 | 计算路径；合法则提交 `MoveToRequest` |
| 不可走/边界 | 不提交；红色提示 |
| 当前格 | 无操作 |
| 瞄准态 | 由 UI-03 处理：确认/取消；不移动 |

- 悬停预览与点击提交分离：悬停就画白色点，点击才走；这样玩家可以先看路径长度再决定。
- 点到敌人时也可在敌人脚下画“目标环”，不要画路径。
- 点到不可走格时，鼠标旁显示 `NO PATH` / `BLOCKED` / `TOO FAR`。

### 3.6 行动槽与路径

- 新路径只在决策点接受（UI-03 的 `check_action_gate`）；
- 路径执行的第一格会生成/刷新移动 action，之后每 0.15s 续步；
- 路径结束时 action 到期 → `DecisionSlot` 清空 → 暂停，回到 `YOUR TURN`；
- 如果路径中间被新敌人挡住：停止并回到决策点，不要把剩余路径“挤”过去；
- 路径不消耗多格行动力：一次连续移动动作只消耗一次行动槽（与现有“按住 WASD 复用 action”一致）；如果设计要“每格消耗”，另立 issue 改 `ActionGauge`，不要在本 issue 偷改。

### 3.7 无头兼容

- `--headless --acceptance` 目前用 `MoveRequest` 逐格移动；保留它，不要强制改 `MoveToRequest`。
- 新增 headless 测试：直接写 `MoveToRequest`，断言 `Footprint` 沿路径到达、路径结束时无残留 action。
- 路径计算在无头 App 里也能测（构造 `VoxelWorld` + `ArenaBounds` + 单位）。

---

## 4. 验收

### 4.1 自动

- [ ] `spatial::path::find_path_4` 单测：直线/绕障/无路/目标占用/超限/确定性/负坐标。
- [ ] `MoveToRequest` 端到端：玩家从 (0,0) 到 (3,2)，逐格移动后 `Footprint.origin == (3,2)`，路径清空。
- [ ] 目标被占：不移动，`PathPreview.reason == Blocked`。
- [ ] 路径被中途挡住：最多重算一次，然后停止；不会穿墙/穿单位。
- [ ] 路径执行期间 `DecisionSlot` 保持 busy；结束时回到 empty（窗口版）。
- [ ] 无头 `MoveRequest` 旧脚本仍通过；`--headless --stg` 移动/施法往返仍成立。
- [ ] 预览纯函数：`path_preview` 对同输入同输出；超过 64 格返回 `TooFar`。

### 4.2 人工

- [ ] 悬停 3 格外：白色点连成路径；点下去角色逐格走到终点。
- [ ] 悬停墙后：显示红色 X/`NO PATH`；点击不动。
- [ ] 悬停敌人：目标环，不出路径；点击选中敌人。
- [ ] 走到一半点别处：路径切换（或按 UI-03 规则取消），不抽搐。
- [ ] 走到一半按 WASD：取消路径，手动移动；不出现“双重移动”。
- [ ] 路径经过火焰/危险地表：能走（是否警告另议），但不得穿水/墙。
- [ ] 1280×720 下白点清晰、不被树/单位完全遮挡；等距视角不歪。

---

## 5. 风险 / 不做

| 风险 | 缓解 |
|---|---|
| 每帧全图 BFS 卡顿 | 只在光标格变化时算；visited/路径上限；缓存 |
| 路径与 WASD 双输入打架 | 新路径清旧路径；WASD 清路径；统一走 `spawn_move_actions` |
| 8 邻路径导致实际走位拐弯 | 只用 4 邻；与对角线收敛语义一致 |
| 移动 action 在两步间过期 → 决策槽闪暂停 | 步间隔 0.15s < action 0.25s；必要时给路径 action 单独 deadline |
| 目标格被移动中的单位占用 | 提交前/每步前检查；被挡就重算/停止 |
| 点到 UI 又穿透 | 依赖 UI-06；本 issue 验收必须包含“点 HUD 不走” |

**不做**

- 不做 A* 权重/地形代价（火焰绕行、危险回避）。
- 不做点击敌人“走到旁边再攻击”的组合指令。
- 不做路径动画（角色滑行/跳跃）；位移仍按格即时结算，路径只控制节奏。
- 不删除 WASD，也不改 `MOVE_ACTION_SECS`/行动槽公式。
