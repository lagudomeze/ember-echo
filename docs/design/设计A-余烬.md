# 设计 A《余烬》Ember · 场域回合制

> **一句话**：你是一个"会操控环境的弱者"——怪物比你强，但**火、水、油、蒸汽、电是你的武器**。
> **核心问题**：环境交互能不能从"彩蛋"变成"核心玩法"？本设计给出的答案是：**能，只要把环境做成"可计算、可预测、可计划"的棋盘资源。**

---

## 1. 核心循环

### 1.1 三层循环

```text
[战斗 · 回合] 观察环境与走位 → 施放/引燃 → 环境结算 → 敌人被地形伤害 → 补刀
                       ↑______________________________________|
[探索 · 分钟] 找可燃/导电/水源/油渍 → 布置"引线" → 把怪引入陷阱 → 拾取
                       ↑______________________________________|
[战役 · 小时] 8-12 小时小战役：4 幕 × 1 个主环境 → 解锁新元素 → 打 Boss
```

### 1.2 为什么这样设计

- **弱角色 + 强环境** = 玩家必须动脑，而不是堆数值 → 满足"掌控感"；
- **每幕一个主环境**（森林/洞窟/沼泽/冰窟）→ 学习曲线平滑，不会一上来教 5 种反应；
- **环境对敌我同一套规则** → 敌人也会被烧、被电，玩家能"借刀杀人" → 涌现故事。

---

## 2. 基本数值（可直接进表）

### 2.1 属性与派生

```text
主属性：STR / DEX / CON / WIL，各 10 起步，每级 2 点自由分配
POW  = 10 + 0.55×(主属性 - 10) + 装备        # 主属性每点 = 0.55 威力
ACC  = 15 + 1.4×Lv + 0.6×DEX + 装备
EVA  = 8  + 1.2×Lv + 0.5×DEX + 装备
ARM  = 0.8×STR + 装备
HRD  = 30% + 2%×STR + 装备（上限 60%）
CRIT = 5% + 0.4%×Lv + 装备（上限 75%）
PEN  = 0.5×STR + 武器 + 技能（上限 70%）
RES  = 1 - Π(1-r)，上限 70%
```

### 2.2 资源：能量制（Energy）

| 项 | 值 | 说明 |
|---|---|---|
| 每回合能量 | 1000 | 所有单位 |
| 移动 1 格 | **300** | 一回合最多走 3 格（或走 2 格 + 攻击） |
| 普通攻击 | **1000** | 占满一回合 |
| 轻技能 | **600** | 一回合可"轻技能 + 走 1 格" |
| 重技能 | **1200** | 需要攒能量（跳过/加速） |
| 防御姿态 | **500** | 获得 30% 减伤直到下回合 |
| 加速 buff | +25% 能量/回合 | 但受到伤害 +10%（有代价） |

**为什么用能量制**：让"走位 / 轻技能 / 重技能 / 防御"变成同一个资源池的取舍——**每一回合都在做决策**，这是回合制的深度来源。

### 2.3 伤害公式（五段流水线）

```text
① base = 武器伤害 × 技能系数 × (1 + POW/80) × (1 + CRIT×(暴击倍率-1))
② base -= min( max(0, ARM - PEN), HRD × base )          # 护甲：小伤害免疫、大伤害穿透
③ base ×= (1 - max(0, RES - PEN_res))                    # 抗性：百分比，≤70%
④ base  = max(1, base - DR_flat)                         # 平减：对多段小伤害强
⑤ 环境/真实伤害跳过 ③，只吃 ④
```

### 2.4 成长与 TTK（本设计专属曲线）

```text
武器/技能强度 = 11.0 × 1.090^(Lv-1)
玩家 DPR      ≈ 10~11 × 1.09^Lv × (1+POW/80) × 命中85% × 暴击期望1.144
玩家 HP       = 70 × 1.105^(Lv-1)
减伤 DR       = 0.50 × Lv/(Lv+20)         # Lv1 2% → Lv50 36%
普通怪 HP     = 2.5 × DPR                 # TTK ≈ 2.5 回合
精英 HP       = 8 × DPR                   # TTK ≈ 8 回合
Boss HP       = 13 × DPR                  # TTK ≈ 13 回合
```

