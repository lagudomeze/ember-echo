# 交付说明 · ember-echo

> 本文记录**当前可玩版本**的内容、操作、验收方式与已知限制。目标口径：
> "漂亮、交互友好、有动感的 Roguelike 战斗——不是实时，但交互感极强"。

## 1. 一局玩什么

```
进入地图（手写森林/岛图，或程序化 Cave/Arena/Rift）
  → **5 幕流程**：森林 → 岛图 → 3 张递增种子程序化地图
     每幕 6 波、幕间回血 +30、幕间事件 + meta 商店 + 商店；`--endless` 时打穿 5 幕继续进入无尽深度
  ↓
6 波敌人（普通狼/弓手/盾卫 → 精英/治疗/召唤 → 第 6 波 Boss + 护卫）
  每幕 Boss 主题不同：余烬领主 → 潮汐领主 → 霜语主母 → 毒母 → 余烬君主
  ↓ 每波清场 → **随机 3~4 选 1** 奖励（回血 / 技能升级 / 30s 赋能 / 永久成长 / 祝福·生机 / 祝福·专注）
   ↓
半即时节奏：行动槽蓄满 → 决策 → 排行动；敌人前摇时开反应窗口（SPACE）
  ↓
击杀全部敌人 → 结算：RANK S/A/B/C + 四行明细（伤害/暴击/连击/击杀/金币/战利品/用时/评分进度）
  ↓
局末：金币收入 ÷4 折算余烬（跨局，可叠加挑战词条与无尽深度加成）+ 成就记录；R 随时开新一局
```

## 2. 操作

| 输入 | 作用 |
|---|---|
| WASD | 移动（按住连发） |
| 1-9 / 0 | 10 格快捷栏主动技能（默认 preset；空槽显示暗格；反应技走 SPACE，不占格；HUD 有悬停说明） |
| 鼠标左/右键 | 锁定目标技能 / 地面点技能（光标格） |
| B | 技能书（决策点/波间换装：点左侧格子选中，再点右侧技能放入/替换；再次点同一格移除） |
| N | 敌人/Boss 图鉴（只读） |
| TAB | 锁定最近敌人 |
| SPACE | 反应窗口内提交反制/闪避/反射 |
| 1-4（奖励期间） | 选择清波奖励 |
| 1-5（商店/事件期间） | 购买商品 / 选择事件选项（选项按收益方向着色） |
| ESC | 暂停（显示 `PAUSED` 遮罩） |
| `--hard` | 启动困难难度（需先通关 1 局解锁；未解锁自动降级并提示） |
| `--class warden\|ranger\|monk\|priest\|warlock` | 六个职业任选开局（守卫/游侠/武僧/祭司/咒术师；默认法师） |
| `--branch <id>` | 职业分支（每职业 **3** 条，各送 1 条签名天赋并默认放进 10 格快捷栏；也可用 `--branch 0/1/2`） |
| F | 饮用治疗药水（+30 HP，库存见左侧 `POTIONS n`） |
| R | 重开一局（清空本局进度，保留跨局 meta；结算后也可用） |
| M | 静音开关（跨局记住，HUD 显示 `SFX ON/MUTED`） |
| C | 色觉模式循环（DEFAULT → DEUTERANOPIA → TRITANOPIA，跨局记住，HUD 显示 `COLOR ...`） |
| `--colorblind deu\|tri` | 启动即用色盲配色（优先于档案记忆值） |
| `--challenge <id,id>` | 启用挑战词条（`glass_cannon` / `swarm` / `frenzy` / `iron_hide` / `blood_pact`，可叠加） |
| `--endless` | 无尽模式：打穿 5 幕后继续生成递增难度的幕（死亡才结算，首次打穿计一次通关） |
| `P` | 跨局档案/成就面板（38 条成就双列 + 生涯统计 + 历史；只读，不暂停） |
| `[` / `]` | 音效主音量 -10% / +10%（跨局记住，HUD 显示 `SFX 80%`） |
| `K` | 导出本局战绩卡：结果/幕波/主题难度/伤害/击杀/装备/资源 + **职业分支/用时/成就进度/生涯统计**，写 `target/last_result.txt` + 复制到系统剪贴板（Windows `clip`，ASCII 可分享） |
| `G` / `V` | 投掷火焰瓶 / 放置束缚陷阱（准星格；无准星落脚下） |
| `--perf [n] --frames N` | 窗口版性能取样：关垂直同步，额外刷 `n` 敌人（默认 100），采 `N` 帧渲染+逻辑耗时后打印 `PERF` 并自动退出 |
| `--headless --acceptance` | 端到端验收脚本：真实逻辑管线跑 9 条链路（场景/移动/施法/火焰瓶/陷阱/药水/奖励/商店/事件），逐项 PASS/FAIL，失败非 0 退出 |
| `--headless --stress [n] --frames N` | 性能压力测试：场景就绪后额外刷 `n` 个敌人（默认 60），统计逐帧耗时与 entities/surfaces/traps |
| `--headless --balance --frames 1200` | 无头平衡取样网格（7 职业 + 3 对照点），输出 wave/hp/dmg/kills/gold/state 表；脚本会低血喝药/风筝/优先治疗/按冷却选技能 |
| F5 / F9 | 存档 / 读档（`target/save/run.json`；读档从当前波重开，保留金币/血量/技能等级） |

