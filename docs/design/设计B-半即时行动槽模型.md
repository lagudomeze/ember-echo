# 设计 B《连锁》· 半即时行动槽模型（tick + 前摇 + 冷却）

> ⚠️ **历史文档（2026-11-18 整理）**：本文已被 [完整设计-余烬回响-v1.md](完整设计-余烬回响-v1.md) 取代。
> 仅用于查"为什么这么定"，**不要当作规范引用**；数值以 [战斗数值契约-v1.md](战斗数值契约-v1.md) 为准。
> 当前目标见 [../00-goal.md](../00-goal.md)，进度见 [../ROADMAP.md](../ROADMAP.md)。

> 你的提案：**每个可行动实体有一条行动槽；槽满时，怪物自动行动，PC 则暂停"逻辑时间"等待输入；行动有前摇与冷却；展示时间与逻辑时间分离。**
> 我的判断：**这个方向是对的，而且比我原来的"双阶段回合"更好。** 它一次统一了三件事：ToME4 的"速度差异"、回合制的"可规划"、动作游戏的"前摇/打断手感"。
> 但它不是一个可以模糊描述的模型——**有 4 个语义问题必须先定死，否则实现出来一定翻车**。本文就是把这 4 个问题定死。

---

## 0. TL;DR

| 结论 | 内容 |
|---|---|
| **模型名** | **STG：Stop-Time Gauge（可停时行动槽）** —— 连续时间模拟 + PC 就绪时冻结逻辑时间 |
| **统一了什么** | 速度（快慢）＝槽填充率；回合＝行动间隔；动作感＝前摇/打断/冷却 |
| **必须定死 4 件事** | ① 暂停边界（谁先结算）② 同时就绪的排序 ③ 前摇期能否被打断 ④ 冷却跑不跑 |
| **对 B 的最大收益** | "打断前摇"变成**主动玩法**（不只是被动断链），链机制和打断机制天然咬合 |
| **最大风险** | 确定性（必须整数 tick）、可读性（前摇条必须清晰）、平衡维度从 1 维变 2 维（槽速 × 冷却） |
| **建议** | 采用；但**只允许"PC 就绪时强制暂停"，不做自由暂停**；tick 固定 50ms；全部整数运算 |

---

## 1. 你的模型到底是什么（先命名，再定义）

这不是"半即时"，也不是"ATB"，更准确的名字是：

> **Stop-Time Gauge：逻辑时间是连续的，但只在"PC 无事可做"的间隙推进；PC 一就绪就冻结。**

用一句话对比：

| 模型 | 逻辑时间 | 玩家何时决策 | 速度差异 | 手感 |
|---|---|---|---|---|
| 纯回合制（ToME4） | 离散（每回合 1000 能量） | 每回合 | 靠能量成本 | 稳，但"静止" |
| ATB（FF） | 连续 | 条满时（不暂停） | 靠条速 | 急，但打断规划 |
| RTwP（博德） | 连续 | 自由暂停 | 靠动作速度 | 复杂，可读性差 |
| **STG（你的提案）** | **连续但可冻结** | **PC 槽满时强制冻结** | **槽速 + 前摇** | **稳 + 有动作感** |

**为什么它比纯回合制好**：纯回合制里"速度"只能表达为"能量成本折扣"，是个很抽象的乘数；STG 里"速度"直接是**"你 1.33 秒动一次，我 2 秒动一次"**——**玩家能直接感受到快慢**，而且**前摇让"快"有了战术含义**（快的人能打断慢的人）。

**为什么它比 ATB 好**：ATB 不暂停，玩家在"看条走"的时候做决策，打断规划；STG 在 PC 就绪时冻结，**给足思考时间**——这正是"深构筑 roguelike"需要的。

---

## 2. 必须定死的 4 个语义问题

### 2.1 问题①：暂停边界——"PC 就绪的那一 tick，先结算谁？"

**错误做法**：PC 槽一满立刻暂停 → 怪物的前摇冻结在半空 → 玩家可以"无限观察" → 前摇失去意义。

**正确规则（推荐）**：

