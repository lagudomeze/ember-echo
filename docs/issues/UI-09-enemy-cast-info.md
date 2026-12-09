# UI-09 · 敌方施法信息与威胁范围提示

> **状态**：草案（2026-12-06，第 2 轮补充）
> **优先级**：P1
> **规模**：M/L
> **依赖**：UI-05（形状/射程几何）、UI-06（悬停单位）、UI-08（信息分级）
> **对应反馈**：怪物施法技能需要合适的信息提示，类似攻击范围

---

## 1. 现状

敌人施法时，玩家现在能看到的只有：

- 头顶一个倒计时数字（只有秒数，没有技能名）：[`windup.rs`](../../crates/app-render/src/windup.rs#L60-L135)；
- 地面上的半透明危险格（能看出“打哪几格”）：[`danger.rs`](../../crates/app-render/src/danger.rs#L69-L169)；
- 屏幕顶部一句 `N ENEMIES CASTING`（只有数量，没有名字/技能/剩余时间）：[`update_enemy_casting`](../../crates/app-hud/src/combat_hints.rs#L210-L250)；
- 选中敌人时目标行只有 `TARGET  WOLF  IN RANGE`（或 `OUT OF RANGE` + 护甲板）：[`target_line_text`](../../crates/app-hud/src/targeting.rs#L21-L45)。

缺的是：

1. 敌人“能打多远”的 **威胁范围**（近战 1 / 弓手 6 / 施法者 8 等）；
2. 正在施放的是 **什么技能**、还剩多久、打的是 **谁/哪格**；
3. 多个敌人同时施法时，哪一个是 **最紧急/冲我来**；
4. 危险格虽然精确，但和“技能名/范围”没有连起来，玩家要靠猜。

用户要的是“类似攻击范围之类的信息提示”，但也要精炼——不能把敌人所有技能/数值都糊在屏幕上。

---

## 2. 目标

1. 悬停/选中敌人时，能看到该敌人的**威胁范围**（它所有可主动施放技能的最大射程）。
2. 敌人进入前摇时，头顶显示 `剩余时间 + 技能名`，地面保留精确危险格。
3. HUD 顶部从“N 个在施法”升级为最多 2–3 行的**紧凑施法列表**：
   - 敌人名 / 技能名 / 剩余秒数 / 目标（`YOU` / `ALLY` / `TILE`）；
   - 最紧急/冲玩家的排前面；超过 3 条显示 `+N`。
4. 玩家站在危险格里时，给一条**明确的** `INCOMING` 提示（不只是格子变红）。
5. 信息仍然精炼：默认只给“谁、什么、多久、打谁”；详细数值放悬停/目标行，不新增常驻大面板。
6. 与玩家侧 UI-05 共用同一套形状/范围几何，不另写一套“敌人范围”。

---

## 3. 方案

### 3.1 敌人威胁范围（hover / selected）

- UI-06 提供 `PointerState.hovered_unit`；`Selection.selected` 已有。
- 在 `app-render` 把现有 `player_max_range`（[`targeting.rs`](../../crates/app-render/src/targeting.rs#L61-L77)）泛化为：

```rust
/// 某单位所有可主动施放技能的最大射程；反应技/无 targeting 的实例跳过。
fn entity_max_range(entity: Entity, lists: &Query<&TalentList>, parts: &Query<TalentParts>) -> u32;
```

- 当鼠标悬停敌人或 `Selection.selected` 是敌人时：
  - 在敌人脚下画一圈**威胁范围**（橙色/低透明度，避免和玩家绿色瞄准圈混淆）；
  - 圈只画边界，不铺满；
  - 近战 1 格也画，让玩家知道“贴脸就会被打”；
  - 如果敌人正在施法，改为画**当前技能**的精确范围/形状（由 UI-05 的 `shape_tiles_oriented` 提供），避免“威胁圈”和“危险格”两套信息打架。
- 目标行追加：

```text
TARGET  WOLF Lv1  HP 24/30  THREAT 1
TARGET  EMBER ACOLYTE Lv3  HP 40/40  THREAT 8  CASTING: SCORCH 1.2s -> YOU
```

- 不在未悬停/未选中时给所有敌人常驻范围圈；会糊屏。

### 3.2 头顶：技能名 + 倒计时

把 [`windup.rs`](../../crates/app-render/src/windup.rs#L60-L135) 的纯数字改成：

```text
0.8  FIREBALL
```

- 第一行/同一行：`剩余秒数 + 技能短名`；快到期变红（沿用 `countdown_color`）；
- 文字过大时只保留技能名，数字由 HUD 列表承担；两者至少有一个带名字；
- 技能名从 `CastState.talent` → `TalentParts` → `display_talent`（`app-core::display`）取 ASCII；
- 多敌人重叠时，名字可能互相压住；用 `COUNTDOWN_LIFT` 错开/只给“最紧急 3 个”显示名字，其余只显示数字；
- 地面危险格保持现有 `danger.rs` 的精确形状；可以在危险格边缘加 1px 亮边，强调“这是当前技能范围”。

### 3.3 HUD 顶部：紧凑施法列表

把 `N ENEMIES CASTING` 升级为最多 3 行（没有施法时隐藏）：

```text
INCOMING
EMBER ACOLYTE  SCORCH   1.2s  -> YOU
GOBLIN ARCHER  SHOT     0.6s  -> YOU
SHIELD GUARD   BASH     0.9s  -> ALLY
```

规则：

- 按“是否以玩家为目标 + 剩余时间”排序：冲玩家的优先，其次最快出手；
- 最多 3 行，超出显示 `+N MORE`；
- 目标：
  - `CastState.target == player` → `YOU`；
  - 目标是其他单位 → `ALLY`（或对玩家显示 `OTHER`，避免暴露友军细节）；
  - `target_pos` 且无目标 → `TILE`（可附格子坐标，如 `TILE 3,5`，但不要每帧变）；
- 颜色：
  - 冲玩家且 <0.35s：红色闪烁；
  - 其它：橙色；
  - 色觉模式加 `!`/`>>` 前缀，不只靠颜色；
- 点击/悬停某一行可选：高亮对应敌人（v1 可不做，先只读）。

> 信息量控制：默认 3 行、每行 4 个字段。不要把所有敌人所有技能列出来。

### 3.4 玩家被瞄准时的 `INCOMING`

- 任一敌方 `CastState.target == player`，或 `target_pos` 覆盖玩家格：
  - 屏幕中央偏下（不挡技能栏）显示一行 `INCOMING: SCORCH 1.2s - MOVE OR INTERRUPT`；
  - 如果玩家在危险格内，危险格已经变红；再加这条文字，避免“没注意到格子”；
  - 玩家离开危险格后自动消失；
- 只有“会被打中”才显示；敌人打别人/空地不弹，避免每波都刷屏；
- 与反应窗口冲突时，反应提示优先（`SPACE: INTERRUPT` 在上，`INCOMING` 在下或隐藏）。

### 3.5 数据与实现分工

| 数据 | 来源 | 谁读 |
|---|---|---|
| 正在施法的敌人 | `ActionOf + CastState` | HUD / render |
| 技能名 | `TalentParts::name/id` | HUD / render |
| 剩余时间 | `started_at + windup - now` | HUD / render（已有纯函数） |
| 目标 | `CastState.target` / `target_pos` | HUD |
| 危险格 | `shape_tiles_oriented` | render（已有） |
| 威胁范围 | `TalentList` + `TalentParts` 最大 range | render / HUD |
| 悬停敌人 | `PointerState.hovered_unit` | render / HUD（UI-06） |

- 纯逻辑函数放 `app-hud`/`app-render` 可测模块：
  - `enemy_cast_label(name, skill, remaining, target) -> String`；
  - `sort_casts_for_hud(casts) -> Vec<...>`（目标玩家优先、剩余时间升序、上限 3）；
  - `entity_max_range`（泛化现有 `player_max_range`）。
- 不要把敌人技能列表/完整数据暴露给玩家；只暴露“当前施法”和“最大威胁范围”。

### 3.6 信息分级（配合 UI-08）

| 层级 | 内容 |
|---|---|
| 常驻 | 头顶 `0.8 FIREBALL`；顶部 `INCOMING` 最多 3 行；玩家危险格 |
| 悬停/选中 | 敌人目标行：`HP / THREAT n / CASTING: skill time -> target` |
| 按需 | 不需要额外面板；详细伤害类型/效果不展开（避免变成数据库） |

> 原则和 UI-08 一致：**默认回答“谁要打我、什么时候、打哪”；细节按需。**

---

## 4. 验收

### 4.1 自动

- [ ] `entity_max_range` 单测：近战 1 / 远程 6 / 施法 8；反应技/无 targeting 跳过；没有天赋返回 0。
- [ ] `enemy_cast_label` 单测：`0.8` + `FIREBALL`；<0.1 显示 `<0.1`；超长名截断。
- [ ] `sort_casts_for_hud` 单测：
  - 冲玩家的排在打别人的前面；
  - 剩余时间短的在前；
  - 超过 3 条截断并返回 `+N`；
  - 没有施法返回空。
- [ ] 目标行包含 `THREAT n` 与 `CASTING`（有施法时）。
- [ ] 敌人施法时头顶文字实体包含技能名；敌人消失/前摇结束自动回收。
- [ ] 插件 smoke：HUD + render 装上后 `app.update()` 两次无 B0001。

### 4.2 人工

- [ ] 悬停近战狼：脚下 1 格威胁圈；悬停弓手/侍僧：6/8 格威胁圈。
- [ ] 敌人开始施法：头顶显示 `1.2 SCORCH`；地面危险格与技能形状一致。
- [ ] 两个敌人同时施法：顶部最多 3 行，冲玩家的在前；多出的显示 `+N`。
- [ ] 玩家站在危险格：`INCOMING: ... MOVE OR INTERRUPT` 可见，离开后消失。
- [ ] Boss 施法：名字/技能/倒计时可读，不被血条/阶段文字遮住。
- [ ] 色觉三档：紧急/非紧急不只靠红橙，带 `!` 或图标。
- [ ] 1280×720 下顶部列表不压 `COMBAT LOG`/波次文字；不压玩家技能栏。

---

## 5. 风险 / 不做

| 风险 | 缓解 |
|---|---|
| 信息太多，变成“敌人技能数据库” | 默认只 3 行 + 当前施法；详情只给悬停目标行 |
| 多个敌人重叠，头顶文字互相压 | 只给最紧急 3 个显示名字；其余只数字；必要时错开高度 |
| 威胁圈与危险格两套信息打架 | 施法中只画当前精确形状；非施法才画最大威胁圈 |
| 暴露 AI 目标/技能池过深 | 只展示 `CastState` 已发生的施法 + 最大 range，不列全部技能 |
| 顶部列表挤掉 `COMBAT LOG` | 放波次下方/左侧，限制 3 行、宽度；截图验收 |
| 色觉/低视力不可读 | 加 `!`/`>>` 前缀、剩余时间数字、边框；不只靠颜色 |

**不做**

- 不做敌方技能完整图鉴/伤害预览。
- 不做“预测 AI 下一步要放什么”；只看已进入前摇的 `CastState`。
- 不做 LOS/遮挡提示（权威层目前不检查 LOS）。
- 不做敌人施法进度条大面板；头顶数字 + 危险格 + 顶部 3 行足够。
- 不把敌人所有技能范围常驻画在地上（会糊屏）。