| Lv | POW | DPR | HP | DR | EHP | 普怪HP | 精英HP | BossHP | 普怪伤害/回合 | 1v1存活 |
|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 10 | 11 | 70 | 2% | 72 | 28 | 91 | 147 | 5.0 | 14 回合 |
| 5 | 12.2 | 16 | 104 | 10% | 116 | 41 | 131 | 213 | 8.1 | 14 |
| 10 | 15 | 26 | 172 | 17% | 206 | 65 | 208 | 337 | 14.4 | 14 |
| 20 | 20.5 | 65 | 467 | 25% | 622 | 162 | 520 | 845 | 43.6 | 14 |
| 25 | 23.2 | 103 | 769 | 28% | 1,064 | 257 | 822 | 1,336 | 74.5 | 14 |
| 35 | 28.7 | 256 | 2,086 | 32% | 3,060 | 640 | 2,049 | 3,330 | 214 | 14 |
| 50 | 37 | 1,004 | 9,329 | 36% | 14,512 | 2,510 | 8,032 | 13,052 | 1,016 | 14 |

> **自洽校验**：`普怪HP/DPR = 2.5`、`EHP/普怪伤害 = 14`——恒定，说明曲线没跑偏。**但注意：单只怪打不死你 → 必须靠"围殴 + 环境"制造威胁**（这也是设计意图：逼玩家用环境）。

### 2.5 怪物数值预算

| 类型 | HP | 伤害/回合 | 命中 | 行为 |
|---|---|---|---|---|
| 杂兵（3-6 只一群） | 2.5×DPR | 7% 玩家 EHP | 65% | 近战冲锋 / 远程齐射 |
| 精英 | 8×DPR | 8% EHP | 70% | 带 1 个元素技能 + 1 个控制 |
| Boss | 13×DPR | 10% EHP | 80% | 2-3 阶段，每阶段换环境机制 |

---

## 3. 数值如何衍生机制（本设计的核心）

### 3.1 机制总览：一个"环境引擎"驱动三件事

```text
                    ┌────────────────────┐
                    │   环境引擎 EnvEngine │
                    │ 3槽位 + 18反应表 +  │
                    │ 环境时钟(100 tick)   │
                    └─────────┬──────────┘
         ┌────────────────────┼────────────────────┐
         ▼                    ▼                    ▼
  ① 地形伤害            ② 地形改造            ③ 借力敌人
  (火/毒/电/坠落)       (冰面/蒸汽遮蔽/        (把怪推进火里/
                          水导电)               引怪踩陷阱)
```

### 3.2 能量制 × 环境：为什么是"场域回合制"

- **环境结算在环境时钟上（每 100 tick）**，而玩家动作消耗能量 → **加速玩家能"多动几次"，但不改变火的绝对节奏**；
- 于是"在火里多站一回合"= 多挨一次环境伤害，**时间成为可计算的成本**；
- 例：Lv10 火 I2 每回合 5 伤害，玩家 HP 172 → 站 3 回合掉 15 点（8.7%），**痛但不致命**，逼玩家"要么灭火、要么离开、要么利用它"。

### 3.3 18 条反应表（完整版见 `../03-environment.md`，这里给"机制衍生"视角）

| 反应 | 机制衍生 | 玩法含义 |
|---|---|---|
| 火 + 草 | 蔓延（P=25%/tick，越远越弱） | 一片草地 = 一个"移动的火墙" |
| 火 + 油 | 火墙 I3、持续 6 回合 | **油是"地形武器"，可预铺引线** |
| 火 + 水 | 蒸汽 I2、T3-6 | 蒸汽遮挡 → 远程怪打不中你 |
| 蒸汽 + 冰 | 凝结成水洼 | 水洼 + 电 = 连锁导电 |
| 电 + 水 | 跳 2 格、伤害 ×1.5 | 一次电击清一排 |
| 电 + 金属 | 跳跃 +2 格、点燃油（30%） | 金属地板 = 导电网络 |
| 毒气 + 火 | 爆燃（伤害 3、范围点燃） | 陷阱式"炸弹" |
| 雨 + 火 | 火衰减加速 | 天气是"免费的灭火器" |
| 风 + 烟/火 | 蔓延方向偏置 | 风向 = 可读的战术信息 |

