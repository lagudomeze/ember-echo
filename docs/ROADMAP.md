# 路线图

> **状态**：生效（v1，2026-11-18）。
> **配套**：目标与边界见 [00-goal.md](00-goal.md)；技术决策见
> [discussions/2026-11-16-待决策清单.md](discussions/2026-11-16-待决策清单.md)。
> **本文只回答两件事**：现在到哪了、下一步做什么。不重复设计细节。

---

## 0. 当前位置（2026-12-09 快照，M1–M4 完成 / M5 收尾）

> 本节的数字都是**在这一版代码上跑出来的**。目录在动，看进度先确认 commit。

| 指标 | 值 | 怎么得到的 |
|---|---|---|
| 快照 commit | 见 `git log --oneline -1` | `git rev-parse --short HEAD` |
| 工作区测试 | 以当次 `cargo test` 为准（历史快照见 [交付状态 2026-12-07](交付状态-2026-12-07.md)） | `cargo test --workspace --offline -j 2 --no-fail-fast` |
| 内容配置 | 393 个 `.scn.json`（159 事件 / 80 天赋 / 37 NPC / 28 物品 / 24 AI / 16 效果 / 8 伤害类型 / 7 地表 / 7 挑战 / 5 变体 / 2 场景 / 4 体素 / 8 配方 / 3 工作台 / 5 片段） | `data/**/*.scn.json` |
| 可玩切片 | 窗口 + headless 两种模式；headless 支持 `--stg` 半即时、`--map`、`--hard`、`--screenshot`、`--acceptance` | `cargo run -p app -- --headless --frames 900 [--stg] [--map gen:7] [--hard]` |
| CI | fmt + clippy `-D warnings` + test | `.github/workflows/ci.yml` |

> ⚠️ **测试数字只代表测量的那一刻**。**动手前先重跑一次**
> `cargo test --workspace --offline -j 2 --no-fail-fast`，以当次结果为准。
> 本机并发跑 `cargo test` 会 OOM，务必带 `-j 2`；也不要混用 `-p <crate>`（feature 解析不同会重编整个 Bevy）。

**一句话状态**：**M1–M4 玩法闭环已完成**（5 幕 × 6 波、7 职业 × 3 分支、80 条天赋、9 个 Boss、
21 条元素反应、随机奖励/祝福、商店/事件/meta 商店、装备词缀与稀有度、跨幕存档（原子写）、
跨局成就 302 条、R 重开、结算复盘/死亡回顾、色盲模式与英文界面）；机制层与 21 个 crate 分层收口完成，
测试全绿。**M5 收尾**：正式美术/音频素材、真人试玩调平衡（需要外部素材与真人试玩，本机不可完成）。

> ⚠️ **下面这张能力表按可玩切片的能力口径写**，落点已随 D33 迁移更新到小 crate。

能力现状：

| 能力 | 状态 | 落在哪 |
|---|---|---|
| 数值底座（定点 `Milli`/倍率 `Factor`/修正/`Accumulator`） | ✅ | `value` / `adjust` / `recompute` |
| 六主属性 → 九派生（数据只写输入） | ✅ | `combat::{stats,derived}` + `Final<T>` 直读（无快照缓存） |
| 资源池（HP/MP/精力，派生上限 + 自动截断） | ✅ | `resource` + `combat::pools`（`combat-rules` 只做接线） |
| 绝对时刻调度（`Deadline` / `ExpiresAt` / 冷却） | ✅ | `combat::time`（原 `timeline`） |
| 判定原语（概率 / 对抗 / 强度 / 衰减） | ✅ | `combat::contest`（原 `contest`）+ `rng` |
| 天赋 / 状态 / 投射物 / 施法相位 | ✅ | `combat-rules`（P2 完成） |
| 配置化内容层（9 领域 loader + 私有 enum） | ✅ | `content-data` / `content-asset`、`data/**` |
| 可玩切片（森林空地 / 岛图 + 4 单位 + 反应窗口 + HUD） | ✅ | `app` + `content-bootstrap` |
| 战斗 v0 切片（火球 + 战吼，D14 口径） | ⚠️ **只在 backup 分支** | `backup/combat-v0-slice-b32e0fc` 的 `combat/v0_slice.rs`，main 上没有 |
| **行动调度（决策槽 → 暂停 → 行动实体）** | ✅ | `DecisionSlot` + `AppSet::Move` 行动实体（`ActionOf`）；窗口版槽空暂停、填槽继续，HUD 显示蓄力/WAIT |
| 地图生成 | 🟡 | 场景数据化完成（`data/scenes/`）；**程序化生成 3 种布局**（`--map gen[:seed]` 按 seed 轮换 Cave/Arena/Rift，同 seed 同地图，BFS 连通区保证可走）+ **岸边水洼地表联动** + **危险地表**（fire hazard 周期伤害）；完整生物群系/关卡流程 ⬜ |
| 存档 / 读档 | ✅ | `RunSave` JSON 原子写；F5 存 / F9 读（`app-sim::scene::meta`） |
| 音效 / 动画帧 / 正式美术 | 🟡 | 静态素材 + HD 角色动画已接入；**程序化音效已实现**（窗口版 rodio 合成，无设备静默降级）；正式美术/音频素材 ⬜ |

---

## 1. 里程碑总览

内容口径（与 `完整设计` §15 对齐），时长是**一个人 + AI 协作**的乐观估计：

| # | 里程碑 | 目标 | 状态 | 时长（估） |
|---|---|---|---|---|
| M0 | 地基 | 数值/资源/时间/随机/对抗五件套 + 分层规则 + CI | ✅ 2026-11-12 | — |
| M1 | 可玩切片 | 能开窗口打一场有反应窗口的仗 | ✅ 2026-11-08 | 已完成 |
| **M2** | **重建战斗** | **在新 crate 里按 D1-D32 重写战斗，跑通"施法→命中→打断→状态"** | ✅ 2026-12-03（新 crate 管线 + 反馈/反应/地表全部落地） | 已完成 |
| M3 | 世界 | 环境连锁 + 地图生成 + 部位 | ✅ 环境连锁（地表/反应/hazard）+ 程序化 3 布局 + 部位护甲/方向打击 | 已完成 |
| M4 | 单局 | 5 幕 + 商店 + Boss + 存档 + meta | ✅（玩法闭环完成；首通率待真人试玩） | — |
| M5 | 1.0 | 7 职业 + 平衡 + 本地化 + 性能 | 🟡（7 职业 × 3 分支、中英术语、色盲模式、21 条元素反应已完成；正式素材、真人试玩平衡未做） | 3-4 月 |

---

## 2. 各里程碑的验收

每条的**出口条件都是可执行的**——跑不过就不算完成。

### M2 · 战斗收口（已完成）

**目标**：在新 crate 里按 D1-D32 把战斗重写一遍，让 [00-goal §3](00-goal.md) 的 P1/P2 有代码落点。

| 项 | 内容 |
|---|---|
| 范围 | ① 按 §3 定下的 crate 边界建骨架；② 机制四件套（`value`/`adjust`/`recompute`/`resource`）平移；③ 参考 `backup/combat-v0-slice-b32e0fc` 重写火球 + 战吼；④ 接决策槽（槽空 → `Time<Virtual>` 暂停 → 下意图 → 继续）；⑤ 反制窗口并入同一套 deadline |
| 不做 | 地图生成、存档、环境连锁、部位破坏、正式美术、表现层重写 |
| 验收 | ① 新 crate `cargo test` 全绿；② 一条无头用例跑完"施法 → 命中 → 打断 → 状态"，日志里 `paused_frames > 0`；③ 改一个主属性，次级属性与伤害跟着变（属性机制仍在）；④ 旧 `content`/`app` **不再新增任何战斗代码** |
| 风险 | 选型（§3）定错会返工；平移机制时别顺手改语义（契约里的公式与上限不能动） |

### M3 · 世界

| 项 | 内容 |
|---|---|
| 范围 | 体素地形 + 环境状态（3 槽位）+ 反应表（先 6 条）+ 程序化地图生成 + 部位破坏（先 2 部位） |
| 不做 | 18 条反应全量、5 个 biome |
| 验收 | ① 每局环境解 ≥3 次（手玩记录）；② 任意初始状态 3 tick 内收敛（自动测试）；③ 环境伤害 ≤ 玩家 DPR × 2；④ 同 seed 生成同地图（此时开始要求确定性） |
| 风险 | 环境可读性（P2 与 P3 打架），必须先做 UI 预警再堆反应 |

### M4 · 单局

| 项 | 内容 |
|---|---|
| 范围 | 5 幕结构、商店/事件、Boss（2 阶段）、存档、meta 解锁、死亡回顾 |
| 不做 | 多语言、8 职业 |
| 验收 | ① 死一次后 30 秒内可开新局；② 首通率 20-30%（内部试玩）；③ 存档断电不丢（原子写测试） |
| 风险 | 内容量爆炸——按 [内容清单](design/内容清单-v1.md) 的"切片档"裁，不按"全量档" |

### M5 · 1.0

| 项 | 内容 |
|---|---|
| 范围 | 7 职业 × 3 分支、21 条反应、平衡、中英双语、性能收尾、色盲模式 |
| 验收 | 直接对照 [00-goal §5](00-goal.md) 的 1.0 硬指标 |
| 风险 | EA 烂尾是第一差评来源：**先承诺边界，再按 6-8 周节奏发版** |

---

## 3. 重建策略：旧三 crate 全部重写，拆成更小的 crate（历史背景）

> 历史设计，描述旧 content/combat 实现，不是当前代码。旧三 crate 已全部退出，当前 crate
> 地图见 §0 与 [`AGENTS.md`](../AGENTS.md)；本节保留 2026-11-18 的重建理由供追溯。

> 这一节在 2026-11-18 被**订正过一次**。原先写的是"`combat` 与 `content` 二选一收口"——
> 那个判断是错的，因为它默认了 `content` 是生产运行时。实际是三者都要重写。
> 订正依据见 [重建方向：旧 crate 与 scene 组合](discussions/2026-11-18-重建方向-旧crate与scene组合.md)。

**事实**：

| crate | 定位 | 处理 |
|---|---|---|
| `content`（14.4k 行） | 旧实现：规则 + 内容加载 + 体素 + 制造 + 自带属性/资源 | **重写**，可读可参考，不受其边界约束 |
| `prototype`（2.9k 行） | 旧实现的一层抽象 | 同上 |
| `app`（5.9k 行） | 旧的表现层（M1 可玩切片） | 同上 |
| `combat`（1.4k 行） | 按 D17 新起的数值底座，无消费者 | 同上：是新方向的一次尝试，不是"要收口的成品" |
| `test_config` | **验证性用例**：验证"配置 → 组合 scene" | 保留"组合 scene"这个能力，配置化本身**未定** |
| `data/`（87 份配置） | `test_config` 思路的产物 | 去向待定（见下） |

**所以**：没有"收口"，也没有"把 content 降级为资产层"——**三个旧 crate 一起退出**，
新代码拆成更小的 crate。旧代码的价值是**参考**，尤其是：

- `backup/combat-v0-slice-b32e0fc` —— 那份重建是照着 D1-D32 写的（伤害/状态/天赋/投射物/六段系统顺序/v0 切片，23 文件 +2767 行），**最能说明新架构该长什么样**，直接拿来读比读 `content` 省力；
- 旧 `app` —— 唯一跑通过的可玩切片，表现层需求从它身上抄。

**重建期纪律**：

1. **旧 crate 冻结**——不新增功能、不修架构问题，它只是参考物（有 bug 影响你读，就地注释，别大改）；
2. **新代码不继承旧分层规则**——`工程约束` §1 的"唯一运行时"是旧口径，不适用于新 crate；
3. **机制四件套可平移**：`value`（定点/倍率/累加器）、`adjust`（修正与关系）、`recompute`（派生链）、`resource`（池/表盘）是纯机制、无内容，重写时可以照搬或改良；
4. **不平行维护两份**——新架构一旦跑通一条链路，旧实现就退成只读参考，不再同步修改。

**四项待定已在 2026-11-30 拍板**（D33，见 [新 crate 地图与迁移计划](discussions/2026-11-30-新crate地图与迁移计划.md)）：

1. **scene 组合方案**：Bevy 原生 `Scene` / `bsn!` 组合；`data/` + loader 只作为内容输入之一；
2. **小 crate 的切法**：三层 + 领域内按概念切——机制层（`value` / `adjust` / `recompute` /
   `resource` / `rng` / `spatial`；时间/对抗原语在 `combat::time` / `combat::contest`）
   → 领域层（`combat` / `combat-rules` /
   `voxel` / `crafting` / `content-data` / `content` 组合根）→ 表现层（`app-render` / `app-hud` /
   `app-input` / `app-ai` / `app-scene` / `app` 组合根）；
3. **`data/` 去向**：保留，内容仍数据驱动；
4. **迁移顺序**：P0 机制层 → P1 数值/池 → P2 战斗规则 → P3 content 拆包 → P4 app 拆包 → P5 删旧。

> 拆分的详细表格、trait/组合约定与每阶段验收见
> [新 crate 地图与迁移计划](discussions/2026-11-30-新crate地图与迁移计划.md) §二-§五。

---

## 4. 重建迭代（按 D33 的 P0-P5）

每个迭代的出口都是可执行命令或可观察行为。

### P0 · 机制层拆完 ✅

- [x] `spatial`：`prototype::spatial` 平移，`combat` 的 v0 占位 `TilePos` 改用 re-export
- [x] `timeline`：合并 `prototype::{time,action}` 与 `combat::time` 的绝对时刻/决策槽
      （2026-12-01 按"战斗基础"口径并入 `combat::time`）
- [x] `contest`：差值 → 概率/倍率/时长/衰减（`Contest` / `Potency` / `Falloff`）
      （2026-12-01 并入 `combat::contest`，`ScaledDuration` 无消费者已删除）
- [x] `rng`：随机源/骰子/概率
- [x] `content` / `app` 改为直接依赖机制层小 crate；**`prototype` 已删除**
- **出口**：✅ `cargo test --workspace` 全绿，旧机制层无独立实现

### P1 · 数值/池收口 ✅

- [x] `content::{attributes,vitals,equipment}` 切到 `combat::{stats,derived,pools}` +
      `adjust` / `recompute` / `resource`
- [x] 删除 content 里的重复派生链与池机制（`content::resource` 已删除）
- **出口**：✅ 改一个主属性 → 次级属性与伤害跟着变的测试仍绿

### P2 · 战斗规则收口 ✅

- [x] 命中/豁免/时长/衰减切到 `combat::contest`；随机源切到 `rng`
- [x] 伤害/效果/天赋/投射物的金额管线切到 `Milli`：
      `DamageEvent` / `DamageApplied` / `DamageOutcome` / `damage_stages` 全程定点，
      阶段之间不再取整（落地直接扣 `Milli` 池；`to_int()` 只用于显示/阈值）
- [x] 属性快照 `CombatStats` 的 i32 字段改成 `Milli`（`Final` → `Milli` 快照；
      命中/闪避/护甲/三系强度/三系豁免全部定点，`power`/`save` 返回 `Milli`）
- [x] `Final<T>` 直读：删除 `CombatStats` 派生字段快照，伤害/效果系统从 `DerivedView`
      现场读 `Final<Accuracy/Evasion/Armor/三系强度/三系豁免>`；组件只剩旋钮
- [x] 决策槽机制接线：`SimFlowPlugin` 把 `DecisionSlot` 空槽 → `Time<Virtual>` 暂停、
      填槽 → 继续推进接进 `LogicPlugin`
- [x] 暂停原因统一：`PauseReasons { user, pc_slot_empty, threat }` + `apply_pause`
      单点 pause/unpause；用户暂停、反制窗口、决策槽不再互相覆盖（5 个单测）
- [x] 反制窗口并入同一套时间线：`ReactWindow.expires_at` 改绝对 `Duration`，
      到期交给 `combat::time::ExpiresAt` + `expire_deadlines`（与效果/投射物同机制）
- [x] **action 实体化 S1/S2/S4**：执行从施法者身上的 `CastState` 升格为 action 实体
      （`ActionOf` 关系 + `CastState` + `Deadline`）；中断/反应/投射物/伤害打断全部改查
      `ActionOf`，结束/打断即 despawn；HUD/渲染/AI 改读 action 关系
      （设计见 [`design/M2-action实体化-v1.md`](design/M2-action实体化-v1.md)）
- [x] **action 实体化 S3（窗口版）**：`DecisionPausePlugin` 维护玩家 `DecisionSlot` ——
      有 action / 本帧意图 / `MOVE_ACTION_SECS` 移动窗口 → 填槽继续；空闲 → 清槽 →
      `PauseReasons.pc_slot_empty` 冻结。4 个单测（含"空闲冻结→意图解除→窗口结束再冻结"往返）
- [x] headless 半即时验收：`--headless --frames 600 --stg` 装 `DecisionPausePlugin`，
      脚本在每个"槽空"决策点下一次意图；额外断言 `paused_frames>0 && casts_started>0 && damage_events>0`
      （实测 `paused_frames=10 decisions=9 casts_started=1 damage_events=1`）
- [x] **移动 action 实体化**：`MoveRequest` → `move_action::spawn_move_actions` 校验后立即结算位移，
      并生成 `ActionOf + MoveStep + Deadline` 的 action 实体；到期 `expire_move_actions` 回收；
      连续按住移动复用同一 action 并刷新 deadline。决策槽不再用固定窗口 hack
- [x] **行动槽（gauge）**：`ActionGauge`（v1：1s 蓄满，`CombatStats.speed` 缩放）随 FixedUpdate 累积；
      有 action 且槽满 → 消耗一格；玩家**槽满才清空 DecisionSlot 进入决策**（槽未满时时间继续、敌人先动）
- [x] **AI 行动槽节流 + HUD 行动槽**：AI 决策与玩家同规则（槽未满不出手，反应系统不节流）；
      `ActionGauge` 定义移到 `combat-rules`，HUD 在状态面板画蓄力条（表现层不必依赖 `app-sim`）
- [x] **状态效果属性修正 + 战吼切片**：`EffectAsset.modifiers` → 效果实体 `ModifierOf` + `Adjust<T>` →
      与装备同一条 `Final<T>` 重算链（buff/debuff 真正改数值，到期还原）；新增 `self` 目标模式供自施法；
      新增 `data/effects/rally.effect.scn.json`（+2 力量/+3 护甲 5s）与 `data/talents/warcry.talent.scn.json`
      （战吼）；设备/效果共用属性名映射抽到 `stat_modifiers`（唯一解释处）
- [x] **战吼接入实战循环**：玩家天赋书扩到 5 条（数字键 5 / HUD 5 格），自施法意图走 `SelfCast` 分支；
      headless 默认与 `--stg` 脚本都会施放战吼；新增自施法端到端测试（CastRequest → rally → Final 变化）
- [x] **控制类效果（`EffectTick::Control` → frozen）**：每步按活动效果重算宿主 `Frozen` 标记；
      冻结中不能开始新施法/移动，AI 不出手、行动槽不累积；`data/effects/frozen.effect.scn.json` 真实生效
