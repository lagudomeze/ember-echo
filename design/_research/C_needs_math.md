# 调研C：玩家需求心理 + 数值设计方法论

> 目标项目：像素风、2.5D 俯视角（非 3D）、回合制/可暂停、构筑 + 环境互动、类 ToME4 深度的 roguelike。
> 标注约定：**【源码】**= 本地仓库真实常量（`research-env-sim/`）；**【Wiki】**= 官方 wiki 公式；**【设计建议】**= 尚无定论的推荐值，需 playtest 校准。
> 调研方法说明：理论框架与社区证据均附可复核链接；当前环境的网页正文抓取端点不可用（HTTP 404），社区评论引用的是搜索返回的页面摘要与评测原文片段，链接可自行打开复核；ToME4 本地源码目录为空，其公式取自 te4.org wiki 与官方论坛。

---

## TL;DR（5 条）

1. **需求定位**：本作核心动机是 Quantic Foundry 的 **Mastery（策略+挑战）与 Creativity（发现/表达）**，Achievement 次之，Social 最弱。对应 SDT：**胜任感 > 自主感 > 关联感**，关联感只能靠每日种子、异步排行、NPC 关系补偿（单机 roguelike 天生弱）。
2. **最大的劝退点不是"难"，而是"不可预测"和"空转"**：ToME4 的"看起来和普通怪一样、实际打不动的噩梦"、20 小时+ 战役、海量垃圾掉落；CoQ 的 UI/键位/维基依赖；DCSS 的频繁死亡与刷层。→ 本项目必须做**信息透明（telegraph、伤害预估、死亡回顾）、单局 3–5h、掉落过滤、自动寻路**。
3. **战斗公式建议"ToME4 命中 + DCSS 护甲 + 百分比抗性封顶"**：命中率 `50% + (Acc-Def)×2.5%`（夹在 5%–95%）；物理用 `min(AR-APR, Hardiness×伤害)` 平减；元素抗性乘法叠加但总抗 ≤70%，穿透 ≤70%。
4. **数值主线**：DPR 与怪物 HP 共用 6.2%/级 曲线（Lv1→50 约 19×），EHP 约 6.9%/级（26×）；普通怪 TTK 3–5 回合、精英 11–13、Boss 约 20；普通怪 1v1 TTD≥18 回合、Boss TTD≈10 回合，**故意让 Boss 战需要约 2× 续航——把"环境互动"做成 Boss 的解**。
5. **核心数值一句话**：**"Lv50 玩家 DPR≈230、EHP≈1780；同级普通怪 HP≈825、TTK 3.6 回合；普通怪每回合打掉玩家约 5% EHP，6–8 只怪必须休整一次。"**

---

## Part 1 需求侧：玩家为什么玩、为什么退

### 1.1 四套框架的映射