### 3.4 8 个流派（4 职业 × 2 分支）

| 职业 | 分支 | 核心机制 | 环境用法 |
|---|---|---|---|
| **焰术师**（火） | 焚城 | 火墙/燃油/爆炸 | 铺油、点火、连锁爆燃 |
| | 余烬 | 燃烧 DoT、灰烬复燃 | 用敌人尸体/残留火焰滚雪球 |
| **霜语者**（冰） | 冻结 | 冰面/减速/冻结 | 冻水面走位、蒸汽凝水 |
| | 碎裂 | 对冻结目标暴击 | 冰+物理组合 |
| **雷刃**（电） | 导电 | 电链/导电扩散 | 水+电清场、金属地板 |
| **沼行者**（毒/自然） | 腐蚀 | 毒云/酸液/破甲 | 毒气+火引爆 |

> **每个流派只有一个"环境钩子"**——少而清晰，玩家 3 场内能记住。

---

## 4. 展现形式（画面 / UI / 音频 / 反馈）

### 4.1 画面：8 层渲染（像素 2.5D 俯视）

| 层 | 内容 | 表现手法 |
|---|---|---|
| 0 地面 | 材质 + 湿度/油/焦黑 | 调色板替换 + 正片叠底；湿润加深 + 高光 |
| 1 液体 | 水/酸/岩浆 | 3 档深度色带 + 8 位邻接掩码拼边 |
| 2 覆盖 | 火/电/冰/网 | 火 3 帧循环；电 2 帧闪 |
| 3 单位 | 角色/怪物（y 排序） | 火中角色下半身叠火光；烟在角色上方 |
| 4 粒子 | 火星/蒸汽/灰烬 | ≤512，池化，不参与逻辑 |
| 5 光照 | 火光/电光 | 1/4 分辨率 lightmap，最近邻放大 |
| 6 后处理 | 热浪（可选） | 热格 2px 行位移 |
| 7 UI | 危险轮廓/tooltip/预测 | 独立分辨率，不受缩放影响 |

### 4.2 UI：玩家在 2 秒内要能回答"我能不能踩这一格"

```
┌──────────────────────────────────────────────────────────┐
│ [头像] HP ████████░░ 172/172   EN ██████░░░░ 600/1000     │
│ 状态: [🔥燃烧2] [💧湿润] [❄冻结]  │  环境时钟 ▓▓▓▓▓░░░░ 60/100 │
├──────────────────────────────────────────────────────────┤
│  悬停格子: 火 强度2/3 ｜ 还能烧5回合 ｜ 每回合5伤害        │
│           风:北 → 蔓延+10% ｜ 可燃地面:干草               │
│  敌方预估: 命中 85% ｜ 预计 18-24 伤害 ｜ 抗性 火-20%     │
├──────────────────────────────────────────────────────────┤
│  日志(只记跃迁): 油渍被火焰点燃 / 蒸汽凝结成水洼           │
└──────────────────────────────────────────────────────────┘
```

### 4.3 反馈设计（"爽"是生理层的）

| 事件 | 音效 | 画面 | 手感 |
|---|---|---|---|
| 点燃 | 干草"呼"声 + 低频 swell | 火焰 3 帧、屏幕微亮 | 手柄轻震（可选） |
| 爆炸 | 短促爆音 + 余响 | 白闪 1 帧 + 粒子爆发 | 屏幕震 2px |
| 连锁（≥3 反应） | 递进音阶（每次反应升半音） | 数字连跳 + 关键词浮字 | — |
| 击杀环境击杀 | "借刀杀人"专属音 | 击杀者显示环境图标 | — |
| 进入危险格 | 持续低频警示音 | 红色边缘脉冲 | 手柄持续微震 |