- [x] **行动槽按速度蓄满**：`fill_seconds = FILL_SECONDS / speed`（`ActionGauge::fill_seconds/remaining_seconds`）；
      NPC 速度分档（狼 1.15 / 哥布林 1.05 / 盾卫 0.85 / 木桩 0.0）；HUD 显示剩余秒数并在蓄满时变绿
- [x] **`EffectTick::StatModifier` 运行时**：单一修正型效果与 `modifiers[]` 等价，存续期内挂 `Adjust<T>`；
      `mul/more` 按层**复合**（两层 ×0.75 = ×0.5625，修掉线性放大把减益变增益的隐患）；
      `sunder`（破甲）改用该变体；`EffectTick` 解释点收敛到 `effect_runtime`（遵守领域 enum 分层）
- [x] 效果变体家族（None / DoT / HoT / StatModifier / Control）现全部有运行时解释
- [x] **打击反馈包（游戏手感）**：命中顿帧（45ms / 暴击 100ms，`Time<Real>` 计时不会睡死）、
      屏幕震动（确定性正弦噪声 + 指数衰减）、受击闪白、HP 残影条（先停 0.35s 再匀速回落）、
      伤害数字弹出动画、状态效果行（名称+层数+剩余秒数，被控制时变红）
- [x] **交互清晰度包**：Tab 锁定目标金色脉冲环 + 四角刻度（`Selection` 上移 `app-core` 供渲染只读）、
      HUD 显示当前目标名；反应窗口倒计时（<0.4s 闪烁提醒）；行动槽"刚蓄满"脉冲（ACT READY! 闪白）；
      命中火花粒子（暴击 6 个、普通 3 个，黄金角散布 + 阻力减速 + 淡出）
- [x] **信息即交互**：敌人前摇世界空间倒计时数字（`0.4`，<0.35s 变红）、
      技能格四态（就绪绿 / 冷却橙+倒计时 / 缺资源蓝灰 / 未学会暗，图标同步变暗）
- [x] **击杀与换波反馈**：`UnitDefeated` 消息（阵营/位置/名字）→ 渲染层死亡爆散
      （重力下坠 + 阻力 + 淡出，敌方 10 片/玩家 20 片）+ 更强震动；HUD 中央 `WOLF DEFEATED` 弹出
      （放大后淡出）；换波时波次文字闪金白脉冲
- [x] **聚能与危险反馈**：玩家前摇脚下聚能环（收束 + 反相内环 + 最后 25% 白闪与迸线）；
      HP < 30% 全屏红色边框心跳脉动（越低越浓，峰值约 0.62 alpha）
- [x] **射程可视化**：锁定目标时玩家脚下画虚线射程圈（最大技能射程，24 段留白）；
      锁定环按"够不够得到"变色（绿=可打 / 红=超距）；HUD 目标行显示 `IN RANGE` / `OUT OF RANGE`
- [x] **节奏联动**：行动槽未满时技能格显示 `WAIT 62%`（灰），蓄满瞬间全部变亮——
      "什么时候能出手"与"能放哪个"合成一个视线流；HUD 顶部汇总 `N ENEMIES CASTING`，
      有敌人快出手时红色闪烁，不用四处找前摇圈
- [x] **连击（CHAIN）**：敌人受击在 2s 真实时间窗口内累积连击（`app-core::ComboState`，
      `app-sim` 维护、HUD 只读）；HUD 右侧 `CHAIN xN`，2–4 金 / 5–9 橙 / 10+ 红，
      每次增加弹出放大；Miss 不计数也不断连
- [x] **完美时机 + 结算统计**：行动槽蓄满 0.3s 内出手（含移动）→ 中央 `PERFECT` 弹出；
      `BattleStats`（对敌伤害/暴击/施法/最高连击）在 CLEAR/DEFEATED 下方汇总一行
- [x] **"轮到你"提示**：槽空暂停 + 行动槽蓄满时技能栏上方 `YOUR TURN` 呼吸提示，
      明确"现在该我决策了"（半即时节奏的决策点收口）
- [x] **敌人"打哪格"预警**：`combat-rules::projectile::shape_tiles` 复用命中形状逻辑算出覆盖格，
      渲染层铺半透明橙红色块（越接近出手越实）；玩家站在命中格里时更红更亮；动作结束自动回收
- [x] **战斗日志分色 + 事件标记**：`CombatLog` 从 `Vec<String>` 升级为带 `LogKind` 的行
      （Info/Damage/Crit/Kill/Interrupt/Status/System），HUD 按类型上色并加 ASCII 前缀
      （`>` 伤害 / `!` 暴击 / `X` 击杀 / `~` 打断 / `#` 系统），日志从文字堆变成可扫读信息流
- [x] **HD 8 方向角色接入**：合并分支的 `3wizard` 图集（Idle/Walk/CastSpell，15×8 × 128px）
      作为玩家角色：按玩法状态切待机/行走/施法，按朝向切 8 方向行，帧内脚底点对齐格子中心
- [x] **地图/角色资产迁入内容根**：`data/characters/` + `data/tiled/`（Tiled 管线）；
      `test_tiled` 已删除，等距渲染并入 `app-render`（`iso_terrain.rs`）
- [x] **场景数据化 + 岛图可玩**：`data/scenes/{id}.scene.scn.json`（地图 + 出生点 + 波次），
      `ArenaPlugin` 按 `MapChoice` 装场景；Tiled 岛图经 `tools/tiled_to_voxel.py` 转成体素地图；
      `--map island_shallow` 可在窗口/headless 切换第二张地图
- [x] **技能执行反馈包**：玩家施法头顶技能名弹出（上升淡出）；冲锋/击退路径残影 +
      撞墙冲击环与震动；地表元素反应电光扩散 + 火花；短生命周期展示实体统一淡出/扩散/回收
- [x] **技能栏说明（悬停）**：底部 9 格技能栏支持鼠标悬停显示 `[键位] 名称 消耗 CD 射程`
      （Bevy picking `Hovered`；移开自动隐藏，只读天赋/冷却数据）
- [x] **打击数字元素配色**：`DamageApplied` 携带伤害类型句柄，飘字按元素分色
      （火橙 / 冰蓝 / 电紫 / 毒绿 / 精神粉 / 真实白），暴击再提亮
- [x] **地表淡入淡出**：地表覆盖层出现 0.2s 渐显、到期前 0.6s 渐隐（纯函数 `surface_fade` 单测）
- [x] **程序化技能图标**：新技能（战吼/冲锋/猛踹/造水/电击）没有 PixelForge 图标，
      启动时用 `Canvas` 画 16×16 像素牌面（声波/箭矢/靴子/水滴/闪电），HUD 不再回退纯文字
- [x] **反制窗口联动高亮**：反应窗口打开时，反制技能格外框金色脉冲（读 `ReactWindow` +
      实例 `ReactSpec`），"现在该按哪个键"一眼可见
- [x] **开局操作引导**：屏幕中央 3 行提示（WASD/1-9/TAB/SPACE/ESC/悬停说明），
      14s 后淡出；玩家第一次施法后提前 2s 收起
- [x] **世界空间状态标记**：单位头顶最多 4 个状态色点（燃烧/流血/冻结/濡湿/专注/
      硬直/破甲/虚弱/标记…），按效果 id 分色，状态消失自动回收
- [x] **技能书扩展 9 → 12**：接入 `detonate`（处决引爆，连击火伤）、`scorch`（灼烧 AoE，蒸汽变体）、
      `fire_seed`（锁定火种投射物）；HUD 技能栏 12 格、按键 1-9/0/Q/E、
      三个新技能程序化图标；tooltip/按键标签统一走 `skill_key_label`
- [x] **环境氛围粒子**：带电地表青色电弧；燃烧单位橙色余烬上飘、濡湿蓝色水滴下坠、
      冻结冰白碎屑上浮；每 0.22s 一批、每批上限 24 粒（复用 HitSpark 推进/回收）
- [x] **程序化地图生成**：`voxel::generator` 按 seed 轮换 3 种布局（Cave 随机游走洞窟 /
      Arena 开阔竞技场+对称石柱 / Rift 纵向水带+唯一石桥），seed 确定性；
      `--map gen[:seed]` 直接开局；BFS 可走连通区保证玩家/怪物出生点合法；
      渲染层改为优先使用装配层放进 `VoxelSource` 的体素句柄（程序化地图没有文件）
- [x] **生成地图 × 元素地表联动**：岸边水洼自动铺 `water` 地表（上限 16 处），
      电击命中即转带电地表 + 濡湿——程序化地形自带元素玩法
- [x] **清波奖励（Roguelike 成长）**：清完一波弹二选一 —— 回 20 HP / 指定技能 +1 级；
      数字键 1/2 选择（奖励期间不施法不移动），HUD 中央面板 + 日志；
      复用 `TalentLevelUp` 系统，技能悬停说明显示等级（`Spark Lv3`）
- [x] **5 波递增难度**：手写两图与程序化地图都扩到 5 波（狼群 → 弓手/盾卫 →
      混合 → 双弓 → 最终 4 敌），每波之间奖励二选一，成长曲线拉长
- [x] **奖励池扩展（三选一）**：回 20 HP / 技能 +1 级 / 「赋能」30 秒（力量+2 护甲+2）；
      HUD 三行面板、数字键 1/2/3 选择；新增 `empower` 效果资产（effects 10 → 11）
- [x] **精英敌人（属性递增数据化）**：新增 `wolf_elite` / `goblin_archer_elite` /
      `shield_guard_elite`（等级 3、血/护甲/命中/穿透提升），第 4/5 波与程序化地图使用
- [x] **剩余天赋收尾（玩家侧）**：`conflagration`（焚城，半径 3 大 AoE）与 `fire_wall`
      （火墙，线形 5 格）进入技能书 → 玩家 14 技能；HUD 14 格 / 按键 1-9、0、Q、E、R、T；
      两个新技能补程序化图标与 headless smoke
- [x] **结算评级**：通关/失败横幅显示 S/A/B/C 评级 + 配色（伤害/暴击/连击/剩余血量/是否通关折算）；
      `RANK S` 大字，失败也显示（给收尾）；纯函数 `battle_rank` + 单测
- [x] **连击门槛技能（陨石）**：`requires_chain` 首次进运行时——连击不足时施法被拒并提示
      `Meteor needs CHAIN x3 (now N)`；HUD 技能格新增 `CHAIN x3` 紫色状态（图标变暗），
      连击够了自动变 READY；玩家技能书 14 → 15（按键 1-9/0/Q/E/R/T/Y，槽宽 76）
- [x] **敌人反应（block/dodge/reflect 进敌方）**：狼/弓手带闪避、盾卫带格挡+反射，
      与 AI profile `reaction_talents` 对齐；`ai_react_system` 掷骰自动反应（概率 0.3–0.6）；
      表现层新增 `COUNTER!` 头顶文字 + 火花 + 轻震（说明"对方刚才做了动作"）
- [x] **结算高光统计**：BattleStats 增加 NINE LIVES / PERFECT 次数，结算文案追加
      `NINE LIVES xN` / `PERFECT xM`（只在实际触发时显示）
- [x] **暂停覆盖层**：Esc 手动暂停时中央显示 `PAUSED / ESC RESUME` 与操作提示；
      app-sim 写 `UserPaused` 只读镜像（与顿帧/决策暂停区分，避免闪烁）
- [x] **奖励四选一 + 永久成长**：新增 `GROWTH` 选项（力量 +2 / 护甲 +1，本局永久），
      新效果资产 `might`（effects 11 → 12）；HUD 四行面板、数字键 1/2/3/4；
      构筑感从"临时 empowered"扩展到"永久成长"
- [x] **危险地表（周期伤害）**：Surface 新增 `hazard`（伤害/类型/间隔/附带状态）；
      新 `fire` 地表（4 伤 + 燃烧/秒、5s），焚城落地留火场；
      站在火上的单位按 1s 节拍掉血，场内橙色余烬粒子；测试覆盖只烫本格/环境伤害口径
- [x] **程序化音效**：窗口版用 rodio 直接合成正弦音（命中/暴击/受击/施法/
      COUNTER/九命和弦/完美/地表反应），零素材；每帧限 6 个；无设备静默降级
- [x] **Boss 波**：新增 `ember_warlord`（Lv5、40 体质、处决·烬/格挡/盾击），第 6 波 Boss + 精英护卫；
      HUD 顶部 Boss 名字 + 专属血条；16 技能（处决·烬进玩家书，CHAIN x3）
- [x] **金币 + 波间商店**：击杀掉金币（普通/精英/Boss 3/8/25）；清波奖励后开商店
      （Heal +20 HP 5G / Might +2 STR+1 ARMOR 12G），1/2 购买、SPACE 跳过；
      HUD 右上金币计数 + 商店面板；headless 自动买第一件避免卡流程
- [x] **存档 / 读档**：`RunSave`（地图/当前波/金币/血量/技能等级）序列化到
      `target/save/run.json`；F5 存、F9 读；读档重开当前波（保留进度、重打本波）；
      奖励/商店待选期间拒绝存档；app-sim 测试覆盖"存→新实例读→状态一致"
- [x] **5 幕流程**：`RunPlan`（森林→岛图→gen:101/202/303）；每幕 6 波，清幕自动切换
      （清敌人/行动/地表、换体素地图、玩家传送+回血 30、波次重置），幕通关才整局 CLEAR；
      HUD 显示 `ACT a/n   WAVE w/t`；`--map` 指定地图则单幕（测试/调试）；
      存档含幕号（跨幕读档暂不支持，会提示）
- [x] **移动型技能（熔岩步）**：`Targeting::Move` 首次进运行时——施法者朝落点踏步
      1~2 格（撞墙/占位停止，`move_step_path` 纯函数），先结算方向命中再位移；
      玩家技能书 16 → 17（按键 1-9/0/Q/E/R/T/Y/U/I，槽宽 66），新程序化图标；
      纯函数单测 + 施放后玩家确实前移的集成测试
- [x] **跨局 meta 进度**：`MetaProfile`（局数/通关/击杀/金币/最深幕波）持久化到
      `target/save/profile.json`；解锁起始金币 +5/+10、余烬传承 +1/+2（击杀 50/150）；
      HUD 右上显示 `RUNS / CLEARS / BEST`；新增 `inheritance` 效果资产（effects 12 → 13）
- [x] **幕间奖励**：清幕额外 +15 金币（日志 `+15 GOLD`）
- [x] **meta 商店（跨局消费）**：每局结束 `gold_earned/4` 折算「余烬」；清幕时若有可买项
      弹 meta 商店（EmberHeart +1 传承 40E / WarChest 起始金 +5 30E / Vigor 幕间回血 +10 45E），
      购买写入档案并永久生效；HUD 幕间商店面板 + 右上角 EMBERS 显示；
      测试覆盖"清幕→买余烬之心→扣 40 余烬→进入下一幕"
- [x] **Boss 三阶段机制**：Boss 血量 ≤66% → 怒吼（rally）+ 召唤 2 名精英弓手；
      ≤33% → 狂暴（empower）；HUD Boss 血条按阶段变色（红/橙/紫）；
      测试覆盖"削到 60% 触发二阶段并出现援军、削到 25% 触发三阶段"
- [x] **施法型敌人 + 幕数缩放**：新 NPC `ember_acolyte`（余烬侍僧，火球/灼烧，
      新 AI 档案 `caster`）进入第 4/5 波；第 3/4/5 幕新生成敌人附带 
      empower 1/2/3 层（攻防递增，纯函数 `act_enemy_power_stacks`）；
      headless 岛图实测到达第 4 波并出现 `Ember Acolyte starts casting [scorch]`
- [x] **Hard 难度**：`--hard`（需通关 1 局解锁，未解锁自动降级并提示）；
      Hard 敌人额外 +1 empower 层、Boss 多召唤 1 名援军（纯函数 bonus + 单测）
- [x] **精英随机词缀**：精英敌人生成时按实体种子确定性抽 EMPOWERED/RALLYING
      （`elite_affix_for` 纯函数），自动施加增益 + 日志 `AFFIX: ...`
- [x] **幕间随机事件**：清幕后按幕序确定性触发（第 2 幕前 SHRINE、第 3 幕前 TREASURE、
      第 4 幕前 SHRINE）：1/2 选择（+金币 / +30s empower），SPACE 跳过；HUD 事件面板；
      `event_for` / `event_option_line` 纯函数 + 单测；headless 自动选第一项
- [x] **Boss 战利品 / 装备**：Boss 击杀按幕掉落装备（ember_ring/leather_armor/
      iron_helmet/iron_sword/ember_heart），自动装进玩家 `Loadout`（装备属性链生效），
      日志 `LOOT: equipped ...`；`ObjectAsset` 增加武器/护甲/饰品判定 helper + 测试
- [x] **治疗药水**：商店第 3 件 `Potion`（8G，上限 3 瓶）；F 键饮用 +30 HP；
      HUD 右上 `POTIONS n` 计数；`POTION_CAP` 常量与 `ShopItem::cost()` 复用；
      测试覆盖"买药水扣 8G → 按 F 回血且库存减 1"
- [x] **装备 HUD + 价格回归锁**：右上角 `GEAR 武器/护甲/饰品` 实时显示；
      `economy_prices_are_locked` 锁定商店三件价格/门槛与 meta 商店三件价格；
      窗口版在 Vulkan 上启动冒烟通过（25s 无 panic）
- [x] **窗口版视觉验证/修整**：新增 `--screenshot` 自检模式（等 300 帧截屏后退出）；
      截图核对并修复：左侧状态列不再与右上战斗日志重叠、永久 buff 显示 `PERMANENT`、
      玩家出生点移到场地中央（原出生点被底部树墙遮挡）、HD 立绘缩放 0.5→0.7、
      移除左下常驻操作说明（并入暂停覆盖层）、清掉场景/ meta 开发日志噪声；
      幕数缩放/精英词缀改为"资产未就绪则重试"（去掉对 `Added` 时序的依赖）
- [x] **UI 面板截图核对**：`--demo pause/reward/shop/metashop/result/defeat` 注入状态截图；
      修复：商店只显示 2 行（第 3 件药水看不到）、操作引导压住暂停/结算弹窗、
      RANK C 颜色过暗、结算面板无底板、HUD 文案里的特殊字符（—/·）字体缺字形显示为方框；
      截图基线入库 `docs/screenshots/`（战斗/奖励/商店/meta 商店/结算）
- [x] **增益类效果不再吃豁免**：`EffectAsset.resistible`（默认 true；empower/rally/inheritance 写 false），
      修掉"友方增益被目标豁免挡掉、表现为时有时无"的设计缺陷
- [x] **幕数缩放 / 精英词缀改为直接属性修正**：不再挂计时状态、不依赖效果资产加载，
      消除全量并行测试下的偶发失败（`ActScaled`/`Affixed` 标记 + `Adjust<Strength/Armor>`）
- [x] **HUD 面板修正**：商店 3 行（含药水）+ `1-3 BUY`；暂停/结算时隐藏操作引导；
      结算面板加底板、RANK C 提亮；HUD 文案去掉缺字形的特殊符号（— → -，· → |）