## 3. 核心系统

| 系统 | 内容 |
|---|---|
| 战斗管线 | `CastStart → React → CastTick → TalentEffect → Projectile → Settle → Status → Damage → Trigger → Interact`，固定 60Hz |
| 技能组合 | JSON 执行树：Sequence / Parallel / Conditional / Repeat / Damage / ApplyStatus / Charge / Knockback / Surface |
| 玩家职业 | **7 个可玩职业 × 3 分支**（21 条分支，`--branch 0/1/2` 或分支 id）：法师（17）/ 守卫 / 游侠 / 武僧 / 祭司 / 咒术师（各 7）/ **影刃（7：高速暴击 + 流血/毒）**；`--class` + `--branch` 选择，分支额外送 1 条签名天赋并默认放进 10 格快捷栏，HUD 标题显示 `职业 / 分支`；每职业第 3 条分支为后续扩充（如 ASH/IRONCLAD/FALCON/STORM/LIGHT/VOID/SHADOW） |
| 玩家技能池 | 80 条天赋（玩家 7 职业基础 + 21 条分支签名 + 敌方/阶段技）；JSON 执行树覆盖直伤/DoT/治疗/位移/召唤/地表 |
| 状态/元素 | 燃烧、冻结、濡湿、专注、破甲、虚弱、标记、硬直、流血、赋能、永久成长；**7 种地表 / 21 条元素反应**（水↔电、火→油爆炸、火势蔓延等） |
| 敌人 | **26 种敌方 NPC**（普通狼/弓手/盾卫、精英、施法者、治疗萨满、召唤军阀、**余烬猎犬/霜灵**）+ **9 个 Boss**（余烬领主/潮汐领主/裂隙领主/霜语主母/毒母/余烬君主 + **主题 Boss：余烬暴君/冰川女巫/废墟巨像**）+ 6 座深层变体（废墟守卫/灰烬祭司/霜刃潜行者/深渊猎手/**深渊圣堂武士**（专属掉落 `templar_plate`）/**虚空织法者**（后排诅咒+瘟疫，专属掉落 `weaver_orb`））；AI 会走位/施法/治疗/召唤，按档案概率格挡/闪避/反射；**前后排站位**（前排会替后排挡刀）、**精英 5 档基础词缀**（EMPOWERED/RALLYING/VITAL/SWIFT/HARDENED）+ **深层第二词缀 8 档池**（新增 BLOODTHIRSTY/VOLATILE/WARDED）；`B` 图鉴面板内置**词缀速查**（8 档 + 效果）；精英脚下有**词缀色光环**（8 色，随宿主移动；深层双词缀叠**第二圈小光环**）、**Boss 3 阶段**（阶段 2/3 解锁专属技能+召唤） |
| 部位护甲 | 护甲板（耐久/破板奖励/破板效果/方向）：正面盾、背面甲、全向甲；**方向打击**（背刺 ×1.25 / 侧击 ×1.10，正面盾格挡正面）；玩家盾牌装备也走同一套 |
| 地图 | 手写 2 张 + 程序化 3 种布局 × **5 种主题**（VERDANT/EMBER/FROST/RUIN/**VOID 虚空**：材质配色 + 液体种类 + 岸边地表 + **主题敌人组合/主题事件** 联动）；`--map gen[:seed]` 同 seed 同地图同布局（只换主题材质），BFS 连通区保证可走；**等距渲染**（voxel → 32×32 iso 图块、2:1 菱形、x+y y-sort、按包围盒自动取景；主题用材质 tint + 半透明色罩强化；单位带贴地阴影、待机微浮动与击杀残影）；**美术 A 档已落地**：HD 主角 8 向 1.35× 放大成画面最清晰单位、树 prop 回归并压到 ≤2 格、草地 2×2 块聚合 + 3 色palette 去噪点、底栏去掉 15 次重复 READY、结算全屏压暗 + 金框面板；**默认 5 幕**（森林→岛→gen:101/202/303），第 3 幕火山、第 4 幕冰窟、第 5 幕废墟、无尽四档轮换；`--act N` 可直接跳到某幕（截图/调试）；`--endless` 打穿后继续 `gen:<seed>`；第 3 幕起生成波次混入主题变体（余烬猎犬/霜灵），越深越杂 |
| `--act <n>` | 调试/截图：直接以第 `n+1` 幕开局（主题 Boss/地图主题/变体波次一起变化） |
| 经济/商店 | 击杀金币（普通 3 / 精英 8 / Boss 25；无尽按深度 ×(1+0.12×深度)）+ 波间商店（Heal 5G / Might 12G / Potion 8G / 火焰瓶 9G / 陷阱 10G）；HUD 左侧金币计数 + 商店面板 |
| 战利品/装备 | 四槽（武器/副手/护甲/饰品）+ **6 件诅咒装备**（护手/霜心坠饰/高塔盔等，正词条+负词条）；9 件掉落池按幕轮转；Boss 按幕掉落并自动装备，每件掷稀有度+词缀（权重 60/30/10%，无尽深度再加成），日志 `LOOT: equipped ... [EPIC] +3 MIGHT`；HUD `GEAR ... / SHIELD n/n` |
| 赛季挑战 | `--season`：按年月派生种子生成地图 + **固定 2 词条组合**（7 选 2），HUD `SEASON 2026-12  BLOOD PACT + IRON HIDE`；整月稳定可复现，档案记录**本季最佳**（同季取高分、新季覆盖）并显示 `BEST <score>`；档案面板「图鉴/精通/每日」行尾追加 `2026-12 BEST n` |
| 每日挑战 | `--daily`：按 UTC 日期派生种子生成地图 + 当日强制词条（7 选 1），HUD `DAILY yyyy-mm-dd  <TRIAL>`；档案记录**每日最佳**（同天取高分、保留最近 7 天）与**连续天数**（断档重置），HUD 追加 `BEST <score>  STREAK <n>` |
| 挑战词条 | 7 条可叠加：玻璃大炮/虫群/狂暴之敌/铁壁/血契（玩家/敌人数值倍率、每波额外敌人、金币与结算余烬加成） |
| 幕间事件 | **159 个**数据驱动事件（9 基础 + 三主题仪式/虚空仪式/回声室/虚空共餐 + 里程碑 深渊试炼/王座/回响/登神/空洞 + 终局 虚空盛宴/王座·终/深渊核心/深渊天顶/深渊永恒/深渊风暴/深渊顶点/深渊原点/深渊奇点/虚空登神/深渊地平/虚空安魂/深渊天顶之门/虚空永恒之门/深渊王冠·终/虚空遗言/深渊余光/虚空尽头/深渊黎明/虚空后记/深渊蚀日/虚空赦免/深渊安魂/虚空终曲/深渊之心/虚空告别/深渊核心·终/虚空终歌/深渊之魂/虚空摇篮曲/深渊誓约/虚空盟约/虚空试炼/深渊回响/深渊记忆/虚空寂灭/深渊抉择/虚空裁决/深渊王冠·寂/虚空王冠·寂/深渊终语/虚空余响/深渊静默/虚空静寂/深渊暮色/虚空暮色/深渊长夜/虚空长夜/深渊拂晓/虚空拂晓/深渊残光/虚空残光/深渊之星/虚空之星/深渊星座/虚空星座/深渊巅峰/虚空巅峰/深渊静王座/虚空静王座/深渊终冠/虚空终冠/深渊至高天/虚空至高天/深渊无界/虚空无界/深渊至臻/虚空至臻/深渊登极/虚空登极/深渊超然/虚空超然/深渊至福/虚空至福/深渊炽天/虚空炽天/深渊智天/虚空智天/深渊总领天使/虚空总领天使/深渊永王座/虚空永王座/深渊静穆王座/虚空静穆王座/深渊星王座/虚空星王座/深渊冠星/虚空冠星/深渊辉王座/虚空辉王座/深渊天神王座/虚空天神王座/深渊星界王座/虚空星界王座/深渊以太王座/虚空以太王座/深渊微光王座/虚空微光王座/深渊幽光王座/虚空幽光王座/深渊明光王座/虚空明光王座/深渊极光王座/虚空极光王座/深渊日耀王座/虚空日耀王座/深渊千年王座/虚空千年王座/深渊月华王座/虚空月华王座/深渊恒星王座/虚空恒星王座/深渊星云王座/虚空星云王座/深渊彗星王座/虚空彗星王座/深渊泰坦王座/虚空泰坦王座/深渊利维坦王座/虚空利维坦王座/深渊海妖王座/虚空海妖王座/深渊卡律布狄斯王座/虚空卡律布狄斯王座/深渊斯库拉王座/虚空斯库拉王座/深渊九头蛇王座/虚空九头蛇王座/深渊刻耳柏洛斯王座/虚空刻耳柏洛斯王座/深渊弥诺陶洛斯王座/虚空弥诺陶洛斯王座/深渊喀迈拉王座/虚空喀迈拉王座/深渊石化蜥王座/虚空石化蜥王座），面板支持 1-5 选项且按收益方向着色（绿=收益/红=代价/金=混合）、行首带 ASCII 图标（`[EQ]/[HP-]/[G+]/[P+]/[HP+]/[!]`）、行尾带机械代价预览（`| HP -10  GOLD +20  POT +2`）；金币/药水不足的选项**置灰并标注 `[LOCKED: NEED nG]`**，选择时拒绝并提示；选项类型：金币/药水/回血/扣血/状态效果/本局永久属性（含负修正=扣上限）/**直接发装备**/**赌装备（掉落池+随机稀有度）**/**召唤精英伏击** |
| 主动道具 | `G` 火焰瓶（火地表 + 半径 2 灼烧）、`V` 束缚陷阱（踩中冻结）；商店购买、HUD 计数 |
| 音效 | 程序化正弦音（零素材）：命中/暴击/受击/施法/反应/九命/完美时机/地表反应/Boss 阶段/破板/道具 + Boss 入场/深渊里程碑/事件结算/成就琶音 + **精英击杀/选项锁定/商店购买/结算 CLEAR-DEFEATED**；无设备静默降级 |
| 档案面板 | `P` 打开：`RUNS/CLEARS/KILLS`、`BEST A?-W?`、`EMBERS`、`BOSSES`、`ACHIEVEMENTS n/56` + 56 条成就（双列） + **`THEMES` 已通主题行** `[x]/[ ]` 列表 + **`HISTORY` 本地前 5 局**（`名次 A?-W? K? 职业 主题 词条 CLEAR/ENDED 分数`，按分数降序持久化） |
| 成就 | **302 条**：Boss/最深幕/连击/九命/完美时机/贪婪/全装/Hard 通关/无尽第 7 幕/带词条通关/5 Boss/破盾/4 事件/5 道具/2 诅咒装/80% 血通关/无尽第 10/15 幕/9 Boss/7 事件/连击 x20/无尽第 20 幕/**火山/冰窟/废墟主题通关/精英狩猎通关/双词条通关/Abyss 通关/无尽第 25 幕/12 Boss/无尽第 30 幕/三词条通关/**精英 8 杀/爬行者 10 杀/**双 Boss/4 诅咒装/满血通关/Abyss 试炼/**三主题通关/10 事件/**无盾通关/无诅咒通关/**无尽 40 幕/破 6 板/Abyss 20 幕/无尽 50/60 幕/**70/80 幕/20/25 事件**/20 Boss**；HUD `ACH n/302` |
| 存档/读档 | `RunSave`（地图/幕/当前波/金币/血量/技能等级）JSON 落盘；F5 存、F9 读；读档重打存档那一波；**跨幕/跨图读档已支持**（先换幕装载场景，再应用金币/血量/技能等级）；存档与 meta 档案都走**原子写**（临时文件 + rename），断电不丢半截文件 |
| 跨局 meta | `MetaProfile`（局数/通关/击杀/金币/最深幕波/余烬/已购升级/**成就**/**静音**）持久化到 `target/save/profile.json`；解锁起始金币与「余烬传承」；每局结束金币收入 ÷4 折算「余烬」，**幕间 meta 商店**可买永久升级（余烬之心 +1 传承 40E / 战争钱箱 起始金 +5 30E / 活力刻印 幕间回血 +10 45E）；HUD 左侧显示 `RUNS/CLEARS/EMBERS/ACH/BEST` |
| 无尽深度 | 奖励：第 6 幕起击杀金币/结算余烬 ×(1+0.12×深度)、掉落稀有度掷点 +3×深度（封顶 30）；**威胁**：敌人强度每 2 幕 +1 层（封顶 10）、**第 10/15 幕深渊压迫再 +1**、100/200 幕仅里程碑、精英叠双词缀、Boss 波追加护卫（第 20 幕起双护卫：猎犬+爬行者各再 1；**第 30 幕起双 Boss、第 50 幕起三 Boss 核心形态 + 三 Boss 联动（任一 Boss 进阶段 3 → 全 Boss +2 层压迫）+ **三王共鸣**（三 Boss 全进阶段 3 → 全队 +3 层且召唤 3 只怨灵）+ **三王终焉**（共鸣后任一 Boss 血 <20% → 全体 +5 层 + 召唤 2 只怨灵 + 全屏红色警示/扩散环演出 + 55/165/330Hz 终末轰鸣）**；核心候选 Boss 第 3 阶段额外掌握「深渊核心新星」）；**里程碑**：第 10 幕前「深渊试炼」、第 15 幕前「深渊王座」、第 20 幕前「深渊回响」、第 25 幕前「深渊登神」、第 30 幕前「深渊空洞」；另有通用深层事件「回声室」、**三主题仪式**（第 6 幕起按地图主题轮换）与**终局事件**（第 35/40/50 幕）：虚空盛宴/深渊王座·终/深渊核心；HUD 显示 `DEPTH n` |
| 结算统计 | RANK + 伤害/暴击/施法/连击/九命/完美 + 击杀/金币 + 战利品/用时 + 历史最佳对比（NEW BEST!） + **世界标注（ACT/深度）** + **徽章行（难度/主题/词条）** + 评级进度 + 道具/事件/格挡活跃度 + 死亡回顾 |
| 反馈 | 顿帧、屏幕震动、受击闪白、HP 残影、伤害数字（元素配色/暴击）、状态色点、氛围粒子、技能名弹出、位移残影、地表反应电光、COUNTER 文字、RANK 评级、**成就解锁 toast（金色淡出 + 琶音，**多条排队依次播放**）** |
| 无障碍 | **色觉模式**：DEFAULT / DEUTERANOPIA（红绿）/ TRITANOPIA（蓝黄）三档，伤害数字换可区分色板并追加类型字母（`12 F` = 火焰），`C` 键循环 + 跨局记住；`--colorblind` 可启动即生效 |

