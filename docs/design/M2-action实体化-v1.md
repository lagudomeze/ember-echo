# M2 · Action 实体化（v1 设计）

> 状态：**S1/S2/S4 已落地；S3 窗口版已落地**（2026-11-30）。目标：把"一次行动"从施法者身上的 `CastState`
> 升格为**独立实体**，让"行动进行中"能被 `DecisionSlot`、暂停模型、时间线统一观测。
>
> 依据：
> - [`调度与暂停规范-v1.md`](调度与暂停规范-v1.md) §4（`ScheduledAction` + `Deadline` + `resolve/end`）
> - [`2026-11-13-Action实体化-批判性review.md`](../discussions/2026-11-13-Action实体化-批判性review.md)
>   ——"定义 / 实例 / 执行"必须分层，执行载体要独立
> - 现状代码：`combat-rules::combat::cast`（`CastState` 在施法者身上）、
>   `combat::time::{Deadline, Due, DecisionSlot, SimFlow}`、`app-sim::flow::PauseReasons`

## 1. 现状（M1 已实现的部分）

| 概念 | 现在的载体 | 说明 |
|---|---|---|
| 定义 | 天赋实例实体（`TalentParts`） | 数据来自 `data/talents/*.talent.scn.json`，loader 产出 `ScenePatch` |
| 实例状态 | 天赋实例实体（`TalentLevel` / `CooldownRemaining`） | 每角色一份，随角色生成 |
| 执行 | **施法者身上的 `CastState`** | 绝对时刻 `started_at/hit_at/ends_at` + `Deadline`，由 `cast_tick_system` 消费 `Due` 推进 |
| 时间线 | `Deadline` + `Due` + `collect_due` | 绝对时刻、每步重建到期表，已统一 |
| 暂停 | `PauseReasons` + `apply_pause` | 用户 / 槽空 / 威胁三类理由单点应用 |

**结论**：时间与暂停底座已经就绪；缺的是"执行"没有实体身份——
所以 `DecisionSlot` 无法指向"正在执行的 action"，玩家待决策暂停也接不上。

## 2. 目标模型

```text
角色（caster）
├─ Final<...>（派生值，伤害管线直读）
├─ TalentList → [天赋实例]            ← 定义 + 实例状态
└─ DecisionSlot(Option<Entity>)       ← 指向"正在执行的 action 实体"

Action（执行实体，一次使用一个）
├─ ActionOf(owner)                    ← 关系：属于哪个角色
├─ ActionTalent(talent_instance)      ← 用的是哪份天赋实例
├─ CastState { phase, windup, ... }   ← 动作自身状态（从角色身上搬过来）
├─ ScheduledAction { resolve_at, end_at, resolved }
└─ Deadline                           ← 下一个要处理的时间点
```

- **一个角色同时最多一个 action**：`start_action` 先检查 `DecisionSlot` / 现有 `ActionOf`；
  重复请求直接拒绝（对应规范 §4.3 "同名动作禁止叠加"）。
- `resolve_at` 到点 → 发 `CastActivated`（伤害/效果/投射物入口不变）；
- `end_at` 到点 → 发 `CastFinished`，despawn action，清 `DecisionSlot`；
- 打断 → despawn action（不结算）+ 半冷却，清 `DecisionSlot`；
- **玩家待决策**：action 结束清槽 → `PauseReasons.pc_slot_empty = true` → 冻结逻辑时间；
  玩家下一次输入生成新 action 并填槽 → 继续。移动同理（每步一个瞬时 action）。

## 3. 迁移切片（每片可独立验证）

| 切片 | 内容 | 验收 |
|---|---|---|
| **S1 ✅ 已落地** | `combat-rules` 新增 `action` 模块：`ActionOf` 关系、`ScheduledAction`、`start_action(owner, talent, target)`、`advance_actions`（到 `resolve_at` 发 `CastActivated`、到 `end_at` 发 `CastFinished` 并 despawn）；`CastState` 移到 action 实体 | 既有 `cast_flow` 测试全绿（把断言从"角色身上"改到"action 实体"） |
| **S2 ✅ 已落地**（与 S1 同批） | 中断/反应/投射物/天赋实例全部改查 `ActionOf`；施法者身上不再有 `CastState` | 打断、反应窗口、投射物测试全绿 |
| **S3 🟡 窗口版已落地** | 玩家施法/移动生成 action 并填/清 `DecisionSlot`；`PauseReasons.pc_slot_empty` 生效 | 无头脚本下 `paused_frames` 增加；日志仍跑完"施法→命中→打断→状态" |
| **S4 ✅ 表现层已改读关系**（窗口版手测待做） | 表现层（HUD 前摇条、AI "正在施法"判定）改读 action 实体关系 | 窗口版手测无回归 |

## 4. 不做 / 风险

- **不做**：行动槽速度（gauge）、同帧多 action、跨 action 组合链、行动队列、回放。
  这些等 S3 跑通、行动单点可观测后再讨论。
- **风险**：`CastState` 的消费者多（HUD/render/AI/测试约 50 处），S1/S2 必须分开提交；
  每片都跑全量 `cargo test --workspace`，避免"测试全绿但窗口版首帧 panic"。
- **兼容**：迁移期 `content::combat::cast` 的 re-export 路径保持可用；
  `CastState` 字段不删，只换承载实体。
- **落地差异（S1 实际实现）**：`ScheduledAction` 暂与 `CastState` 合并——`hit_at` / `ends_at`
  就是 resolve/end 两个时刻，避免两份时间表；等 S3 出现"非施法 action"（移动/冲锋）时再抽独立组件。
- **落地差异（行为）**：action 实体改变 archetype 顺序，AI 查询遍历顺序随之变化，
  同 seed 的无头 smoke 数值会与拆分前略有差异（`hp`/`damage_total` 变化），属预期。
- **落地差异（S3 实际实现）**：决策槽插件 `DecisionPausePlugin` **只装窗口版**；
  `LogicPlugin`/headless/测试保持连续推进（无"玩家空闲"概念）。移动暂用固定
  `MOVE_ACTION_SECS = 0.25s` busy 窗口模拟耗时，等移动做成真实 action 实体后换成 `ends_at`。
  headless STG 脚本已落地（`--headless --stg`：槽空 → 一次意图 → 行动结束再暂停）；
  移动已升级为真实 action 实体（`app-sim::move_action`：`ActionOf + MoveStep + Deadline`，
  位移在开始时结算，到期 despawn，连续按住复用同一实体）；
  行动槽（gauge）已落地（`app-sim::gauge`：1s 蓄满 / speed 缩放；槽满才允许清 `DecisionSlot`）；
  后续待做：AI 行动槽节流、按速度计算蓄满时间、冲锋/位移技能 action 实体。

## 5. 与 M2 验收的关系

ROADMAP M2 出口"无头用例跑完施法→命中→打断→状态 + `paused_frames > 0`"当前已满足（M1 路径）。
本设计是**把执行层做成可观测实体**，让"槽空 → 暂停 → 下意图 → 继续"从机制演示变成真实节奏；
不改变现有数值契约（`战斗数值契约-v1`）。