```text
每个 tick 的结算顺序（固定）：
  1. 推进所有实体的行动槽（gauge += 填速）
  2. 收集本 tick 内"到期"的事件（槽满 / 前摇结束 / 冷却结束），按 (到期tick, 实体id) 排序
  3. 依次执行到期事件
     - 怪物槽满 → 立即开始行动（进入自己的前摇）
     - PC 槽满 → 标记"待决策"，但不暂停
  4. 本 tick 所有事件结算完后，若 PC 处于"待决策" → **冻结逻辑时间**
```

**关键**：**暂停发生在"一 tick 全部结算完之后"**。所以不存在"子弹停在空中"——PC 暂停时，所有本 tick 该发生的事都已经发生完了。玩家看到的是一个**完整的状态快照**。

### 2.2 问题②：同时就绪——"三个怪和 PC 同时满了，谁先？"

```text
排序键 = (就绪tick, 实体id)
就绪tick 相同 → id 小的先
PC 与怪物同时就绪 → PC 优先（体验优先，且可预期）
```

**为什么不用"速度高先"**：速度已经体现在"槽满的 tick 更早"里了；同一 tick 再用速度排序会造成"速度双重收益"（既快又先），导致快怪无解。

### 2.3 问题③：前摇期能否被打断——这是整个模型的价值所在

```text
实体进入"前摇"后：
  - 可以被"打断"（interrupt）
  - 打断条件（满足任一）：
      a) 单次伤害 ≥ 10% 最大 HP
      b) 受到控制（眩晕/冰冻/定身）
      c) 打断者速度 ≥ 目标速度 × 1.2，且单次伤害 ≥ 6% 最大 HP   ← "快打慢"的额外收益
  - 打断后：
      - 前摇取消，技能不进冷却（或进半冷却）
      - 行动槽返还 30%（给"被打断但不至于全亏"的缓冲）
      - 链减半（若被打断者是 PC）
```

**这一条把"速度"从"多打几下"升级成"战术优势"**：
- 快角色不只打得频繁，还能**打断敌人的大招前摇**；
- 慢角色（高伤害/重甲）必须**用防御/走位保护自己的前摇**；
- 于是"速度 vs 伤害"的取舍变得真实。

### 2.4 问题④：冷却跑不跑——"暂停时冷却会恢复吗？"

```text
冷却、前摇、状态持续时间，全部跑在"逻辑时间"上 → PC 暂停时全部冻结。
```
**否则**：玩家可以"暂停等冷却"，冷却就失去意义。
**副作用**：这也意味着"冷却"实际上是"以行动次数计"的（因为逻辑时间只在 PC 非就绪时走），**这反而是好事**——冷却对玩家是"再等 N 次行动"，而不是"等 N 秒"，更可读。

---

## 3. 完整规范（可直接写进代码）

### 3.1 时间基准

| 项 | 值 | 说明 |
|---|---|---|
| tick | **50 ms** | 20 tick/秒；整数运算，不用 float 累加 |
| 行动槽 | **0 - 1000（整数）** | |
| 填速 | `speed × 0.25`/tick（定点数，×100 存整数） | speed 100 → 25/tick → 40 tick = 2.0 秒 |
| 逻辑时间 | `logic_tick: u64` | 只在非冻结时 +1 |
| 展示时间 | `render_time: f32` | 插值渲染，与逻辑解耦 |

### 3.2 速度 → 行动间隔（已算好）

| speed | 间隔 | 10 秒行动次数 | 定位 |
|---|---|---|---|
| 50 | 4.00 s | 2.5 | 沉重（石像/重甲） |
| 75 | 2.67 s | 3.7 | 慢（重武器/坦克） |
| **100** | **2.00 s** | **5.0** | **基准（人类）** |
| 125 | 1.60 s | 6.2 | 快（刺客/轻甲） |
| 150 | 1.33 s | 7.5 | 很快（疾风/野兽） |
| 200 | 1.00 s | 10.0 | 极端（Boss 狂暴） |

> **设计含义**：speed 150 的敌人 = 你每动 2 次它动 3 次。这个"2:3"直觉玩家能立刻理解，比"能量 800 vs 1000"直观得多。