## 3.5 GitHub MR 合并（2026-12-06）

| PR | 内容 | 状态 |
|---|---|---|
| #8 feat/asset-showcase | 骑士/critters/Spell 怪物立绘 + 低多边形方块素材包 | 已合入 main |
| #16 / #19 feat/iso-map-phase1 | 等距地形/单位对齐/地面特效形状/y-sort/自动取景 | 已合入 main |
| #18 feat/remove-test-tiled | 删除 test_tiled → `tools/`；PDB/编译 profile 优化；telegraph 椭圆 | 已合入 main |

合并后本仓补充：五主题材质显式映射（lava/brine/void_pool 等 → 水面/Dirt/Rock，
避免深层主题满屏 fallback Block）、Dirt/Rock/水面 `theme_tint` 染色、深层 `--act` 截图支持，
并重拍 combat/主题/档案/结算截图；主题色罩（18% alpha）让 VOID 紫 / FROST 蓝 / EMBER 橙 一眼可辨。

## 4. 数值与平衡

当前版本的完整数值表（玩家基线 / 7 职业与 80 条天赋 / 24 种敌人与 9 个 Boss / 5 幕波次 /
幕数与难度缩放 / 经济 / 挑战词条 / 无尽深度奖励）
见 [`docs/design/平衡曲线-v1.md`](design/平衡曲线-v1.md)。该文档与
`crates/content-bootstrap/tests/content_pipeline.rs` 里的 `balance_curve_is_locked` 一一对应：
改数值必须同时更新两处。另有 `--headless --balance` 无头取样网格做横向复盘（见该文档第 0 节）。

