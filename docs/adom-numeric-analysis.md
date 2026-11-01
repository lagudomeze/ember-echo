# ADOM 数值设计拆解（基于 `D:\work\adom` 实际文件）

> 数据来源（三层，标注可信度）：
> - **【源码/脚本】** `D:\work\adom\games\adom-constants.noe`、`adom-creature.noe`、`adom-pc.noe`、`adom-hud.noe` 等 NotEye Lua 脚本——这是 ADOM 真正的**前端数据表与 UI 逻辑**（枚举、阈值、颜色/文字规则）。
> - **【手册】** `D:\work\adom\docs\manual.txt`（6708 行，ADOM 官方手册）——**能量系统、武器技能表、属性定义、经验/等级规则**都在这里，是本文最重要的数值来源。
> - **【社区/Wiki】** 怪物具体数值（DV/PV/HP/伤害/速度/经验值来自 [Ancardia Wiki](https://ancardia.fandom.com/) 转述），属于"快照"，标了出处。
> - 注意：`adom.exe` 是编译产物，真正的怪物/物品数值表在代码里，**本目录拿不到**；所以"怪物数值"部分用社区数据补，并明确标注。

---

## 0. 先说结论：ADOM 的数值设计到底牛在哪

1. **"小而离散"的加值体系**：命中/DV/PV/伤害都是 **+1 级别的小整数**，玩家能心算，每一档都看得见。现代游戏动辄"暴击率 +3.7%"，ADOM 是"+1 to hit"——**可读性极强**。
2. **能量制成本表把"熟练度"变成"行动经济"**：武器技能 0→15 级，攻击成本从 **1000 能量降到 595 能量**（约 1.68 倍行动频率）。这不是"伤害+5%"，而是**"你每回合能多打一下"**——质变。
3. **武器系有"数值人格"**：剑=均衡、斧=伤害、匕首=命中、长柄=命中+DV、双手=伤害爆炸、法杖=**DV 爆炸**（每级 +2.67 DV，15 级 +40 DV）。**不同武器不是数值高低，而是三种属性的不同分配曲线**。
4. **伤害模型极简**：`伤害 - PV`（平减），暴击 ×2。没有抗性百分比、没有护甲穿透——**但用"PV 平减"天然做出了"小伤害免疫、大伤害穿透"**。
5. **属性 1-99、平均 10**，且**最大潜力由初始值决定**（只靠魔法突破）——成长是"逼近潜力"而不是"无限膨胀"，天然控制通胀。
6. **等级上限 50**，但**经验需求由种族/职业/属性共同修正**——"强角色升级更慢"，这是最早的"强度-成本平衡"设计之一。
7. **怪物威胁用"语言等级"而非数字**：`no experience` → `Somewhat` → `Moderately` → `Experienced` → `Very` → `Highly` → `Extremely` → `Omnipotent`（7 档，来自 `adom-creature.noe` 的 `xplevelnames`）。**玩家不需要看数字就知道"这怪大概多强"**。

> 一句话：**ADOM 的数值不是"更复杂"，而是"更少、更硬、更可读"**。这恰好是我们三套设计最该学的。

---

## 1. 文件清单：`D:\work\adom\games` 里有什么

| 文件 | 大小 | 是什么 | 数值价值 |
|---|---|---|---|
| `adom-constants.noe` | 26 KB | **全部枚举/ID 表**：种族、职业、星座、属性、战术、身体部位、伤害类型、武器/护甲类型、难度、掉落率、命中类型、饥饿等级… | ★★★★★ 设计骨架 |
| `adom-functions.txt` | 46 KB | NotEye 函数清单（UI API） | ★★ 接口参考 |
| `adom-creature.noe` | 18 KB | 怪物渲染：血条颜色、**经验等级名称表**、动画 | ★★★ 威胁分级 |
| `adom-pc.noe` | 11 KB | 角色渲染 | ★ |
| `adom-hud.noe` | 26 KB | HUD 布局 | ★★ UI 参考 |
| `adom-tilesets.noe` / `adom-maptile.noe` | 26/50 KB | 图块与地图渲染（含等距/第一人称等模式） | ★★ 2.5D 参考 |
| `adom-utils.noe` | 63 KB | 通用工具 | ★ |
| `adom-widgets.noe` | 68 KB | UI 控件 | ★ |
| `../docs/manual.txt` | 247 KB | **官方手册** | ★★★★★ 数值规则 |
| `../docs/monsters.html` / `items.html` | 428/337 KB | 480 个怪物 + 全部物品的图鉴（**只有名字/描述/字符，无属性数值**） | ★★ 内容量参考 |

> 结论：**这个目录不是"数值表"，而是"ADOM 的前端 + 文档"**。真正的数值要么在手册里（能量/武器/属性/经验），要么在社区 wiki 的怪物页。本文两层都用。

---

## 2. 行动经济：能量系统（最重要的一段）

### 2.1 基本规则（手册 `manual.txt:5030-5107`）

```text
每个单位有 speed（基础 100）与 energy（当前能量）
每"分段（segment）"：energy += speed
energy >= 1000 → 可以行动一次；行动后 energy -= 1000（通常）
speed 100 → 每 10 分段行动一次
```

**关键设计**：
- **行动不是"回合"，而是"能量阈值"**——所以"加速/减速"是改变能量获取，不是"额外回合"；
- **动作有不同成本**（攻击 1000、移动 1000、施法 3000、逃跑 800…），**同一回合内可以组合**（例如 700 能量的攻击 + 300 能量的移动）；
- **成本有"折扣叠加"公式**（手册 `5104`）：
  ```
  实际成本 = 100000 / (100 + [(100000 / 基础成本) - 100] × 来源数)
  ```
  含义：**多个折扣来源是"并联"而不是"叠加"**——两个 20% 折扣不是 36%，而是更少。**这是防通胀的关键机制。**

### 2.2 武器技能 = 攻击成本折扣（手册 `3432-3441`）

| 技能等级 | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 攻击能量 | **1000** | 980 | 960 | 940 | 920 | 895 | 870 | 845 | 820 | 790 | 760 | 730 | 700 | 665 | 630 | **595** |
| 折算"每回合攻击次数" | 1.00 | 1.02 | 1.04 | 1.06 | 1.09 | 1.12 | 1.15 | 1.18 | 1.22 | 1.27 | 1.32 | 1.37 | 1.43 | 1.50 | 1.59 | **1.68** |

**这是 ADOM 最值得抄的设计**：
- 技能成长不是"伤害 ×1.05"，而是**"行动频率 ×1.68"**——玩家体感是"我变快了"，不是"数字变大了"；
- **0→15 只差 405 能量**，但跨过"每回合 2 次攻击"的阈值（约技能 10 级，760 能量）时，**质变**；
- 与"伤害+12"这种线性加成相比，**能量折扣是乘算的、可感知的**。

> 对应我们的设计：B《连锁》的"链加速"（每 5 链 +2% 能量回复）就是同一思路的轻量版；可以升级为"技能熟练度 → 动作折扣"。

### 2.3 特殊动作成本（手册散见）

| 动作 | 成本 | 出处 |
|---|---|---|
| 普通攻击（无技能） | 1000 | 3432 |
| 移动 | 1000（正常）；七里靴 500 | 5068 |
| 双武器攻击 | 800 + max(两武器成本) − 4×双武器技能 | 3439-3440 |
| 施法（书） | 3000 | 3758 |
| 战士"强力打击" | 2500（双倍伤害） | 1262 |
| 战士"恐怖打击" | 4000（三倍伤害） | 1264 |
| 武僧"踢" | 2500 | 1585 |
| 战术"懦夫"逃跑 | 800（HP < 1/3 时） | 5074-5076 |

**洞察**：**"强力技能 = 多花能量"**，而不是"冷却时间"。这是回合制里更自然的资源模型——**你可以在同一回合里透支能量做大事，代价是接下来几回合无法行动**。

---

## 3. 战斗模型：命中 / DV / PV / 伤害

### 3.1 三个值（手册 `3582-3598`）

| 值 | 含义 | 起点 | 平均 | 成长来源 |
|---|---|---|---|---|
| **DV（Defensive Value）** | 你有多难被打中 | 1 | ~10 | 敏捷、装备、技能、负担、饥饿… |
| **PV（Protection Value）** | 被打中后**平减多少伤害** | 0 | 随装备 | 体质、装备、少数因素 |
| **To-Hit** | 攻击命中修正 | 0 | — | 武器技能、敏捷、装备、战术 |

**伤害结算（社区与手册共识）**：
```text
命中判定：to-hit vs DV（差值决定命中率）
伤害     = max(1, 武器伤害骰 - 目标 PV)     # 平减！不是百分比
暴击     = ×2（近战）
```

**为什么"PV 平减"好**：
- **小伤害高频攻击**被完全吃掉（PV 10 打 1-6 的哥布林=永远 1 点）；
- **大伤害单发**只被削一点（PV 10 打 30 点=20 点）；
- 天然做出"重甲怕大锤、轻甲怕小刀"的克制，**不需要抗性百分比系统**；
- 缺点：**极端 PV 会变成"无敌"**——所以 ADOM 用"暴击 ×2"和"高伤怪"来破。

### 3.2 武器技能表：三属性的"人格化"（手册 `3254-3341`）

| 武器系 | 命中 0→15 | 伤害 0→15 | DV 0→15 | 每级命中 | 每级伤害 | 每级DV | 定位 |
|---|---|---|---|---|---|---|---|
| **剑 Swords** | 0→18 | 0→12 | 0→6 | 1.20 | 0.80 | 0.40 | **均衡**（默认首选） |
| **锤/棒 Clubs** | 0→18 | 0→12 | 0→6 | 1.20 | 0.80 | 0.40 | 与剑相同（换个皮） |
| **锤矛 Maces** | 0→18 | 0→12 | 0→6 | 1.20 | 0.80 | 0.40 | 同上 |
| **斧 Axes** | 0→18 | 0→16 | 0→4 | 1.20 | **1.07** | 0.27 | **伤害偏重** |
| **匕首 Daggers** | 0→20 | 0→12 | 0→5 | **1.33** | 0.80 | 0.33 | **命中最高、DV最低** |
| **长柄 Polearms** | 0→20 | 0→12 | 0→22 | 1.33 | 0.80 | **1.47** | **命中+DV最高、伤害低** |
| **双手 Twohanded** | 0→20 | 0→30 | 0→8 | 1.33 | **2.00** | 0.53 | **伤害爆炸、DV低** |
| **法杖 Staves** | 0→20 | 0→10 | 0→40 | 1.33 | **0.67** | **2.67** | **DV爆炸、伤害极低** |
| **徒手 Unarmed** | 0→12 | 0→12 | 0→12 | 0.80 | 0.80 | **0.80** | 三项都高（比例），但绝对值最低 |

**读法**：这 9 行就是 ADOM 的"武器职业系统"——**不靠技能树，靠成长曲线分配**。玩家选武器 = 选"未来 15 级的成长方向"。

**额外规则（手册 `3329-3333`）**：双手武器获得**一半的额外力量伤害加成**，上限 = 武器技能 ×2（最低 +4）。→ 力量流必须练双手，**属性与技能有交叉加成**。

### 3.3 战术（Tactics）与命中修正

ADOM 有 7 档战术（`tacticids`：`T_BERSERK` / `T_VERY_AGGRESSIVE` / `T_AGGRESSIVE` / `T_NORMAL` / `T_DEFENSIVE` / `T_VERY_DEFENSIVE` / `T_COWARD`）——**每一档同时改"命中/伤害/DV"**（手册散见，未给完整表）。设计含义：**一个滑块同时改变攻防两端**，比"攻击/防御模式"更连续。

### 3.4 技能判定的"阈值重掷"（手册 `1964-1969`、`3013` 等）

```text
技能 >= 80：每次判定自动掷 2 次，取较好结果
技能 == 100：掷 3 次，取最好
```
**这是"把随机性变成可读的成长"**：不是"+5% 成功率"，而是"多给一次机会"。玩家体感："我变稳了"。

> 对应我们的设计：所有"5%-95%"的判定都可以加"技能 ≥80 时重掷一次"，作为**高端成长的可见奖励**。

---

## 4. 属性与经验：如何控制通胀

### 4.1 属性（手册 `3457-3478`）

- **9 个主属性**（力量/学习/意志/敏捷/体质/魅力/外貌/魔力/感知），**1-99**，平均 10；
- **增长上限由"初始值"决定**（种族修正），**只能靠魔法突破**；
- 属性是**线性影响**（每点都有用），不是指数。

**设计含义**：ADOM 的成长是**"逼近潜力"而不是"无限叠加"**——这是最省力的防通胀设计。

### 4.2 经验与等级（手册 `3629-3657`）

- 等级上限 **50**；
- **"升级所需经验由种族/职业/属性修正"**——强者升级更慢（隐性平衡）；
- 每级：+HP/+PP、技能点（数量取决于**学习**属性：`(学习-10)/5`，最少 3 最多 20）、有概率提升属性；
- 社区估算：**某些等级会出现"反常"**（如从 1→2 比 2→3 难）——说明经验曲线不是平滑公式，而是**手工调过的表**。

> 对应我们的设计：04 文档的 `1.062^Lv` 是"平滑指数"；ADOM 证明**手工表 + 反直觉峰值**（技能 10 级质变、等级 2 门槛高）更能制造"记忆点"。

---

## 5. 怪物威胁：用"语言"而不是"数字"

### 5.1 7 档经验等级（`adom-creature.noe:82-87`）

```lua
xplevelnames = { "Somewhat", "Moderately", "Experienced", "Very", "Highly", "Extremely", "Omnipotent" }
xplevelnames[0] = "no experience"
```
对应手册/社区的阈值（论坛数据）：

| 档位 | 等级区间 |
|---|---|
| no experience | Lv 1 |
| Somewhat experienced | Lv 2-5 |
| Moderately experienced | Lv 6-10 |
| Experienced | Lv 11-21 |
| Very experienced | Lv 22-31 |
| Highly experienced | Lv 32-41 |
| Extremely experienced | Lv 42+ |

**为什么好**：玩家**不需要看数字**就能判断"这怪该不该打"；**且"语言"比数字更有氛围**。

### 5.2 血条颜色 = 状态（`adom-creature.noe:90-96`）

```lua
if health < 50 then 红→黄渐变（0xFF0000 + 0x100×health×255/50）
else 黄→绿渐变（0xFFFF00 - 0x10000×(health-50)×255/50）
```
**血条本身是信息编码**：不用读数字，看颜色就知道"这怪快死了"。

### 5.3 怪物数值实例（社区数据，Ancardia Wiki）

| 怪物 | Lv | DV | PV | HP | 攻击次数 | 伤害 | 速度 |
|---|---|---|---|---|---|---|---|
| [goblin](https://ancardia.fandom.com/wiki/Goblin) | 1 | 10 | 0 | 2 | 1 | 1-6 | 100 |
| [assassin](https://ancardia.fandom.com/wiki/Assassin_(monster)) | 16 | 25 | 6 | 116 | 3 | 7-12 | 100 |
| [dark elven lord](http://dbkwik.webdatacommons.org/describe/?uri=http://dbkwik.webdatacommons.org/resource/WbwfvudGvtR4N4DJrkofaA==) | — | 19 | 10 | 45 | 2 | 9-17 | 110 |
| [great black wyrm](https://ancardia.fandom.com/wiki/Great_black_wyrm) | — | 40 | 28 | 340 | 3 | 16-60 | 120 |

**读出三条曲线**：
- **HP 跨度极大**（2 → 340，170 倍）；DV 10→40（4 倍）；PV 0→28；伤害 1-6 → 16-60；
- **速度只从 100 到 120**（20% 差异）——ADOM 刻意**不让速度成为主要强度维度**（否则"快怪"=无解）；
- **PV 增长慢于 HP**（28 vs 340）——意味着后期"平减"不再能免疫，玩家必须靠"更高伤害"和"暴击"破局。

---

## 6. 物品与职业：用"数量"做深度

### 6.1 装备槽（`bodypartids`，15 个）

```
HEAD 头 / NECK 颈 / BODY 身 / GIRDLE 腰带 / CLOAK 斗篷 / RIGHT_HAND 右手 / LEFT_HAND 左手 /
RIGHT_FINGER 右戒 / LEFT_FINGER 左戒 / BRACERS 护腕 / GAUNTLETS 手套 / BOOTS 靴 /
MISSILE_WEAPON 远程武器 / MISSILES 弹药 / TOOL 工具
```
**15 个槽**是"装备驱动"的密度来源：每个槽都是一个 build 决策。

### 6.2 武器/护甲类型（`itemweapontypeids` / `itemarmortypeids`）

- **42 种武器类型**（含 4 种盾：小/中/大/塔）；
- **12 种护甲类型**（衣服→长袍→毛皮→皮甲→镶钉皮→鳞甲→链甲→板甲→环甲→板条甲→壳甲→全身板甲）；
- **9 种伤害类型**（火/水/压碎/爆炸/闪电/酸/冰/腐化/破片）——注意 **水、压碎、腐化** 这些非常规类型，**用"类型"做克制**，而不是抗性表。

### 6.3 职业与种族（`pcraceids` / `pcclassids`）

- **12 种族**：人类、巨魔、高等精灵、灰精灵、暗精灵、矮人、侏儒、霍比特人、兽人、龙裔、雾精灵、鼠人；
- **21 职业**：战士、圣骑士、游侠、盗贼、刺客、法师、牧师、吟游诗人、武僧、治疗师、武器匠、弓箭手、商人、农夫、心灵术士、野蛮人、德鲁伊、死灵法师、元素师、兽斗士、混沌骑士、决斗者；
- **12 星座**（`starsignids`）：乌鸦、书、法杖、独角兽、火蜥蜴、龙、剑、猎鹰、圣杯、蜡烛、狼、树。

**设计含义**：**深度 = 组合数（12×21×12 = 3024 种开局）**，而每个维度的数值都很简单。**用"组合"而不是"复杂系统"制造深度**——这是 ADOM 最核心的产品策略。

### 6.4 难度与掉落的分级枚举

```
monsterdifficultyids: MD_LOW / MD_STANDARD / MD_HIGH
treasurerateids:      TR_LOW / TR_STANDARD / TR_HIGH
```

**把"难度/掉落"做成 3 档枚举**，而不是连续数值——**小团队最容易实现、也最容易调的方案**。

### 6.5 世界模拟的枚举（`weatherlevelids` / `daytimeids` / `satiationlevelids` …）

- 天气 7 档：暴风雨/雨/风/晴/阳光/热/酷热；
- 昼夜 4 档：夜/黎明/白天/黄昏；
- 饥饿 7 档：饱胀/满足/正常/饿/很饿/饥饿/饿死；
- 负担 5 档：负重/吃力/很吃力/超重/压垮；
- 体型/装备/战术/态度/阵营…全部枚举化。

**洞察**：ADOM 的"世界感"来自**大量小型枚举的叠加**（天气+昼夜+饥饿+负重+阵营+腐化），而不是一个复杂公式。**每个枚举只改 1-2 个数值，但组合出"活着"的感觉。**

---

## 7. UML：ADOM 的系统结构（从数据反推）

### 7.1 组件图（ADOM 的核心循环）

```mermaid
flowchart TB
    subgraph Sim["模拟层（每个 segment）"]
        SEG["SegmentLoop<br/>每分段：energy += speed"]
        ACT["ActionResolver<br/>energy >= 1000 → 行动"]
        COST["EnergyCostTable<br/>攻击/移动/施法/技能"]
    end
    subgraph Actor["单位"]
        A["Actor<br/>speed / energy / HP / PP"]
        STAT["9 主属性"]
        SEC["派生：DV / PV / To-Hit"]
        INV["装备（15 槽）"]
        SKL["技能（0-100 + 武器 0-15）"]
    end
    subgraph World["世界"]
        MAP["地牢/荒野<br/>tile + feature"]
        WEA["天气（7 档）/ 昼夜（4 档）"]
        STA["饥饿（7 档）/ 负重（5 档）"]
    end
    subgraph Rules["规则表"]
        WPN["武器系成长表<br/>命中/伤害/DV"]
        THR["技能阈值<br/>80→重掷 / 100→三掷"]
        MON["怪物：Lv/DV/PV/HP/攻击/伤害/速度"]
        EXP["经验等级 7 档命名"]
    end
    SEG --> ACT --> COST
    COST --> A
    ACT --> SEC
    STAT --> SEC
    SEC --> MON
    SKL --> WPN
    SKL --> COST
    INV --> SEC
    WEA --> STA --> A
    STA --> SEC
    THR --> SKL
    MON --> EXP
    MAP --> WEA
```

### 7.2 类图（ADOM 的战斗数据模型）

```mermaid
classDiagram
    class Actor {
        +int speed
        +int energy
        +int hp
        +int maxHp
        +int pp
        +Attributes attrs
        +Derived derived
        +Equipment equip
        +SkillSet skills
        +tickSegment()
        +canAct() bool
        +spendEnergy(int)
    }
    class Attributes {
        +int strength
        +int learning
        +int willpower
        +int dexterity
        +int toughness
        +int charisma
        +int appearance
        +int mana
        +int perception
    }
    class Derived {
        +int dv
        +int pv
        +int toHit
        +int damageBonus
    }
    class SkillSet {
        +int meleeSkill
        +int weaponSkill
        +int dodge
        +int athletics
        +check(int skill) bool
    }
    class Equipment {
        +Item[15] slots
    }
    class WeaponSkillTable {
        +int[] toHit
        +int[] toDamage
        +int[] dv
        +int[] energyCost
        +lookup(int level) WeaponRow
    }
    class CombatResolver {
        +hitRoll(Actor, Actor) bool
        +damageRoll(Actor, Actor) int
        +crit(Actor) int
    }
    Actor --> Attributes
    Actor --> Derived
    Actor --> SkillSet
    Actor --> Equipment
    Attributes --> Derived : 派生
    Equipment --> Derived : 装备加成
    SkillSet --> WeaponSkillTable : 查表
    WeaponSkillTable --> Derived : 命中/伤害/DV
    CombatResolver --> Actor
```

### 7.3 时序图：一次攻击（能量 + 命中 + 平减 + 暴击）

```mermaid
sequenceDiagram
    autonumber
    participant SEG as SegmentLoop
    participant P as 玩家 Actor
    participant M as 怪物 Actor
    participant WT as WeaponSkillTable
    participant CR as CombatResolver
    participant UI as HUD

    SEG->>P: energy += speed(100)
    Note over SEG: 每 10 分段，P 达到 1000
    SEG->>P: canAct() = true
    P->>WT: lookup(weaponSkill=10)
    WT-->>P: 攻击成本 760 / 命中+9 / 伤害+6 / DV+4
    P->>P: spendEnergy(760)
    P->>CR: attack(P, M, weapon)
    CR->>CR: 命中判定(toHit+9 vs M.DV)
    alt 命中
        CR->>CR: damage = max(1, roll(武器骰) + 力量加成 + 6 - M.PV)
        alt 暴击(2%)
            CR->>CR: damage × 2
        end
        CR->>M: takeDamage(damage)
        CR-->>UI: 伤害数字 + 命中类型(NORMAL/CRITICAL)
    else 未命中
        CR-->>UI: "你未命中" + NO_HIT
    end
    Note over P: 剩余 240 能量 → 可以再移动 1 格（成本 1000 不够）或等待
```

### 7.4 状态图：能量状态机

```mermaid
stateDiagram-v2
    [*] --> Charging: 每分段 energy += speed
    Charging --> Charging: energy < 1000
    Charging --> Ready: energy >= 1000
    Ready --> Acting: 选择动作
    Acting --> Charging: energy -= 动作成本
    Ready --> Ready: 动作成本 > 当前能量（无法执行）
```

---

## 8. ADOM vs 我们的三套设计：怎么用

### 8.1 横向对比

| 维度 | ADOM | A《余烬》 | B《连锁》 | C《残躯》 |
|---|---|---|---|---|
| 数值粒度 | **+1 级小整数** | 公式化 | 公式化 | 公式化 |
| 行动模型 | **能量阈值 + 成本表** | 能量制（1000/回合） | 轻回合制 | 回合制 |
| 伤害模型 | **平减（伤−PV）+ 暴击×2** | 五段流水线 | 五段流水线 | 五段流水线 |
| 命中模型 | to-hit vs DV | **同**（2.5%/点） | 同 | 同 |
| 抗性 | **9 种伤害类型**（无百分比） | 8 种 + 70% 上限 | 同 | 同 |
| 属性 | **9 个，1-99** | 4 个 | 4 个 | 4 个 |
| 成长 | **潜力上限 + 技能 0-100** | 指数曲线 | 指数曲线 | 指数曲线 |
| 深度来源 | **组合数 12×21×12** | 4×2 流派 | 3 职业 + 模块 | 5 职业 + 改造 |
| 威胁显示 | **7 档语言 + 血条颜色** | 数字 | 数字 | 数字 |
| 战斗时长 | 长（消耗战） | 2.5 回合 | 2 回合 | 2.5 回合 |

### 8.2 建议直接抄（Adopt）

1. **攻击成本表**（1000→595）：把"武器熟练度"做成"行动频率"，比伤害加成更可感知。→ 放进 A/B/C 的"技能熟练度"里，每 3 级 -5% 成本。
2. **武器系三属性分配表**（剑/斧/匕首/长柄/双手/法杖）：**用成长曲线区分武器，而不是用技能树**。→ 这是我们三套设计里最缺的"武器人格"。
3. **技能阈值 80/100 重掷**：把"变强"做成"更稳"。→ 所有命中/检定都可以加。
4. **7 档威胁语言 + 血条颜色**：零成本的 UI 可读性。→ 我们的怪物 HUD 直接可用。
5. **3 档难度/掉落枚举**（LOW/STANDARD/HIGH）：小团队最省力的分级。
6. **"潜力上限"属性设计**：初始值决定成长上限 → 天然防通胀。

### 8.3 建议改造（Adapt）

1. **平减（伤−PV）** → 我们的五段流水线里已经有"护甲+Hardiness"，**可以把"PV 平减"作为"第二层"**（对多段小伤害极强），但要加"PV 上限"防止无敌。
2. **9 属性** → 保留 4 主属性 + 派生（我们的方案），**但可把"学习/魔力/感知"降级为"技能熟练度/法术强度/暴击"派生**，避免属性过多。
3. **经验由种族/职业修正** → 我们的"职业成长权重"已经是轻量版；可以加"强力职业升级慢 10-20%"。
4. **能量成本折扣的"并联公式"** → 我们的"链加速"和"技能折扣"叠加时，用 ADOM 的并联公式防叠加爆炸。

### 8.4 建议不抄（Avoid）

1. **9 属性 + 21 职业 + 12 种族 + 12 星座**：组合深度是好事，但**对首作来说内容量是灾难**。我们的"8 职业 × 3 流派"更现实。
2. **永久属性/HP 损失**（如"使用魔法过度降低意志/体质/魔力"，手册 `3617-3624`）：老派硬核，但对现代玩家是**劝退点**。
3. **大量隐藏公式**（命中率具体百分比未公开）：与现代"信息透明"趋势相反。我们的设计坚持"可心算"。
4. **随机生成 + 大量状态叠加**（饥饿/负重/腐化/疾病/中毒…）：**认知负荷过高**，是我们"信息预算"要克制的。

---

## 9. 落到我们三套设计的具体改法（可直接执行）

| 改动 | 改哪里 | 具体数值 |
|---|---|---|
| **加"武器熟练度 → 攻击成本"** | A/B/C 的战斗系统 | 熟练度 0/3/6/9/12/15 → 攻击成本 1000/950/900/845/790/730（一回合可打 1.0-1.37 次） |
| **给武器系"人格表"** | 装备系统 | 短剑（命中+）、战斧（伤害+）、长柄（DV+）、双手（伤害+++）、法杖（DV+++），按 ADOM 比例缩放 |
| **加"威胁语言"** | 怪物 UI | 用 ADOM 7 档：无经验/略有/中等/有经验/非常/高度/极强（按怪物等级区间映射） |
| **血条颜色编码** | HUD | <50% 红→黄；>50% 黄→绿（直接抄 `healthbarcolor`） |
| **技能 80/100 重掷** | 检定系统 | 命中/暴击/技能检定：技能 ≥80 掷 2 取优，=100 掷 3 取优 |
| **PV 平减作为"第二层"** | 伤害公式 | 在护甲之后、抗性之前加 `- PV_flat`，PV 上限 = 玩家等级×0.5 + 装备（防无敌） |
| **并联折扣公式** | 所有"成本/冷却折扣"叠加 | `实际 = 100000/(100 + ((100000/基础)-100)×来源数)` |
| **3 档难度/掉落枚举** | 生成器 | LOW/STANDARD/HIGH × 掉落权重（照抄即可） |

---

## 10. 附录：数据出处索引

**手册（`D:\work\adom\docs\manual.txt`）**
- 能量系统：`5030-5107`（每分段加能量、1000 阈值、速度 100=10 段/次、折扣并联公式 `5104`）
- 攻击能量表：`3432-3441`
- 武器技能三属性表：`3254-3341`（徒手 3260、匕首 3269、锤棒 3277、锤矛 3285、剑 3293、斧 3301、长柄 3317、双手 3325、法杖 3340）
- 双手武器力量加成：`3329-3333`
- 属性：`3457-3554`（9 属性、1-99、平均 10、潜力上限）
- DV/PV：`3582-3598`
- 经验/等级：`3629-3657`（上限 50、种族/职业修正、技能点由学习决定）
- 技能阈值重掷：`1964-1969`（≥80 掷 2、=100 掷 3）、`1988-1993`
-  Athletics 速度加成：`2015-2018`
- 施法成本 3000：`3758`；战士技能 2500/4000：`1262-1264`

**脚本（`D:\work\adom\games`）**
- `adom-constants.noe`：`pcraceids`(12)、`pcclassids`(21)、`starsignids`(12)、`attributeids`(9)、`tacticids`(7)、`bodypartids`(15)、`damagetypeids`(9)、`itemweapontypeids`(42)、`itemarmortypeids`(12)、`monsterdifficultyids`(3)、`treasurerateids`(3)、`hittypeids`(3)、`effecttypeids`(24)、`mentalpowerids`(14)、`monsterspellids`(13)、`weatherlevelids`(7)、`satiationlevelids`(7)、`burdenlevelids`(5)、`gamemodeids`(7)
- `adom-creature.noe:82-87`：`xplevelnames` 7 档；`:90-96`：`healthbarcolor` 红黄绿渐变

**社区数据（怪物数值，快照）**
- [Goblin](https://ancardia.fandom.com/wiki/Goblin)：Lv1 / DV10 / PV0 / HP2 / 1 次 / 1-6 / 速度 100
- [Assassin](https://ancardia.fandom.com/wiki/Assassin_(monster))：Lv16 / DV25 / PV6 / HP116 / 3 次 / 7-12
- [Dark elven lord](http://dbkwik.webdatacommons.org/describe/?uri=http://dbkwik.webdatacommons.org/resource/WbwfvudGvtR4N4DJrkofaA==)：DV19 / PV10 / HP45 / 2 次 / 9-17 / 速度 110
- [Great black wyrm](https://ancardia.fandom.com/wiki/Great_black_wyrm)：DV40 / PV28 / HP340 / 3 次 / 16-60 / 速度 120
- 经验等级阈值（论坛）：[NPC Experience Levels](https://www.adom.de/forums/showthread.php/17721-NPC-Experience-Levels)
- 伤害公式（社区共识）："damage on char screen − monster PV = damage done；criticals ×2"

> 说明：`adom.exe` 为编译产物，无法直接读取怪物/物品数值表；`monsters.html` 与 `items.html` 只有 480 个怪物的名称/描述与图鉴，**不含属性数值**。因此怪物数值部分使用社区 wiki 快照，已逐条标注来源。
