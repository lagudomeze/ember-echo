# UI-05 · 技能范围 / 形状 / AoE 预览与超距拒绝反馈

> **状态**：草案（2026-12-06）
> **优先级**：P0
> **规模**：L
> **依赖**：UI-03（瞄准态提供 shape/range/目标）、UI-06（指针格）
> **对应反馈**：⑤ 选目标时应有技能范围展示；超出范围提示不能施法之类

---

## 1. 问题

### 1.1 现在的“范围圈”不是当前技能的范围

[`draw_target_ring`](../../crates/app-render/src/targeting.rs#L80-L132) 只在**已锁定目标**时绘制，而且用的是玩家所有天赋里的**最大射程**：

```rust
let range = player_max_range(player, &lists, &parts); // 所有技能的最大值
let distance = chebyshev(player_footprint.origin, target_footprint.origin);
in_range = within_range(distance, range);
draw_range_ring(...); // TILE * (range + 0.5) 的椭圆
```

问题：

- 技能 A 射程 1、技能 B 射程 10，玩家永远看到 10 的范围圈；
- 没锁目标时什么都不画；选技能后也没有“这个技能能打多远”的反馈；
- 射程判定是 **Chebyshev**（方形可达域），却画成**椭圆**，视觉与规则不一致；
- 没有形状（点/圆/线/锥）与 AoE 覆盖格；火球半径 1、焚城半径 3 看起来一样。

### 1.2 超距/无目标只写一条日志

[`player_cast_intent_system`](../../crates/app-sim/src/gameplay.rs#L511-L539) 在超距/无目标时：

- `at` 被过滤成 `None`；
- 没有锁定目标就回退最近敌人；
- 仍不行才写 `No target in range`。

玩家看不到“差几格”“为什么不能放”，只看到技能没反应。

### 1.3 范围权威判定是 Chebyshev，`metric` 字段没被消费

- 天赋数据有 `metric: chebyshev`（[`TargetingSpec`](../../crates/talent/src/lib.rs#L247-L263)）；
- [`cast_start_system`](../../crates/combat-rules/src/combat/systems/cast.rs#L103) 和 [`player_cast_intent_system`](../../crates/app-sim/src/gameplay.rs#L501-L536) 都硬编码 `chebyshev`；
- 当前所有玩家技能数据都是 `chebyshev`，所以还没炸；但 UI 若按 `metric` 画，未来加 Euclidean 技能会出现“UI 说能打、结算说超距”。

### 1.4 线/锥形状固定朝 +x

[`shape_contains`](../../crates/combat-rules/src/combat/projectile.rs#L353-L378) 对 `Line` / `Cone` 只判断 `dx >= 0`，即永远朝 +x；[`shape_tiles`](../../crates/combat-rules/src/combat/projectile.rs#L406-L418) 也复用它。

熔岩步（`Targeting::Move`、`Line len 2 width 1`，[`magma_step`](../../data/talents/magma_step.talent.scn.json#L41-L52)）无论往哪走，形状预览/命中都朝右。UI 预览会把这个 bug 直接暴露出来；**不能只改 UI**。

---

## 2. 目标

1. 瞄准态显示**当前技能**的范围，不是全技能最大值。
2. 显示当前形状的覆盖格：Point / Circle / Line / Cone；地面技能显示 AoE，单位技能高亮目标。
3. 合法/非法有明确视觉与文字：
   - 合法：绿色/暖白；
   - 超距：红色边缘 + `OUT OF RANGE (距离/射程)`；
   - 无目标/非法格：红色 X + `NO TARGET` / `INVALID TILE`；
   - 其它原因（CD/资源/连击/非决策点）由 UI-03 的 `AimBlock` 提供。
4. 点击非法目标时不施法、不扣资源/冷却，留在瞄准态。
5. 视觉与权威判定用同一套几何；不在 `app-render` 另写 `shape_contains`。

---

## 3. 方案

### 3.1 先修领域的“方向形状”，再谈预览

在 `combat-rules::combat::projectile` 增加：

```rust
/// 以 `direction` 为朝向展开形状；Circle/Point 忽略方向。
pub fn shape_tiles_oriented(
    targeting: TargetingSpec,
    center: TilePos,
    direction: TilePos,
) -> Vec<TilePos>;
```

实现要点：

- `shape_contains` 改为接收“已旋转到形状局部坐标”的点；或新增 `shape_contains_oriented(shape, origin, point, direction)`；
- `Line` / `Cone` 用 8 方向（`Facing` 已有 `dx/dy`）或从 `caster → target` 求主导方向；
- `shape_tiles` 保留为 `shape_tiles_oriented(targeting, center, TilePos::new(1, 0))` 的兼容包装，避免一次性改所有调用点；
- `resolve_target_hits` 与 `sync_danger_tiles`（[`danger.rs`](../../crates/app-render/src/danger.rs#L104-L131)）改用带方向的版本；
- 补单测：向上的线、向左的锥、对角线线形、圆形不受方向影响。

> 这是“预览与结算共用同一几何”的前提。先修它，UI-05 才不会复制一个固定 +x 的错误。

### 3.2 范围显示：`app-sim` 算格，`app-render` 只画

新增 `app-core` 只读投影（和 UI-03 的 `AimUi` 同一层）：

```rust
#[derive(Resource, Debug, Default, Clone)]
pub struct AimPreview {
    /// 当前技能射程的边界格（Chebyshev/Euclidean，按数据 metric）。
    pub range_tiles: Vec<TilePos>,
    /// 当前形状覆盖格（含目标格/落点）。
    pub affected: Vec<TilePos>,
    /// 单位目标或地面落点。
    pub target: Option<TilePos>,
    /// 线/锥方向（调试与线/锥预览用）。
    pub direction: TilePos,
    /// 与 AimUi.reason 同步。
    pub valid: bool,
}
```

- `app-sim`（有 `talent`/`combat-rules`）计算 `range_tiles` / `affected` / `target`；复用 `shape_tiles_oriented`，不把几何下放给渲染层。
- `app-render` 只把 `Vec<TilePos>` 画成菱形/边界，**不 import `shape_contains`**；`app-render` 里不出现 `match TargetShape`。
- 计算时机：只在 `PointerState.tile` / `AimState.slot` / 玩家位置变化时重算（缓存）。
- `app-render` 的绘制系统放在 `Update` 的 `AppSet::Input.after(...)`（或同一 `SystemSet` 里 `.after(AppSet::Input)`），避免预览比瞄准状态慢一帧。

绘制分层：

```text
range_tiles  → 很淡的菱形边（z = -0.95）
affected     → 半透明覆盖格（z = -0.90）
target       → 目标/落点高亮（z = -0.85）
invalid      → 红色 X / 红边（z = -0.80）
```

- 距离用 `TargetingSpec.metric`：
  - `Chebyshev`：方形可达域（等距投影下是菱形边）；
  - `Euclidean`：按平方距离；
  - 纯函数 `in_skill_range(metric, from, to, range) -> bool`，单测覆盖边界（刚好等于射程可打）。
- 范围边界**只画边界**，不铺满 21×21 格；否则遮挡地面。
- 用 `visuals.diamond` + `Sprite`（和危险格同一套），z 放在地面之上、单位之下：
  - 范围边界 `z = -0.95`（很淡）；
  - 形状覆盖 `z = -0.90`（半透明）；
  - 目标/落点标记 `z = -0.85`。
- 等距投影下不要用 `Gizmos::circle_2d` 画“圆”；会变成屏幕圆，不是地面格。需要圆就用格列表。

### 3.3 形状预览

| 模式 | 中心 | 预览 |
|---|---|---|
| `Targeting::Unit` + `Point` | 悬停单位格 | 单位脚下环 + 目标格高亮 |
| `Targeting::Unit` + 非 Point | 悬停单位格 | `shape_tiles_oriented` 覆盖格（如果数据允许） |
| `Targeting::Ground` + `Circle` | 悬停格 | 覆盖圆格（含半径） |
| `Targeting::Ground` + `Line` / `Cone` | 悬停格 | 从施法者朝落点方向展开的线/锥 |
| `Targeting::SelfCast` | 施法者格 | 自身环（不需要鼠标） |
| `Targeting::Move` | 施法者 → 落点 | 线/锥覆盖 + 落点 + 可达步数（与 `apply_move_mode_step` 一致） |

- 颜色：合法 `Color::srgba(0.65, 1.0, 0.45, 0.22)`；非法 `Color::srgba(1.0, 0.34, 0.24, 0.22)`；当前悬停格更亮。
- 覆盖格要与危险格区分：玩家预览用绿/白，敌人预警用橙红；色觉模式再加边框/图标。
- 半径 0 的 `Point` 不要画成一个巨大圆；只亮一格。

### 3.4 合法性判定与文字

复用 UI-03 的 `AimBlock`，在 `app-core` 加纯函数：

```rust
pub fn aim_block_label(block: AimBlock) -> String; // ASCII
```

示例：

```text
OUT OF RANGE (9/8)
NO TARGET
INVALID TILE
WAIT 62%
CD 2.3s
NO RES
CHAIN x3 (NOW 1)
NOT YOUR TURN
REACTION ONLY
```

- 超距时在光标旁/屏幕下方显示，同时把范围圈超出的部分染红；
- 点击非法目标：**不写 `PlayerCastIntent`**，不扣资源/CD，`last_reject` 显示 1.2s；
- 不要每帧写 `CombatLog`；只有“确认尝试”时写一条（可选）。

### 3.5 HUD tooltip 补全

[`skill_tooltip_text`](../../crates/app-hud/src/skill_tooltip.rs#L54-L98) 现在只有 `name / cost / CD / RANGE`。建议：

```text
[2] Fireball Lv1   14 MANA   CD 5.0s   RANGE 8   AoE r1   GROUND
```

- `SHAPE`：`POINT` / `CIRCLE r1` / `LINE 5x1` / `CONE 5@60`；
- `TARGET`：`UNIT` / `GROUND` / `SELF` / `MOVE`；
- 资源名用现有 `ResourceKind` 的 ASCII；
- 不在 tooltip 里写“能否施放”的实时判定（那是技能格状态），只写静态规格。

### 3.6 旧 `targeting.rs` 的处理

- `draw_target_ring` 保留“锁定目标环”，但：
  - 不再在空闲态画“全技能最大射程”圈；
  - 瞄准态由 `aim_preview` 画当前技能范围；
  - 锁定环颜色：有 Aiming 时读 Aiming 的合法性；无 Aiming 时用中性金色（不要假装知道射程）。
- `max_cast_range` / `player_max_range` 如果没有其他消费者，可以删除或降级为测试工具；不要保留“最大值圈”作为默认表现。

### 3.7 性能

- 只在 `PointerState.tile` / `hovered_unit` / `AimState.slot` 变化时重算覆盖格；缓存 `(slot, center, direction) -> Vec<TilePos>`。
- 范围边界最多约 `8 * range` 格（Chebyshev），射程 10 也就 ~40 格；不要每帧遍历 21×21 建实体。
- 用“池化”的预览实体：数量上限（例如 256），超出截断；换技能/移动时回收。

---

## 4. 验收

### 4.1 自动

- [ ] `in_skill_range` 单测：Chebyshev/Euclidean 的边界、0 射程、负坐标。
- [ ] `shape_tiles_oriented` 单测：向上/向左/对角线/圆形不受方向影响。
- [ ] `aim_block_label` 单测：每个 `AimBlock` 都有 ASCII 文案，不含中文/特殊字符。
- [ ] 超距确认不产生 `CastRequest`（与 UI-03 联测）。
- [ ] 瞄准火球（circle r1）时覆盖 5 格（中心 + 上下左右，按当前 `shape_contains` 的圆定义），与 `shape_tiles` 结果一致。
- [ ] 瞄准焚城（circle r3）时覆盖格数量与 `shape_tiles` 一致；不是“只画一个圈”。
- [ ] 线/锥技能朝四个方向时预览格与 `shape_tiles_oriented` 一致。

### 4.2 人工

- [ ] 选火球：范围 8、圆形 r1；选火花：范围 1/短；切换技能时范围立即变化。
- [ ] 目标在 9 格：范围边界红、提示 `OUT OF RANGE (9/8)`，点击不施法。
- [ ] 目标在 8 格：绿色可确认，点击后正常施法。
- [ ] 地面技能：悬停不同格，AoE 覆盖跟着走；点墙/水有 `INVALID TILE`。
- [ ] 熔岩步：朝上/左/右/下时线形预览跟着转，不再永远朝右。
- [ ] 色觉三档：合法/非法除了红绿还有文字/边框区别。

---

## 5. 风险 / 不做

| 风险 | 缓解 |
|---|---|
| 预览与结算几何不一致 | 只复用 `combat-rules` 的 `shape_tiles_oriented`；禁止 render 里写 `match shape` |
| 方向形状改动影响已有技能 | `shape_tiles` 保留 +x 兼容；先加测试，再逐个调用点迁移 |
| 范围圈铺满屏幕 | 只画边界；覆盖格限制上限；alpha 低 |
| 等距投影下“圆”看起来像椭圆 | 用格列表而不是屏幕圆；接受等距投影的视觉变形 |
| `metric` 权威未统一 | 本 issue 先按数据画；加内容测试前不新增 Euclidean 技能；后续把 `cast_start_system` 的 `chebyshev` 改成读 `metric` |

**不做**

- 不做 LOS/遮挡提示：当前 `cast_start_system` 不检查 LOS，UI 不能先撒谎；等规则层加了再加。
- 不做弹道预测/命中概率预览（命中率是战斗公式，另立 issue）。
- 不做“范围外自动寻路到射程内”；点击超距就是拒绝，不替玩家走位。
- 不做敌人 AI 的独立预览；敌方施法名/威胁范围/`INCOMING` 由 UI-09 负责，但共用本 issue 的方向形状修复。