**数据规模（2026-12-09）**：`data/**/*.scn.json` 共 **393** 个：
159 幕间事件 / 80 天赋 / 37 NPC / 28 物品 / 24 AI 档位 / 16 状态效果 / 8 伤害类型 /
7 地表 / 7 挑战词条 / 5 变体 / 2 场景 / 4 体素 / 8 配方 / 3 工作台 / 5 可复用片段。

## 4.5 术语

界面使用英文 ASCII 文案（默认字体无中文字形），设计文档与代码注释使用中文；
两者的对应关系见 [`docs/术语对照.md`](术语对照.md)。

## 5. 运行与验收

```powershell
# 窗口版（需要图形环境）
cargo run -p app --offline

# 指定地图
cargo run -p app --offline -- --map island_shallow
cargo run -p app --offline -- --map gen:42

# 无头验收（CI 口径，退出码 0 为通过）
cargo run -p app --offline -- --headless --frames 900
cargo run -p app --offline -- --headless --frames 900 --stg
cargo run -p app --offline -- --headless --frames 900 --map island_shallow
cargo run -p app --offline -- --headless --frames 900 --map gen:1
cargo run -p app --offline -- --headless --frames 900 --hard
cargo run -p app --offline -- --headless --frames 900 --challenge glass_cannon,swarm
cargo run -p app --offline -- --headless --frames 600 --endless
cargo run -p app --offline -- --headless --stress 60 --frames 600
cargo run -p app --offline -- --headless --balance --frames 1200

# 质量门禁
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --offline -j 2 -- -D warnings
cargo test --workspace --offline -j 2 --no-fail-fast
```