### 3.3 动作的三段时间（前摇/生效/后摇）

```text
[前摇 Windup] → [生效 Hit] → [后摇 Recovery] → [冷却 Cooldown]
   可被打断        瞬时         不可行动          技能不可用
```

| 动作类型 | 前摇 | 后摇 | 冷却 |
|---|---|---|---|
| 普通攻击 | 0.20 s | 0.15 s | 0 |
| 轻技能（600） | 0.30 s | 0.20 s | 2 s |
| 中技能（800） | 0.45 s | 0.25 s | 4 s |
| 重技能（1000） | 0.65 s | 0.30 s | 6 s |
| 终结技（1200） | **1.00 s** | 0.40 s | 8 s |
| 防御姿态 | 0.10 s | 0（持续到下次行动） | 3 s |
| 移动 1 格 | 0.15 s | 0.10 s | 0 |

**设计含义**：
- **终结技前摇 1 秒** = 在 Boss 战里"很可能被打断"——**大招是有风险的**，不是无脑放；
- **防御前摇 0.1 秒** = 几乎即时，可以作为"应对打断"的手段；
- **移动极短** = 走位是自由的，不会被前摇锁死。

### 3.4 中断与硬直（新增的数值轴）

```text
硬直抗性 Stagger = 10% + 1.5%×CON + 装备 − 目标速度差修正   # 上限 60%
打断概率 = clamp( (伤害 / 最大HP − 阈值) × 系数 , 0 , 1 )
简化实现：按 §2.3 的 a/b/c 三条硬判定，不做概率
```

> **建议先用"硬判定"，不要用概率**——前摇被打断是"手感事件"，玩家必须能预判，概率会破坏可读性。

### 3.5 暂停的 UI 语义

```text
PC 槽满 → 逻辑冻结 → 进入"战术视角"：
  - 屏幕轻微降饱和
  - 所有敌人的前摇条、冷却、出生点、下个就绪时间 全部显示
  - 玩家可以做 1 个动作（技能/移动/防御/等待）
  - 动作前摇结束后，若还有事可做（例如技能是瞬发），逻辑立即恢复
```

**不做"自由暂停"**：自由暂停会让"时间"变成摆设，也会让节奏失控（玩家按空格思考 5 分钟）。**PC 就绪时的冻结已经提供了全部思考时间。**

---

## 4. 它怎么和"链"咬合（这是最妙的地方）

### 4.1 链的累积改为"动作序列"

| 旧（回合制） | 新（STG） |
|---|---|
| 链在"命中"时 +1/+2 | 链在"动作**生效**时" +1/+2（前摇被打断则不加） |
| 一回合不攻击 −2 | **超过 1 个行动周期未造成伤害 −2**（按逻辑时间算） |
| 受击 >15% HP 减半 | **前摇被自己被打断：减半**；**被控：清空** |

### 4.2 新增玩法：主动打断

```text
玩家看到"控场法师 前摇 0.7/1.0 秒（要放眩晕）"
  → 选择：① 这 0.3 秒内用突刺（快，前摇 0.2s）打断它 → +1 链，且阻止断链
           ② 用防御（0.1s 前摇，抗控+30%）硬吃
           ③ 赌它打不中
```

**这比"回合制里看到意图然后选技能"更紧张、更有动作感，但仍然是"可计算"的**——因为你冻着时间在想。

### 4.3 打断 → 断链 → Overdrive 的完整循环

```text
打满链(20+) → 找敌人前摇窗口 → 用终结技（前摇 1s，会被打断！）→
  成功：Overdrive ×2.7 必暴击
  失败：链减半、白白浪费 1 秒
→ 于是"什么时候放大招"= 读敌人的前摇节奏
```

**结论：STG 把"链"从一个"计数器"变成了"节奏游戏"——但节奏是算出来的，不是按出来的。**

---

## 5. 数值调整（相对细化版的改动）

