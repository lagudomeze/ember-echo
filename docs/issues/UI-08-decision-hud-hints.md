# UI-08 · 决策态 HUD、上下文提示与键位收敛

> **状态**：草案（2026-12-06）
> **优先级**：P1
> **规模**：M
> **依赖**：UI-03（瞄准态）、UI-06（指针模式）、UI-02（10 格）
> **对应反馈**：③④⑤ 的可读性；以及“很多交互细节”

---

## 1. 问题

### 1.1 键位提示是手写字符串，已经和实际按键不一致

- 开局引导第一行：`1-9/0 Q E R T Y U I SKILLS`（[`spawn_onboarding`](../../crates/app-hud/src/onboarding.rs#L29-L70)）——**漏了 `O`**；
- 暂停遮罩：`1-9/0/Q/E/R/T/Y/U/I SKILLS`（[`spawn_pause_overlay`](../../crates/app-hud/src/pause.rs#L16)）——**也漏了 `O`**；
- 但技能栏实际有 `[O]` 格（[`skill_key_label`](../../crates/app-hud/src/skill_bar.rs#L117-L132)）；
- [`DELIVERY.md`](../../docs/DELIVERY.md#L24-L54) 和 [`术语对照.md`](../../docs/术语对照.md#L123-L143) 又是另一份 18 键列表。

同一件事写了 4 份，已经漂移。UI-02 改成 10 格后如果不收敛，会再次漂移。

### 1.2 引导压住战场，且没有教鼠标

`spawn_onboarding` 把两行 18px/14px 的字放在屏幕 38% 处，正好压在敌人和角色上方；截图 `docs/screenshots/combat.png` 里能看到它盖住战场中央。
引导只讲键盘，不讲“点击地面移动 / 点技能选目标 / 右键取消”——而这正是用户想要的交互。

### 1.3 技能格状态与提示不一致

- `WAIT 62%` 只是文案；按技能仍然生效（见 UI-03 §1.2）；
- `intercept` 显示 `READY`，按了没反应（见 UI-02 §1.2）；
- 没有“为什么不能放”的 toast；只有战斗日志里一条 `No target in range`；
- 反应窗口提示 `SPACE: INTERRUPT [block] 0.8s` 是有的，但和技能栏/瞄准态没有视觉关联。

### 1.4 `YOUR TURN` 位置尴尬

[`spawn_your_turn`](../../crates/app-hud/src/combat_hints.rs#L347-L365) 放在 `bottom: 122px`，而 18 格技能栏高 86px + 底部 14px，实际会贴到战场底部/技能栏上沿；截图里 `YOUR TURN` 几乎被地面和技能栏夹住。

### 1.5 tooltip 信息太薄

`[2] Fireball 14 MANA CD 5.0s RANGE 8` 只有一行；没有：
- 这是职业/通用/分支哪一组；
- 目标类型（单位/地面/自身/位移）；
- 形状/AoE；
- 当前不可用的原因（CD/资源/连击/非决策点）。

---

## 2. 目标

1. **键位只有一个来源**：HUD 文案从 `skill_key_label` / 输入表生成，不再手写 18 键字符串。
2. 引导只教 3 件事，首次运行显示一次，不压战场中央：
   - 点地面移动（白点路径）；
   - 点技能 → 选目标 → 确认；
   - 反应窗口按 `SPACE`。
3. 决策态有明确的上下文操作条：`MOVE / SKILL / TARGET / CONFIRM / CANCEL`。
4. 技能格、tooltip、toast、战斗日志对“能不能放/为什么不能”给出一致答案。
5. `YOUR TURN` / 瞄准提示不再和技能栏/战场重叠。
6. 文档里的操作表与 HUD 同步（至少不再写 18 键）。
7. **信息分级**：常驻只留“能不能按”，悬停给紧凑规格，技能书放完整说明；不再用大段文字压战场。

---

## 3. 方案

### 3.1 键位提示单一来源

在 `app-hud`（或 `app-core` 的 display 模块）提供：

```rust
/// 主动技能键位行（从 skill_key_label 生成，不要手写）。
pub fn skill_keys_line() -> String;      // "1-9 / 0"
pub fn input_hints() -> &'static [Hint]; // 结构化：Move/Skill/Target/React/Potion...
```

- `spawn_onboarding`、`spawn_pause_overlay`、`spawn_action_bar` 全部调用同一函数；
- 加单测：`skill_keys_line()` 与 `skill_key_label(0..MAX_ACTIVE_SKILLS)` 一致；不含 `Q/E/R/T/Y/U/I/O`；
- `DELIVERY.md` / `术语对照.md` 手写表同步改；文档无法自动测试，但 code review 清单里加一条“改键位必须搜文档”。

> 不要为了兼容旧习惯保留 `Q/E` 作为技能键；`R` 已经是重开、`F/G/V/P` 是道具/面板，键位空间并不宽裕。

### 3.2 上下文操作条（屏幕底部，技能栏上方）

新增 `HudActionBar`，只显示当前模式的一行（10–12px 高，不挡战场）：

| 模式 | 文案 |
|---|---|
| `Idle` + `YOUR TURN` | `LMB MOVE   [1-0] SKILL   TAB TARGET   SPACE REACT` |
| `Idle` + 时间流动 | `WAIT - NEXT TURN IN 0.4s`（或隐藏，只保留行动槽） |
| `Aiming` | `AIM: FIREBALL   LMB CONFIRM   RMB/ESC CANCEL   TAB TARGET` |
| `Aiming` 非法 | 同一行替换为原因：`OUT OF RANGE (9/8)   LMB RETRY   RMB CANCEL` |
| `Moving` | `MOVING - 3 STEPS   ESC STOP`（如果允许取消） |
| `Reaction` | `SPACE: INTERRUPT [block] 0.8s`（复用现有反应提示，不重复画） |
| `Modal` | 隐藏 |
| `UserPause` | 隐藏（暂停遮罩已有自己的提示） |

- 文案全部由 `PointerMode` + `AimState` + `PauseReasons` 推导；不手写状态判断。
- `YOUR TURN` 从 `bottom: 122px` 移到操作条上方，字号 18–20，避免和技能栏重叠；
- 技能栏 10 格后宽度足够，操作条可以居中放在技能栏正上方，不再横跨全屏。

### 3.3 开局引导：3 步、首次、可跳过

替换现有 2 行常驻文案：

```text
1) CLICK GROUND TO MOVE - WHITE DOTS SHOW THE PATH
2) CLICK A SKILL (OR 1-0), THEN PICK A TARGET
3) SPACE WHEN THE REACTION PROMPT APPEARS
```

- 位置：屏幕下方 20–25%，不要 38% 正中；或放在暂停/开局卡片里，等玩家第一次点击后再淡出。
- 时长：10s 或直到玩家完成“移动/施法/反应”各一次；不要 14s 一直压着。
- 持久化：`MetaProfile.tutorial_seen: bool`（`serde(default)`），老档默认 `false`，只显示一次；`--demo tutorial` 可强制显示。
- `Esc`/任意点击可提前关闭。
- 新手也可以在暂停遮罩里重新打开 `CONTROLS`（可选）。

### 3.4 信息分级：足够但精炼

按第 2 轮反馈，信息要“够用但不堆”。分三层：

| 层级 | 何时出现 | 内容 |
|---|---|---|
| **常驻** | 始终 | 键位、技能短名、`READY/WAIT/CD/NO RES/CHAIN`、行动槽百分比 |
| **悬停** | 指针停在技能格上 | 2 行紧凑 tooltip：`消耗 / CD / 射程 / 形状 / 目标` + `分组 / 职业分支` |
| **按需** | 点击无效 / 技能书 | 一行 `AimBlock` 原因 toast；技能书里看完整说明/池 |

tooltip 建议最多 2 行：

```text
[2] Fireball Lv1   14 MANA  CD 5.0s  RANGE 8
CORE - PYROMANCER / INFERNO - AoE r1  GROUND
```

- 第一行：键位 + 名称 + 等级 + 消耗/CD/射程；
- 第二行：分组 + 职业/分支 + 形状/目标；
- 反应技：`REACTION - SPACE WHEN PROMPTED`，不显示主动键；
- 不可用时，在第二行末尾追加原因：`WAIT 62%` / `CD 2.3s` / `NO RES` / `CHAIN x3 (NOW 1)`；
- **不要**把完整技能描述、成长曲线、所有状态塞进 tooltip；那些放技能书/后续详情页；
- tooltip 锚定到技能格上方/下方，不要用全屏底部的固定条（现在 `bottom: 116px` 会盖住 `YOUR TURN`/技能栏）。

> 原则：**常驻信息只回答“现在能不能按”；悬停回答“按了大概会发生什么”；技能书回答“所有细节”。**

### 3.5 拒绝反馈：toast，而不是日志刷屏

- 数据源：`AimState.last_reject`（UI-03）与 `PathPreview.reason`（UI-04）；
- HUD 中央偏下显示 1 行，1.2s 淡出；同一原因重复出现时只刷新计时，不叠加；
- 文案用 `aim_block_label` / `path_block_label`（ASCII）；
- 不写 `CombatLog`（避免每帧/每次点击刷屏）；只有“确认尝试”可选写一行 Info；
- 音效可选：短促低音（现有 audio 模块可加），但不要每个无效悬停都响。

### 3.6 技能格与状态

- 10 格后每格可以放大到 64×78，字号 11–12；`READY/WAIT/CD/NO RES/CHAIN` 更可读；
- 状态不只靠颜色：`READY` 加小绿点，`WAIT` 加进度条/百分比，`CD` 加扇形遮罩（如果 UI-01 做），`CHAIN` 加 `x3` 文本；
- 反应技不再占格（UI-02）；反应窗口仍用现有 `update_reaction_prompt` + 金色脉冲；
- `Aiming` 的技能格用 pressed 皮肤 + 外框脉冲；`Tab` 目标在 HUD 目标行显示 `TARGET 2/5`。

### 3.7 暂停遮罩与文档同步

暂停遮罩改成短行 + 可点击按钮（UI-01）：

```text
PAUSED
[ RESUME ]  [ CONTROLS ]
1-0 SKILLS   LMB MOVE/CONFIRM   RMB CANCEL   TAB TARGET
SPACE REACT   F POTION   G FLASK   V TRAP   P PROFILE   ESC RESUME
R NEW RUN   F5 SAVE   F9 LOAD
```

- 不再罗列 `Q/E/R/T/Y/U/I/O`；
- `RESUME` 按钮走 UI-06 的点击路由，不穿透；
- `CONTROLS` 可重新打开 3 步引导。

同步更新：

- [`DELIVERY.md`](../../docs/DELIVERY.md#L24-L54) 操作表；
- [`术语对照.md`](../../docs/术语对照.md#L106-L143) 面板/技能表；
- `docs/screenshots/` 的 `combat/pause` 基线。

---

## 4. 验收

### 4.1 自动

- [ ] `skill_keys_line()` / `input_hints()` 单测：与 `MAX_ACTIVE_SKILLS`、`skill_key_label` 一致；不含旧键。
- [ ] `aim_block_label` / `path_block_label` 单测：全部 ASCII、无空串、超距带数字。
- [ ] `action_bar_text(mode, aim, reject)` 纯函数：每个模式返回非空且不超长（≤ 80 字符）。
- [ ] `tutorial_seen` 持久化：新档 false、读档 true、`--demo tutorial` 强制显示。
- [ ] HUD 首帧 smoke：10 格 + 操作条 + tooltip 根节点，无查询冲突。
- [ ] 引导在 `Modal`/`UserPause`/结算时隐藏（沿用现有 `update_onboarding` 的 modal 判断）。

### 4.2 人工

- [ ] 首次启动：3 步提示不压住角色/敌人；完成移动/施法后自动消失；第二次启动不再出现。
- [ ] 暂停遮罩不再出现 `Q/E/...`；`1-0` 与技能栏一致；`RESUME` 可点击。
- [ ] 瞄准时操作条显示 `AIM: ... / LMB CONFIRM / RMB CANCEL`；超距时原因同帧更新。
- [ ] tooltip 三行信息完整；不遮挡技能栏/`YOUR TURN`；移到另一格立即更新。
- [ ] 无效点击只出现一条 toast，1.2s 消失；不刷战斗日志。
- [ ] 色觉三档：技能状态有文字/形状区别，不只靠红绿。
- [ ] 1280×720 全 HUD 无重叠：左上状态、右上日志、右侧 CHAIN/GEAR、底部 10 格 + 操作条、中央提示。

---

## 5. 风险 / 不做

| 风险 | 缓解 |
|---|---|
| 提示太多又变成“文字墙” | 操作条只显示当前模式；引导只 3 步；toast 同时只 1 条 |
| 操作条与 `YOUR TURN`/tooltip 抢位置 | 从下到上垂直堆叠：技能栏 → 操作条 → `YOUR TURN`；tooltip 锚定技能格，不用固定底部 |
| 键位表再次漂移 | 单一生成函数 + code review 清单；文档手写表只保留一张 |
| 首次引导被老档跳过 | `tutorial_seen` 默认 false；`--demo tutorial` 可重看 |
| 反应提示与操作条重复 | 反应模式只保留一个来源（现有 `update_reaction_prompt`），操作条隐藏 |

**不做**

- 不做完整设置菜单/键位重绑定。
- 不做中文 UI 字体与本地化。
- 不做战斗日志滚动/过滤（另立 issue）。
- 敌方施法列表/威胁范围/`INCOMING` 由 UI-09 负责；本 issue 只定义“信息分级”的通用原则。
- 不把 `YOUR TURN` 做成可点击按钮；它只是状态提示。