2026-12-05 全量结果（历史记录；当前以当次 `cargo test` 为准）：

- `fmt --check` ✅
- `clippy -D warnings` ✅ 0 warning
- `test --workspace` ✅ **558 passed / 0 failed / 2 ignored**（含 MR 合入后的 8 个渲染/资产测试）
- 窗口版冒烟：`cargo run -p app` 在 Vulkan/AMD 840M 上成功启动；截图自检可自动截屏
- 视觉基线截图：`docs/screenshots/` 共 **31 张**（战斗/挑战词条/盾牌/事件/画面压力 40 敌/**火山/冰窟/废墟/虚空主题**/奖励/商店/meta 商店/通关/阵亡/暂停/职业/色盲/档案）
- 性能基线：`--headless --stress 60/200` 逻辑帧 avg 0.45~0.50ms、p95 ≤0.80ms（详见 6.4）

**验收矩阵（2026-12-05 逐条实跑）**

| 验收命令 | 期望 | 实测 |
|---|---|---|
| `--headless --frames 900` | 退出码 0、场景就绪 | ✅ exit 0 |
| `--headless --frames 900 --stg` | 决策槽暂停链路正常 | ✅ exit 0 |
| `--headless --frames 900 --map island_shallow` | 岛图加载 | ✅ exit 0 |
| `--headless --frames 900 --map gen:1` | 程序化地图 | ✅ exit 0 |
| `--headless --frames 900 --hard` | Hard 难度生效 | ✅ exit 0 |
| `--headless --frames 900 --challenge glass_cannon,swarm` | 词条加载生效 | ✅ exit 0 |
| `--headless --frames 600 --endless` | 无尽模式启动 | ✅ exit 0 |
| `--headless --stress 60 --frames 600` | 60 敌人压测报告 | ✅ exit 0（avg 0.45ms / p95 0.66ms） |
| `--headless --acceptance` | 9 条端到端链路全 PASS | ✅ exit 0（9/9 checks passed） |
| `--headless --balance --frames 1200` | 9 行平衡取样表 | ✅（基线 v3 见平衡曲线第 0 节） |
| `--screenshot target/shots/x.png --demo combat` | 自动截屏 | ✅ `Screenshot saved` |
| `fmt --check` / `clippy -D warnings` / `test --workspace` | 全绿 | ✅ 534 passed |