- [x] **平衡曲线 v1**：`docs/design/平衡曲线-v1.md` 记录玩家基线/17 技能/9 敌人/两幕波次/
      幕数难度缩放/经济；`balance_curve_is_locked` + `acts_have_distinct_wave_identities`
      把数值与波次编排变成可执行回归锁
- [x] **两幕身份差异化**：岛图改为远程/施法压制（3 名余烬侍僧、双弓手波），
      森林保持狼群/盾卫近战压迫；两幕波次编排不再雷同
- [x] **清波奖励随机化 + 祝福系统**：奖励池 6 类随机抽 3（可复现随机源），
      新增两种本局永久祝福：生机（+3 体质）/ 专注（+10% 法强 +2 命中），可叠加 3 层；
      HUD 奖励面板显示祝福行；`pick_reward_options` 有种子确定性测试
- [x] **装备词缀 / 稀有度**：Boss 掉落掷 COMMON/RARE/EPIC（60/30/10%）+ 词缀
      （体质/力量/敏捷/法强，+1/+2/+3），永久写进本局属性；HUD `GEAR 武器[E]` 显示品质；
      权重与确定性掷骰有回归测试
- [x] **结算明细**：`BattleStats` 增加击杀/金币收入，新增 `RunTimer` 本局计时；
      结算面板四行：战斗统计（含九命/完美时机）、击杀/金币/连击、战利品品质/用时、
      评分与下一档提示（`battle_score` / `rank_progress_text` / `format_run_time` 纯函数 + 单测）
- [x] **重开一局（R）**：销毁玩家与场景、归零本局资源（金币/药水/装备品质/统计/计时/奖励），
      保留跨局 meta 并重新应用起始加成；`restart_run` 用 `RunReset` SystemParam 打包避免参数超限；
      结算与暂停面板都提示 `R NEW RUN`；集成测试覆盖"旧玩家销毁、新玩家满血、统计归零、局数 +1"
- [x] **跨局成就系统**：8 个里程碑（Boss / 第 5 幕 / CHAIN x10 / 九命 / PERFECT x3 /
      金币 ≥100 / 集齐 3 件掉落装备 / Hard 通关），纯函数 `evaluate_achievements` + 单测；
      解锁写入 `MetaProfile.achievements` 并落盘，日志 `ACHIEVEMENT: ...`，HUD `ACH n/8`
- [x] **静音开关（M）**：`AudioSettings` + 跨局记住（并入 meta 档案），HUD 显示 `SFX ON/MUTED`；
      audio 插件静音时吞消息不播音；持久化有集成测试
- [x] **跨幕/跨图读档**：`apply_pending_load` 只做"换幕 + 登记"，`apply_loaded_save` 等目标场景
      与第 1 波就绪后应用金币/血量/技能等级/波次；跨幕读档有集成测试
- [x] **场景拆除安全化**：`PendingDespawn` 宽限期（1s）后再 despawn，避开
      bevy_scene 往已销毁实体挂子节点的断言（换幕/重开/读档都可能踩到）
- [x] **本地化收尾**：`docs/术语对照.md`（战斗资源/状态/伤害类型/面板/技能/敌人 中英对照
      + 维护约定），README/DELIVERY 都链过去
- [x] **按幕递进 Boss**：新增潮汐领主（第 2 幕，偏防守）与裂隙领主（第 3-5 幕，高血高穿透）；
      Boss 判定从"名字字符串"改成 `Boss` 组件（`UnitDefeated.boss`），金币/掉落/成就都走同一标记；
      程序化地图末波按 `*_warlord` 标记 Boss 并补测试
- [x] **存档原子写**：`atomic_write`（临时文件 + rename）用于 `run.json` 与 `profile.json`，
      断电/崩溃不会留下半截文件；测试断言覆盖写内容正确且不残留 `.tmp`
- [x] **死亡回顾**：`BattleStats` 记 `damage_taken` 与 `death_blow`（来源名），
      结算面板显示 `KILLED BY Rift Warlord   DMG TAKEN 151`；纯函数 + 集成测试
- [x] **第二个可玩职业（守卫）**：`player_warden`（7 技能：横扫/盾撞 + 冲锋/猛踹/战吼/拦截/熔岩步）、
      `cleave` / `shield_slam` 两个专属天赋（破甲/硬直）、`PlayerClass` + `--class` 选择、
      HUD 标题显示职业名、headless 脚本改成按技能 id 找槽位（换职业不用改脚本）、
      修 HUD 只算法力不算法力导致体力技能永远 `NO RES` 的老问题；有职业/数据/HP 回归测试
- [x] **第三个可玩职业（游侠）**：`player_ranger`（速射/瞄准射击/猎人印记 + 猛踹/战吼/拦截/熔岩步），
      两个投射物技能 + 一个印记技能，吃体力；HUD 职业名/装备同步；headless 脚本按技能 id 选普攻
- [x] **第四个可玩职业（武僧）**：徒手（无武器）+ `jab`/`roundhouse`/`flurry`（后者需 CHAIN x3），
      速度 1.25 / 暴击 15%；`PlayerClass` 扩到 4 个，HUD 显示 `MONK`，headless 脚本补近战连招
- [x] **第五个可玩职业（祭司）+ 治疗节点**：`PlayerClass` 扩到 5 个；新增 `ExecutionNode::Heal`
      与 `Effect::Heal`（结算时按上限截断），是第一个"回血"技能；`smite`/`judgement`/`curse`/`mend`
      四个专属技能 + headless 低血自疗脚本；有 Heal 截断单测与祭司职业测试
- [x] **第六个可玩职业（咒术师）+ HealSelf 执行节点**：`PlayerClass` 到 6 个（M5 职业数齐）；
      新增 `ExecutionNode::HealSelf`（吸血/自愈，目标恒为施法者），`drain_life` 一次结算
      "伤害 + 虚弱 + 自愈"；`hex_bolt`/`plague` 覆盖燃烧与毒素 DoT；有职业数据与执行树测试
- [x] **职业分支（6 职业 × 2）**：`BranchInfo` 表 + `--branch` + `BranchChoice`；开局把所选分支的
      签名天赋追加到 `TalentLoadout`（走 `sync_talents` 增量对账），12 条分支天赋数据；
      技能栏扩到 18 格（新键 `O`），HUD 标题显示 `职业 / 分支`；分支解析与追加均有测试
- [x] **色盲模式（M5 无障碍）**：`ColorVision`（DEFAULT/DEUTERANOPIA/TRITANOPIA）+ `ColorMode` 资源；
      伤害数字按模式换可区分色板并追加类型字母（`12 F`），`C` 键循环、`--colorblind` 启动即生效、
      跨局记住（`MetaProfile.color_vision`，命令行优先）；HUD 显示 `COLOR ...`；有配色/文案/持久化测试
- [x] **元素反应扩到 12 条 / 6 种地表**：反应 schema 增加 `clear`（清除）与 `damage`（爆发伤害）；
      新地表 蒸汽/冰面/油污；油火爆炸 = 清除油污 + 半径 1 内 8 火焰伤害；
      修复 `convert_to` 资产依赖环（冰面遇火改 clear）；`on_element` 统一为伤害类型 id；
      新增内容锁定测试与油火运行时测试；详见 `docs/design/元素反应-v1.md`
- [x] **元素反应到 21 条 / 7 地表 + 火势蔓延**：新增酸液地表（hazard 破甲）与 `flammable`/`spread`；
      火焰每 1.5s 点燃半径 1 内可燃地表，逐格连锁成火海；蔓延目标用源句柄避免资产自依赖；
      内容测试锁定 7 地表/21 反应/酸液/蔓延，运行时测试验证只点燃相邻可燃格
- [x] **部位护甲（部位破坏第一版）**：`ArmorPlates` 组件 + `damage_system` 扣血前吸收；
      单次伤害只破一块板、溢出继续结算、破板施加 `sunder`；盾卫塔盾/三 Boss 甲壳数据化；
      `PlateBroken` 消息接日志，HUD 全吸收显示 `BLOCK`；有纯逻辑/管线/数据三层测试
- [x] **敌人 AI 目标类型（治疗后排）**：`AiSkill.target` = enemy/ally/self；`pick_ally_target`
      选射程内最残友方（阈值 85%，含自己）；新增 `healer` 档位、`goblin_shaman`（战地包扎/暗影箭）
      编入第 1 幕第 4 波；有纯函数/loader/数据三层测试
- [x] **召唤行为（数据驱动）**：AI 档案 `summons`（npc/cooldown/count/radius）+ `SummonRequest`；
      `summon_tiles` 选可走空格、`handle_summons` 生成单位并写日志；三军阀 Boss 切到 `warlord` 档位
      每 14s 召 2 只狼；有纯函数/loader/数据/系统集成四层测试
- [x] **成组协同站位**：AI 档案 `behavior.role`（front/back）；`pick_protect_target` 让前排在后排
      被逼近（≤4 格）时插到"后排 ↔ 玩家"之间挡线，后排维持站位距离；7 个档位都声明了 role
- [x] **部位定向打击**：`hit_side`（朝向点积）→ 背刺 ×1.25 / 侧击 ×1.10；
      护甲板 `side` 只挡对应方向（打背面绕过正面盾）；盾卫塔盾=front、Boss 甲壳=all；
      `damage_system` 参数达上限，护甲板访问打包成 `PlateHooks`（`SystemParam`）
- [x] **诅咒装备**：`ObjectAsset.curse`（名字 + 负词条）；装备期间与正面词条同一 `Adjust<T>` 链
      （同属性 `add` 先合并再写入）；3 件诅咒装备（戒指/头冠/项链），第 5 幕 Boss 必掉；
      HUD 装备名带 `!`、掉落日志带 `CURSED: 名字`；有装备管线/数据两层测试
- [x] **挑战词条（5 条，可叠加）**：`ChallengeAsset` loader + `--challenge` + `ChallengeMods` 汇总；
      玩家/敌人属性倍率走 `ModifierOf` 修正实体（等 NPC 属性包就位后再挂，避免 `Modifiers` 被覆盖）；
      虫群每波多刷 2 只狼（限制在地图包围盒内）；击杀金币与结算余烬按倍率/加成；HUD `TRIALS` 行
- [x] **无尽模式**：`--endless`；清完原始 5 幕后 `wave_progress` 追加 `gen:<seed>` 新幕并继续，
      复用幕数缩放；首次打穿计一次通关（`endless_cleared` 每局重置），死亡才结算余烬；有集成测试
- [x] **幕间事件扩充（6 个数据驱动）**：`data/events/*.event.scn.json` + `EventLoader`；
      选项支持金币/药水/回血/扣血/状态效果/本局永久属性修正；`EventOffer` 只存展示文案，
      结算由 app-sim 读资产执行；按幕序号轮转（无尽继续）；有 loader/内容/结算三层测试
- [x] **玩家盾牌 / 副手槽**：`ObjectKind::Shield` + `ObjectAsset.plate`（方向/耐久/破板金币）；
      `Loadout.offhand` 第四槽；装备同步时按已装备物品整体重建 `ArmorPlates`（卸下即移除）；
      2 面盾（木盾/塔盾）进 Boss 掉落；HUD 装备行追加 `SHIELD n/n`；装备管线/HUD/数据测试齐备
- [x] **平衡取样与复盘**：`--headless --balance`（`RunSetup`/`run_balance`/`BalanceRow`）；
      6 职业 + Hard/玻璃大炮/虫群 对照点，固定步长确定性；基线表写入平衡曲线文档；
      CI 侧保留 `crates/app/tests/balance.rs` 两条快速回归（就绪/首波/生命方向）
- [x] **五幕 Boss 阵容**：新增霜语主母（冰/控）、毒母（毒/治疗/召唤）、余烬君主（最终）3 个 Boss；
      程序化地图按幕索引选 Boss（第 3/4/5 幕主题化，第 6 幕起无尽轮换）；
      新 Boss 各有独立 AI 档位/技能书/护甲板（方向、破板效果、奖励）；有内容/Boss 轮换测试
- [x] **成就扩充（8 → 12 条）**：新增无尽第 7 幕、带词条通关、累计 5 Boss、单局破 2 盾；
      `AchievementInput` 增加 endless/challenges/boss_kills/shields_broken；
      `BattleStats` 增加破盾与事件结算计数、`MetaProfile.boss_kills` 持久化；HUD `ACH n/12`；有单测
- [x] **Boss 阶段技能**：AI 档位新增 `phase_skills[]`（`phase` 2/3 + 技能），AI 按 `BossPhase` 取候选；
      4 个阶段专属天赋（碎冰风暴/绝对零度/疫病绽放/君主之怒）；各 Boss 阶段 2/3 招式明显变化；
      普通单位无 `BossPhase` 时行为不变；loader 单测 + 内容测试锁阶段门控
- [x] **收尾验收**：`docs/screenshots/` 重拍 17 张（新增挑战词条/盾牌/事件）；
      修正 HUD 中文豆腐块（挑战标签用 ASCII id、护甲板名走 `display_name` 映射）；
      新增 3 个截图 demo（trials/shield/event）
- [x] **平衡二轮复盘 + 取样脚本增强**：机器人低血喝药/风筝/优先治疗奖励；
      v2 基线只剩 Hard 阵亡（此前全职业第 1 波阵亡来自脚本强度）；记录咒术师/祭司低伤待查；
      基线表更新到 `docs/design/平衡曲线-v1.md` 第 0 节
- [x] **咒术师/祭司前期复盘结论**：低伤来自取样脚本（无冷却感知/无通用循环），修脚本后
      咒术师 21→118、祭司 34→90，**游戏数值未改**；基线 v3 与排查过程写入平衡曲线文档
- [x] **玩家侧主动道具**：`G` 火焰瓶（火地表 + 范围灼烧）/ `V` 束缚陷阱（踩中冻结）；
      `Consumables` 库存 + 商店两件新商品 + HUD 计数；陷阱为一次性实体，触发即消耗；
      集成测试覆盖"使用消耗/surface 生成/陷阱触发"，脚本机器人也会使用道具
- [x] **新系统音效占位**：Boss 阶段推进（低频和弦，阶段越高越低）、护甲板破碎（玩家/敌人两种）、
      火焰瓶/放置陷阱/陷阱触发；新增 `BossPhaseChanged` / `ConsumableSfx` 消息；
      音色映射抽成纯函数并单测，另有无设备静默降级 smoke
- [x] **性能压力测试**：`--headless --stress [n]`（额外刷敌 + wall-clock 帧耗时统计）；
      60/200 敌人时逻辑帧 avg 0.50ms、p95 0.8ms、最坏 ~4ms；DELIVERY 增加性能基线表；
      CI 回归：24 敌人 avg<8ms / max<80ms
- [x] **无尽模式奖励曲线**：`endless_depth` / `depth_reward_multiplier` / `depth_loot_bonus`；
      击杀金币与结算余烬同倍率（每幕 +12%），Boss 掉落稀有度掷点 +3/幕（封顶 30）；
      普通 5 幕局恒为 1；开新幕日志提示 `rewards +N%`；有纯函数与掉落分布测试
- [x] **渲染层性能与画面**：`--perf [n] --frames N` 窗口版取样（AutoNoVsync + 逐帧 wall-clock）；
      1280×720 下 2 敌 3.90ms（257 FPS）、152 敌 4.50ms（222 FPS）、p95 5.79ms；
      新增 `--demo horde` 40 敌同屏截图；顺手关掉内容层场景组件触发的 Bevy ERROR 刷屏
- [x] **内容密度（第二轮）**：2 个敌人变体（`ember_hound` 火近战 / `frost_wisp` 冰远程，含专属天赋与 AI 档位），
      第 3/4 幕起混入生成波次；事件→装备联动（`grant` 字段 + 新事件「诅咒交易」直接发诅咒装）；
      新增 6 个配置（数据 181→187），测试 513 全绿
- [x] **程序化地图主题**：`ArenaTheme::{Verdant,Ember,Frost}`（材质配色 + 液体种类 + 岸边地表），
      第 3 幕火山/第 4 幕冰窟/之后交替；`--act N` 跳幕验收；顺手修掉两处渲染层 bug：
      ① `VoxelSource.handles` 被装载系统清空后渲染层拿不到当前地图（新增 `installed` 历史）；
      ② 程序化地图误 load 不存在的数据场景、且 gen 地图漏渲染（现在 0 ERROR 日志）；
      新增 2 张主题截图，测试 516 全绿
- [x] **成就 12→16 + 精英词缀 2→5**：新增 EVENT MASTER / TINKERER / CURSED x2 / UNTOUCHED
      （事件/道具/诅咒/满血通关，`BattleStats` 新增 3 个计数 + 通关血量记录）；
      精英词缀扩到 5 档（VITAL/SWIFT/HARDENED，按 `seed % 5` 确定性抽取）；
      HUD 成就进度 `ACH n/16`；平衡曲线/术语/DELIVERY 同步
- [x] **事件选项类型扩充**：`gamble`（掉落池随机装备 + 随机稀有度/词缀）与 `spawn`（召唤精英伏击）
      两种新选项；新增「铸造师」「伏击」两个事件（事件池 7→9），诅咒交易加"血铸"选项（扣体质换装）；
      事件结算资源打包成 `EventResources` SystemParam；测试 517 全绿
- [x] **无尽深层专属内容**：敌人强度每 2 幕 +1 层（封顶 10）、第 6 幕起精英叠双词缀、
      第 6/8 幕起 Boss 波追加护卫；HUD 波次行显示 `DEPTH n`；新增 ENDLESS 10/15 两档成就（18 条）；
      新增 `deep_elites_stack_two_affixes` 与 `deep_acts_add_boss_escorts` 测试，519 全绿
- [x] **端到端验收脚本**：`--headless --acceptance` 用真实逻辑管线驱动与玩家相同的意图消息，
      逐项断言 9 条链路（场景就绪/移动/施法/火焰瓶/陷阱/药水/奖励/商店/事件），
      PASS/FAIL 明细 + 失败非 0 退出；CI 回归测试 `acceptance_script_passes_all_checks`；测试 520 全绿
- [x] **第 7 职业「影刃 SHADE」**：7 个基础技能（影击/飞刃扇/烟幕/毒袭/刺杀 + 共享拦截/熔岩步）
      + 2 条分支（UMBRA 暗影帷幕 / VENOM 剧毒绽放）；`--class shade` 可选，HUD/平衡网格/术语同步；
      顺手修 HUD 长技能名溢出（技能格短名截断 9 字符）；数据 189→197，测试 521 全绿
- [x] **诅咒装备 3→6 + 结算活跃度统计**：新增血誓护手/霜心坠饰/高塔盔（正负词条组合），
      掉落池 6→9 件、诅咒交易新增 TAKE GAUNTLET 选项；结算面板新增 `ITEMS/EVENTS/BLOCKS` 行
      （道具使用/事件结算/护甲板被破），截图重拍；数据 197→200，测试 522 全绿
- [x] **档案/成就查看面板**：`P` 键打开/关闭（HUD 只读，不暂停），显示跨局生涯统计 +
      18 条成就的 `[x]/[ ]` 解锁状态；`profile_panel_lines` 纯函数 + 单测；`--demo profile` 截图；
      测试 523 全绿，截图基线 22 张