| 项 | 旧值 | 新值 | 原因 |
|---|---|---|---|
| 能量 | 1000/回合 | **删除**（改为行动槽） | 统一为时间 |
| 移动成本 | 300 能量 | 前摇 0.15s，无冷却 | 走位自由 |
| 轻/中/重技能 | 600/800/1000 能量 | **冷却 2/4/6 s** | 冷却替代能量 |
| 终结技 | 1200 能量 | **前摇 1.0s + 冷却 8s** | 风险代替成本 |
| 玩家 HP | `60 × 1.095^(Lv-1)` | 不变 | |
| 普怪 HP | 2.0 × 有效DPR | 不变（但 DPR 要按"每 2 秒"重算） | 见下 |
| 战斗时长 | 2/6/11 **回合** | 2/6/11 **行动周期 ≈ 4/12/22 秒** | 更直观 |

**DPR 口径要改**：原来的 DPR 是"每回合"，现在是"每 2 秒（一次行动）"。所以：

```text
DPR_new = DPR_old / 1        # 每次行动 ≈ 原来的一回合
→ 怪物 HP 不变，但"战斗时长"从"回合数"变成"秒数"：
   普怪 2 次行动 = 4 秒；精英 6 次 = 12 秒；Boss 11 次 = 22 秒
```
> **注意**：Boss 战 22 秒太短了——所以 STG 下 **Boss HP 要 ×2.5**（TTK 从 11 次行动拉到 25-28 次行动 ≈ 55 秒）。这是采用 STG 后必须做的一处平衡修正。

---

## 6. Bevy 实现方案

### 6.1 时间分层

```rust
// 逻辑时间：固定 50ms tick，整数，可冻结
#[derive(Resource)]
struct SimClock { tick: u64, frozen: bool }

// 展示时间：浮动，用于插值渲染
#[derive(Resource)]
struct RenderClock { time: f32 }

// 固定步长：50ms
app.insert_resource(Time::<Fixed>::from_hz(20.0));
```

**关键**：**逻辑系统全部跑在 `FixedUpdate`，且用 `run_if(sim_running)` 门控**；渲染跑在 `Update`，用 `RenderClock` 插值。

```rust
fn sim_running(clock: Res<SimClock>) -> bool { !clock.frozen }

app.add_systems(FixedUpdate, (
    advance_gauges,
    collect_due_events,
    execute_events,
    check_pc_ready_and_freeze,
).chain().run_if(sim_running));
```

### 6.2 组件

```rust
#[derive(Component)] struct Speed(pub u32);              // 100 基准
#[derive(Component)] struct ActionGauge { cur: u32, max: u32 }  // 0..1000
#[derive(Component)] struct Windup { remaining_ticks: u32, action: ActionId }
#[derive(Component)] struct Recovery { remaining_ticks: u32 }
#[derive(Component)] struct Cooldowns { map: HashMap<SkillId, u32> }  // 剩余 tick
#[derive(Component)] struct Stagger { resistance: u32 }   // 硬直抗性

#[derive(States, Default, PartialEq, Eq, Clone, Debug)]
enum SimState { Running, PlayerTurn }

#[derive(Event)] struct ActionStarted { actor: Entity, action: ActionId, windup_ticks: u32 }
#[derive(Event)] struct ActionResolved { actor: Entity, action: ActionId }
#[derive(Event)] struct ActionInterrupted { actor: Entity, action: ActionId }
```

### 6.3 系统顺序（固定，保证确定性）

```text
FixedUpdate（sim_running 且 SimState::Running）:
  1. advance_gauges            槽 += 填速
  2. advance_timers            前摇/后摇/冷却 各减 1
  3. collect_due_events        收集：槽满 / 前摇结束 / 冷却结束
  4. sort_events               (due_tick, entity_id) 稳定排序
  5. execute_events            怪物槽满→开始前摇；前摇结束→生效
  6. apply_damage_and_interrupt 伤害→检查打断
  7. check_pc_ready            PC 槽满 → SimState::PlayerTurn
  8. advance_clock             tick += 1

PlayerTurn 状态:
  - 玩家输入 → 校验（冷却/前摇未进行）→ ActionStarted
  - 动作生效/前摇结束 → SimState::Running
```

### 6.4 确定性清单