### 4.4 可读性三原则

1. **可预测**：任何 ≥3 伤害变化，提前 1 环境 tick 显示预警（虚线/闪烁）；
2. **可检查**：按住 Alt 用**同一套规则 dry-run** 画出下一 tick（零偏差）；
3. **可归因**：日志 + 死亡回顾写明"你死于：火（来自你点燃的油）"。

---

## 5. UML

### 5.1 组件图（系统架构）

```mermaid
flowchart TB
    subgraph Client["客户端"]
        UI["UI 层<br/>HUD / Tooltip / 预测"]
        Render["渲染层<br/>8 层合成"]
        Input["输入层<br/>键盘/鼠标/手柄"]
    end
    subgraph Core["核心逻辑（纯函数，可重放）"]
        Turn["TurnEngine<br/>能量制 · 行动队列"]
        Env["EnvEngine<br/>3 槽位 · 反应表 · 环境时钟"]
        Combat["CombatResolver<br/>五段伤害流水线"]
        AI["AISystem<br/>行为树"]
        RNG["DeterministicRNG<br/>hash(seed,tick,tile)"]
        Rules["RulesData<br/>JSON: 反应表/技能/装备"]
    end
    subgraph World["世界状态"]
        Map["TileMap<br/>Surface/Medium/Overlay"]
        Actors["ActorRegistry"]
        Log["EventLog<br/>状态跃迁"]
    end

    Input --> Turn
    Turn --> Combat
    Turn --> Env
    Env --> Map
    Turn --> AI
    AI --> Combat
    Combat --> Actors
    Env --> Actors
    Combat --> RNG
    Env --> RNG
    Rules --> Combat
    Rules --> Env
    Env --> Log
    Combat --> Log
    Map --> Render
    Actors --> Render
    Log --> UI
    Env --> UI
    Render --> UI
```

### 5.2 类图（核心数据模型）

```mermaid
classDiagram
    class TurnEngine {
        +int turn
        +int energyPool
        +queue~Action~ pending
        +step()
        +spendEnergy(cost) bool
    }
    class EnvEngine {
        +int envClock
        +TileEnv[] tiles
        +ReactionTable rules
        +tick()
        +forecast() Highlight[]
    }
    class CombatResolver {
        +resolve(Attacker, Defender, Skill) DamageReport
        -applyArmor()
        -applyResist()
        -applyFlatDR()
    }
    class Actor {
        +int hp
        +int maxHp
        +Stats stats
        +StatusSet statuses
        +ResourcePool resource
        +takeDamage(DamageReport)
    }
    class TileEnv {
        +Surface surface
        +Medium medium
        +Overlay overlay
        +int temperature
    }
    class Surface {
        +Mat material
        +u8 wetness
        +u8 oil
        +u8 fuel
        +bool scorched
    }
    class Medium {
        +MedKind kind
        +u8 intensity
        +u16 ttl
        +u8 spreadRate
    }
    class Overlay {
        +OvKind kind
        +u8 intensity
        +u16 ttl
        +EntityId source
    }
    class ReactionRule {
        +int priority
        +Cond cond
        +Effect[] results
        +int chance
    }
    class DamageReport {
        +int raw
        +int afterArmor
        +int afterResist
        +int final
        +DmgType type
        +string cause
    }

    TurnEngine --> EnvEngine : 每 tick 推进
    TurnEngine --> CombatResolver : 行动触发
    EnvEngine --> TileEnv
    EnvEngine --> ReactionRule
    TileEnv --> Surface
    TileEnv --> Medium
    TileEnv --> Overlay
    CombatResolver --> Actor
    CombatResolver --> DamageReport
    Actor --> StatusSet
    Actor --> ResourcePool
    DamageReport --> Actor : 结算
```

### 5.3 时序图：玩家施放"火球术"（跨系统一次完整流程）