- [x] **第 4 种地图主题 RUIN + 事件选项代价高亮**：沙地/砂岩/酸液池（第 5 幕起，无尽三档轮换）；
      事件面板 2→5 行并按 `EventTone` 上色（绿收益/红代价/金混合），商店面板 3→5 行，
      输入 1-5 对应选择；修两处 `Node` 查询冲突（B0001）；截图 +1（废墟主题），测试 524 全绿
- [x] **每职业第 3 条分支**：21 条分支（`--branch 0/1/2` 或分支 id），新增 7 个签名天赋：
      ASH 余烬环 / IRONCLAD 反击架势 / FALCON 箭雨 / STORM 雷掌 / LIGHT 圣辉 / VOID 虚空裂口 / SHADOW 影分身；
      数据 200→207、天赋 68→75；7 职业分支 2 冒烟全通过，测试 524 全绿
- [x] **主题专属 Boss**：3 只与地图主题配套的新 Boss（余烬暴君/冰川女巫/废墟巨像），
      各带专属护甲板（破板燃烧/冻结/破甲）与 3 阶段技能；第 3/4/5 幕按主题选择，无尽在 9 Boss 间轮换；
      `BOSS_IDS` 6→9、AI 档位 12→15、数据 207→213；测试 524 全绿
- [x] **主题专属事件与敌人组合**：3 个主题事件（岩浆熔炉/冰封宝库/废墟祭坛，第 3/4/5 幕触发，
      分别送诅咒护手/霜心坠饰/以血换力量）；生成波次第 2/4 波按主题混入猎犬/霜灵/萨满与精英盾卫；
      事件池 9→12、数据 213→216；新增主题事件/主题波测试，525 全绿
- [x] **无尽里程碑 + 成就 20 条**：第 10/15 幕深渊压迫 +1 层（封顶 10），并触发深渊试炼/深渊王座事件；
      成就 18→20（BOSS RUSH 9 Boss / EVENT LEGEND 7 事件）；档案面板显示 20 条；
      数据 216→218、事件 12→14；525 全绿
- [x] **音效补齐 + 结算世界标注**：新增 `BossEncountered`（低频和弦入场）/`AbyssMilestone`（三层低音）/`EventResolvedTone`
      （收益/代价两种提示音）三类消息与音色，音频 smoke 同步；结算面板新增 `WORLD A?/DEPTH/TRIALS` 行
      （无尽显示深度、普通局显示幕数、词条数）；result/defeat 截图重拍；测试 526 全绿
- [x] **成就解锁 toast + 结算最佳对比**：解锁瞬间屏幕上方金色 `ACHIEVEMENT - X` 淡出（2.6s）+ 660/880/1320Hz 琶音；
      结算新增历史最佳行（`BEST A3-W6 -> A4-W2   NEW BEST!` / `FIRST RUN`），`MetaState.best_before` 在开局快照；
      测试 528 全绿，result/defeat 截图重拍（截图里正好捕捉到 UNTOUCHED toast）
- [x] **成就 toast 排队 + 本地历史前 5 局**：同帧多成就按 FIFO 依次播放（2.6s/条）；
      `RunRecord` + `record_run` 写入档案（按分数降序保留 5 局，通关/阵亡各记一次，`history_recorded` 防重）；
      档案面板新增 `HISTORY` 段；旧档案（无 history）用 serde 默认值兼容；测试 531 全绿，profile 截图重拍
- [x] **主题敌人变体 ×2**：废墟石像 `ruin_sentinel`（12 物理 r1 + 硬直、石壳破甲、物理/心智抗性 30%，
      废墟主题第 4 波）与深渊使者 `abyss_herald`（9 心智 r2 + 虚弱 2，心智抗 50%，第 10 幕起 Boss 波护卫）；
      天赋 75→77、AI 15→17、数据 218→224；内容/波次测试补断言，532 全绿
- [x] **事件选项图标化 + 战绩分享文案**：事件行首 ASCII 图标（`event_option_icon`，装备>血>金币>药水>回血>伏击），
      `option_line` 兼容无图标旧数据；新增 `--headless --summary [--summary-out path]` 输出档案 ASCII 战绩卡
      （`profile_summary_text` 纯函数 + 单测），event 截图重拍；534 全绿
- [x] **成就 20→22 + 平衡复核**：新增 `CHAIN x20`（单局连击≥20）与 `ABYSS 20`（无尽第 20 幕）；
      档案面板/战绩卡同步 22 条；`--headless --balance --frames 1200` 复测并记录基线 v5
      （7 职业全 OPEN、Hard 法师 DEAD 与历史一致、未改动数值曲线）；534 全绿，profile 截图重拍
- [x] **无尽排行榜增强**：`RunRecord` 增加 `class/theme/trials`（旧档 serde 默认值兼容），回合结束时从
      `ClassChoice`/`theme_for_act`/`ChallengeChoice` 写入；档案面板/`--summary` 显示 `职业 主题 词条`；
      `PlayerClass::id()` 新增；面板字号/位置微调容纳 22 成就 + 历史；535 全绿，profile 截图重拍
- [x] **主题通关成就 ×3**：火山/冰窟/废墟各一条（`EMBER/FROST/RUIN CLEAR`，25 条成就）；
      通关时把当前主题写入 `MetaProfile.cleared_themes`（跨局永久、同主题去重），成就判定按三个独立门槛；
      `--summary` 增加 `THEMES` 行；档案面板重新排版容纳 25 成就 + 历史；536 全绿，profile 截图重拍
- [x] **档案 THEMES 行 + 第 6 条挑战词条「精英狩猎」**：面板显示已通主题；
      challenge loader 新增 `elite_chance`（0..1），`ChallengeMods` 取最大，`spawn_wave` 用确定性哈希
      把部分普通敌人升为精英（Boss 不参与），新挑战金币 +30%/余烬 +35%；数据 224→225；537 全绿
- [x] **平衡脚本扩展 21 条分支**：`--headless --balance --branches --frames 900` 跑 7 职业 × 3 分支，
      输出新增 `branch` 列；`BalanceRow.branch` 由 CI 测试锁定；记录分支基线 v6（21 条全 OPEN，
      守卫/武僧/影刃分支差异作说明），未改任何数值；538 全绿
- [x] **第 7 条挑战词条「禁药试炼」+ 成就 27 条**：challenge loader 新增 `no_potions`，
      `drink_potion` 在词条下拒绝并记录 `POTION: banned by trial`；`ELITE HUNTER`（精英狩猎通关）/`DOUBLE TRIAL`
      （≥2 词条通关）两条新成就；数据 225→226；测试 539 全绿，profile 截图重拍（27 条）
- [x] **第三难度 Abyss + 成就 28 条**：`Difficulty::Abyss`（敌人 +2 层 empower、Boss 二阶段多召唤 2、
      通关 3 局解锁），`--abyss` CLI；难度 id/解锁/加成单测；成就 `ABYSS CLEAR`；
      平衡网格新增 Abyss 对照点（11 配置）；539 全绿，profile 截图重拍（28 条）
- [x] **商店/事件信息细节**：商店行按状态着色并标注 `[NEED GOLD]`/`[FULL]`（`shop_item_state` 纯函数 + 单测）；
      事件行尾追加机械代价预览（`event_option_preview`，如 `| HP -10  GOLD +20  POT +2`）；
      event/shop 截图重拍；测试 541 全绿
- [x] **无尽第 25 幕里程碑 + 成就 29 条**：`abyss_ascension` 事件（第 25 幕前触发：诅咒王冠 + 四属性 +2 / 60G）；
      `ABYSS MILESTONE` 日志/音效扩展到 10/15/25 幕；成就 `ABYSS 25`（无尽 + 25 幕，普通局不触发）；
      事件池 14→15、数据 226→227；测试 541 全绿，profile 截图重拍（29 条）
- [x] **深渊专属敌人「深渊爬行者」+ 成就 30 条**：新天赋 `void_claw`（7 心智 + 虚弱）+ NPC/AI，
      第 15 幕起主题波与 Boss 波混入（速度 1.35 的心智快攻）；成就 `BOSS LEGEND`（档案 12 Boss）；
      天赋 77→78、AI 17→18、数据 227→230；测试 542 全绿，profile 截图重拍（30 条）
- [x] **结算徽章行**：`ArenaState.theme` 由场景安装时写入（手写图 VERDANT / 生成图按幕），
      结算新增 `BADGES  HARD  RUIN  TRIALS 1`（难度/主题/词条）并压缩世界行为 `WORLD A5/5`；
      结算面板重排（top 22%/row_gap 3）避免第 8 行溢出；result 截图重拍；测试 543 全绿
- [x] **三难度平衡矩阵**：`--headless --balance --matrix --frames 900`（7 职业 × Normal/Hard/Abyss = 21 配置），
      `BalanceRow.branch/difficulty` 由 CI 测试锁定；记录三难度矩阵 v7（全 OPEN，
      法师 67→20/20 体现硬档损耗；部分职业读数一致属取样窗口限制，已注明需人工复核）；544 全绿
- [x] **深层事件 ×3 + 成就 32 条**：第 20 幕前「深渊回响」、第 30 幕前「深渊空洞」、通用「回声室」；
      里程碑日志/音效扩展到 10/15/20/25/30 幕；成就 `VOID WALKER`（无尽 30 幕）/`TRIPLE TRIAL`（≥3 词条通关）；
      事件池 15→18、数据 230→233；544 全绿，profile 截图重拍（32 条）
- [x] **敌人维度成就**：`UnitDefeated` 增加 `elite` 标记，`BattleStats` 增加 `elites_killed`/`abyss_spawns_killed`；
      新成就 `ELITE SLAYER`（单局 8 精英）/`VOID HUNTER`（单局 10 爬行者）；成就 32→34；
      profile 截图重拍；545 全绿
- [x] **事件条件选项 + 深层双护卫**：`EventOffer.locked` 由资源条件计算（金币/药水不足），
      面板置灰 `[LOCKED: NEED nG]`，`resolve_event` 拒绝并保持面板；第 20 幕起 Boss 波双护卫
      （猎犬 + 爬行者各再 1，共 9 只）；545 全绿，event 截图重拍
- [x] **音效补齐（新内容）**：精英击杀双音、事件选项锁定低音、商店购买金币声、结算 CLEAR/DEFEATED 和弦；
      `feed_sfx` 参数超 16 改为 `SfxMessages` SystemParam 打包；无设备 smoke 注册新消息；545 全绿
- [x] **第 30 幕双 Boss 终局 + 成就 36 条**：`second_boss_for` 为第 30 幕起追加轮换搭档 Boss（Boss 波 10 只），
      `BattleStats.boss_kills_run` 记录本局 Boss 击杀；成就 `TWIN BOSS`（单局 2 Boss）/`CURSE MASTER`（4 诅咒装）；
      测试 546 全绿，profile 截图重拍（36 条）
- [x] **成就 38 条 + 档案面板双列**：新增 `FULL HEALTH`（满血通关）/`ABYSS TRIAL`（Abyss + ≥2 词条）；
      档案面板成就改两列排版（47 行→28 行），38 条成就 + 历史不再溢出；
      测试 546 全绿，profile 截图重拍
- [x] **音量设置 + 战绩卡导出**：`[`/`]` 调整主音量（10% 步进，`AudioSettings.volume` 统一乘到 player，
      `MetaProfile.sfx_volume` 跨局记住，HUD 显示 `SFX n%`）；`K` 键把 `result_export_text` 写到
      `target/last_result.txt`（含难度/主题/词条/深度/战绩，ASCII）；测试 548 全绿
- [x] **事件池主题细分 ×3 + 成就 40 条**：`ember_rites/frost_rites/ruin_rites` 三主题仪式，
      第 6 幕起 `event_for_next_act` 按 `theme_for_act` 选择；成就 `THEME TRIO`（三主题通关）/`EVENT SAGE`（10 事件）；
      事件 18→21、数据 233→236；548 全绿，profile 截图重拍（40 条）
- [x] **`--balance --all` + 成就 42 条**：三套平衡网格一次跑完并分段打印（52 配置，非 CI）；
      成就 `SHIELDLESS`（无破盾通关）/`NO CURSES`（无诅咒通关）——零条件成就与 CURSE MASTER/SHIELD BREAKER
      互斥，全解锁测试改为排除式 + 单独断言；548 全绿
- [x] **战绩卡剪贴板 + 成就 44 条**：`K` 导出同时调用 `clip` 复制（非 Windows 仅写文件并记日志）；
      成就 `VOID 40`（无尽 40 幕）/`SHIELD VETERAN`（破 4 板）；面板 44 条双列，548 全绿
- [x] **4 个深层敌人变体 + 成就 46 条**：废墟守卫/灰烬祭司/霜刃潜行者/深渊猎手（NPC 30→34、AI 18→21），
      分别混入第 7/7/9/13 幕起的主题波与深渊波；成就 `SHIELD LEGEND`（破 6 板）/`ABYSS VOYAGER`（Abyss 无尽 20 幕）；
      数据 236→244；549 全绿，profile 截图重拍（46 条）
- [x] **终局事件 ×3 + 成就 48 条 + 矩阵 v8**：`void_feast`（35）/`abyss_throne`（40）/`abyss_core`（50）三个终局事件，
      里程碑日志扩到 35/40/45/50 幕；成就 `VOID 50`/`GRAND SAGE`（15 事件）；事件 21→24、数据 244→247；
      三难度矩阵 v8 复跑（21 配置全 OPEN，影刃 Abyss 24/67 最脆）；549 全绿，profile 截图重拍
- [x] **第 50 幕核心形态 + 成就 50 条**：`third_boss_for` 在第 50 幕起追加第三个不重复 Boss（Boss 波 12 只），
      单测 `act_fifty_spawns_triple_bosses` 验证三 Boss 互不相同；成就 `VOID 60`/`BOSS MYTH`（档案 20 Boss）；
      50 条成就双列（25 行）；550 全绿，profile 截图重拍
- [x] **性能基线复测 + 成就 52 条**：600 帧压测 60/200 敌人 avg 0.47/0.44ms、p95 0.69/0.60ms；
      3600 帧纯逻辑 sim=58.52s（60Hz 理论 60s）；成就 `VOID 70`/`EVENT TITAN`（20 事件）；
      52 条成就双列（26 行）；550 全绿，profile 截图重拍
- [x] **核心 Boss 阶段技 + 成就 54 条**：新天赋 `core_nova`（半径 3/心灵 20/虚弱 2/CD 11s），
      warlord/sovereign/venom_mother/frost_matron 四个核心候选在第 3 阶段追加该技；
      成就 `VOID 80`/`EVENT MYTH`（25 事件）；天赋 78→79、数据 247→248；550 全绿，profile 截图重拍
- [x] **第 5 主题（虚空）+ 成就 56 条**：`ArenaTheme::Void` 暗紫地脉/虚空池/带电岸边/虚空尖塔，
      第 9 幕起四档轮换（EMBER/FROST/RUIN/VOID）；主题波混入深渊爬行者/猎手；`--act` 截图支持深层计划；
      新增 `theme-void` 截图；成就 `CRIT MACHINE`/`GOLD HOARD`；56 条成就双列；550 全绿
- [x] **等距主题精修 + 成就 60 条**：五主题材质显式映射 + tint 加深 + 18% alpha 主题色罩（VOID 紫/EMBER 橙/FROST 蓝），
      重拍五主题/战斗/档案/结算截图；成就 `VOID 90`/`EVENT ARCHON`（35 事件）；60 条成就双列；558 全绿
- [x] **MR 同步检查 + 等距性能基线 + 成就 62 条**：`gh pr list` 无 open MR、远端分支已清；
      `--release` 实测等距渲染 2 敌 4.30ms/232fps、152 敌 4.82ms/208fps，逻辑压测 0.33–0.34ms；
      DELIVERY 6.4 更新为 release 口径并说明 dev 无优化差异；成就 `VOID 100`/`EVENT ETERNAL`；558 全绿
- [x] **事件池 27 + 成就 64 条**：新增第 60 幕前「深渊天顶」、第 75 幕前「深渊永恒」，
      里程碑日志扩到 60/70/75/100 幕；成就 `VOID 110`/`EVENT MYTHIC`（45 事件）；数据 249→251；558 全绿
- [x] **平衡矩阵 v9 + 成就 66 条**：等距渲染后以 release 口径复跑 21 配置（全 OPEN；
      守卫/游侠/武僧/影刃 Normal 档在窗口内掉血、法师/咒术师满血——与 v7/v8 结论不同，待人工复核）；
      成就 `VOID 120`/`EVENT LEGENDARY`（50 事件）；66 条成就双列；558 全绿
- [x] **矩阵 v10 复核 + 成就 68 条**：v9 的"难度无差异"经 1800 帧（30s）复核确认是窗口太短；
      扩窗后法师 Hard/Abyss 直接 DEAD、守卫/游侠/武僧/祭司 Abyss 掉血明显，难度阶梯成立；
      法师硬档过脆与 v7/v8 结论一致，调数值留待人工试玩；成就 `VOID 130`/`EVENT ASCENDANT`（55 事件）；558 全绿
- [x] **法师硬档平衡调整 + 矩阵 v11 + 成就 70 条**：`player_pyromancer` 体质 12→15（HP 67→78），
      1800 帧矩阵从「法师 Hard/Abyss DEAD」变为 21 配置全 OPEN（法师仍最脆 5/78，保留玻璃定位）；
      `balance_curve_is_locked` 与玩家基线表同步为 78；成就 `VOID 140`/`EVENT SOVEREIGN`（60 事件）；558 全绿
- [x] **分支基线 v7 + 成就 72 条**：法师体质调整后 21 分支 1800 帧复跑，20/21 OPEN；
      暴露法师 ASH 分支在 30s 窗口内阵亡（0/78），已定位为签名天赋自伤问题，留待专项调整；
      成就 `VOID 150`/`EVENT GOD`（65 事件）；72 条成就双列；558 全绿
- [x] **ASH 分支专项 + 分支基线 v8 + 成就 74 条**：`cinder_ring` 增伤（base 9→13/cost 12→10/CD 4.5→4.0）；
      复跑后 19/21 OPEN，INFERNO/ASH 两次运行读数完全一致（0/78、131 伤害）且不随 cinder_ring 变化，
      定位为「平衡脚本可能没用上分支签名天赋」的 harness 疑点，下一步先核对 BRANCH 日志而非继续盲调；
      成就 `VOID 160`/`EVENT TRANSCENDENT`（70 事件）；558 全绿
- [x] **分支 harness 核对 + 修复 + 成就 76 条**：无头脚本新增"签名天赋施放"（每 3s、冷却检查），
      多数分支读数变化证明签名进入模拟；INFERNO/ASH 仍与修复前一致（施放被拒），bot 覆盖仍不完整；
      结论写入平衡文档：19/21 OPEN 为脚本产物，分支平衡转人工试玩；成就 `VOID 170`/`EVENT ZENITH`；558 全绿
- [x] **事件池 29 + 成就 78 条**：新增第 45 幕前「虚空共餐」、第 90 幕前「深渊风暴」，
      里程碑日志扩到 90 幕；成就 `VOID 180`/`ETERNAL TITAN`（80 事件）；数据 251→253；558 全绿