## 6. 视觉基线（截图）

用 `--demo` 注入界面状态后自动截取，作为 UI 回归参照。**一键重拍/回归见
[`截图基线.md`](截图基线.md)（`pwsh tools/screenshots.ps1` / `-Check`）**；下面是等价的逐条命令：

```bash
cargo run -p app -- --screenshot target/shots/combat.png
cargo run -p app -- --screenshot target/shots/reward.png --demo reward
cargo run -p app -- --screenshot target/shots/trials.png --demo trials
cargo run -p app -- --screenshot target/shots/shield.png --demo shield
cargo run -p app -- --screenshot target/shots/event.png --demo event
cargo run -p app -- --screenshot target/shots/profile.png --demo profile
```

| 战斗 | 清波奖励 | 波间商店 | 职业分支（法师 / INFERNO） |
|---|---|---|---|
| ![combat](screenshots/combat.png) | ![reward](screenshots/reward.png) | ![shop](screenshots/shop.png) | ![branch](screenshots/branch.png) |

| 幕间 meta 商店 | 结算（通关） | 结算（阵亡，含死亡回顾） |
|---|---|---|
| ![meta shop](screenshots/meta-shop.png) | ![result](screenshots/result.png) | ![defeat](screenshots/defeat.png) |

| 守卫（`--class warden`） | 游侠（`--class ranger`） | 武僧（`--class monk`） |
|---|---|---|
| ![warden](screenshots/warden.png) | ![ranger](screenshots/ranger.png) | ![monk](screenshots/monk.png) |

| 祭司（`--class priest`） | 咒术师（`--class warlock`） | 影刃（`--class shade`） | 色盲配色（DEUTERANOPIA） |
|---|---|---|---|
| ![priest](screenshots/priest.png) | ![warlock](screenshots/warlock.png) | ![shade](screenshots/shade.png) | ![colorblind](screenshots/colorblind.png) |

| 挑战词条（`--demo trials`：TRIALS + 玻璃大炮/虫群） | 玩家盾牌（`--demo shield`：GEAR 四槽 + SHIELD 耐久） | 幕间事件（`--demo event`：血祭坛） |
|---|---|---|
| ![trials](screenshots/trials.png) | ![shield](screenshots/shield.png) | ![event](screenshots/event.png) |

| 画面压力（`--demo horde`：40 只狼同屏） | 火山主题（`--map gen:7 --act 2`） | 冰窟主题（`--map gen:7 --act 3`） | 废墟主题（`--map gen:7 --act 4`） |
| ![void](screenshots/theme-void.png) | — | — | — |
|---|---|---|---|
|---|---|---|
| ![horde](screenshots/horde.png) | ![ember](screenshots/theme-ember.png) | ![frost](screenshots/theme-frost.png) | ![ruin](screenshots/theme-ruin.png) |

| 档案/成就面板（`--demo profile` 或 `P` 键） |
|---|
| ![profile](screenshots/profile.png) |

## 6.4 性能基线

### 2026-12-15 当前基线（90×51 大地图，DESKTOP-3UKJUSB）

主机 `DESKTOP-3UKJUSB`（AMD Ryzen 5 7500F / 6 核 / 31.6 GiB，RTX 4070 Ti SUPER / Vulkan），
`--release`，commit `7c7af96`。`--headless --stress` 默认地图 `forest_clearing`（90×51），
每档连续 5 轮取中位数（括号内为轮次范围）：

| 场景 | avg | p95 | max | entities | surfaces | traps |
|---|---|---|---|---|---|---|
| `--stress 60 --frames 600` | 0.19ms（0.18–0.21） | 0.27ms（0.24–0.33） | 1.24–1.44ms | 59–61（spawned=60） | 0 | 0 |
| `--stress 200 --frames 600` | 0.19ms（0.19–0.37，含 1 次抖动） | 0.26ms（0.26–0.50） | 1.29–1.52ms | 200–202（spawned=200） | 0 | 0 |

程序化 `gen:1`（同 ≥90×51，单次对照）：`--stress 60` avg 0.18–0.20ms / p95 0.23–0.28ms
（entities 61 / surfaces 16）；`--stress 200` avg 0.19ms / p95 0.26ms（entities 201 / surfaces 16）。

> 旧基线 avg 0.45–0.50ms / p95 ≤0.80ms 及更早的 0.33/0.34ms 均作废：YT-41 已确认旧数字
> 受主机/轮次漂移影响（同机复测 BJ-DZ0106459 为 avg ~1.1–1.2ms / p95 ~1.6–1.9ms），
> 不是 90×51 地形/寻路回归；本机实测 0.19–0.21ms 远低于 60Hz 帧预算。后续逻辑帧对比以本表为准，
> 注意标注主机、日期与 commit。