```mermaid
sequenceDiagram
    autonumber
    actor P as Player
    participant IN as Input
    participant TE as TurnEngine
    participant AI as AISystem
    participant CR as CombatResolver
    participant EE as EnvEngine
    participant MP as TileMap
    participant UI as UI/Log

    P->>IN: 选目标格 + 火球术
    IN->>TE: CastSkill(fireball, target)
    TE->>TE: 检查能量/冷却/射程
    TE->>CR: resolve(caster, target, fireball)
    CR->>CR: 五段流水线算初始伤害
    CR->>MP: 读取目标格 Surface(草/油)/Medium
    CR->>EE: emit ExplosionEvent(center, radius, force)
    EE->>EE: 生成 Overlay(Fire) + 燃料加成
    TE->>EE: 推进 envClock(玩家消耗能量→满 100 → env tick)
    EE->>MP: 反应结算(只写 delta) → 蔓延 BFS → apply(delta)
    EE->>CR: 环境伤害(火/毒/电) 对格内单位
    CR->>P: DamageReport(含 cause="火焰(来自你的火球)")
    EE->>UI: 状态跃迁事件(点燃/蔓延)
    UI-->>P: 数字跳字 + 音效 + 预测更新
    TE->>AI: 敌方回合(读最新环境状态)
```

### 5.4 状态机：一格的"环境生命周期"

```mermaid
stateDiagram-v2
    [*] --> Dry: 草地/木材
    Dry --> Burning: 接到火源（fuel>0）
    Burning --> Burning: 每 tick fuel-- / 向邻格申请点燃
    Burning --> Scorched: fuel=0 且 ttl=0
    Scorched --> Dry: 长时间后恢复（可选）
    Dry --> Wet: 水/雨
    Wet --> Dry: 每 tick wetness 减 1（3 tick 变干）
    Wet --> Steam: 火/高温(temp>60°C)
    Steam --> Wet: 遇冷或天花板（凝结）
    Burning --> Wet: 水或雨（ttl 减 2）
```

---

## 6. 平衡红线（本设计专属）

1. **单只普通怪打不死玩家**（存活 14 回合）——威胁必须来自"围殴 + 环境"，否则玩家只会站桩。
2. **环境伤害 ≥3 点必须预警**，且预测模式与实际结算零偏差。
3. **火不能无限蔓延**：链深 ≤3、每 tick 每格至多 1 次反应、蔓延概率越远越低。
4. **环境伤害期望 ≤ 玩家 DPR 的 2 倍**：环境是"战术解"，不是"唯一解"。
5. **Boss 至少有 1 个阶段"环境会反噬玩家"**（火会烧到你），逼玩家管理环境。
6. **同屏危险色 ≤3 种**，否则玩家无法在 2 秒内读懂。

---

## 7. MVP：4-6 周只验证两件事

| 周 | 内容 | 验收 |
|---|---|---|
| 1 | TileMap + 3 槽位 + 火/油/草/水 4 种状态 | 能画出来、能查 inspect |
| 2 | 18 条里的 6 条（火+油、火+草、火+水、水+电、蒸汽凝结、雨灭火） | 一条链能跑通 |
| 3 | 能量制 + 五段伤害 + 2 个技能（火球、水弹） | 3 回合清 3 只小怪 |
| 4 | 环境预测（Alt）+ 危险轮廓 + 掉落 1 件装备 | 新手能预判 |
| 5-6 | 1 张验证图 + 1 个精英 + 数值调平 | **"火球→地面燃烧→水灭火→蒸汽→凝结"全链路爽** |

**过关标准（用户测试 10 人）**：
- ≥7 人能说出"我可以用水灭火或用电连一片"；
- ≥5 人主动尝试"把怪引到油上"；
- 没人抱怨"看不懂环境状态"。

---

## 8. 与其它设计的关系

- **A 是"表现与系统的实验室"**：它的环境引擎、渲染分层、UI 可读性，会被 B/C 直接复用。
- **A 的风险**：环境系统开发量最大（UI 占 40%），且"深度"可能被视为"繁琐"——所以 MVP 必须只做 6 条反应。
- 若 A 的测试结果好 → 把 A 的环境引擎作为正式产品的"世界层"，套上 B 的节奏。