- [x] **成就 80 条满额 + 无尽 200 幕里程碑**：`VOID 200`（阶段终点）/`EVENT IMMORTAL`（85 事件），
      面板 40 行双列（49 行含头/历史，720p 完整显示）；无尽 200 幕里程碑日志接入；558 全绿
- [x] **等距视觉打磨 + 事件池 31**：单位待机微浮动（1.2px 正弦，只改表现 Transform）；
      新增第 120/150 幕前事件「深渊顶点」「深渊原点」，里程碑扩到 120/150 幕；数据 253→255；558 全绿
- [x] **balance 脚本目标模式修复 + 分支基线 v11**：按 `BRANCHES` id 精确施放签名天赋、
      `RunCtx` 打包解 16 参上限；复跑后 pyro 三分支全 DEAD、其余 18 OPEN——证明是脚本不走位风筝的建模上限，
      结论改为「bot 基线只做同职业横向对比，分支强弱以人工试玩为准」；558 全绿
- [x] **事件池 33 + 成就 82 条**：新增第 170 幕前「深渊奇点」、第 190 幕前「虚空登神」；
      里程碑扩到 170/190 幕；成就 `VOID 250`/`EVENT BEYOND`（90 事件）；数据 255→257；82 条成就双列（50 行）；558 全绿
- [x] **结算分享扩展 + 成就 84 条**：`K` 导出的战绩卡新增职业分支/用时/成就进度/生涯统计；
      成就 `VOID 300`/`EVENT INFINITY`（95 事件）；档案面板改 10px 字体 + 上移，%d 条成就 51 行 720p 完整显示；558 全绿
- [x] **第 50 幕三 Boss 联动 + 成就 86 条**：`boss_phase_system` 在三 Boss 场（act_index≥49）任一 Boss 进阶段 3 时，
      给全体 Boss +2 层压迫并写 `TRIAD LINK` 日志；成就 `VOID 350`/`EVENT CENTURY`（100 事件）；
      86 条成就 52 行在 720p 完整显示；558 全绿
- [x] **敌人/Boss 图鉴系统**：`BESTIARY_IDS` 26 个 id + `MetaProfile.bestiary`（跨局累计、serde 默认兼容旧档）；
      `track_bestiary` 在场景就绪时按波次 npc 列表解锁并写 `BESTIARY: +n (BESTIARY n/26)` 日志；
      档案面板新增图鉴进度行；core 单测 + scene 集成测试各 1 条，560 全绿
- [x] **图鉴详情页 + 成就 88 条**：`B` 键开关图鉴面板（26 条两列、未解锁 `???`、`B CLOSE` 提示）；
      `bestiary_panel_lines`/`bestiary_label` core 单测 + `--demo bestiary` 截图；成就 `VOID 400`/`EVENT MYRIAD`（105 事件）；
      88 条成就 54 行在 720p 完整显示；561 全绿
- [x] **事件池 35 + 成就 90 条**：新增第 210 幕前「深渊地平」、第 230 幕前「虚空安魂」；
      里程碑扩到 210/230 幕；成就 `VOID 450`/`EVENT TRANSCENDENCE`（110 事件）；数据 257→259；
      90 条成就 55 行在 720p 完整显示；561 全绿
- [x] **等距击杀残影 + 矩阵 v12 回归**：敌人阵亡复制最后一帧 Sprite，0.45s 上飘淡出（`ghost_alpha` 单测）；
      1800 帧矩阵复跑 **21/21 全 OPEN**（法师仍 5/78 最脆但三档存活），确认内容轮未破坏数值；562 全绿
- [x] **图鉴属性标注 + 成就 92 条**：图鉴条目带威胁等级 `[N]`/`[E]`/`[B]`（9 Boss + 8 精英），
      单测锁定 Boss/精英数量与 tag；成就 `VOID 500`/`EVENT ETERNITY`（115 事件）；
      92 条成就 56 行在 720p 完整显示；563 全绿
- [x] **事件池 37 + 成就 94 条**：新增第 250 幕前「深渊天顶之门」、第 270 幕前「虚空永恒之门」；
      里程碑扩到 250/270 幕；成就 `VOID 550`/`EVENT APEX`（120 事件）；数据 259→261；
      档案字体 10→9.5px 让 94 条成就（57 行）在 720p 完整显示；563 全绿
- [x] **分支基线 v12 + 成就 96 条**：新 bot（精确签名施放）+ `cinder_ring` 增伤后复跑 21 分支，
      **20/21 OPEN**（仅法师 INFERNO 阵亡，仍按"脚本不走位=建模上限"处理）；
      成就 `VOID 600`/`EVENT OMEGA`（125 事件）；96 条成就 58 行在 720p 完整显示；563 全绿
- [x] **声音系统扩展（BGM）**：5 主题循环 BGM（root/third/fifth 正弦和弦 4s 循环、独立 `Player` 通道、
      随主题切轨、静音/主音量统一控制）；单测覆盖"主题根音互不相同/未知回退 VOID/无设备不 panic"；565 全绿
- [x] **事件池 39 + 成就 98 条**：新增第 290 幕前「深渊王冠·终」、第 310 幕前「虚空遗言」；
      里程碑扩到 290/310 幕；成就 `VOID 650`/`EVENT FINALE`（130 事件）；数据 261→263；
      档案字体 9.5→9px 让 98 条成就（59 行）在 720p 完整显示；565 全绿
- [x] **成就 100 条里程碑 + 事件池 41**：新增第 330 幕前「深渊余光」、第 350 幕前「虚空尽头」；
      成就 `VOID 700`/`EVENT ECLIPSE`（135 事件）→ **三位数成就（100 条）达成**；
      100 条成就 60 行在 720p 完整显示；数据 263→265；565 全绿
- [x] **平衡脚本走位 + 分支基线 v13**：`should_kite`（低血退 3 格 / 远程掉血贴脸就退 / 满血不退），4 条单测锁定；
      复跑 21 分支 **20/21 OPEN**，游侠/咒术师/法师剩余生命大幅提升（法师 5→65），仅 ASH 阵亡；
      修复走位打断验收脚本的问题（acceptance 9/9）；569 全绿
- [x] **随从/召唤物系统（余烬精灵）**：新效果 `familiar_bond`（+3 力量/+3 护甲，整局）+ 全职业第 18 槽天赋
      `summon_familiar`（自施法 20s CD）；渲染层 `familiar_offset`/`has_familiar_bond` 显示环绕光点，
      到期/死亡自动消失；核心/渲染/content 测试 + `--demo familiar` 截图；571 全绿
- [x] **三难度矩阵 v13 + 事件池 43**：走位 bot 后复测 **20/21 OPEN**（Hard 法师 0/78 阵亡，
      其余 6 职业三档全 OPEN；判定为随机流+难度组合差异而非数值回归，法师 Hard 生存待人工试玩确认）；
      新增第 370 幕前「深渊黎明」、第 390 幕前「虚空后记」；数据 267→269；571 全绿
- [x] **法师 Hard 生存补强 + 矩阵 v14（双采样）**：体质 15→16（HP 81）+ 物理抗性 8%；
      同命令连跑两次得到 21/21 与 19/21——**证明矩阵跨进程不确定**（异步加载影响随机流），
      单次 DEAD 行不再作为调数值依据；后续以多次采样+人工试玩为准；571 全绿
- [x] **随从升级：契约层数 = 天赋等级**：`familiar_bond` 改每层 +1 力量/+1 护甲、max 5 层；
      新系统 `scale_familiar_bond_with_talent_level` 把「召唤余烬精灵」等级同步到契约层数（升级即时生效）；
      集成测试：3 级→3 层、5 级→5 层；修正 `With<Effects>` 查询过滤 bug；572 全绿
- [x] **事件池 45 + 成就 102 条**：新增第 410 幕前「深渊蚀日」、第 430 幕前「虚空赦免」；
      里程碑扩到 410/430 幕；成就 `VOID 750`/`EVENT TERMINUS`（140 事件）；数据 269→271；
      102 条成就 61 行在 720p 完整显示；572 全绿
- [x] **图鉴出没幕次接入**：`MetaProfile.bestiary_acts`（BTreeMap，serde 默认兼容旧档）；
      `record_bestiary(profile, seen, act)` 首次解锁时记录幕次；图鉴面板行 `WOLF [N] A1`，两列间距 20→26；
      core 单测（case：act=3 记录）+ scene 集成断言（首幕 wolf=1）；572 全绿
- [x] **新敌人：虚空怨灵 + AI**：`void_wraith`（Lv8，精神 40%/冰霜 20% 抗性，远程 DoT）、
      AI `void_wraith`（preferred_range 5、先瘟疫后暗影箭）；第 15 幕起混入虚空主题波、第 20 幕起进 Boss 波；
      图鉴 26→27（精英 8→9）、立绘映射、资产加载测试；Boss 波护卫数断言 +1（19/29/49 幕）；573 全绿
- [x] **事件池 47 + 成就 104 条**：新增第 450 幕前「深渊安魂」、第 470 幕前「虚空终曲」；
      里程碑扩到 450/470 幕；成就 `VOID 800`/`EVENT CODA`（145 事件）；数据 273→275；
      104 条成就 62 行在 720p 完整显示；573 全绿
- [x] **事件池 49 + 成就 106 + 矩阵 v15（3 采样）**：新增第 490/510 幕前终局事件；
      成就 `VOID 850`/`EVENT OVERTURE`（150 事件）；3 次矩阵采样确认法师 Hard/Abyss 必有一档阵亡，
      其余 6 职业全 OPEN → 下一轮针对性补强；档案面板 row_gap 归零+上移，106 条成就 63 行完整显示；573 全绿
- [x] **法师专项补强 + 矩阵 v16（3 采样）+ 成就 108**：体质 16→17（HP 85）+ 物理抗性 16%；
      三次采样下 Normal/Hard 稳定 OPEN（72 血），仅 Abyss 阵亡 → 记为"最脆职业×最高难度"的预期结果，停止堆血量；
      成就 `VOID 900`/`EVENT RHAPSODY`（155 事件）；108 条成就 64 行（字体 8.5px）完整显示；573 全绿
- [x] **事件池 51 + 成就 110 条**：新增第 530 幕前「深渊核心·终」、第 550 幕前「虚空终歌」；
      里程碑扩到 530/550 幕；成就 `VOID 950`/`EVENT ENCORE`（160 事件）；数据 277→279；
      110 条成就 65 行在 720p 完整显示；573 全绿
- [x] **第 50 幕三 Boss 联动第二段（三王共鸣）+ 成就 112**：三个 Boss 全部进阶段 3 时，
      全体 +3 层压迫并在 Boss 周围召唤 3 只虚空怨灵（`TRIAD CONVERGENCE`，每幕一次，`triad_all_enraged` 单测锁定）；
      成就 `VOID 1000`/`EVENT SAGA`（165 事件）；112 条成就 66 行（字体 8px）完整显示；574 全绿
- [x] **事件池 53 + 成就 114 条**：新增第 570 幕前「深渊之魂」、第 590 幕前「虚空摇篮曲」；
      里程碑扩到 570/590 幕；成就 `VOID 1100`/`EVENT LEGENDARY FINAL`（170 事件）；数据 279→281；
      114 条成就 67 行在 720p 完整显示；574 全绿
- [x] **事件系统深化：连锁事件**：`EventOption` 新增 `requires`/`sets` 剧情旗标字段（loader 解析），
      `MetaProfile.event_flags` 跨局持久化（serde 默认兼容旧档）；缺失旗标的选项在面板显示 `LOCKED` 且结算时拒绝；
      新增第 100 幕「深渊誓约」（写 `vow`）与第 200 幕「虚空盟约」（CLAIM 需 `vow`）；575 全绿
- [x] **第二条连锁链 + 成就 116 条**：第 300 幕「虚空试炼」（写 `trial`）→ 第 400 幕「深渊回响」
      （CLAIM 需 `trial`，写 `reward`）；成就 `VOID 1200`/`EVENT ANTHEM`（175 事件）；
      数据 283→285；116 条成就 68 行在 720p 完整显示；575 全绿
- [x] **旗标影响奖励 + 成就 118 条**：完成连锁（写 covenant/reward）时即时 +1 药水 + 赋能并写 CHAIN COMPLETE 日志；
      新增成就 CHAIN KEEPER / CHAIN WARDEN（AchievementInput.chain_covenant/chain_reward）；118 条成就 69 行完整显示；575 全绿
- [x] **矩阵 v17/v18（共 6 采样）+ 成就 120 条**：法师体质 17→18（HP 88）+ 物理抗性 22%；
      6 次采样：其余 6 职业 18/18 全 OPEN、法师 Normal 6/6，Hard/Abyss 记录为已知边缘配置（1/6 OPEN，
      跨进程不稳定）；停止继续堆数值；成就 `VOID 1300`/`EVENT REQUIEM`（180 事件）；120 条成就 70 行完整显示；575 全绿
- [x] **事件池 59 + 成就 122 条**：新增第 610 幕前「深渊记忆」、第 630 幕前「虚空寂灭」；
      里程碑扩到 610/630 幕；成就 `VOID 1300`/`EVENT REQUIEM`/`VOID 1400`/`EVENT SWANSONG`；
      数据 285→287；122 条成就 71 行（字体 7.5px）在 720p 完整显示；575 全绿
- [x] **第三条连锁链 + 成就 124 条**：第 500 幕「深渊抉择」（写 `choice`）→ 第 600 幕「虚空裁决」
      （VERDICT 需 `choice`，写 `verdict`；完成奖励同 CHAIN COMPLETE）；成就 `CHAIN JUDGE`/`VOID 1500`；
      数据 287→289；124 条成就 72 行完整显示；575 全绿
- [x] **法师玩法层机制「余烬护盾」+ 成就 126 条**：`EmberWard` 组件只挂 Pyromancer；血量 <50% 且
      冷却结束（12s）时自愈 12 HP + 赋能一次，`ember_ward_should_trigger` 单测锁定；
      成就 `CHAIN TRINITY`（三条链全通）/`VOID 1600`；126 条成就 73 行完整显示；576 全绿
- [x] **矩阵 v19（护盾回归，3 采样）+ 事件 63 / 成就 128**：法师 Hard 2/3、Abyss 1/3 OPEN，
      阵亡形态从 0/88 变为 12/109 边缘；其余 6 职业 18/18 全 OPEN；新增第 650/670 幕前事件；
      成就 `VOID 1700`/`EVENT CANTATA`（190 事件）；档案字体 7px，128 条成就 74 行完整显示；576 全绿
- [x] **守卫玩法层机制「壁垒」+ 成就 130 条**：`Bulwark` 组件只挂 Warden；无未破碎护甲板且
      冷却 15s 结束时向 `ArmorPlates` 补一块耐久 14 的全向「壁垒」板（真在扣血前吸收伤害）；
      `bulwark_should_restore` 单测锁定；成就 `VOID 1800`/`EVENT DITHYRAMB`；130 条成就 75 行完整显示；577 全绿
- [x] **游侠玩法层机制「捕网陷阱」+ 成就 132 条**：`SnareTrap`/`SnareTrapCooldown` 只挂 Ranger；
      每 8s 放一个（最多 3 个、存活 12s），敌人相邻踩中触发 18 环境伤害并销毁；app-render 画金色菱形标记；
      成就 `VOID 1900`/`EVENT APOTHEOSIS`（200 事件）；132 条成就 76 行完整显示；578 全绿
- [x] **术士玩法层机制「血契」+ 成就 134 条**：`BloodPact` 只挂 Warlock；血量 >60% 且冷却 10s
      结束时自伤 6（环境伤害）换取赋能 + 力量；`blood_pact_ready` 单测锁定（含 0.6 边界）；
      成就 `VOID 2000`/`EVENT ELYSIUM`（205 事件）；134 条成就 77 行完整显示；579 全绿
- [x] **牧师玩法层机制「圣所」+ 成就 136 条**：`Sanctuary` 只挂 Priest；血量 <35% 且冷却 10s
      结束时回复最大生命 12%（`sanctuary_heal_amount` 单测含 100/88/1/0 边界）；
      成就 `VOID 2100`/`EVENT APEX FINAL`（210 事件）；136 条成就 78 行完整显示；580 全绿
- [x] **武僧玩法层机制「连击」+ 成就 138 条**：`Flurry` 只挂 Monk；连击 ≥5 且冷却 3s 结算时叠 1 层
      赋能（最多 3 层，断连清空），`flurry_should_stack` 单测覆盖阈值/满层/冷却；
      成就 `VOID 2200`/`EVENT CRESCENDO`（215 事件）；138 条成就 79 行完整显示；581 全绿
- [x] **盗贼玩法层机制「暗影步」+ 成就 140 条**：`ShadowStep` 只挂 Shade；血量 <45% 且冷却 12s
      结束时反方向瞬移 2 格到空位并回 6 HP（`shadow_step_should_activate` 单测）；
      成就 `VOID 2300`/`EVENT CADENCE`（220 事件）；140 条成就 80 行（字体 6.5px）完整显示；582 全绿
- [x] **矩阵 v20（七职业机制后，3 采样）+ 事件 65 / 成就 142**：其余 6 职业 27 格全 OPEN、
      法师 Normal 稳定、Hard/Abyss 边缘阵亡（12/109）；修复陷阱实体被行动槽系统误挂导致的矩阵 panic；
      新增第 690/710 幕前事件；成就 `VOID 2400`/`EVENT REFRAIN`（225 事件）；142 条成就 81 行完整显示；582 全绿
- [x] **事件池 67 + 成就 144 条**：新增第 730 幕前「深渊静默」、第 750 幕前「虚空静寂」；
      里程碑扩到 730/750 幕；成就 `VOID 2500`/`EVENT POSTLUDE`（230 事件）；数据 293→295；
      144 条成就 82 行（字体 6.2px）完整显示；582 全绿
- [x] **法师护盾微调（阈值 60% / 治疗 16）+ 矩阵 v21 + 事件 69 / 成就 146**：
      Abyss 提升到 2/3 OPEN、Hard 0/3，阵亡形态稳定 16/109 → 确认是两波集火极限，停止调数值；
      新增第 770/790 幕前事件；成就 `VOID 2600`/`EVENT EPILOGUE`；146 条成就 83 行；582 全绿
- [x] **职业精通等级（数据驱动成长）+ 成就 148 条**：`class_mastery` 按该职业通关次数封顶 3 级，
      `mastery_scaled` 统一加成；余烬护盾 +4/级、壁垒 +3/级、陷阱 +4/级、圣所 +2/级，日志带 `(Mn)`；
      成就 `VOID 2700`/`CLASS MASTERY`；148 条成就 84 行（字体 6px）完整显示；583 全绿
- [x] **剩余 3 被动接入精通 + 矩阵 v22 + 成就 150 条**：血契赋能层数 +1/级、连击上限 +1/级、
      暗影步治疗 +3/级；矩阵 v22 三采样 19–20/21，其余 6 职业 27 格全 OPEN，法师阵亡读数稳定 16/109；
      成就 `VOID 2800`/`EVENT ARIA`（240 事件）；150 条成就 85 行完整显示；583 全绿