**渲染 + 逻辑帧（`--perf`，`--release`，`forest_clearing` 90×51，AutoNoVsync；2026-12-15）**

地形日志：`4579 地面格 + 874 装饰格 + 90 立面墙 + 1 顶面块`（正交，scale 1.00）。

| 场景 | 分辨率 | 平均帧耗时 | p95 | 最坏帧 | FPS | 峰值工作集 |
|---|---|---|---:|---:|---:|---:|
| 正常画面（2 敌） | 1280×720 | 1.25ms | 1.53ms | 1.80ms | ~797 | ~517MB |
| +100 敌人（102 敌同屏） | 1280×720 | 1.19ms | 1.35ms | 1.50ms | ~842 | ~517MB |
| 正常画面（2 敌） | 1920×1080 | 1.16ms | 1.35ms | 1.51ms | ~861 | 未单测 |
| `gen:1` 正常画面（2 敌，4490 地面 + 186 立面 + 98 顶面） | 1280×720 | 1.16ms | 1.36ms | 1.58ms | ~865 | 未单测 |

> 峰值工作集由 PowerShell 每 20ms 轮询 `WorkingSet64`/`PeakWorkingSet64` 取得，未含 GPU 显存；
> `--perf` 需要图形环境，不进 CI。以下 2026-12-05/06 表为历史记录。

---

**以下为历史记录（2026-12-05/06，等距或 P6 切换前）；逻辑帧（`--headless --stress`，固定 60Hz，无渲染；2026-12-06 起用 `--release` 取值——dev profile 已改为不优化换编译速度）**

| 场景 | 平均帧耗时 | p95 | 最坏帧 | 实体数 |
|---|---|---|---|---|
| 普通战斗（1 波） | 0.33ms | 0.47ms | ~3ms | ~5 |
| +60 敌人 | 0.33ms | 0.47ms | 3.03ms | 61 |
| +200 敌人 | 0.34ms | 0.51ms | 2.58ms | 202 |

**渲染 + 逻辑帧（`--perf`，`--release`，窗口 1280×720，AutoNoVsync，AMD Radeon 840M / Vulkan；等距渲染，2026-12-06 取值）**

| 场景 | 平均帧耗时 | p95 | 最坏帧 | FPS |
|---|---|---|---|---|
| 正常画面（2 敌） | 4.30ms | 5.70ms | 8.07ms | ~232 |
| +150 敌人（152 敌同屏） | 4.82ms | 6.85ms | 9.62ms | ~208 |

**P6 投影切换前后（`--perf`，dev 无优化构建，1280×720，AutoNoVsync，同机同场次；两侧各自全量重编，避免共享 target 目录串产物）**

| 场景 | 投影 | 地形 sprite 数 | 平均帧耗时 | p95 | 最坏帧 | FPS |
|---|---|---|---|---|---|---|
| 森林空地（2 敌） | 等距（HEAD `0ad1d44`） | 463 地面 + 82 装饰 = 545 | 21.68ms | 23.02ms | 27.80ms | 46 |
| 森林空地（2 敌） | 正交（P6） | 463 地面 + 79 装饰 + 3 墙面 = 545 | 21.38ms | 22.56ms | 26.88ms | 47 |
| 森林空地（152 敌） | 等距 | 545 | 25.01ms | 26.58ms | 32.65ms | 40 |
| 森林空地（152 敌） | 正交 | 545 | 22.52ms | 24.19ms | 26.72ms | 44 |
| 程序化 `gen:7`（2 敌） | 等距 | 376 地面 + 92 装饰 = 468 | 21.69ms | 23.23ms | 29.04ms | 46 |
| 程序化 `gen:7`（2 敌） | 正交 | 468 地面 + 0 装饰 + 92 墙面 = 560 | 21.73ms | 22.94ms | 26.92ms | 46 |

> **方格墙没有显著增加开销**：手写图的岩石（3 格）从"一块贴图"变成"地面垫层 + 立面"，
> 但等距那 3 格本来也是独立 sprite，总数持平（545 ↔ 545）；程序化图里每个实心格的
> 立面要多一块 sprite，`gen:7` 从 468 增到 560（+19.7%），帧时间仍在 21.7ms 不变。
> draw call 未单列：地形（含墙）共用同一张正交图集，Bevy 2D 按纹理合批，sprite 数变化
> 不新增批次。dev 构建下 152 敌同屏正交反而更快，属同轮噪声（±2ms），不代表运行时；
> release 口径见上表（等距 4.30/4.82ms），正交未单独跑 release。
> 每条日志里的"地面格 + 装饰格 + 墙面"即本条地形的 sprite 数，可直接复核。