1. **整数 tick**，禁止 `delta_seconds` 直接进逻辑；
2. 事件排序键 **必须含 entity id**，且 id 分配也要确定性；
3. RNG 按 `(run_seed, tick, event_index)` 派生，不用全局随机；
4. 同一 tick 内的 `HashMap` 迭代 → **改成 `Vec` + 排序**；
5. 回放：每 tick 存 `state_hash`（最近 600 tick），可二分定位发散点。

### 6.5 渲染插值

```text
槽条显示 = lerp(上一tick的gauge, 当前tick的gauge, render_alpha)
前摇条   = (总前摇 − 剩余) / 总前摇，用 render_time 平滑
```
**逻辑冻结时渲染也冻结**（PC 回合就是"静止画面 + UI 高亮"），避免"时间停了但特效还在动"的错位感。

---

## 7. UML

### 7.1 状态图：实体的行动状态机

```mermaid
stateDiagram-v2
    [*] --> Charging: 出生/行动结束
    Charging --> Ready: 槽满(1000)
    Ready --> Windup: 开始动作（扣槽）
    Windup --> Resolved: 前摇结束
    Windup --> Interrupted: 受击超阈值或被控
    Resolved --> Recovery: 生效
    Recovery --> Charging: 后摇结束
    Interrupted --> Charging: 返还三成槽
    Charging --> Frozen: PC就绪（全局冻结）
    Frozen --> Charging: PC完成动作（恢复）
```

### 7.2 时序图：PC 打断敌人前摇（一次完整交互）

```mermaid
sequenceDiagram
    autonumber
    participant SIM as SimClock
    participant E1 as 控场法师
    participant P as 玩家
    participant CR as CombatResolver
    participant UI as HUD

    SIM->>E1: 槽满 → 开始前摇(眩晕, 1.0s)
    E1-->>UI: 显示前摇条 0/1000ms
    SIM->>SIM: 推进 200ms
    P->>SIM: 槽满 → 冻结(PlayerTurn)
    UI-->>P: 战术视角：法师前摇 20%
    P->>CR: 突刺(前摇 200ms)
    SIM->>SIM: 恢复时间
    SIM->>CR: 200ms 后突刺生效
    CR->>E1: 伤害 = 12% 最大HP
    CR->>E1: 打断判定：≥10% → 打断
    E1->>E1: 前摇取消，返槽 30%，冷却不触发
    E1-->>UI: "打断！" + 法师踉跄
    P->>P: 链 +2（命中 + 打断奖励）
    Note over E1: 法师需重新蓄力 → 玩家赢得 2 秒窗口
```

### 7.3 组件图：Bevy ECS 结构

```mermaid
flowchart TB
    subgraph Time["时间层"]
        FC["SimClock<br/>tick/frozen"]
        RC["RenderClock<br/>插值"]
        TS["SimState<br/>Running/PlayerTurn"]
    end
    subgraph ECS["实体组件"]
        G["ActionGauge"]
        W["Windup"]
        R["Recovery"]
        CD["Cooldowns"]
        SP["Speed"]
        ST["Stagger"]
    end
    subgraph Systems["系统（FixedUpdate，固定顺序）"]
        S1["advance_gauges"]
        S2["advance_timers"]
        S3["collect_and_sort_events"]
        S4["execute_events"]
        S5["damage_and_interrupt"]
        S6["freeze_if_pc_ready"]
    end
    subgraph View["表现层（Update）"]
        HUD["槽条/前摇条"]
        VFX["打断特效"]
        AUD["音效"]
    end
    FC --> S1
    TS --> Systems
    SP --> S1 --> G
    S2 --> W
    S2 --> R
    S2 --> CD
    S3 --> S4 --> S5
    S5 --> W
    S5 --> ST
    S6 --> TS
    G --> HUD
    W --> HUD
    S5 --> VFX
    S5 --> AUD
    RC --> HUD
```

### 7.4 类图：与《连锁》数值系统的关系