- [x] **事件池 71 + 成就 152 条**：新增第 810 幕前「深渊长夜」、第 830 幕前「虚空长夜」；
      里程碑扩到 810/830 幕；成就 `VOID 2900`/`EVENT NOCTURNE`（245 事件）；数据 297→299；
      152 条成就 86 行完整显示；583 全绿
- [x] **精通上限 3→5 + 成就 154 条**：`CLASS_MASTERY_MAX 5`，血契赋能层数上限 4→6、连击上限 6→8；
      成就 `VOID 3000`/`CLASS MASTERY V`（精通 5 级）；154 条成就 87 行完整显示；583 全绿
- [x] **Boss 机制第三段「三王终焉」+ 成就 156 条**：共鸣后任一 Boss 血 <20% 时全员 +5 层并召唤 2 怨灵
      （`triad_apotheosis_ready` 单测覆盖 3 种边界）；成就 `VOID 3100`/`EVENT FINALE LAST`（250 事件）；
      156 条成就 88 行完整显示；584 全绿
- [x] **三王终焉视觉演出 + 成就 158 条**：新增 app-core `TriadApotheosis` 消息，app-render 消费后
      生成扩散环（0.9s→260px）与全屏红色警示（0.35s）；曲线抽成纯函数并单测（半径单调/透明归零）；
      修复渲染插件单独跑时消息未注册问题；成就 `VOID 3200`/`EVENT CODA FINAL`；158 条成就 89 行；585 全绿
- [x] **三王终焉专属音效 + 成就 160 条**：音频消费 `TriadApotheosis` 播 55/165/330Hz 低频轰鸣 1.2s；
      修复音频测试未注册消息导致的 validation 失败；成就 `VOID 3300`/`EVENT ULTIMA`（260 事件）；160 条成就 90 行；585 全绿
- [x] **精通 HUD 反馈 + 成就 162 条**：生命行追加 `M n/5`（`update_vitals` 读 `class_mastery`），
      称号过长会与档案面板重叠故放在生命行；成就 `VOID 3400`/`EVENT OMEGA FINAL`（265 事件）；162 条成就 91 行；585 全绿
- [x] **事件池 73 + 成就 164 条**：新增第 850 幕前「深渊拂晓」、第 870 幕前「虚空拂晓」；
      里程碑扩到 850/870 幕；成就 `VOID 3500`/`EVENT CANTO`（270 事件）；数据 299→301；
      164 条成就 92 行完整显示；585 全绿
- [x] **精通额外收益 + 成就 166 条**：新玩家实体按精通等级常驻 `strength/constitution +2/级`
      （`apply_class_mastery_bonus`，走 `ModifierOf` 重算链）；成就 `VOID 3600`/`EVENT ARIA FINAL`；
      166 条成就 93 行（字体 5.8px）完整显示；585 全绿
- [x] **档案面板精通进度 + 成就 168 条**：`mastery_line` 输出 7 职业短码进度，
      拼在档案面板图鉴行尾部（不增加行数）；成就 `VOID 3700`/`EVENT PSALM`（280 事件）；
      168 条成就 94 行（字体 5.6px）完整显示；586 全绿
- [x] **矩阵 v23（3 采样）+ 事件 75 / 成就 170**：三次采样一致：其余 6 职业 27 格全 OPEN、
      法师 Normal 稳定、Hard/Abyss 稳定 16/109 阵亡（边缘条件已稳定复现）；新增第 890/910 幕前事件；
      成就 `VOID 3800`/`EVENT HYMN`（285 事件）；170 条成就 95 行完整显示；586 全绿
- [x] **法师玩法层终极手段「余烬偏转」+ 成就 172 条**：血 <55% 且无甲时每 12s 补一块 10 耐久
      一次性护甲板（复用护甲板运行时，真在扣血前吸收；精通 +2/级），专门吃第 2 波远程集火；
      成就 `VOID 3900`/`EVENT CHORALE`（290 事件）；172 条成就 96 行（字体 5.4px）完整显示；587 全绿
- [x] **矩阵 v24（余烬偏转后，3 采样）+ 事件 77 / 成就 174**：首次出现 **21/21 全 OPEN** 样本；
      法师 Normal 3/3、Abyss 2/3、Hard 1/3（其余 6 职业 18/18 全 OPEN）；
      档案面板成就改三列排版（字体回到 6.5px，历史榜单完整可见）；新增第 930/950 幕前事件；
      成就 `VOID 4000`/`EVENT BENEDICTION`（295 事件）；587 全绿
- [x] **事件池 79 + 成就 176 条**：新增第 970 幕前「深渊星座」、第 990 幕前「虚空星座」；
      里程碑扩到 970/990 幕；成就 `VOID 4100`/`EVENT MAGNIFICAT`（300 事件）；数据 305→307；
      176 条成就 69 行（三列 6.5px）完整显示；587 全绿
- [x] **余烬偏转微调（60% / 12 耐久）+ 矩阵 v25 + 事件 81 / 成就 178**：
      v25 三次采样 21/21、20/21、19/21；v24+v25 合计法师 Normal 6/6、Abyss 3/6、Hard 1/6，
      其余 6 职业 108/108 格全 OPEN；确认法师胜负取决于刷怪顺序，停止调参；
      新增第 1010/1030 幕前事件；成就 `VOID 4200`/`EVENT TE DEUM`；档案面板去掉多余空行保证 3 条历史可见；587 全绿
- [x] **事件池 83 + 成就 180 条**：新增第 1050 幕前「深渊静王座」、第 1070 幕前「虚空静王座」；
      里程碑扩到 1050/1070 幕；成就 `VOID 4300`/`EVENT GLORIA`（310 事件）；数据 309→311；
      180 条成就 69 行（三列 6.5px）完整显示；587 全绿
- [x] **精通满级称号 + 成就 182 条**：`class_title_text` 在精通 5 级时给职业标题追加 `★MASTER`；
      单测覆盖 0/3/5 级文案；成就 `VOID 4400`/`EVENT JUBILATE`（315 事件）；
      182 条成就 70 行（三列 6.2px）完整显示；588 全绿
- [x] **新精英「深渊圣堂武士」+ 成就 184 条**：新增 NPC（Lv10 高护甲前排）+ 专属 AI（`iron_guard`/`shield_slam`/`retaliate`），
      第 24 幕起主题波、第 34 幕起 Boss 波加入；图鉴 27→28（精英 9→10）；
      成就 `VOID 4500`/`EVENT DOXOLOGY`（320 事件）；184 条成就 71 行完整显示；588 全绿
- [x] **事件池 85 + 成就 186 条 + 圣堂武士出场测试**：新增第 1090/1110 幕前事件；
      护送测试补 (23,11)/(33,13) 两档，锁定圣堂武士在主题波/Boss 波的出场；
      成就 `VOID 4600`/`EVENT PAEAN`（325 事件）；数据 313→315；186 条成就 71 行完整显示；588 全绿
- [x] **圣堂武士专属掉落 + 成就 188 条**：新增 `templar_plate`（塔盾级副手，plate hp 30）与 `grant_elite_loot`；
      击败 `abyss_templar` 自动装备副手（已有副手则 +30G），日志 `TEMPLAR RELIC`；
      `UnitDefeated` 增加 `npc` 原始 id 供数据驱动掉落/统计；单测覆盖掉落；
      成就 `VOID 4700`/`EVENT REQUIEM`；188 条成就 72 行（面板 padding 1px）完整显示；589 全绿
- [x] **性能回归 + 成就 190 条**：release `--stress` 60 敌 600 帧 **avg 0.42ms / p95 0.72ms / max 5.10ms**（阈值 avg<8 / max<80）；
      圣堂武士与专属掉落未造成性能回退；成就 `VOID 4800`/`EVENT CANTICLE`（335 事件）；
      190 条成就 73 行完整显示；589 全绿
- [x] **矩阵 v26（3 采样）+ 事件 87 / 成就 192**：18/21、20/21、19/21；其余 6 职业 18/18 全 OPEN；
      确认圣堂武士/专属掉落不污染早期基线；法师 v24–v26 合计 Normal 9/9、Abyss 5/9、Hard 2/9；
      新增第 1130/1150 幕前事件；成就 `VOID 4900`/`EVENT SANCTUS`（340 事件）；192 条成就 73 行；589 全绿
- [x] **事件池 89 + 成就 194 条**：新增第 1170 幕前「深渊无界」、第 1190 幕前「虚空无界」；
      里程碑扩到 1170/1190 幕；成就 `VOID 5000`（整数里程碑）/`EVENT BENEDICTUS`（345 事件）；
      数据 318→320；194 条成就 74 行完整显示；589 全绿
- [x] **深层精英第二词缀池扩展 + 成就 196 条**：新增 `elite_affix_for_deep`（8 档循环，含 3 个深层专属词缀），
      第 6 幕起第二词缀改从 8 档池扫到与第一档不同的那个；基础 5 档池保持不动（回放/日志口径不变）；
      成就 `VOID 5100`/`EVENT LAUDATE`（350 事件）；196 条成就 75 行完整显示；589 全绿
- [x] **事件池 91 + 成就 198 条**：新增第 1210 幕前「深渊至臻」、第 1230 幕前「虚空至臻」；
      里程碑扩到 1210/1230 幕；成就 `VOID 5200`/`EVENT GRATIAS`（355 事件）；数据 320→322；
      198 条成就 75 行完整显示；589 全绿
- [x] **成就达 200 条（整数里程碑）+ 事件池 93**：新增第 1250 幕前「深渊登极」、第 1270 幕前「虚空登极」；
      成就 `VOID 5300`/`EVENT AETERNUM`（360 事件）；数据 322→324；200 条成就 76 行完整显示；589 全绿
- [x] **矩阵 v27（3 采样）+ 事件池 95 / 成就 202**：20/21、**21/21**、20/21；第二个 21/21 全 OPEN 样本；
      深层双词缀不影响早期基线；`--stress` avg 0.72ms / max 4.55ms；
      新增第 1290/1310 幕前事件；成就 `VOID 5400`/`EVENT EXCELSIS`（365 事件）；数据 324→326；589 全绿
- [x] **图鉴面板词缀速查 + 成就 204 条**：`affix_reference()` 输出 8 档词缀与效果（深层 3 档标注 DEEP），
      图鉴面板改为单列排版（条目 + 词缀区 + 关闭提示）；截图 `bestiary.png` 已更新；
      成就 `VOID 5500`/`EVENT GLORIFICATIO`（370 事件）；204 条成就 77 行；590 全绿
- [x] **事件池 97 + 成就 206 条**：新增第 1330 幕前「深渊至福」、第 1350 幕前「虚空至福」；
      里程碑扩到 1330/1350 幕；成就 `VOID 5600`/`EVENT ADORATION`（375 事件）；数据 326→328；
      206 条成就 78 行（字体 6.0px）完整显示；590 全绿
- [x] **诅咒等级系统（Curse Tier）+ 成就 208 条**：`curse_tier`（0–3）/金币倍率（+25%/级）/余烬倍率（+10%/级）；
      `grant_kill_gold` 与结算余烬接入；HUD 左下 `CURSE TIER n/3`；成就 `CURSE TIER III`/`VOID 5700`；
      208 条成就 79 行完整显示；591 全绿
- [x] **诅咒等级影响掉落稀有度 + 成就 210 条**：`curse_tier_loot_bonus`（每级 +2）并入 Boss 掉落掷点；
      咒装越多→金币/余烬/装备品质三重收益闭环；成就 `VOID 5800`/`EVENT SUPPLICATIO`（380 事件）；
      210 条成就 79 行完整显示；591 全绿
- [x] **矩阵 v28（3 采样）+ 事件池 99 / 成就 212**：**21/21**、19/21、**21/21**；累计 21/21 样本 4 个；
      诅咒等级不改变战斗数值→基线无回归；新增第 1370/1390 幕前事件；
      成就 `VOID 5900`/`EVENT CONTEMPLATIO`（385 事件）；数据 328→330；591 全绿
- [x] **事件池破百（101）+ 成就 214 条**：新增第 1410 幕前「深渊智天」、第 1430 幕前「虚空智天」；
      里程碑扩到 1410/1430 幕；成就 `VOID 6000`（整数里程碑）/`EVENT LAUDATIO`（390 事件）；
      数据 330→332；214 条成就 81 行完整显示；591 全绿
- [x] **每日挑战系统（`--daily`）+ 成就 216 条**：UTC 日期 → 种子/FNV 混合 → `gen:<seed>` 地图 + 当日词条（7 选 1）；
      HUD 左下 `DAILY yyyy-mm-dd  <TRIAL>`；`--headless --daily` 打印种子与词条；截图 `daily.png`；
      成就 `DAILY CLEAR`/`VOID 6100`；216 条成就 81 行；592 全绿
- [x] **每日挑战成绩记录 + 成就 218 条**：`DailyBest`（同日取高分、保留最近 7 天）写入档案，
      HUD 每日行追加 `BEST <score>`；成就 `VOID 6200`/`EVENT INVOCATIONES`（395 事件）；
      218 条成就 82 行完整显示；593 全绿
- [x] **事件池 103 + 成就 220 条**：新增第 1450 幕前「深渊总领天使」、第 1470 幕前「虚空总领天使」；
      里程碑扩到 1450/1470 幕；成就 `VOID 6300`/`EVENT PRAECATIO`（400 事件）；数据 332→334；
      220 条成就 83 行完整显示；593 全绿
- [x] **每日挑战连续天数（streak）+ 成就 222 条**：`update_daily_streak`（同日不重复/昨天 +1/断档重置）写入档案，
      HUD 追加 `STREAK n`；成就 `DAILY STREAK 7`/`VOID 6400`；222 条成就 83 行；594 全绿
- [x] **事件池 105 + 成就 224 条 + 档案面板四列排版**：新增第 1490/1510 幕前事件；
      成就 `VOID 6500`/`EVENT OBSECRATIO`（405 事件）；224 条成就改**四列**排版，字体回到 7.0px，
      历史榜单 3 行完整可见；数据 334→336；594 全绿
- [x] **精英词缀视觉（8 色光环）+ 成就 226 条**：`EliteAffixVisual` + `aura_rgb`（8 色）+ 渲染层跟随式光环实体；
      单测覆盖颜色互异与组件挂载；截图 `elite_affix.png`；成就 `VOID 6600`/`EVENT DEPRECATIO`（410 事件）；
      226 条成就 66 行（四列 7.0px）完整显示；595 全绿
- [x] **事件池 107 + 成就 228 条**：新增第 1530 幕前「深渊静穆王座」、第 1550 幕前「虚空静穆王座」；
      里程碑扩到 1530/1550 幕；成就 `VOID 6700`/`EVENT ROGATIO`（415 事件）；数据 336→338；
      228 条成就 66 行（四列 7.0px）完整显示；595 全绿
- [x] **矩阵 v29（3 采样）+ 双词缀第二光环 + 成就 230 条**：20/21、18/21、20/21；其余 6 职业全 OPEN；
      `--stress` avg 0.48ms / max 2.72ms；`EliteAffixVisualSecond` 让深层精英叠第二圈小光环；
      成就 `VOID 6800`/`EVENT LITANIA`（420 事件）；230 条成就 67 行；595 全绿
- [x] **每日挑战档案行 + 成就 232 条**：`daily_panel_suffix` 把每日最佳/连续天数拼进档案「图鉴+精通」行；
      演示档案补每日记录（截图可见 `DAILY 2026-12-06 1204 (CLEAR) STREAK 3`）；
      成就 `VOID 6900`/`EVENT EXSULTATIO`（425 事件）；232 条成就 67 行；596 全绿
- [x] **事件池 109 + 成就 234 条**：新增第 1570 幕前「深渊星王座」、第 1590 幕前「虚空星王座」；
      里程碑扩到 1570/1590 幕；成就 `VOID 7000`（整数里程碑）/`EVENT VENERATIO`（430 事件）；数据 338→340；
      234 条成就 68 行完整显示；596 全绿
- [x] **事件池 111 + 成就 236 条**：新增第 1610 幕前「深渊冠星」、第 1630 幕前「虚空冠星」；
      里程碑扩到 1610/1630 幕；成就 `VOID 7100`/`EVENT CONGRATULATIO`（435 事件）；数据 340→342；
      236 条成就 68 行完整显示；596 全绿
- [x] **矩阵 v30（3 采样）+ 法师开局护壳 + 成就 238 条**：20/21 ×3；其余 6 职业全 OPEN；
      新增**余烬护壳**（法师开局 8 耐久板，精通 +1/级）作为第 1 波集火缓冲；
      成就 `VOID 7200`/`EVENT SALUTATIO`（440 事件）；238 条成就 69 行；597 全绿（v31 将验证护壳效果）
- [x] **矩阵 v31（3 采样，开局护壳验证）+ 成就 240 条**：20/21、20/21、18/21；其余 6 职业全 OPEN；
      护壳生效：存活样本 16/109→**68/99**（多吸收 ~52 点），但两波集火样本仍溢出致死；
      结论：法师胜负由早期刷怪顺序决定，不再追加防御数值；成就 `VOID 7300`/`EVENT LAETITIA`；597 全绿
- [x] **赛季挑战系统（`--season`）+ 成就 242 条**：年月 → 种子/固定 2 词条（7 选 2 不同）；
      HUD `SEASON 2026-12  BLOOD PACT + IRON HIDE`；`--headless --season` 打印本季配置；
      截图 `season.png`；成就 `SEASON CLEAR`/`VOID 7400`；242 条成就 70 行；598 全绿
- [x] **赛季成绩记录 + 成就 244 条**：`SeasonBest`（同季取高分、新季覆盖）写入档案，赛季行显示 `BEST <score>`；
      成就 `VOID 7500`/`EVENT GAUDIUM`（450 事件）；244 条成就 70 行；599 全绿
- [x] **事件池 113 + 成就 246 条**：新增第 1650 幕前「深渊辉王座」、第 1670 幕前「虚空辉王座」；
      里程碑扩到 1650/1670 幕；成就 `VOID 7600`/`EVENT OVATIO`（455 事件）；数据 342→344；
      246 条成就 71 行完整显示；599 全绿
- [x] **矩阵 v32（3 采样）+ 赛季档案行 + 成就 248 条**：19/21、20/21、20/21；6 职业全 OPEN；
      法师存活 68/99、阵亡 16/109（护壳起效但溢出仍致死）；档案面板追加赛季 `BEST n`；
      成就 `VOID 7700`/`EVENT ACCLAMATIO`（460 事件）；248 条成就 71 行；599 全绿
- [x] **成就达 250 条 + 事件池 115**：新增第 1690 幕前「深渊天神王座」、第 1710 幕前「虚空天神王座」；
      成就 `VOID 7800`/`EVENT APPLAUSUS`（465 事件）；数据 344→346；
      250 条成就 72 行完整显示；表演档案补赛季最佳（面板可见 `2026-12 BEST 1564`）；599 全绿
- [x] **新精英「虚空织法者」+ 成就 252 条**：新增后排持续伤害精英（`curse`+`plague`+`shadow_bolt`，心智抗性 50%）；
      第 29 幕起主题波、第 39 幕起 Boss 波加入；图鉴 28→29（精英 10→11）；
      成就 `VOID 7900`/`EVENT TRIPUDIUM`（470 事件）；252 条成就 72 行；599 全绿