> 2026-12-06 复测：600 帧压测 60/200 敌人 avg 0.33/0.34ms、p95 0.47/0.51ms；
> 等距渲染后窗口版 152 敌仍 ~208 FPS（帧预算 4.82ms/16.6ms）；dev 无优化构建的 PERF 约 27ms，仅用于调试不代表运行时。`--stress`（release，60 敌/600 帧）**avg 0.42ms / p95 0.72ms / max 5.10ms**（新增圣堂武士与专属掉落后的回归）。
> 结论：窗口版在 152 个敌人同屏时仍 ~222 FPS（帧预算 4.5ms/16.6ms），
> 渲染层不是瓶颈；逻辑帧在 200 敌人时 <1ms。`--perf` 需要图形环境，不进 CI；
> CI 用 `--stress` 的逻辑帧阈值（27 敌人 avg<8ms / max<80ms）做回归。

## 6.5 交付状态（M1–M5）

| 阶段 | 内容 | 状态 |
|---|---|---|
| M1 | 可玩切片：场景 + 战斗管线 + HUD + 固定波次 | ✅ 完成 |
| M2 | action 实体化 + 半即时行动槽 + 反应窗口 + Effect/Process/Trigger | ✅ 完成 |
| M3 | 环境连锁（地表/元素反应/hazard）+ 程序化地图 + **部位护甲/方向打击** | ✅ 完成（21 条反应、护甲板、背刺/侧击） |
| M4 | 5 幕 × 6 波 + 商店/事件/meta 商店 + **5 幕各异 Boss 阵容** + 存档（原子写）+ 跨局 meta + 死亡回顾 + 挑战词条 + 无尽模式 | ✅ 玩法闭环完成；首通率 20-30% 需真人试玩校准 |
| M5 | 7 职业 × 3 分支、色盲模式、英文界面 + 术语对照、成就系统（M5 时 12 条，现 302 条）、主动道具、音效；正式美术/音频 | ✅ 玩法与无障碍完成；⛔ 正式美术/音频素材未做 |

**M4 验收对照**

| 验收 | 结果 |
|---|---|
| ① 死一次后 30 秒内可开新局 | ✅ `R` 立即重开（整局状态归零 + 玩家重建），有集成测试 |
| ② 首通率 20-30%（内部试玩） | ⚠️ 需真人试玩，本机无法测量 |
| ③ 存档断电不丢（原子写测试） | ✅ 临时文件 + `rename`，覆盖写与无残留均有测试 |
| ④ 5 幕各有独特 Boss 与阶段技 | ✅ 6 个 Boss、按幕选择、阶段 2/3 解锁专属技能（数据 + 内容测试） |
| ⑤ 无尽深度有递增奖励 | ✅ 金币/余烬 ×(1+0.12×深度)、掉落掷点 +3/幕（有纯函数与分布测试） |
| ⑥ 挑战词条可叠加且影响对局 | ✅ 5 条词条、`--challenge` 启动、HUD `TRIALS`、集成测试 |
| ⑦ 无头性能可回归 | ✅ `--stress` + CI 阈值测试（27 敌人 avg<8ms / max<80ms） |

**本机无法完成的剩余项**（需要外部条件，不属于本会话范围）：
正式美术/音频素材包、真人试玩调平衡（工作量按"月"计）。

## 7. 已知限制

| 限制 | 说明 |
|---|---|
| 音效 | **已实现程序化音效**（窗口版 rodio 直接合成正弦音，无素材/解码依赖；命中/暴击/受击/施法/COUNTER/九命/完美/地表反应各一档）。无音频设备时静默降级；CI 无法试听，音量/音色需人工验收 |
| 窗口视觉/听觉未在 CI 验证 | 无头环境只能验证系统不 panic / 资源加载 / 逻辑链路；画面构图与音色依赖窗口版人工验收 |
| 正式美术/音频 | 当前为程序化/占位素材（像素立绘由代码生成、音效为正弦音）；正式素材包需外部提供 |
| 平衡 | 数值已数据化并被回归测试锁定（见平衡曲线 v1），但缺少真人试玩调校；平衡脚本为简化 AI，取样结论只做横向对比 |
| 渲染性能 | `--stress` 只覆盖逻辑帧；窗口模式 200 敌人下的渲染帧率未测 |
| 首通率 | 需真人试玩测量（脚本机器人不能代表玩家操作） |

## 8. 代码地图（22 crates）

| 层 | crates |
|---|---|
| 机制层 | `value` / `adjust` / `recompute` / `resource` / `rng` / `spatial` |
| 领域层 | `combat` / `combat-rules` / `talent` / `content-data` / `content-asset` / `voxel` / `crafting` |
| 表现层 | `app-core` / `app-visuals` / `app-sim` / `app-render` / `app-hud` |
| 组合根 | `content-bootstrap`（loader 注册 + 领域插件装配）、`app`（装配 + main + headless） |
| 验证性 | `test_config`（`test_tiled` 已删除，等距渲染并入 `app-render`） |
| 工具 | `xtask`（仓库策略检查：`cargo xtask layering`） |

架构约束见 [`design/工程约束-v1.md`](design/工程约束-v1.md)，
分层由 `crates/xtask/tests/layering.rs` 强制。