**SDT（自我决定论）**：Ryan 等人的 PENS 研究认为游戏的黏性主要来自自主、胜任、关联三种基本心理需求被满足（[PENS 新闻稿](https://www.eurekalert.org/news-releases/596421)、[SDT 官网](https://selfdeterminationtheory.org/)）。但 2026 年的 BANG 研究给出重要反例：需求满足与实际游玩行为的相关性偏弱（[BANG 论文](https://europepmc.org/article/PPR/PPR1147558)）——**说明"满足感"不等于"留下来"，还需要清晰目标结构与即时反馈**。

| SDT 需求 | 在 roguelike 中的载体 | 本项目落点 | 主要风险 |
|---|---|---|---|
| 自主 Autonomy | 职业/构筑/路线/暂停节奏 | 8 职业 × 3 流派、回合制可暂停、分支路线、可重置天赋（有代价） | 选择过载（CoQ 的 UI 抱怨正是此风险） |
| 胜任 Competence | 规则学习、数值成长、死亡归因 | 可见 DPR/TTK、威胁 telegraph、死亡回顾、难度锯齿 | 难度 spike、信息不透明导致"死得不明不白" |
| 关联 Relatedness | 单机弱项 | 每日种子、异步排行榜、NPC/神祇好感、社区种子分享 | 单机难以做重，别投入过度 |

**Quantic Foundry 六动机簇**（基于 25 万玩家，[ACM 论文](https://dl.acm.org/doi/pdf/10.1145/2967934.2967937)、[官网](https://quanticfoundry.com/)）：Action（刺激/破坏）、Social、Mastery（挑战/策略）、Achievement（力量/完成）、Creativity（设计/发现）、Immersion（故事/幻想）。本作权重建议：

| 动机簇 | 权重 | 设计抓手 |
|---|---|---|
| Mastery | ★★★ | 深度战斗、构筑、环境解、可学习的规则 |
| Creativity / Discovery | ★★★ | 环境互动组合、build 实验、图鉴/秘密 |
| Achievement | ★★ | 解锁、成就、meta 进度 |
| Immersion | ★★ | 世界观、像素美术、涌现故事 |
| Action | ★ | 打击反馈、粒子/屏幕震动（2.5D 可做） |
| Social | ☆ | 不做 PvP；只做种子分享/排行 |

**MDA**（Mechanics-Dynamics-Aesthetics，[原文](https://www.cs.northwestern.edu/~hunicke/MDA.pdf)、[GDC 整理](https://www.gamedeveloper.com/game-platforms/gdc-game-design-workshop-mechanics-dynamics-aesthetics)）：从玩家体验倒推机制，比"加系统"更省成本。

| 目标 Aesthetics | Dynamics（玩家行为） | Mechanics（我们要做的系统） |
|---|---|---|
| Challenge | 读招、算回合、管理资源 | 回合制、命中/抗性、TTK 设计 |
| Discovery | 试环境组合、找秘密 | 元素/地形交互、随机地图、图鉴 |
| Expression | 组 build、炫技 | 天赋树、词缀、可重置 |
| Fantasy | 代入角色/世界 | 种族职业、文本、美术统一 |
| Narrative | 讲自己的故事 | 事件日志、死亡回顾、世界状态 |

**8 kinds of fun**（LeBlanc，[Wikipedia](https://en.wikipedia.org/wiki/Marc_LeBlanc#8_Kinds_of_Fun)）：Sensation、Fantasy、Narrative、Challenge、Fellowship、Discovery、Expression、Submission。本作主打 **Challenge / Discovery / Expression / Fantasy**；Narrative 中；Sensation 用像素美术+音效+打击感补；Fellowship/Submission 不做重点。

**Bartle 四型**（[原文](https://mud.co.uk/richard/hcds.htm)）：Achiever / Explorer / Socializer / Killer。类 ToME4 玩家以 **Explorer + Achiever** 为主。服务 Explorer（秘密、环境互动、图鉴）与 Achiever（解锁、成就、可见成长），Socializer 用分享，**Killer 型不服务（不做 PvP/恶意机制）**。

### 1.2 roguelike 特有的六个心理机制

1. **损失厌恶与 meta 进度**：前景理论指出损失的心理权重约为等额收益的 2–2.5 倍（[Prospect theory](https://en.wikipedia.org/wiki/Prospect_theory)）。永久死亡 = 一次性损失 2–5 小时，必然劝退一部分人。Hades 式做法是把 meta 进度当作"心理锚"：死亡仍带回 20–30% 资源与永久解锁。**建议：保留 20–30% meta 收益 + 解锁制，绝不做"归零"**。
2. **可变奖励**：随机掉落是双刃剑。掉落随机提供惊喜，但 roguelike 的核心快感是"决策"而非"抽卡"；**权重必须透明 + 有保底**，否则会滑向老虎机，破坏掌控感（[操作性条件反射/变率强化](https://en.wikipedia.org/wiki/Operant_conditioning)）。
3. **掌控感（mastery）**：玩家真正爽的是"我看懂了这个系统"。DCSS 社区名言是"慢慢玩，理解你为什么死"——**死亡必须可归因**。ToME4 社区最刺耳的抱怨恰恰是归因断裂："你无脑清掉几十个垃圾怪，然后一个长得一模一样的怪是无法击杀的噩梦"（[Steam 评论](https://steamcommunity.com/id/aliksy/recommended/259680/)）。
4. **涌现叙事（emergent narrative）**：CoQ 的招牌。系统交互越一致，故事越多（[RPS 评测](https://www.rockpapershotgun.com/caves-of-qud-review)、[Nintendo Life](https://www.nintendolife.com/reviews/switch-eshop/caves-of-qud)）。**环境互动系统就是叙事生成器**；建议内置"本局大事记/战斗日志"，帮玩家把故事讲出来。
5. **build 幻想**：ToME4 33 职业、数百天赋是核心卖点（[Metacritic 用户评测](https://www.metacritic.com/game/tales-of-majeyal/user-reviews/)），但也是选择过载来源（[Steam 评论："rather overwhelming"](https://steamcommunity.com/profiles/76561197970346386/recommended/259680/)）。**建议：少而清晰的流派，而非多而杂的天赋**。
6. **"再来一局"的代价结构**：ToME4 主线被老玩家抱怨"太长"（[官方论坛](https://forums.te4.org/viewtopic.php?f=39&t=46884)）；Backloggd 评测直言"我到处狂按自动探索，否则慢得无法忍受"（[评测](https://backloggd.com/u/AstrinSchmidt/review/4838817)）。**单局长 = 提高单局价值，也提高死亡损失**；建议单局 3–5h，前 30 分钟必须出现第一次显著 build 变化或解锁。

### 1.3 三款对标游戏的真实诉求与抱怨

| 游戏 | 吸引点（玩家原话/摘要） | 劝退点（玩家原话/摘要） | 来源 |
|---|---|---|---|
| **ToME4** | 职业/天赋海量、"数百天赋""33 职业带来惊人重玩价值"；解锁驱动；build 与战斗深度 | "战役真的太长了，东部应该缩短"；"几十个垃圾怪……然后一个长得一样的怪是不可击杀的噩梦"；"垃圾物品太多，护送任务很烦"；"游戏节奏慢，只能狂按自动探索"； dungeon 过短导致环境多样性收益感弱 | [论坛](https://forums.te4.org/viewtopic.php?f=39&t=46884)、[Steam](https://steamcommunity.com/id/aliksy/recommended/259680/)、[Steam Kaia](https://steamcommunity.com/profiles/76561197970346386/recommended/259680/)、[Backloggd](https://backloggd.com/u/AstrinSchmidt/review/4838817)、[Metacritic](https://www.metacritic.com/game/tales-of-majeyal/user-reviews/) |
| **Caves of Qud** | "极其丰富的 roguelike 世界，可以沉迷数月"；涌现故事、世界设定、build 自由 | "画面难以接受，UI 混乱，键位像地狱"（来自 ToME4 与矮人要塞玩家）；"菜单令人窒息"；"前期要么太随机，要么熟练后完全平推"；"装备阶梯太僵硬，很多系统不随等级缩放" | [RPS](https://www.rockpapershotgun.com/caves-of-qud-review)、[Steam 差评](https://steamcommunity.com/app/333640/negativereviews/)、[MobyGames](https://www.mobygames.com/game/99752/caves-of-qud/user-review/2814664/)、[论坛](https://ganker.com/is-this-game-supposed-to-be-this-easy-1000-766537/) |
| **DCSS** | 纯粹战术、无 meta 进度、死亡公平、神祇/职业组合 | "新玩家难度至少是过去 3 倍……频繁死亡让人怒退"；"D5 就反复死"；"探索收益弱，楼梯舞/引怪太强"；鉴定卷轴等内容被抱怨繁琐 | [Tavern 难度帖](https://tavern.dcss.io/t/can-players-avoid-dying-by-playing-very-carefully/1302)、[Tavern 鉴定帖](https://tavern.dcss.io/t/ideas-for-potion-of-degeneration-rework/80/41)、[DCSS Wiki: Level Feelings](https://github.com/crawl/crawl/wiki/Level-Feelings)、[社区帖](https://bitbang.social/@rivercityrandom/115850804572664174) |

**归纳**：
- **共同吸引点**：深度 build、可学习系统、公平且有意义的死亡、涌现故事、解锁/发现。
- **共同劝退点**：① 信息不可见（外观无法判断威胁、依赖 wiki）；② 空转（跑图、垃圾物品、重复杂兵）；③ 长度失控（单局过长 / 前期过慢）；④ 难度 spike 不可预测；⑤ UI/操作摩擦。
- **结论：这类游戏的"难"从来不是问题，"不公平、不透明、低信息密度的重复劳动"才是问题。**

### 1.4 本项目的取舍建议

| 冲突 | 决策 | 代价 | 验证指标 |
|---|---|---|---|
| 深度 vs 可读性 | 首发 **8 职业 × 3 明确流派**，天赋树每层 2–3 选 1；不做 33 职业 | 重玩广度略低 | 首次通关前体验 ≥3 个 build |
| 单局长度 | **5 幕 × 40–60 分钟 ≈ 3–5h/局**；不做 20h+ 战役 | 单局叙事容量有限 | 首通率 15–25%，平均局数 ≥8 |
| 信息透明 | 伤害预估、威胁 telegraph（稀有/精英/Boss 外观与音效差异化）、怪物图鉴、死亡回顾 | 削弱"惊喜恐惧" | 新手死亡归因正确率 ≥80% |
| 垃圾治理 | 掉落过滤/自动分解、词缀少而强（每件 1–2 条）、商店回购 | 掉落爽感略降 | 背包整理时间 <10% 游戏时长 |
| 操作负担 | 自动寻路、可暂停、宏/快捷键、可跳过动画 | 开发成本 | 单层平均 ≤8 分钟，空转 <15% |
| 环境互动作为差异点 | 每幕引入 1–2 个新交互（火/水/电/毒/重力/可推物），规则全局一致且可视化 | 系统复杂度上升 | 每局至少 3 次"用环境解战斗" |
| 难度与辅助 | 难度选项只调**敌人数量/资源/提示**，不改核心公式；提供"预告+暂停"辅助 | 硬核玩家可能嫌软 | 各难度通关率差距 ≤2× |
| 死亡惩罚 | 永久死亡 + 保留 20–30% meta 资源 + 永久解锁；不做归零 | 紧张感略降 | 死亡后 30 秒内开新局比例 ≥70% |

---

## Part 2 数值设计方法论（可执行版）

### 2.1 属性与派生

**主属性 4 项**：力量 Str、敏捷 Dex、体质 Con、意志 Wil。初始各 10，每级 +2 自由点（Lv50 共 98 点）。参考配比：主属性 40 点、Con 20 点、其余 38 点分配到副属性（符合下表 Lv50 的主属性 50）。

```
HP        = 25 + 3.5×Con + 13×(Lv-1)          # 不含装备
EP(资源)  = 20 + 2×Wil + 4×(Lv-1)             # 法力/耐力/专注
Acc(命中) = 15 + 1.4×Lv + 0.6×Dex + 装备
Def(闪避) = 8  + 1.2×Lv + 0.5×Dex + 装备
Crit%     = 5 + 0.4×(Lv-1) + 装备/天赋        # 上限 75%
CritMult  = 1.6                                # 暴击伤害 +60%
AR(护甲)  = Σ装备 + 0.3×Str
Hardiness = 30%~60%                            # 由装备决定（见 2.2）
元素抗     = Σ装备/天赋                        # 乘法叠加，总上限 70%
```

**属性取舍设计**：
- Str：护甲 + 重武器伤害门槛 → 重甲/力量 build；
- Dex：命中/闪避/暴击 → 敏捷/暴击 build，但怕"必中"与 AoE；
- Con：HP 与毒/疾病抗性 → 生存保底，收益线性、最稳；
- Wil：资源上限 + 意志豁免 + 元素抗 → 法系/控制 build，怕物理爆发。
- 三系 build 的"有效 EHP×DPR"乘积应大致相等（±15%），用 2.6 的软上限约束。

**主属性的边际递减**：属性加成建议线性（好读），但"战斗强度 power"用 ToME4 式 sqrt 压缩。ToME4 的 `rescaleDamage` 在论坛被引用为 `power = (sqrt(power/10)-1)×0.8+1`（[te4 论坛](https://forums.te4.org/viewtopic.php?f=69&t=29203)）：power=10 时系数 1.0，power=40 时 1.8，power=1000 时 8.2——**增长远慢于线性**，可防后期膨胀。

### 2.2 战斗公式

**(1) 命中判定（ToME4 风格）** 【Wiki：[Saves and To-Hit](https://te4.org/wiki/Saves_and_To-Hit)】

```
P_hit = clamp(0.05, 0.95, 0.50 + (Acc - Def) × 0.025)
```

- 基线设计：对**同级普通怪** `Acc-Def = +14` → 85%；精英 +10 → 75%；Boss +6 → 65%。
- 好处：线性、可读、每点命中/闪避 = 2.5%，不会出现"永远打不中"。
- 反制：必中技能（少量）、AoE（不吃闪避）、"破防"词缀（降 Def）。

**(2) 暴击**

```
P_crit = clamp(0.05, 0.75, Crit% - 目标韧性%)
期望乘子 = 1 + P_crit × (CritMult - 1)
```

建议精英/Boss 带"暴击抗性/暴击抵抗"词缀（shrug），避免玩家堆暴击到 100% 后无视一切。

**(3) 护甲（平减 + Hardiness 混合，ToME4 风格）** 【Wiki：[Damage Reduction, Armor, Resistances, and Affinities](https://te4.org/wiki/Damage_Reduction,_Armor,_Resistances,_and_Affinities)】

```
armor_cut   = min( max(0, AR - APR), Hardiness × damage )
after_armor = max(0, damage - armor_cut)
```

例：AR 30、APR 5、Hardiness 50%、伤害 100 → `min(25, 50) = 25` → 实收 75。**特点：小伤害被完全吃掉，大伤害只削一部分**——天然反高攻速、反小怪海，同时保留"重击破甲"的解法。ARMOR 由装备+Str 提供，APR（穿甲）由武器/技能提供。

**(4) DCSS 的 AC/EV/准确度（对照参考）** 【本地源码】

- 命中：`mhit = 15 + Dex/2 + Fighting/100 + 武器加成`，然后 `random2(mhit)` 对比 `random2avg(2×EV, 2)`（`attack.cc:173-216`、`attack.cc:1040-1070`）。命中率近似 `1 - EV/mhit`（EV 远小于 mhit 时），所以**堆 EV 的边际收益是线性但递减很慢**，DCSS 用 5% 必中/必闪兜底。
- AC：每 1 点伤害独立以 `1/81` 概率被每点 AC 挡掉，期望乘子 `(80/81)^AC ≈ e^(-AC/81)`：AC 20 减伤 22%、AC 40 减 39%、AC 80 减 63%（`fight.cc:954-974`）。
- 保底减伤 GDR：`GDR = 16 × AC^0.25`（`player.cc:6917-6921`），防止高 AC 被单次大伤害穿透。
- 启示：**"每点伤害独立判定"适合多段小伤害与高攻速；本项目单次大伤害为主，用 ToME 平减更直观**；若做多段攻击（连击/散射），则每段独立套 AC 公式。

**(5) 抗性与穿透（百分比，ToME4 风格）** 【Wiki：[Resistances](https://te4.org/wiki/Resistances)】

```
res_total = 1 - Π(1 - r_i)        # 60% 火 + 30% 全抗 = 72%
res_eff   = min(0.70, res_total)  # 玩家总抗上限 70%
take      = damage × (1 - max(0, res_eff - pen))   # pen ≤ 70%
```

- 抗性**乘法叠加**（不是加法），天然防线性爆炸；上限 70% 制造"多抗性搭配"空间。
- 穿透上限 70%，且不能把伤害抬到 100% 以上（ToME4 明确此规则）。
- 负抗性（易伤）允许：`take = damage × (1 + |res|×0.5)`，但易伤上限 50%。

**(6) 百分比减伤 vs 平减：取舍表**

| 机制 | 小伤害 | 大伤害 | 高攻速 | 可读性 | 无敌 build 风险 | 适用 |
|---|---|---|---|---|---|---|
| 平减（护甲） | 极强 | 弱 | 天然压制 | 高 | 中（堆甲全免） | 物理普攻 |
| 百分比（抗性） | 等价 | 等价 | 等价 | 中 | 高（堆满 100%） | 元素/法术 |
| 混合（Hardiness） | 中 | 中 | 中 | 高 | 低 | **推荐：物理** |

**建议**：物理 = 平减 + Hardiness（30–60%）；元素 = 百分比 + 70% 上限 + 穿透；真实/环境伤害（毒、坠落、陷阱）不吃抗性、只吃"减伤 buff"，避免"全抗 100% 免疫环境"。

**(7) DPR 与 TTK 定义**

```
DPR  = 武器基础 × 属性倍率 × 技能倍率 × 暴击期望 × 命中率 × (1 - 敌方有效减伤)
TTK  = 怪物 EHP / 玩家 DPR
EHP  = HP / (1 - DR_total)          # DR_total 含护甲、抗性、闪避折算
TTD  = EHP / 敌方每回合预期伤害
```

### 2.3 伤害预算与 TTK 目标

| 目标 | 普通怪 | 精英 | Boss |
|---|---|---|---|
| 玩家 TTK（回合） | 3–5（基准 3.6） | 11–13（基准 11.5） | 18–22（基准 ≈20） |
| 1v1 玩家 TTD（回合） | ≥18（基准 20） | 12–14（基准 13） | 10–12（基准 10） |
| 单次击杀玩家掉血 | 约 5% EHP | 约 8% EHP | 需 2× 续航 |
| 战斗时长（现实时间） | 20–40 秒 | 1–2 分钟 | 3–6 分钟 |

设计含义：**普通怪 1v1 永远不该杀死满血玩家**（新手安全），但 3 只围攻时约 7–9 回合耗光 EHP——逼玩家用走位/控制/环境；Boss 用"TTD 10 < TTK 20"强制玩家消耗药水、技能与环境互动，把差异点做成机制。

### 2.4 成长曲线

**等级与经验**（上限 50）：

```
XP_next(L) = 15 × 20 × 1.062^(L-1)   # 每级约 15 只同级普通怪
累计到 Lv50 ≈ 93,000 XP
```

每级 15 杀保持恒定节奏（曲线底数 = 怪物 XP 底数，杀怪数不变），避免"越练越慢"的劝退感；如需拉长后期，可改为 `(12 + 0.15L)` 杀/级。

**属性与数值增长**：

```
DPR(L)  = 12  × 1.062^(L-1)      # Lv1→50 约 19×
EHP(L)  ≈ 63  × 1.0697^(L-1)     # 约 26×，略快于 DPR（防御成长稍强）
HP(L)   = 25 + 3.5×Con(L) + 13×(L-1)，Con(L)=10+0.4(L-1)
装备 HP%：Lv50 约 +20%
DR_total(L) ≈ 0.62L/(L+14)       # Lv1 4% → Lv50 48%，封顶 70%
```

**DPR 的乘区拆分**（相对 Lv1 的倍率，乘积 ≈ 目标曲线，偏差 <±4%）：

| 等级 | 武器有效倍率 | 主属性倍率 | 技能倍率 | 暴击期望 | 命中率 | 计算 DPR | 目标 DPR |
|---|---|---|---|---|---|---|---|
| 1 | 11.0 | 1.20 | 1.00 | 1.03 | 0.85 | 11.6 | 12 |
| 10 | 15.2 | 1.32 | 1.14 | 1.05 | 0.85 | 20.3 | 20.6 |
| 25 | 26.2 | 1.52 | 1.36 | 1.09 | 0.85 | 49.8 | 50.8 |
| 50 | 65.2 | 1.84 | 1.74 | 1.15 | 0.85 | 201.5（+终极天赋 ×1.14 → 230） | 228.7 |

**装备 tier 与 item level**：

| Tier | 等级段 | 武器有效伤害 | 参考价格 | 掉落 ilvl | 词缀数 |
|---|---|---|---|---|---|
| T1 | 1–10 | 11 | 100 金 | 1–13 | 1 |
| T2 | 11–20 | 17.8 | 350 金 | 8–23 | 1–2 |
| T3 | 21–30 | 28.9 | 1,200 金 | 18–33 | 2 |
| T4 | 31–40 | 46.8 | 4,200 金 | 28–43 | 2–3 |
| T5 | 41–50 | 75.8 | 15,000 金 | 38–50 | 3 |

`item_level = 角色等级 ± 3`（超出则按 tier 截断）；装备贡献约 55% 的 DPR、45% 的属性/天赋。

### 2.5 基准数值表（Lv1/10/25/50，可直接进原型）

| Lv | 主属性 | HP | 减伤 DR | EHP | DPR | 普怪 HP | 精英 HP | Boss HP | 普怪伤害/回合 | 精英伤害/回合 | Boss 伤害/回合 | XP/级 | 金币/级 | 装备 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | 12 | 60 | 4% | 63 | 12 | 43 | 138 | 181 | 3.1 | 4.8 | 6.3 | 300 | 150 | T1 |
| 10 | 19 | 199 | 26% | 268 | 21 | 74 | 238 | 312 | 13.4 | 20.6 | 26.8 | 516 | 258 | T1→T2 |
| 25 | 31 | 446 | 40% | 741 | 51 | 183 | 585 | 769 | 37 | 57 | 74 | 1,271 | 636 | T3 |
| 50 | 50 | 919 | 48% | 1,782 | 229 | 824 | 2,636 | 3,459 | 89 | 137 | 178 | 5,721 | 2,859 | T5 |

**自洽反推（必须成立）**：
- 普通怪 TTK：`43/12=3.6`、`74/21=3.5`、`183/51=3.6`、`824/229=3.6` ✓ 落在 3–5 目标；
- 精英 TTK：`138/12=11.5`、`238/21=11.3`、`585/51=11.5`、`2636/229=11.5` ✓（对精英命中 75%，实际约 13 回合）；
- Boss TTK：`181/12=15.1`、`312/21=14.9`、`769/51=15.1`、`3459/229=15.1`；Boss 命中 65% → `15.1×0.85/0.65 ≈ 19.8` ✓ 落在 18–22；
- 普通怪 TTD：`63/3.1=20.3`、`268/13.4=20`、`741/37=20`、`1782/89=20` ✓（≥18 安全线）；
- 精英 TTD：`63/4.8=13.1`、`268/20.6=13`、`741/57=13`、`1782/137=13` ✓；
- Boss TTD：`63/6.3=10`、`268/26.8=10`、`741/74=10`、`1782/178=10` ✓；
- 单只普通怪消耗 EHP：`1/20=5%` → **6–8 只必须休整**，与资源经济目标一致。

> 表中"伤害/回合"已计入怪物命中率（普通 65%、精英 70%、Boss 80%）；单次命中伤害 = 上表值 ÷ 命中率（如 Lv50 普怪 ≈137/次）。

### 2.6 数值通胀与压缩

| 手段 | 公式/规则 | 目的 |
|---|---|---|
| 抗性乘法叠加 | `1-Π(1-r_i)` | 防加法爆炸；多抗性搭配有空间 |
| 抗性/穿透上限 | 玩家总抗 70%、穿透 70% | 防无敌/防穿透无意义 |
| 护甲 Hardiness | `min(AR-APR, Hardiness×damage)` | 小伤害免疫、大伤害穿透，防"堆甲全免" |
| 主属性 sqrt 压缩 | `power: (sqrt(p/10)-1)×0.8+1`（ToME 风格） | 后期每点属性收益递减 |
| 闪避/暴击/速度上限 | 闪避 75%、暴击 75%、行动速度 ≤2.0/回合 | 防"永不被命中""永远先手" |
| 软上限（收益衰减） | 超过阈值后每点收益 ×0.5（如 AR>80、res>60%） | 给出"堆到多少停"的清晰决策点 |
| 新乘区替代堆叠 | 后期解锁"穿透/真实伤害/环境伤害/破甲"，而非继续堆同一乘区 | 让 build 迭代而不是数值滚雪球 |

**通胀红线**：玩家 DPR 与怪物 HP 必须同曲线增长（本方案均 6.2%/级）。任一乘区（装备/天赋/词缀）单独贡献不得超过总 DPR 的 60%；否则该乘区一旦被削，整个 build 报废。

### 2.7 随机性与保底

- **掉落**：普通怪 12% 掉装备、精英 60%、Boss 3 件；品质权重 普通 70% / 优秀 22% / 稀有 7% / 传说 1%。期望：每 15–20 只普通怪 1 件，每层 1.5–2 件。
- **保底（pity）**：连续 10 件未出稀有 → 下一件必稀有；每个 Boss 第 3 次击杀必掉传说；商店每幕刷新 1 件"定向装备"（玩家选择部位/属性方向）；词缀重铸 3 选 1（消耗金币，不消耗随机次数）。
- **随机源**：全局种子 + 事件流（种子可分享，"种子挑战"是低成本社交）；战斗判定用 `roll-under`（`random(100) < P`），比"掷骰相加"更易读；伤害浮动 ±10%，避免"固定数值最优解"。
- **防连续倒霉**：暴击/闪避用递进概率（连续 N 次未触发则概率递增，触发后重置），降低"脸黑"体验方差；但保底机制必须写进 UI/帮助，**不能暗改**。
- **防负反馈螺旋**：不做动态难度暗改；低血量时给"可撤退"的明示（出口、传送卷轴、敌人不追杀），撤退有代价（怪物回血/门关闭）而非必死；"打不过"应转化为"换 build/换路线"的信息，而不是惩罚。
- **存档与重 roll**：单存档 + 自动存档（回合制可暂停），战斗内不可重 roll；允许"装备重铸"和"技能重置"作为明面上的重 roll，明确"读档不算数"——否则会摧毁损失厌恶带来的张力。

### 2.8 节奏与难度曲线

- **时间配比目标**：战斗 50–55%、探索 30–35%、管理（装备/技能/商店）10–15%。玩家 80% 的时间在做有意义的决策。
- **遭遇长度**：普通 4–8 回合、精英 10–15、Boss 20–30（与 2.3 的 TTK 目标一致）。
- **资源经济**：药水 4–6 瓶/幕、卷轴 2–4 张；普通怪单杀耗 5% EHP → 6–8 只必须休整；每 1.5–2 层一个休息点/篝火；金币主要消耗在"定向装备/重铸/传送/鉴定"。
- **难度曲线（5 幕锯齿）**：幕首 −10%（呼吸）、幕末 +15%（精英/守关）、全局峰值放在 **65–75% 进度（第 4 幕中段）**，最终 Boss 前给 1 次固定补给。每幕引入 1–2 个新机制：先安全展示（教学房），再实战，再组合。
- **学习曲线**：前 30 分钟教完"移动/攻击/命中/抗性/构筑/环境互动"六件事；新手前 3 局死亡率控制在 50–70%（可接受），第 5 局后熟练玩家通关率应明显上升。

### 2.9 10 条平衡红线（写进验收标准）

1. **一击线**：任何单次攻击对同级玩家的伤害 ≤45% 最大 HP；Boss 大招 ≤60%，且必须提前 1 回合 telegraph。
2. **免伤上限**：玩家总有效减伤（护甲+抗性+闪避折算）≤75%，且至少存在 1 种伤害类型无法被完全免疫。
3. **普通怪 TTK**：同级普通怪 1v1 的 TTK 必须在 **2–6 回合**之间，低于 2 回合=无脑平推，高于 6 回合=拖沓。
4. **普通怪 TTD**：满血玩家 1v1 普通怪 TTD ≥15 回合；Boss 的 TTD 与 TTK 之比 ≤2 倍（防"必死"或"无伤"）。
5. **乘区上限**：任意单一乘区（武器/属性/技能/暴击/元素）对 DPR 的贡献 ≤60%；暴击率、闪避、速度均设硬上限。
6. **资源红线**：每层可获得的治疗/资源总量 ≤ 该层期望伤害量的 60%（防无限续航）；单场 Boss 战消耗品上限 3 件。
7. **掉落红线**：单局传说装备 ≤3 件；稀有度权重随进度压缩（防止后期只掉垃圾）；每件装备词缀 ≤3 条且无"废词缀"。
8. **经验红线**：等级差 ≥5 时经验衰减到 10% 以下，禁止刷低层；越级击杀奖励上限 +50%。
9. **难度红线**：全局难度峰值在 60–75% 进度处；Boss 前必须可撤退、可补给；不做暗改动态难度。
10. **死亡红线**：永久死亡但保留 20–30% meta 收益与永久解锁；死亡后 30 秒内可开新局；死亡回顾必须能回答"我为什么死"。

---

## 参考链接

**理论框架**
- SDT / PENS：<https://selfdeterminationtheory.org/>、<https://www.eurekalert.org/news-releases/596421>
- BANG 模型（SDT 的反例）：<https://europepmc.org/article/PPR/PPR1147558>
- Quantic Foundry 动机模型：<https://quanticfoundry.com/>、ACM 论文 <https://dl.acm.org/doi/pdf/10.1145/2967934.2967937>
- MDA：<https://www.cs.northwestern.edu/~hunicke/MDA.pdf>、<https://www.gamedeveloper.com/game-platforms/gdc-game-design-workshop-mechanics-dynamics-aesthetics>
- Bartle 玩家类型：<https://mud.co.uk/richard/hcds.htm>
- 8 kinds of fun：<https://en.wikipedia.org/wiki/Marc_LeBlanc#8_Kinds_of_Fun>
- 损失厌恶/前景理论：<https://en.wikipedia.org/wiki/Prospect_theory>；可变奖励：<https://en.wikipedia.org/wiki/Operant_conditioning>；涌现玩法：<https://en.wikipedia.org/wiki/Emergent_gameplay>

**ToME4（公式与社区）**
- Combat Damage：<https://te4.org/wiki/Combat_Damage>
- Saves and To-Hit：<https://te4.org/wiki/Saves_and_To-Hit>
- Resistances（70% 上限/穿透）：<https://te4.org/wiki/Resistances>
- Armor / APR / Hardiness：<https://te4.org/wiki/Damage_Reduction,_Armor,_Resistances,_and_Affinities>
- 伤害公式讨论（rescaleDamage）：<https://forums.te4.org/viewtopic.php?f=69&t=29203>
- 战役长度抱怨：<https://forums.te4.org/viewtopic.php?f=39&t=46884>
- Steam 评论（垃圾怪/垃圾物品）：<https://steamcommunity.com/id/aliksy/recommended/259680/>
- Steam 评论（信息过载）：<https://steamcommunity.com/profiles/76561197970346386/recommended/259680/>
- Backloggd 评测（节奏慢/自动探索）：<https://backloggd.com/u/AstrinSchmidt/review/4838817>
- Metacritic 用户评测（职业/天赋广度）：<https://www.metacritic.com/game/tales-of-majeyal/user-reviews/>

**Caves of Qud**
- RPS 评测：<https://www.rockpapershotgun.com/caves-of-qud-review>
- Steam 差评（UI/键位）：<https://steamcommunity.com/app/333640/negativereviews/>
- MobyGames 玩家评测（菜单过载）：<https://www.mobygames.com/game/99752/caves-of-qud/user-review/2814664/>
- 平衡讨论（前期随机/装备阶梯僵硬）：<https://ganker.com/is-this-game-supposed-to-be-this-easy-1000-766537/>
- Nintendo Life 评测（涌现故事）：<https://www.nintendolife.com/reviews/switch-eshop/caves-of-qud>

**DCSS（公式与社区）**
- Tavern：新玩家难度讨论 <https://tavern.dcss.io/t/can-players-avoid-dying-by-playing-very-carefully/1302>
- Tavern：鉴定/繁琐机制讨论 <https://tavern.dcss.io/t/ideas-for-potion-of-degeneration-rework/80/41>
- DCSS Wiki Level Feelings（探索激励问题）：<https://github.com/crawl/crawl/wiki/Level-Feelings>
- 源码（命中/护甲/AC）：<https://github.com/crawl/crawl/blob/master/crawl-ref/source/fight.cc>、<https://github.com/crawl/crawl/blob/master/crawl-ref/source/attack.cc>、<https://github.com/crawl/crawl/blob/master/crawl-ref/source/player.cc>
- 本地源码（可 grep 的真实常量）：`research-env-sim/dcss/crawl-ref/source/`：`fight.cc:954-974`（chunked AC）、`fight.cc:239-243`（mon_to_hit_base）、`attack.cc:173-216`（玩家 mhit）、`attack.cc:1040-1070`（test_hit）、`player.cc:6917-6921`（GDR=16×AC^0.25）、`player.cc:2373-2426`（EV 公式）
- 其他参考仓库：Brogue CE <https://github.com/tmewett/BrogueCE>、Cataclysm-DDA <https://github.com/CleverRaven/Cataclysm-DDA>

**待 playtest 校准的假设**
1. DPR 乘区拆分（2.4 表）在 Lv50 需 +14% 天赋补足，实际可能 10–20% 区间浮动；
2. Boss TTD=10 / TTK≈20 的"2× 续航"是否过严（可用环境互动抵消 30–50% 伤害来验证）；
3. 精英命中 75% 是否让玩家体验"总打空"，需在原型中记录 miss streak；
4. 单局 3–5h 与"每级 15 杀"的组合是否导致密度不足，需实测 XP/小时。