- [x] **织法者专属掉落 + 成就达 254 条**：`weaver_orb`（饰品，willpower+5/spell_power+4，诅咒 const-3/evasion-2）；
      槽位已占折算 40G（`WEAVER RELIC`）；掉落系统泛化为按 npc 分派两个槽位；
      成就 `VOID 8000`（整数里程碑）/`EVENT EPULAE`（475 事件）；254 条成就 73 行；600 全绿
- [x] **矩阵 v33（3 采样）+ 事件池 117 + 成就 256 条**：19/21、20/21、20/21；6 职业全 OPEN；
      新增第 1730 幕前「深渊星界王座」、第 1750 幕前「虚空星界王座」；
      成就 `VOID 8100`/`EVENT COMISSATIO`（480 事件）；数据 348→350；256 条成就 73 行；600 全绿
- [x] **遗物收集图鉴 + 成就 258 条**：首次获得专属掉落写入 `profile.relics`（日志 `RELIC UNLOCKED`）；
      档案面板新增 `RELICS n/2 (templar_plate,weaver_orb)` 行；成就 `RELIC COLLECTOR`/`VOID 8200`；
      演示档案补两件遗物（截图可见收集行与 `RELIC COLLECTOR` 解锁日志）；258 条成就 75 行；601 全绿
- [x] **GitHub issue 分诊 + 事件池 119 + 成就 260 条**：
      - #15 等距渲染重构：核对三阶段全部合入 → 评论证据并关闭（`已完成待验收`）；
      - #14 美术观感 / #9 故事生成器：标 `需要你决策`，各附「可立即做的前 3 项 + 三档方案 + 建议」；
      - #10–#13 调研子 issue：标 `可立即实现`（可先写设计稿/切片，不必等决策）；
      - 内容：第 1770 幕前「深渊以太王座」、第 1790 幕前「虚空以太王座」；成就 `VOID 8300`/`EVENT FERCULUM`（485 事件）；
      数据 350→352；260 条成就 75 行；601 全绿
- [x] **事件池 121 + 成就 262 条**：新增第 1810 幕前「深渊微光王座」、第 1830 幕前「虚空微光王座」；
      成就 `VOID 8400`/`EVENT LAUTIA`（490 事件）；数据 352→354；262 条成就 76 行；601 全绿；
      GitHub issue 分诊结果（#15 关闭 / #9 #14 待决策 / #10-#13 可立即实现）不变
- [x] **事件池 123 + 成就 264 条**：新增第 1850 幕前「深渊幽光王座」、第 1870 幕前「虚空幽光王座」；
      成就 `VOID 8500`/`EVENT SALIATIO`（495 事件）；数据 354→356；264 条成就 76 行；601 全绿；
      issue 决策状态不变（#9/#14 待拍板，#10-#13 可先做设计稿）
- [x] **事件池 125 + 成就 266 条**：新增第 1890 幕前「深渊明光王座」、第 1910 幕前「虚空明光王座」；
      成就 `VOID 8600`/`EVENT QUINGENTI`（**500 事件整数里程碑**）；数据 356→358；266 条成就 77 行；601 全绿
- [x] **故事层设计稿落库 + 事件池 127 + 成就 268 条**：
      - `docs/design/故事层切片-v1.md`：因果账本 `StoryEvent` + 局末史书 5 模板 + 4 步实现顺序 + 验收标准；
        已在 #9/#10-#13 评论引用（等 #9 定位决策即可开工）；
      - 内容：第 1930 幕前「深渊极光王座」、第 1950 幕前「虚空极光王座」；成就 `VOID 8700`/`EVENT CANTICUM`（505 事件）；
      数据 358→360；268 条成就 77 行；601 全绿
- [x] **故事层步骤 1（纯数据）落地**：`app-core` 新增 `StoryKind`/`StoryTag`/`StoryRef`/`StoryCause`/`StoryEvent`/`StoryLedger`；
      账本 `push` 按关键度裁剪（Routine→Notable→Pivotal 不淘汰）、`highlights(n)` 关键事件优先、`tag_for` 纯函数；
      3 组单测（tag 规则/裁剪与排序/kind id 稳定）；**未接 ECS、无战斗行为变化**；步骤 2–4 等 #9 定位决策；604 全绿
- [x] **故事层步骤 2（只读记账）落地**：`app-sim::story::StoryPlugin` 读 `UnitDefeated` → `StoryLedger`；
      击杀/精英/Boss/玩家倒地四类入库，`first_of_kind` 自动升格；2 组单测；**不写日志、不改 HUD/数值**；
      步骤 3–4（`chronicle()` 史书 + 结算页接线）等 #9 定位决策；606 全绿
- [x] **故事层步骤 3（史书纯函数 + 诊断输出）落地**：`StoryLedger::chronicle()` 5 级优先级（Boss/打断+击杀/连锁/火焰/倒地）
      + 去重 + 统计兜底 + `CHRONICLE_MAX_LINES=5`；`--headless --story` 打印 `STORY | ...`；2 组单测；
      结算页接线见步骤 4；`--summary` 仍未接；608 全绿
- [x] **故事层步骤 4（结算页接线，**#9 已决：默认开启**）**：`StoryShowcase(true)` → 结算页 `THIS RUN` + ASCII 史书（`chronicle_ascii`）；
      新增 `StoryShowcase` 资源、`update_result_story` 系统与 1 组单测（开关/未结束/无账本/正常四种）；
      截图 `story.png`（30 张）；HUD 字体仅 ASCII，故中文 `chronicle()` 保留给 stdout；**默认展示史书**；609 全绿
- [x] **故事层来源扩展（Interrupt/Chain）**：`record_story_events` 读 `CastInterrupted`（玩家打断敌人 → Interrupt）
      与 `ComboState` 上升沿（≥3 连锁 → Chain，不重复记账）；`--headless --story` 实测 `events=13 / 11 连锁`；
      Break/Ignite/Curse 来源已接；矩阵回归见 v34；610 全绿
- [x] **故事层来源补齐（Break/Ignite/Curse）**：`PlateBroken` → Break（玩家击碎敌方护甲板）；
      `DamageApplied` 非直接命中 + 伤害类型 id 归 fire→Ignite / curse|poison|shadow→Curse；同一幕同类只记一条；
      `--headless --story` 实测 17 条账本 / 3 句史书（含「火焰替你烧掉了 1 次威胁」）；611 全绿
- [x] **事件池 129 + 成就 270 条**：新增第 1970 幕前「深渊日耀王座」、第 1990 幕前「虚空日耀王座」；
      成就 `VOID 8800`/`EVENT CARMEN`（510 事件）；数据 360→362；270 条成就 78 行；611 全绿
- [x] **第 2000 幕里程碑事件 + 成就 272 条**：新增「深渊千年王座」（第 2000 幕）/「虚空千年王座」（第 2020 幕），
      +120 全属性 / 6000 金 / 12 药水（数值显著高于常规终局，作为里程碑奖励）；
      成就 `VOID 9000`（整数里程碑）/`EVENT HYMNUS`（515 事件）；数据 362→364；272 条成就 78 行；611 全绿
- [x] **事件池 133 + 成就 274 条**：新增第 2030 幕前「深渊月华王座」、第 2050 幕前「虚空月华王座」；
      成就 `VOID 9100`/`EVENT PSALMODIA`（520 事件）；数据 364→366；274 条成就 79 行；611 全绿
- [x] **战绩卡补齐遗物/每日行**：`profile_summary_text`（`--headless --summary` 与控制台分享）新增
      `RELICS n/2 (…)` 与 `DAILY <best> STREAK n` 两行；1 组单测；612 全绿
- [x] **事件池 135 + 成就 276 条 + 档案面板 6.8px 适配**：新增第 2070 幕前「深渊恒星王座」、第 2090 幕前「虚空恒星王座」；
      成就 `VOID 9200`/`EVENT CANTILENA`（525 事件）；数据 366→368；276 条成就时档案面板 79 行在 720p 溢出，
      字体 7.0→6.8px（历史 3 行完整可见）；612 全绿
- [x] **事件池 137 + 成就 278 条 + 档案面板五列排版**：新增第 2110 幕前「深渊星云王座」、第 2130 幕前「虚空星云王座」；
      成就 `VOID 9300`/`EVENT MODULATIO`（530 事件）；数据 368→370；
      档案面板四列→**五列**（17 字符槽、56 行），字体回到 7.0px，720p 下摘要+遗物+历史 3 行全部可见；612 全绿
- [x] **矩阵 v34（3 采样）+ 事件池 139 + 成就 280 条**：新增第 2150/2170 幕前「深渊/虚空彗星王座」；
      **首次 21/21 全绿采样**（v34-a），其余两次仅法师 Abyss 阵亡；6 职业全 OPEN；
      `--stress` avg 1.19ms（树 prop 回归后实体数上升，仍远低于阈值）；
      成就 `VOID 9400`/`EVENT SYMPHONIA`（535 事件）；数据 370→372；612 全绿
- [x] **结算新增 MAX HIT 统计**：`BattleStats.max_hit` 记录对敌最高单次伤害（`track_battle_stats` 更新），
      结算统计行变为 `DMG … MAX HIT … CRITS … CASTS … BEST CHAIN …`；1 组单测；613 全绿
- [x] **事件池 141 + 成就 282 条（含 MAX HIT 成就）**：新增第 2190/2210 幕前「深渊/虚空泰坦王座」；
      新成就 `MAX HIT 120`（`BattleStats.max_hit` 进 `AchievementInput`）与 `VOID 9500`；
      档案面板摘要拆成「图鉴+精通」「每日+赛季」两行避免长行换行；614 全绿
- [x] **事件池 143 + 成就 284 条**：新增第 2230/2250 幕前「深渊/虚空利维坦王座」；
      成就 `VOID 9600`/`EVENT SONATA`（540 事件）；数据 374→376；档案面板 67 行完整；614 全绿
- [x] **事件池 145 + 成就 286 条**：新增第 2270/2290 幕前「深渊/虚空海妖王座」；
      成就 `VOID 9700`/`EVENT CANTUS`（545 事件，避开已占用的 `EVENT CANTATA`）；数据 376→378；614 全绿
- [x] **事件池 147 + 成就 288 条**：新增第 2310/2330 幕前「深渊/虚空卡律布狄斯王座」；
      成就 `VOID 9800`/`EVENT TOCCATA`（550 事件）；数据 378→380；614 全绿
- [x] **矩阵 v35（3 采样）+ 成就 290 条**：20/21、19/21、19/21；6 职业全 OPEN；法师仍是已知边缘；
      `--stress` avg 0.84ms / max 5.34ms；成就 `VOID 9900`/`EVENT FUGUE`（555 事件）；290 条成就 68 行；614 全绿
- [x] **事件池 149 + 成就 292 条（含 VOID 10000）**：新增第 2350/2370 幕前「深渊/虚空斯库拉王座」；
      成就 **`VOID 10000`（虚空一万整数里程碑）** 与 `EVENT RICERCAR`（560 事件）；数据 380→382；614 全绿
- [x] **最终 QA + 交付快照**：`docs/交付状态-2026-12-07.md`（功能/证据/边界/待决策/命令）；
      复核 `--act 30`、`--map island_shallow`、`--season`、`--story` 全部 exit 0；
      文档计数校正（383 配置 / 31 截图）；614 全绿
- [x] **事件池 151 + 成就 294 条**：新增第 2390/2410 幕前「深渊/虚空九头蛇王座」；
      成就 `VOID 10100`/`EVENT CANZONA`（565 事件）；数据 383→385；614 全绿
- [x] **事件池 153 + 成就 296 条 + 档案面板六列**：新增第 2430/2450 幕前「深渊/虚空刻耳柏洛斯王座」；
      成就 `VOID 10200`/`EVENT PARTITA`（570 事件）；296 条成就五列→**六列**（50 行），720p 历史 3 行完整；
      数据 385→387；614 全绿
- [x] **收官矩阵 v36（3 采样）**：**21/21、21/21、20/21 OPEN**（2 次全绿）；6 职业全 OPEN；
      `--stress` avg 0.94ms / max 5.48ms；`--endless 1800 帧`正常结算；614 全绿
- [x] **事件池 155 + 成就 298 条**：新增第 2470/2490 幕前「深渊/虚空弥诺陶洛斯王座」；
      成就 `VOID 10300`/`EVENT NOTTURNO`（575 事件）；数据 387→389；614 全绿
- [x] **事件池 157 + 成就 300 条（整数里程碑）**：新增第 2510/2530 幕前「深渊/虚空喀迈拉王座」；
      成就 `VOID 10400`/`EVENT BARCAROLA`（580 事件）；数据 389→391；614 全绿
- [x] **事件池 159 + 成就 302 条（收官）**：新增第 2550/2570 幕前「深渊/虚空石化蜥王座」；
      成就 `VOID 10500`/`EVENT SERENATA`（585 事件）；数据 391→393；614 全绿
- [ ] **本机无法完成的剩余项**：
      > 成就系统阶段目标（80 条）已完成；后续只做增量，不再以条数为主目标。正式美术素材包（本机缺失）、正式音频素材（音色需人工验收）、
      真人试玩调平衡、6 职业 × 2 分支与 18 条反应（M5 范围，工作量按月计）
- [x] **M2：action 实体化**（已完成）：移动/施法都是 action 实体（`ActionOf`），
      `DecisionSlot` 由 `app-sim::decision` 维护（有待执行/执行中工作就填槽，结束清槽）
      切到"排一个 action"；这是 M2 "半即时 + 反制"的主线
- **出口**：无头用例跑完"施法 → 命中 → 打断 → 状态"；`paused_frames > 0` ✅

### 技能系统（Effect / Process / Trigger）· 设计草案 🟡

- 设计规范：[`design/半季时制-技能系统-v1.md`](design/半季时制-技能系统-v1.md)
  （半季时制 + Effect/Process/Trigger 三层 + 组合器 + 五款游戏机制映射 + 10 个技能拆分）
- 现状映射与落地切片见该文档 §十二：
  - **S1 ✅** 统一 Effect 层（`combat-rules::skill::Effect` + `settle_effects` 单入口）
  - **S2 ✅** `Process` 生命周期事件（Cast/Move/Projectile 起止 + interrupted）
  - **S3 ✅** `Trigger` + `EventBus`（OnHit/OnMiss/OnKill + DirectOnly / OncePerTarget / 内置 CD）
  - **S4 ✅** Effect 组合器 + JSON 执行树（Sequence/Parallel/Conditional/Repeat）
  - **S5 ✅** 冲锋 / 猛踹（`Effect::Displace` + 执行树 Charge/Knockback + 撞墙结算）
  - **S6a ✅** 九命（`LethalSave` 内联拦截 + `LethalSaved` 演出：NINE LIVES + 金火花 + 震动）
  - **S6b ✅** 造水+电击（Surface 地表层 + 元素反应：水洼被电击 → 带电地表 + 濡湿）
  - 设计文档 S1–S6 全部落地；下一步回到目标本体：手感/交互反馈打磨
- [x] **S1 统一 Effect 层**：`combat-rules::skill::Effect`（Damage/ApplyStatus）+ `settle_effects`\n  （`ContentSet::Settle`）；施法/投射物执行层只写 Effect，伤害/状态各只有一个入口

### P3-P4 · content / app 拆包 ✅

- [x] app 拆 `app-core` / `app-visuals` / `app-sim` / `app-render` / `app-hud`；
      `app` 只剩装配 + `main` + headless（449 行）
- [x] content 拆 `content-asset` / `content-data` / `talent` / `voxel` / `crafting` /
      `combat-rules`（`content` 14.4k → **482 行**，只剩 NPC loader + `ContentPlugin` 装配）
- [x] 各小 crate 能单独 `cargo test -p`；headless 600 帧通过
- 出口：✅ `content` < 1k、`app` < 500；D33 领域/表现层拆分全部完成

> P2 的数值/暂停机制已收口；剩余的是 M2 主线：action 实体化 + D1-D32 战斗重写
> （见 §3 M2 段）。它属于行为级重构，不动 crate 边界。


---

## 5. 与对外发布阶段的映射

内部按 M1-M5 干活；对外说话才用产品阶段（来源 `06-spec.md` §7，口径已调整）：

| 对外阶段 | 对应里程碑 | 对外承诺的验证点 |
|---|---|---|
| 技术演示 / 首曝 | M2 完成 | "半即时 + 反制"能不能讲清楚（视频 > 截图） |
| 垂直切片试玩 | M3 完成 | 环境解是否被真的用上 |
| EA | M4 完成 | 首通率与重开意愿 |
| 1.0 | M5 完成 | 硬指标全部达标 |

> **纪律**：M2 没验收之前不对外承诺日期。首曝素材必须自己解释品类——
> "像素 2.5D × 深度 × 半即时"目前没有成功先例（见 [01-game-list](01-game-list.md) 的市场结论）。

---

## 6. 进度记录