```mermaid
classDiagram
    class SimClock { +u64 tick; +bool frozen; +advance() }
    class Actor {
        +Speed speed
        +ActionGauge gauge
        +Windup windup
        +Cooldowns cooldowns
        +Stagger stagger
        +int chain
    }
    class ActionDef {
        +u32 windup_ms
        +u32 recovery_ms
        +u32 cooldown_ms
        +Tag tagIn
        +Tag tagOut
        +f32 coef
    }
    class InterruptRule {
        +u32 damageThresholdPct
        +u32 speedRatioPct
        +onInterrupt(Actor)
    }
    class ChainSystem { +onActionResolved(Actor); +onInterrupted(Actor) }
    SimClock --> Actor : 驱动
    Actor --> ActionDef
    InterruptRule --> Actor
    ChainSystem --> Actor
```

---

## 8. 这个模型带来的 4 个新设计问题（必须提前想）

| # | 问题 | 解法 |
|---|---|---|
| 1 | **"抢行动"问题**：PC 与怪物同时就绪，玩家总想先手 | PC 优先（§2.2）；但"被包围"时敌方会先结算 → 包围危险 |
| 2 | **"前摇太长没人用"**：终结技 1s 前摇，玩家会永远不用 | 给"安全窗口"：敌人后摇/冷却时是安全放大招的时机 → 这才是 Boss 战的节奏博弈 |
| 3 | **"速度通胀"**：堆速度到 200 就能打断一切 | 速度上限 150（玩家）；打断还要求"伤害≥6-10%HP"，光快没用 |
| 4 | **"慢角色没法玩"**：慢 = 少动 = 弱 | 慢角色的补偿：单次伤害更高、前摇更短（重武器硬直抗性更高）、有"反击"机制 |

---

## 9. 与其它方案的对比（结论表）

| 方案 | 开发量 | 深度 | 动作感 | 可读性 | 确定性 | 推荐 |
|---|---|---|---|---|---|---|
| 纯回合制（细化版） | 低 | ★★★★ | ★☆ | ★★★★★ | ★★★★★ | 备选 |
| **STG（你的提案）** | **中** | **★★★★★** | **★★★☆** | **★★★★** | **★★★★（整数 tick 后）** | **✅ 推荐** |
| ATB（不暂停） | 中 | ★★★ | ★★★★ | ★★★ | ★★★★ | 后置 |
| RTwP | 高 | ★★★ | ★★★★ | ★★ | ★★ | 不做 |
| 纯动作 | 极高 | ★★ | ★★★★★ | ★★★ | ★★★ | 不做 |

**为什么 STG 深度更高**：它多了一个免费的设计维度——**"时间窗口"**。玩家不只在选"打哪个技能"，还在选"什么时候打"；敌人不只在"有意图"，还有"前摇可被抢"。**深度直接翻倍，而可读性只降半星。**

---

## 10. 实施建议（分三步，别一次到位）

| 阶段 | 内容 | 周期 | 验证 |
|---|---|---|---|
| **Step 1** | 槽 + tick + PC 冻结 + 基础动作（无前摇无冷却） | 1 周 | 能感受到"快怪动得多" |
| **Step 2** | 加前摇/后摇/冷却 + 打断判定 + 前摇条 UI | 2 周 | 玩家会主动打断 |
| **Step 3** | 与链系统耦合 + 平衡（Boss HP ×2.5） | 2 周 | 链在 STG 下仍然"能攒、能断、能兑现" |

---

## 11. 一页纸总结

```
模型：STG（Stop-Time Gauge）
  tick 50ms · 槽 0-1000 · 填速 = speed×0.25/tick · speed100 = 2s/次
  暂停：PC 槽满时冻结逻辑时间（本 tick 全部结算完之后）
  排序：(就绪tick, entity_id)，PC 优先
  动作：前摇 → 生效 → 后摇 → 冷却；前摇可被打断（≥10%HP / 被控 / 快打慢 6%）
  打断：取消前摇、返槽30%、链减半（PC）
  冷却/前摇/状态：全跑逻辑时间，暂停时冻结
  确定性：整数 tick、稳定排序、事件含 id、RNG 按 (seed,tick,idx)
  渲染：插值；冻结时画面也冻结
平衡修正：Boss HP ×2.5（TTK 11 次行动 → 25-28 次 ≈ 55 秒）
```