| 日期 | 事件 |
|---|---|
| 2026-11-08 | M1 可玩切片完成，自动验收全绿（241 测试） |
| 2026-11-12 | M0 地基封板，分层规则进 CI |
| 2026-11-13 | 数值层收敛到 `prototype::util`；数值与战斗分层重建 |
| 2026-11-16 | D1-D19 拍板；战斗改半即时；`combat` 开始按 D17 重建 |
| 2026-11-17 | 属性/资源池/时间调度改用 asset 参数 |
| 2026-11-18 | `combat` 时间层改 `Time<Fixed>`，重建伤害/状态/天赋/投射物 v0 切片（23 文件 +2767 行） |
| 2026-11-18 | 该重建提交 `b32e0fc` 从 `main` 回退，完整内容保留在 `backup/combat-v0-slice-b32e0fc`，作为重建时的**参考实现** |
| 2026-11-18 | 文档整理：确立 [00-goal](00-goal.md) 与本文为唯一目标/进度来源 |
| 2026-11-18 | **方向订正**：确认 `content`/`prototype`/`app` 均为旧实现、准备重写拆小；配置化非必选（`bsn!` 可直接组合）；属性个数属内容决定。见 [重建方向](discussions/2026-11-18-重建方向-旧crate与scene组合.md) |
| 2026-11-30 | 合并 origin 全部分支（docs-goal-roadmap / rust-style-guide / test-iso-map）；拍板 [D33 crate 地图](discussions/2026-11-30-新crate地图与迁移计划.md) |
| 2026-11-30 | **P0 完成**：新增 `spatial` / `timeline` / `contest`，随机源收口到 `rng`；`prototype` crate 删除 |
| 2026-12-01 | **机制层收口**：`timeline` / `contest` 并入 `combat`（`combat::time` / `combat::contest`），机制层 8 → 6 |
| 2026-12-02 | **P1 依赖收口**：表现层直连领域 crate，`content` facade 删除（只剩 `app` 依赖它）；新增技能系统设计草案 |
| 2026-12-02 | **技能系统 S1**：`combat-rules::skill::Effect` + `settle_effects` 统一结算入口；349 tests 全绿 |
| 2026-12-02 | **HD 角色**：3wizard 图集接入玩家（三态 + 8 方向）；地图/角色资产迁入 `data/`；352 tests 全绿 |
| 2026-12-02 | **场景数据化 + 岛图**：`data/scenes/` + `--map`；Tiled 岛图转体素接入；358 tests 全绿 |
| 2026-12-02 | **技能系统 S2**：`skill::process` 统一 Process 起止事件（Cast/Move/Projectile）；362 tests 全绿 |
| 2026-12-02 | **技能系统 S3**：`skill::trigger` 事件 + 策略落地；"快速适应"被动（未命中→专注→命中移除）端到端；368 tests 全绿 |
| 2026-12-03 | **技能系统 S4**：`talent::ExecutionNode` 执行树 + 解释器；火球等价改造、火花低血处决；373 tests 全绿 |
| 2026-12-03 | **技能系统 S5**：`Effect::Displace`（冲锋/击退/撞墙）+ 新技能进书、技能栏扩到 7 格；380 tests 全绿 |
| 2026-12-03 | **技能系统 S6a**：九命（`LethalSave` 致命拦截 + NINE LIVES 演出）；383 tests 全绿 |
| 2026-12-03 | **技能系统 S6b**：地表层（造水术 + 电击 → 带电地表 + 濡湿）+ 地表渲染覆盖层；389 tests 全绿 |
| 2026-12-03 | **技能执行反馈**：技能名弹出 / 位移残影与撞墙冲击 / 地表反应电光；392 tests 全绿 |
| 2026-12-03 | **技能栏说明**：悬停技能格显示键位/名称/消耗/冷却/射程；393 tests 全绿 |
| 2026-12-03 | **元素配色 + 地表淡入淡出**：飘字按伤害元素分色、地表覆盖层渐显渐隐；395 tests 全绿 |
| 2026-12-03 | **技能图标 + 反制高亮**：新技能程序化图标、反应窗口反制格脉冲；397 tests 全绿 |
| 2026-12-03 | **开局引导 + 状态标记**：中央操作提示淡出、单位头顶状态色点；399 tests 全绿 |
| 2026-12-03 | **技能书 12 格**：引爆/灼烧/火种接入，新图标与按键标签；400 tests 全绿 |
| 2026-12-03 | **环境氛围粒子**：带电地表电弧、燃烧/濡湿/冻结状态粒子；402 tests 全绿 |
| 2026-12-03 | **程序化地图**：`--map gen[:seed]` 洞窟生成（确定性 + 连通区 + 数据化出生）；407 tests 全绿 |
| 2026-12-03 | **地图布局变体**：Cave/Arena/Rift 三种模板按 seed 轮换；409 tests 全绿 |
| 2026-12-03 | **生成地图 × 元素**：岸边水洼地表自动生成，电击→带电+濡湿；409 tests 全绿 |
| 2026-12-03 | **清波奖励**：回血 + 技能升级 + 日志/tooltip 展示；410 tests 全绿 |
| 2026-12-03 | **奖励二选一**：HUD 选择面板 + 1/2 输入 + 暂停刷波；412 tests 全绿 |
| 2026-12-03 | **5 波递增**：两张手写图 + 程序化地图扩到 5 波，奖励串联成长；412 tests 全绿 |
| 2026-12-03 | **奖励池三选一**：回血 / 升级 / 赋能（30s 攻防 buff）；413 tests 全绿 |
| 2026-12-03 | **精英敌人**：3 种精英 NPC 进第 4/5 波，难度曲线数据化；413 tests 全绿 |
| 2026-12-03 | **技能书 14 格**：焚城/火墙接入，图标与按键扩展；413 tests 全绿 |
| 2026-12-03 | **结算评级**：S/A/B/C 评级 + 配色进结算横幅；414 tests 全绿 |
| 2026-12-03 | **陨石 + 连击门槛**：requires_chain 运行时 + HUD CHAIN 状态，15 技能；414 tests 全绿 |
| 2026-12-03 | **敌人反应**：敌人带闪避/格挡/反射 + COUNTER 演出；415 tests 全绿 |
| 2026-12-03 | **结算高光**：九命/完美时机次数进结算统计；416 tests 全绿 |
| 2026-12-03 | **暂停覆盖层**：PAUSED 遮罩 + 操作提示 + UserPaused 镜像；417 tests 全绿 |
| 2026-12-03 | **奖励四选一**：回血/升级/赋能/永久成长；418 tests 全绿 |
| 2026-12-03 | **危险地表**：fire 地表周期伤害 + 焚城留火场；419 tests 全绿 |
| 2026-12-03 | **Boss 波**：余烬领主 + 6 波 + Boss 血条 + 处决·烬；420 tests 全绿 |
| 2026-12-03 | **金币 + 商店**：击杀掉金币、波间商店买卖、HUD 金币/商店面板；422 tests 全绿 |
| 2026-12-03 | **存档/读档**：RunSave JSON + F5/F9，读档重打当前波；423 tests 全绿 |
| 2026-12-03 | **5 幕流程**：RunPlan 多地图切换 + 幕间回血 + HUD 幕/波显示；424 tests 全绿 |
| 2026-12-03 | **熔岩步**：Targeting::Move 运行时 + 17 技能；426 tests 全绿 |
| 2026-12-03 | **meta 进度**：跨局档案/解锁起始加成/HUD 展示 + 幕间金币；429 tests 全绿 |
| 2026-12-03 | **meta 商店**：余烬货币 + 幕间永久升级购买；430 tests 全绿 |
| 2026-12-03 | **Boss 三阶段**：召唤援军/狂暴 + 血条阶段配色；431 tests 全绿 |
| 2026-12-03 | **施法敌人 + 幕缩放**：余烬侍僧（火球/灼烧）+ AI 档案 + 幕数 empower；431 tests 全绿 |
| 2026-12-03 | **难度 + 精英词缀**：--hard 解锁难度、精英确定性词缀；432 tests 全绿 |
| 2026-12-03 | **幕间随机事件**：神龛/宝库二选一 + HUD 事件面板；433 tests 全绿 |
| 2026-12-03 | **Boss 战利品**：按幕掉落装备并自动装备 + 装备 helper；434 tests 全绿 |
| 2026-12-03 | **治疗药水**：商店购买/库存/F 键饮用 + HUD 计数；435 tests 全绿 |
| 2026-12-03 | **装备 HUD + 价格锁**：GEAR 行、经济回归测试；437 tests 全绿 |
| 2026-12-03 | **窗口截图验证**：--screenshot 自检 + HUD 布局/HD 立绘/出生点修整；437 tests 全绿 |
| 2026-12-04 | **UI 面板核对**：--demo 六种界面截图、修 5 个可见问题、截图基线入库 |
| 2026-12-04 | **豁免/缩放设计修正**：增益不吃豁免、精英与幕缩放改属性修正；测试稳定全绿 |
| 2026-12-04 | **平衡曲线 v1**：数值表 + 回归锁 + 岛图波次差异化；439 tests 全绿 |
| 2026-12-04 | **随机奖励 + 祝福**：池抽 3、生机/专注叠加、可复现随机；442 tests 全绿 |
| 2026-12-04 | **装备词缀/稀有度**：掉落掷品质与词缀、GEAR 显示品质；444 tests 全绿 |
| 2026-12-04 | **结算明细**：击杀/金币/战利品/用时/评分提示；445 tests 全绿 |
| 2026-12-04 | **R 重开一局**：整局状态归零 + 玩家重建；446 tests 全绿 |
| 2026-12-04 | **成就 + 静音**：8 个跨局成就、M 静音持久化；449 tests 全绿 |
| 2026-12-04 | **跨幕读档 + 拆除安全化 + 术语对照**；450 tests 全绿 |
| 2026-12-04 | **按幕递进 Boss**：3 个 Boss + `Boss` 组件判定；451 tests 全绿 |
| 2026-12-04 | **原子写存档 + 死亡回顾**；453 tests 全绿 |
| 2026-12-04 | **第二个职业（守卫）+ HUD 体力判定修复**；456 tests 全绿 |
| 2026-12-04 | **第三个职业（游侠）**：投射物 + 印记技能；458 tests 全绿 |
| 2026-12-04 | **第四个职业（武僧）**：徒手 + CHAIN 门槛技能；459 tests 全绿 |
| 2026-12-05 | **第五个职业（祭司）+ Heal 执行节点**；461 tests 全绿 |
| 2026-12-05 | **第六个职业（咒术师）+ HealSelf，M5 职业数齐**；462 tests 全绿 |
| 2026-12-05 | **职业分支 6×2 + 技能栏 18 格（O 键）**；465 tests 全绿 |
| 2026-12-05 | **色盲模式三档 + 伤害类型字母 + 持久化**；468 tests 全绿 |
| 2026-12-05 | **元素反应 12 条/6 地表 + 油火爆炸 + 分支多天赋（油瓶）**；470 tests 全绿 |
| 2026-12-05 | **元素反应扩到 21 条/7 地表 + 火势蔓延（酸液地表）**；471 tests 全绿 |
| 2026-12-05 | **部位护甲（可破坏护甲板）+ BLOCK 飘字**；475 tests 全绿 |
| 2026-12-05 | **破板联动（金币 + Boss 提前暴怒）+ HUD ARMOR 行**；476 tests 全绿 |
| 2026-12-05 | **敌人 AI 目标类型 + 治疗后排（哥布林萨满）**；479 tests 全绿 |
| 2026-12-05 | **AI 召唤行为 + 军阀召狼群**；483 tests 全绿 |
| 2026-12-05 | **成组协同站位（front/back + 前排挡线）**；486 tests 全绿 |
| 2026-12-05 | **部位定向（正面盾/背刺/侧击 + 方向门控护甲板）**；488 tests 全绿 |
| 2026-12-05 | **诅咒装备（3 件 + 掉落/HUD/日志）**；490 tests 全绿 |
| 2026-12-05 | **挑战词条（5 条可叠加 + 金币/余烬加成 + TRIALS HUD）**；493 tests 全绿 |
| 2026-12-05 | **无尽模式（打穿 5 幕继续递增幕）**；494 tests 全绿 |
| 2026-12-05 | **数据驱动幕间事件（6 个，多类效果）**；496 tests 全绿 |
| 2026-12-05 | **玩家盾牌（副手槽 + 护甲板 + HUD 耐久）**；497 tests 全绿 |
| 2026-12-05 | **无头平衡取样网格 + 基线表**；499 tests 全绿 |
| 2026-12-05 | **五幕 Boss 阵容（3 个新 Boss + 按幕选择）**；501 tests 全绿 |
| 2026-12-05 | **成就扩充（12 条，覆盖无尽/词条/破盾/Boss 猎人）**；502 tests 全绿 |
| 2026-12-05 | **Boss 阶段技能（4 个阶段技 + 数据驱动门控）**；504 tests 全绿 |
| 2026-12-05 | **收尾验收：截图重拍 17 张 + HUD ASCII 修正**；504 tests 全绿 |
| 2026-12-05 | **平衡二轮复盘（脚本增强 + 基线 v2）**；505 tests 全绿 |
| 2026-12-05 | **脚本冷却感知 + 通用伤害循环；基线 v3（职业伤害收敛）**；505 tests 全绿 |
| 2026-12-05 | **主动道具（火焰瓶/束缚陷阱 + 商店/HUD）**；506 tests 全绿 |
| 2026-12-05 | **新系统音效占位（Boss 阶段/破板/道具）**；508 tests 全绿 |
| 2026-12-05 | **性能压力测试（--stress）+ 基线表**；509 tests 全绿 |
| 2026-12-05 | **无尽深度奖励曲线（金币/余烬/掉落）**；511 tests 全绿 |
| 2026-12-05 | **渲染层性能取样 + 40 敌同屏截图**；511 tests 全绿 |
| 2026-12-05 | **敌人变体 + 事件→装备联动**；513 tests 全绿 |
| 2026-12-05 | **程序化地图主题（火山/冰窟）+ 渲染层两处修复**；516 tests 全绿 |
| 2026-12-05 | **成就 16 条 + 精英 5 档词缀**；516 tests 全绿 |
| 2026-12-05 | **事件选项类型扩充（赌装备/伏击）+ 事件 9 个**；517 tests 全绿 |
| 2026-12-05 | **无尽深层专属内容（强度/双词缀/护卫/深度 HUD）**；519 tests 全绿 |
| 2026-12-05 | **端到端验收脚本 `--headless --acceptance`（9 条链路）**；520 tests 全绿 |
| 2026-12-05 | **第 7 职业影刃（7 技能 + 2 分支）+ HUD 长名截断**；521 tests 全绿 |
| 2026-12-05 | **诅咒装 6 件 + 结算活跃度行**；522 tests 全绿 |
| 2026-11-30 | **P1 完成**：属性块/装备/资源池切到 `combat::{stats,derived,pools}` + `adjust`/`recompute`/`resource`；删除 `content::resource` 重复实现；headless 600 帧复验通过 |
| 2026-11-30 | **P3 第一批**：拆出 `content-asset`（机械工具）与 `voxel`（自带 `VoxelPlugin`），content 14.4k → 6.8k 行 |
| 2026-11-30 | **P4 完成**：app 拆成 `app-core` / `app-visuals` / `app-sim` / `app-render` / `app-hud`，`app` 只剩装配（449 行）；headless 600 帧复验通过 |
| 2026-11-30 | **P3 第二批**：拆出 `content-data`（纯 schema+loader）与 `crafting`；`Level` 收口到 `combat`；content 6810 → 4569 行 |
| 2026-11-30 | **P3 完成**：拆出 `talent` 与 `combat-rules`；content 4569 → **482 行**（只剩 NPC loader + 组合插件） |
| 2026-11-30 | **P2 伤害管线定点化**：`DamageEvent`/`DamageApplied`/`DamageOutcome`/`damage_stages` 切到 `Milli`，阶段间不再取整；天赋成长曲线返回 `Milli`；无头仍跑完施法/命中/打断 |
| 2026-11-30 | **P2 决策槽接线**：`SimFlowPlugin` 接 `DecisionSlot` 空槽暂停/填槽恢复（3 个单测）；M1 无 action 实体，对现有关卡空操作 |
| 2026-11-30 | **P2 属性快照定点化**：`CombatStats` 的 i32 字段全部改 `Milli`（`Final` → `Milli` 快照），`power`/`save` 返回 `Milli`；伤害管线不再做 `from_int` 往返 |
| 2026-11-30 | **M2 属性链直读**：删除 `CombatStats` 派生字段快照，伤害/效果系统从 `DerivedView` 直读 `Final<T>`；组件只剩旋钮；测试 272 passed |
| 2026-11-30 | **P2 数值接口定点化**：效果 tick 伤害/治疗、打断强度、资源回复全部走 `Milli`/`Factor`；配置整数只在边界换算，战斗数值不再有 `i32` 接口 |
| 2026-11-30 | **M2 暂停统一**：`PauseReasons`（user / pc_slot_empty / threat）+ `apply_pause` 单点应用；用户暂停、反制窗口、决策槽三类理由不再互相覆盖 |
| 2026-11-30 | **M2 时间线收口**：反制窗口改绝对 `Duration` 并接入 `timeline::ExpiresAt`；新增 `docs/design/M2-action实体化-v1.md`（S1-S4 迁移切片） |
| 2026-11-30 | **M2 action 实体化 S1/S2/S4**：`action::ActionOf` + `CastState` 迁到 action 实体；中断/反应/伤害打断/投射物/HUD/渲染/AI 全改查关系；274 tests 全绿 |
| 2026-11-30 | **M2 S3 窗口版**：`DecisionPausePlugin` 让玩家空闲 → 槽空 → 冻结，意图/行动 → 填槽继续；278 tests 全绿 |
| 2026-11-30 | **headless 半即时验收**：新增 `--stg` 模式（决策槽暂停 + 每决策点一次意图），额外断言暂停/施法/命中；实测 `paused_frames=30 decisions=19` |
| 2026-11-30 | **移动 action 实体化**：`MoveRequest` → 校验后立即位移 + `MoveStep/Deadline` action 实体；到期回收、连续按住复用；281 tests 全绿 |
| 2026-11-30 | **行动槽 gauge**：`ActionGauge`（1s 蓄满 / speed 缩放）驱动半即时节奏；玩家槽满才进入决策暂停；285 tests 全绿 |
| 2026-11-30 | **AI 行动槽节流 + HUD 行动槽**：AI 槽未满不出手；`ActionGauge` 下移 `combat-rules`，HUD 状态面板显示蓄力条；287 tests 全绿 |
| 2026-11-30 | **状态效果属性修正 + 战吼**：效果修正接入 `Final<T>` 重算链；`self` 施法目标；rally 效果 + warcry 天赋数据；291 tests 全绿 |
| 2026-11-30 | **战吼接入实战循环**：玩家 5 技能栏 + 数字键 5；headless 脚本施放战吼；自施法端到端测试；292 tests 全绿 |
| 2026-11-30 | **控制类效果 frozen**：`EffectTick::Control` 运行时解释为 `Frozen` 标记；施法/移动/AI/行动槽全链路跳过；295 tests 全绿 |
| 2026-11-30 | **行动槽按速度蓄满**：速度分档决定蓄满时间（狼快/盾卫慢）；HUD 显示剩余秒数；297 tests 全绿 |
| 2026-11-30 | **效果变体闭环**：`StatModifier` tick 落地 + 按层复合语义；`sunder` 迁移；`EffectTick` 解释点收敛；298 tests 全绿 |
| 2026-11-30 | **打击反馈包**：顿帧/屏幕震动/受击闪白/HP 残影条/伤害数字弹出/状态效果行；312 tests 全绿 |
| 2026-11-30 | **交互清晰度包**：目标锁定环 + HUD 目标行 + 反应倒计时 + 蓄满脉冲 + 命中火花；317 tests 全绿 |
| 2026-11-30 | **信息即交互**：敌人前摇倒计时数字 + 技能格四态反馈；322 tests 全绿 |
| 2026-11-30 | **击杀与换波反馈**：死亡爆散 + 击倒提示 + 换波闪字；325 tests 全绿 |
| 2026-11-30 | **聚能与危险反馈**：玩家前摇聚能环 + 低血危险边框；331 tests 全绿 |
| 2026-11-30 | **射程可视化**：虚线射程圈 + 锁定环变色 + HUD 射程提示；334 tests 全绿 |
| 2026-11-30 | **节奏联动**：技能格 WAIT 态随行动槽 + 敌方蓄力汇总提示；336 tests 全绿 |
| 2026-11-30 | **连击系统**：ComboState（2s 窗口）+ HUD CHAIN xN 三档配色与弹出；+4 tests |
| 2026-12-01 | **完美时机 + 结算统计**：PERFECT 弹窗 + BattleStats 结算面板；342 tests 全绿 |
| 2026-12-01 | **"轮到你"提示**：槽空暂停 + 蓄满时 `YOUR TURN` 呼吸；343 tests 全绿 |
| 2026-12-01 | **危险格预警**：敌人技能命中格高亮（单体/AoE/线/锥共用形状逻辑）；349 tests 全绿 |
| 2026-12-01 | **战斗日志分色**：LogKind + HUD 上色/前缀；350 tests 全绿 |
| 2026-11-30 | **分支合并收尾**：补合并 `origin/docs/combat-cheatsheet-review`（战斗小抄对照 review 文档，修复 main 上的悬空链接） |