# A. 环境交互系统拆解与 2D 像素落地方案

> 调研员：env-systems｜2026-10-30｜证据标注：〔源〕=本地源码（文件:行号），〔二手〕=网络资料（链接见文末）
> 面向读者：设计文档 Lead。本文只解决一件事：**在一个像素风、2.5D 俯视、非 3D、回合制/可暂停的类 ToME4 roguelike 里，如何用可实现的代码做出「水汽变动、火球后地面持续燃烧、元素连锁」这种交互体验，同时让玩家看得懂。**

---

## TL;DR（5 条）

1. **不要做 3D 流体/温度场，做「每格 3 槽位」**：`Surface`（地面材质＋湿度＋油污＋燃料）／`Medium`（液体或气体二选一，带强度＋剩余时间）／`Overlay`（火/电/冰/网/烟，带强度＋剩余时间）。CDDA 每格用 `map<field_type, field_entry>` 允许任意多 field 并存〔源：cdda/src/field.h:199-204〕，代价是"一格里烟、火、毒气同时存在"根本读不出来；Caves of Qud 官方 wiki 直接承认**多气体同格无法同时渲染**，只能按 Ctrl+Space 检查〔二手：Qud Gas〕。我们要从数据结构上避免这个坑。
2. **环境状态只需要 3 个数字：类型、强度（1-3）、剩余时间（TTL 回合）**。DCSS 的 `cloud_struct{type, decay, spread_rate}`〔源：dcss/crawl-ref/source/cloud.h:10-43〕用两个整数撑起火云/冷云/蒸汽/毒气全部玩法，是性价比最高的抽象；CDDA 的 `field_entry{type, intensity, age}`〔源：cdda/src/field.h:97-110〕是同一思路的另一个实现。
3. **"火球术之后地面继续燃烧"的本质不是火焰 DoT，而是「地面燃料时间」**。CDDA 把可燃物折算成"火还能活多少回合"（`time_added` 扣 `age`，1 turn/单位燃料）〔源：cdda/src/map_field.cpp:1050-1052,1143-1150〕，且新火种故意做弱（intensity 1、age 2min）〔源：map_field.cpp:1348〕，于是火焰自己形成"蔓延—壮大—熄灭"的生态，而不是一刀切的燃烧 buff。
4. **决定论和可读性靠三条硬规则兜底**：①每格每环境 tick 最多触发 1 次反应；②反应链深度 ≤3、同环（同 BFS 距离）同步结算；③任何会造成伤害的环境变化，必须比玩家行动提前 ≥1 个 tick 可见地预警。Brogue 的 `exposedToFire<=12` 上限与 `CAUGHT_FIRE_THIS_TURN` 标记〔源：brogue/src/brogue/Time.c:1188,1528-1537〕、CDDA 把同强度气体前沿成批处理〔源：cdda/src/map_field.cpp:2197-2243〕都是同一类解法。
5. **2.5D 俯视"看得懂"的解法是分层＋冗余编码＋可预测**：地面层/液体层/覆盖层/粒子层/光照层分开画；每种危险至少用"颜色＋形状＋动画＋状态图标＋tooltip"中的 3 个通道冗余；按住预览键时用**同一套规则 dry-run** 画出下一 tick 的蔓延范围。Noita 开发者的原话值得抄进设计原则："玩家因为看不懂而死，会怪游戏；能看懂因果，就会怪自己"〔二手：GDC Noita 记录 / RPS 访谈〕。

---

## 1. 本地源码拆解（真实证据）

### 1.1 Cataclysm: DDA —— field 系统、火、温度、雨、爆炸、材质

**数据结构**〔源：cdda/src/field.h:23-110，field_type.h:103-129,188-277〕

- 每格 `field` 内含 `lazy<std::map<field_type_id, field_entry>>`：**同一类型最多一个 entry，但类型数量无上限**。
- `field_entry`：`type + intensity(int，1..max) + age(time_duration) + causer(效果来源) + decay_time + is_alive`。
- `field_type`（JSON 定义）：`intensity_levels[]`（每级各自 name/symbol/color/move_cost/light_emitted/translucency/concentration/convection_temperature_mod/effects）、`half_life`、`decay_amount_factor`、`percent_spread`、`outdoor_age_speedup`、`underwater_age_speedup`、`gas_absorption_factor`、`priority`（决定同格显示哪一个）、`phase`（solid/liquid/gas/plasma）、`linear_half_life`。
- 每级的 `translucency` 与 `light_emitted` 直接喂给渲染/光照：火 3 级分别是 20/60/160 光强、透明度 0.7/0.4/0.1〔源：cdda/data/json/field_type.json:361-385〕——**"强度分级"同时是玩法参数和视觉参数**，这是很值得抄的设计。

**更新频率**〔源：map_field.cpp:164-184,440-519〕

- 每游戏回合 `map::process_fields()` 遍历所有有 field 的 submap（12×12），只处理非空 submap。
- 内层逐格逐 entry 调 `type.processors`（按字段类型组装的处理函数链），然后 `do_decay()`。
- **新生成的 field 当回合不处理**：`if( cur.get_field_age() == 0_turns ) { do_decay(); continue; }`〔map_field.cpp:496-504〕——给玩家一回合反应时间，这是"预警"最廉价的原生实现。

**衰减参数**〔源：field.cpp:100-132；field_type.json〕

| field | 强度级 | half_life | decay_amount_factor | percent_spread | 备注 |
|---|---|---|---|---|---|
| fd_fire | 3 | 30 min | 3 | — | phase=plasma；伤害/光/透明度按级；火焰用特例衰减 `dice(2, age) > half_life` 时降级 |
| fd_smoke | 3 | 2 min | 5 | 10 | 室外额外老化 0；`gas_absorption_factor 100m` |
| fd_toxic_gas | 3 | 10 min | 5 | 30 | 室外老化 3 min；吸收 80m |
| fd_acid | 3 | 2 min | — | — | 水下老化加速 2 min；会向下层"掉落" |
| fd_sludge | 3 | 30 min | — | — | 粘稠：移动力 −intensity×300 |
| fd_electricity | 10 | 4 turns | — | — | phase=plasma；在不可见格子改用 `fd_electricity_unlit` 变体〔源：map_field.cpp:2343-2346〕——按可见性换渲染变体，可读性细节 |
| fd_hot_air1..4 | 3 | 50 min | 5 | 10 | 对流温度 +2..+160（华氏增量） |
| fd_cold_air2..4 | 3 | 50 min | 5 | 10 | 对流温度 −6..−160 |

**气体蔓延**〔源：map_field.cpp:237-369〕

- 条件：`intensity>1` 且 `rng(1,100-windpower) <= percent_spread`（风越大越容易顺风扩散，逆风被 `get_wind_blockers` 去掉 3 个迎风格〔map_field.cpp:2132-2165〕）。
- 顺序：**先向下（可穿过可通行格）→ 再 8 邻格随机 → 都不行才向上**；`gas_spread_to` 把强度 −1、年龄按强度比例分摊给目标格〔map_field.cpp:250-274〕。
- 室外每回合额外老化 `outdoor_age_speedup`；`scent_neutralization` 顺带清理气味。
- 性能量级：只遍历"有 field 的 submap"＋每格 entry 少，实际是稀疏更新；代价主要在火（会碰 8 邻＋物品）。

**火的处理（最值得抄的一段）**〔源：map_field.cpp:963-1445〕

- 燃料经济：物品 `simulate_burn` 累计 `fuel_produced / smoke_produced`，火每回合 `age -= time_added`（age 越小火越久）〔map_field.cpp:1143-1150；item_degrade.cpp:1118-1170〕。material JSON 里 `fuel` 就是"能续多少回合"：油 300/600/900、纸 1.1/2.2/3.3、水 **−100/−50/−10**（负燃料＝灭火剂）〔源：materials.json:1601-1605,1667-1670,2762-2766〕。
- 地面燃料：`TFLAG_FLAMMABLE` 每回合 `time_added += (5 - intensity)` turns，`FLAMMABLE_HARD` 只有 1/3 概率 `(4 - intensity)`；同时 smoke += 2 + windpower/5〔map_field.cpp:1069-1099〕。
- 洪水/水：站在 `TFLAG_SWIMMABLE` 上 `age += 4_minutes`（"Flames die quickly on water"）〔map_field.cpp:1063-1066〕。
- 蔓延：`spread_chance = 25 * (intensity-1)`，目标有蛛网则 `50 + spread_chance/2`；`power = intensity + one_in(5)`；目标 `FLAMMABLE` 需 power≥2 且 1/2 判定〔map_field.cpp:1324-1355〕。
- **新火种：`add_field(dst, fd_fire, 1, 2_minutes)`**——强度 1、已老化 2 分钟，注释写明"Make the new fire quite weak, so that it doesn't start jumping around instantly"〔map_field.cpp:1348〕。
- 邻火互相喂养：强度 >1 且 1/3 概率时，把 `-5_minutes` 转给邻火、自己 `+5_minutes`〔map_field.cpp:1183-1208〕；相邻火数 ≥3 → 上限 2 级，≥7 → 3 级；燃料超过 −500min 直接 3 级〔map_field.cpp:1240-1274〕。
- 烟：`rng(0,100-windpower) <= smoke && rng(3,35) < intensity*10`，优先在头顶格生成，否则原地〔map_field.cpp:1419-1436〕；热空气 5 格随机泼洒，但邻火 ≥5 时关闭以省 CPU〔map_field.cpp:1442-1444〕。
- **热辐射（温度）**：半径 6 内每格 `temp += 6 * intensity² / dist`（华氏增量），要求视线可见〔源：cdda/src/game.cpp:1654-1687〕；对流温度按 intensity level 直接加〔game.cpp:1727-1746〕。人体温度阈值 28/31/34/37/40/43/46 °C〔源：weather.h:32-44〕。
- 玩家反馈：火强度 1 不伤人；强度 2 只有 10% 概率才伤人；分开的"站在火里"警示语与"你着火了"燃烧语〔源：map_field.cpp:1563-1591〕——**分级阈值本身就是可读性设计**。

**雨**〔源：weather.cpp:455-480〕：降水每 6 秒对玩家施加 wetness 5/30/60，并调用 `decay_fields_and_scent(decay_time)`，`decay_time = 5/15/45 turns`，再 ÷ `decay_amount_factor`（火 3、烟 5）加老化〔源：map.cpp:4005-4013〕。即"下雨时火/烟按倍率加速消亡"，不需要单独写一套灭火逻辑。

**爆炸**〔源：explosion.cpp:195-361〕：`force = power * distance_factor^distance`（每格衰减），`power/15` 后：火强度 = `(force>50)+(force>100)`，且 `force>10` 或 `x_in_y(force,10)` 再 +1〔explosion.cpp:349-354〕；冲击波有"定向爆破"加成（最多 200%），但火焰爆炸只给一半且无加成〔explosion.cpp:260-272〕。**这是"爆炸边缘留下低强度火"的定量来源。**

### 1.2 Brogue —— 环境 tick、体积气体、地形火焰

**数据结构**〔源：brogue/src/brogue/Rogue.h:1307-1322〕

```c
typedef struct pcell {
    enum tileType layers[NUMBER_TERRAIN_LAYERS]; // DUNGEON/SURFACE/LIQUID/GAS... 每层一个地形
    unsigned long flags;          // HAS_MONSTER / CAUGHT_FIRE_THIS_TURN ...
    unsigned short volume;        // 仅 GAS 层有体积
    short exposedToFire;          // 本环境 tick 内被火"烤"了几次
    ...
} pcell;
```

- 地形表 `floorTileType` 里直接带 `chanceToIgnite`（草地 15%、枯草 40%、蛛网 100%、木门 50%、木栅栏 100%）、`fireType`、`promoteChance`（自然蔓延/演替）〔源：Globals.c:442-447,465；Rogue.h:1885-1901〕。
- 水/深水：`TM_EXTINGUISHES_FIRE + TM_ALLOWS_SUBMERGING + DF_STEAM_ACCUMULATION`，即"水灭火并产生蒸汽"是**地形属性**，不是特判代码〔源：Globals.c:413-414,432-433〕。

**更新频率**〔源：Time.c:2240-2242,2424-2425〕：**每 100 ticks 一次 `updateEnvironment()`**（一个普通速度生物一回合＝100 ticks），与生物行动节奏解耦。这是"环境时间轴"最干净的实现。

**更新顺序**〔源：Time.c:1435-1543〕：
1. 怪物坠落结算；2. 清空 `exposedToFire`；3. 气体扩散 **跑两遍**（体积法）；4. 地形 promotion 两遍（先全图记录、再统一执行，保证顺序无关）；5. 火：对每格火，`exposeTileToFire` 自己＋4 邻格；6. 地面物品更新。

**气体**〔源：Time.c:1246-1345〕：GAS 层是唯一"体积"层；每格把自身与 8 邻格体积求和后取平均（带随机取整），跑两遍；`TM_GAS_DISSIPATES_QUICKLY` 50% 概率 −1 体积/步，`TM_GAS_DISSIPATES` 20%；不同气体相遇时新体积钳到 3（"otherwise interactions between gases are crazy"）；深渊格让气体逃逸出关卡。

**火**〔源：Time.c:1181-1244〕：`exposedToFire >= 12` 直接 return（**单 tick 内同格最多被点 12 次**）；取最易燃层与最高优先级灭火层比较，`rand_percent(ignitionChance)` 点燃；燃烧层被消耗/替换（`promoteTile`）；`CAUGHT_FIRE_THIS_TURN` 防止同一环境 tick 内火焰"左右互点"造成不对称蔓延〔Time.c:1477,1528-1537〕。

**性能**：全图 DCOLS×DROWS（约 79×29）逐格，每 100 ticks 一次，天然廉价；两遍扩散只是常数×2。**反馈**：地形贴图动画＋flavor text＋侧栏；气体只占 GAS 层一个符号，靠颜色与体积变化区分（色板极简但语义稳定）。

### 1.3 DCSS —— cloud 系统

**数据结构**〔源：dcss/crawl-ref/source/cloud.h:10-43〕：`cloud_struct{pos, cloud_type type, int decay, uint8_t spread_rate, whose, killer, source, excl_rad}`；`env.cloud` 是 `map<coord_def, cloud_struct>`——**一格最多一朵云**，多类型靠 `cloud_is_stronger` 覆盖。

**生成/寿命**〔源：cloud.cc:883-884〕：`decay = cl_range * 10`，每回合按玩家 `time_taken`（通常 10）递减 → 射程 4 的云约 4 回合。伤害 `NORMAL_CLOUD_DAM = {6, 16, true}`（6 + random2avg(16,2)，对玩家额外加）〔cloud.cc:56-67〕。

**扩散/衰减**〔源：cloud.cc:460-495,570-623〕：
- 每回合若 `decay>30` → 80% 概率扩散，`>20` → 50%，否则 30%；对每个 8 邻空格独立判定。
- 新云 `decay = parent.decay/2 + 1`，父云额外 `decay -= 8`（**扩散是衰减式的，不会无限膨胀**）。
- 蒸汽/烟/墨的 `spread_rate` 默认 22（雨/墨 11）；每次扩散后 `spread_rate -= spread_rate/10` → 云越老越难扩散。
- 火/冷云相遇互相删除并消耗 5 格射程〔beam.cc:3003-3011〕；火云邻水 1/14 概率生成蒸汽 `decay=2+random2(5), spread=11`〔cloud.cc:540-561；beam.cc:3033-3037〕。
- 玩家生成的非不透明云在失去视野时立即消失〔cloud.cc:574-581〕——雾战内存/信息双赢。

**可见性/反馈**：云可挡视线（`is_opaque_cloud`），变化会触发 LOS 重算〔cloud.cc:436-446〕；每种云有 `cloud_tile_info{variation}`，**贴图随剩余 `decay` 变化**（CTVARY_DUR）〔cloud.cc:45-58,96〕——"云越淡越薄"是纯数据驱动的可读性。

**性能量级**：`env.cloud` 是稀疏 map，每回合只遍历有云的格（典型几十朵），O(云数×8 邻)；真正成本是 LOS 重算，故只在云类型变化/不透明云增删时触发。

### 1.4 四款游戏横向对比

| 维度 | CDDA | Brogue | DCSS | Caves of Qud〔二手〕 |
|---|---|---|---|---|
| 单格表示 | 任意多 field 叠加（同类型唯一） | 4 层地形＋GAS 体积＋fire 计数 | 单云（强覆盖弱） | 单气体对象带 density，可多类型并存 |
| 时间模型 | 每回合全量 | 每 100 ticks | 每回合 | 每回合 |
| 蔓延模型 | 概率＋风向＋Dijkstra | 体积平均扩散（8 邻） | decay/spread_rate 概率扩散 | density>10 时 25%/回合，喷 1-30 density 到 1-4 格 |
| 可读性机制 | intensity 分级命名＋warning 文案＋显示优先级 | 地形贴图/动画＋气体体积贴图 | 贴图随 decay 变、不透明挡视线 | Ctrl+Space 检查（承认多气同格渲染缺陷） |
| 最大教训 | 表达力强但同格状态爆炸 | 极简、决定论好 | 极省参数、扩散手感好 | 温度/液体最完整，但 UI 欠账 |

---

## 2. 联网补充（二手资料，均可点击）

- **Caves of Qud（温度/液体/气体）**：默认环境温度 25；每回合向环境温度回归 `max(5, diff/50)`；水的冻结 0／沸腾 100；物体默认阈值 脆化 −100、点燃 350、汽化 10000〔Qud Temperature〕。液体以 dram 计量，<200 为 puddle、200-1999 pool、>2000 deep pool；蒸发按 evaporativity 逐 dram 判定；液体会 coating/染色/滑倒；液体可混合且前缀叠加〔Qud Liquid〕。气体：density>10 时每回合 25% 概率扩散到 1-4 格、每格搬运 1-30 density；density≤10 时每回合 50% 整体消散；同格多气体并存但**官方承认无法同时渲染**〔Qud Gas〕。→ 对我们的直接启示：**温度用"回归环境值"就够用；气体/液体要控制单格状态数**。
- **Noita（像素模拟）**：引擎 Falling Everything，90% 规则是"像素看邻近格决定去哪"；世界切成 64×64 chunk、每 chunk 维护 dirty rect；四轮棋盘式分批更新以支持多线程；512×512 世界块流式加载、常驻约 12 块〔GDC 记录〕。设计上"涌现有两个颜色：好玩的，和把游戏搞坏的"；最终靠 roguelite 结构＋**UI 沟通**（湿身/油污图标）让玩家理解并原谅模拟〔GDC 记录；RPS 访谈〕。→ 启示：**性能靠 chunk+dirty，可读性靠图标层，超模靠随机世界兜底**。
- **Dwarf Fortress（流体）**：深度 1-7；先下落再侧向；加压时"传送"到远端空格（不模拟真实流动）；深度 1/7 会蒸发；`SHOW_FLOW_AMOUNTS` 关闭时靠 ≈/~ 闪烁表示"正在流动"〔DF wiki: Flow〕。→ 启示：**用"格子深度＋状态闪烁"表达流体，比真流体便宜且可读**。
- **SS13 /tg/（atmos）**：LINDA 系统：只有"活跃 turf"参与计算，活跃格组成 excited group 周期性均衡；管道按体积瞬时均分；高温"超导"让地板/墙参与换热；>`1000 kPa` 会窒息伤害〔tg wiki〕。→ 启示：**只更新活跃格（active set）是 2D 游戏性能的正解**；压力/摩尔这套不要抄。
- **Divinity: OS2（地表）**：官方脚本文档把地表拆成 **基础表面（Fire/Water/Blood/Poison/Oil/Lava/Web/Deepwater/各 Cloud）× 状态修饰（Electrified/Frozen/Blessed/Cursed/Purified）**〔Larian docs〕。→ 这是我们"Surface 材质 × State 修饰"槽位模型最好的商业验证：**状态是正交修饰，不是新元素**。
- **可读性理论**：〔二手/综述〕系统互锁产生涌现，但"系统过多会变成混乱，玩家必须保有控制感"（GDC 2009 相关总结）；降低"感知复杂度"能在保持系统深度的同时扩大受众（GDC Vault 议题摘要）。CDDA 官方文档也写了反面案例：DF"在世界构建上过度投资，而 UI 重视不足，UI 才是比深度更大的门槛"〔源：cdda/doc/design-balance-lore/design-user-experience.md:104〕；同时 CDDA 的核心信条是"现实中成立的就应在游戏中成立"〔源：design-doc.md:31〕。**我们的取舍：规则层面忠于直觉物理，表现层面极度简化。**

> 未核实声明：Noita 英文 wiki（noita.wiki.gg/wiki/Reactions、/wiki/Materials、/wiki/Alchemy）与 DF 新版 wiki 直链返回 404，RimWorld wiki 抓取超时；因此这两块只用官方/媒体二手资料，未引用其 wiki 原文。

---

## 3. B 节：面向「像素风 2.5D 俯视、回合制」的落地方案

### 3.1 目标与非目标（先划边界）

**目标（可验收）**：① 水+火→蒸汽、油+火→火墙、电+水→导电、草+火→蔓延、火球→地面续燃，全部 1 个 tick 内可被玩家观察到；② 任意连锁在 ≤3 tick 内收敛（不会越烧越多）；③ 同 seed/同输入重放逐格一致；④ 128×128 地图满火场景环境 tick <2ms。

**非目标**：不模拟压力/摩尔/密度分层；不做 z 轴流体；不做连续温度场（只做稀疏温度）；不做 Noita 级像素粒子物理（那是另一个引擎）。

### 3.2 数据结构（建议 Rust 形态，可直接抄）

```rust
// 每格环境 = 一个 Surface（地面） + 至多一个 Medium（液/气） + 至多一个 Overlay（覆盖）
#[derive(Clone, Copy)]
struct Surface {
    material: SurfaceMat,   // Dirt/Grass/DryGrass/Wood/Stone/Metal/Ice/Water/Swamp...
    wetness: u8,            // 0..=3，水汽系统的载体
    oil: u8,                // 0..=3，油污层
    fuel: u8,               // 0..=10，可燃地面剩余燃料
    scorched: bool,         // 烧焦（视觉+不可再燃一段时间）
    ice: bool,              // 结冰修饰
}

#[derive(Clone, Copy)]
struct Medium {             // 液体或气体，二选一
    kind: MedKind,          // Water/Steam/Smoke/ToxicGas/AcidPool...
    intensity: u8,          // 1..=3
    ttl: u16,               // 剩余回合；0 表示该消失
    spread_rate: u8,        // 0..=100，每次扩散后递减（DCSS 手法）
}

#[derive(Clone, Copy)]
struct Overlay {            // 火/电/冰/网——"正在发生的事"
    kind: OvKind,           // Fire/Shock/Web/Frost
    intensity: u8,          // 1..=3
    ttl: u16,
    source: EntityId,
    phase_tick: u32,        // 用于渲染帧偏移，不影响逻辑
}

struct TileEnv {
    surface: Surface,
    medium: Option<Medium>,   // 单槽位：新介质覆盖旧介质（按优先级/强度）
    overlay: Option<Overlay>, // 单槽位：同上
    temperature: i16,         // 0.1°C；只有 != ambient 时才在稀疏表里存在
}
```

**不变量（务必写进代码注释/测试）**：
1. 每格至多 1 个 `medium`、1 个 `overlay`——这是"能读懂"的物理保证（对比 CDDA 的无限叠加）。
2. `medium/overlay` 替换时保留总"能量"（新 ttl = max(旧.ttl/2, 新.ttl)），避免玩家感觉"火被新火吞了"。
3. 任何逻辑读 `TileEnv` 都走快照；写走 `delta` 缓冲，阶段末统一 apply（见 3.4）。
4. 状态种类全局 ≤ 12（Surface 材质 ≤8、Medium ≤4、Overlay ≤4），**不确定的东西不要新增槽位，优先做修饰位（wetness/oil/fuel/ice）**。

### 3.3 元素反应表（草案，可直接抄进 Excel）

优先级：数字小先结算。`P` = 触发概率/回合；`T` = 结果持续回合。

| # | 输入 A | 输入 B | 条件 | 结果 | 参数 | 玩家可读提示 |
|---|---|---|---|---|---|---|
| 1 | Fire | Water(medium) | 同格 | 水消失；蒸汽 `intensity 2, T=3+rand(3)`；火 ttl −2 | 100% | "水被烧开，腾起蒸汽" |
| 2 | Fire | Surface(wetness≥1) | 同格 | wetness −1；火强度 −1（50%） | 每 tick | 地面滴水/嘶声 |
| 3 | Fire | Surface(oil) | 同格 | oil −1；火 intensity=3；fuel +8 | 100% | "油渍轰然爆燃" |
| 4 | Fire | Surface(Grass/DryGrass) | 同格且 fuel>0 | 火 ttl += fuel；fuel −1；干草 P=60%，鲜草 25% | 每 tick | 草由黄转黑 |
| 5 | Fire | Overlay(Frost)/Surface(ice) | 同格 | 冰→水(wetness=3)；蒸汽 T=2；火 intensity −1 | 100% | 白雾升腾 |
| 6 | Fire | Overlay(Web) | 同格 | 火 ttl+2；网消失；P 扩散 +50% | 100% | 蛛网爆燃 |
| 7 | Shock | Medium(Water) / wetness≥1 | 同格或相邻 | 电沿所有水/湿润格跳跃 `3+intensity` 格；伤害 ×1.5 | 每 tick | 水面电弧、蓝色链 |
| 8 | Shock | Surface(Metal) | 同格 | 跳跃距离 +2；可点燃 oil（P=30%） | 每 tick | 金属火花 |
| 9 | Shock | Surface(oil) | 同格 | oil −1 → 火 intensity=1, T=3 | P=30% | 油面电弧→起火 |
| 10 | Steam | 冷源（冰/低温格/寒系法术） | 同格 | 蒸汽消失；wetness=2；10% 生成水洼 | 50% | 凝结成水珠 |
| 11 | Steam | Fire | 相邻 | 蒸汽被推向远离火的方向 1 格 | 100% | 蒸汽上冲 |
| 12 | Acid | Surface(Metal/Corpse) | 同格 | 腐蚀 surface（金属→锈蚀视觉）；产毒气 P=20% | 每 tick | 冒泡、绿色 |
| 13 | ToxicGas | Fire | 相邻/同格 | 爆燃：火 ttl+3、范围内 P=50% 点燃、伤害 3 | 100% | 轰的一声、火球 |
| 14 | Fire | Surface(Wood/易燃家具) | 相邻（BFS） | 目标地面获得燃烧（`intensity=1, ttl=2, fuel+=8`） | P = 15% + 5%×I | 木纹由内向外焦黑 |
| 15 | Wind | Medium/Overlay | 每 tick 全局 | 扩散方向按风向量偏置；迎风格扩散概率 ×0.3；顺风 ×1.5 | 常驻 | 烟/火苗倾斜 |
| 16 | Rain | Fire / Medium | 室外 | 火每 tick intensity −1（P=50%）；烟 ttl −2；gaseous 扩散率减半 | 天气 | 雨幕、蒸汽遍地 |
| 17 | Fire | Explosion（一次性） | 半径内 | `intensity = (force>50)+(force>100)+(force>10)`；`intensity 1, ttl=2` | 事件 | 爆炸边缘留残火 |
| 18 | Ice | Fire | 同格 | 见 #5；冰面→水，水再过 2 tick 蒸发 | 100% | 融化水痕 |

**规则约束**：① 每格每 tick 只结算优先级最高的一条；② 反应不直接改邻格状态，只"申请"邻格 Delta（由相位 C 统一执行）；③ 同一反应每 tick 最多触发一次（用 `last_reaction_tick` 位图）；④ 反应链深度 ≤3，超出进入 `pending_chain` 下 tick 处理。

### 3.4 每环境 tick 的更新顺序（决定论核心）

```
env_tick():                       # 每 100 ticks 一次（见 3.5 时间轴）
  # A. 收集意图：玩家/怪物/法术/地形发射器写入 pending[]
  intents = drain(pending)

  # B. 反应结算（只读快照，写 delta）
  for tile in active_tiles_sorted_by_id():      # 固定顺序，保证可重放
      for rule in REACTIONS_BY_PRIORITY:
          if match(tile.snapshot, rule) and not fired_this_tick(tile):
              apply_rule(tile, rule)            # 只写 delta，不写 state
              break

  # C. 蔓延（环同步 BFS：同距离同批，互不可见）
  spread_fire()      # 由强到弱，rings = 1..3
  spread_medium()    # 蒸汽/烟/毒气，按 spread_rate
  spread_shock()     # 电：沿线/水跳跃，visited 集合去重
  apply(delta)       # 所有 delta 一次性落盘 —— 至此本 tick 状态定稿

  # D. 衰减
  for tile in active_tiles:
      ttl -= 1; if fuel>0 { ttl += 1; fuel -= 1 }     # 燃料拖住寿命
      wetness = wetness.saturating_sub(1)
      temperature += clamp(ambient - temperature, -5, 5) # Qud 式回归
  remove_dead(); recompute_active_set()

  # E. 结算到生物（必须在状态定稿后，避免"半格伤害"）
  for actor in actors_on_active_tiles: apply_env_damage(actor)

  # F. 事件/日志/脏标记：只在"状态跃迁"时发事件（点燃/熄灭/结冰/蒸发）
  emit_transition_events(); mark_dirty_chunks()

  # G. 供 UI/AI 读取；预览模式另走 dry_run()
```

**决定性四件套**：
1. **双缓冲**：`state` 只读、`delta` 只写、阶段末 `apply`。杜绝"先改的格子影响后改的格子"。
2. **固定遍历顺序**：按 `tile_id` 升序（或 chunk 内 Morton 序），不用 HashMap 迭代顺序。
3. **同环同步**：BFS 按距离分层，同一层的格子互相不可见；这同时保证"火不会一 tick 内跨 10 格"。
4. **RNG 可复现**：`rng = hash(world_seed, tick, tile_id, phase_id)`，每个格子每个相位独立，不受调用顺序影响。溢出/上限：每 tick `delta ≤ 512`、新增火 ≤ 64、粒子 ≤ 512；超出的按 `(距离, 类型 id, tile_id)` 稳定排序进 `pending_next_tick`。

**Dry-run 预测（只读）**：`forecast(state) -> Vec<Highlight>` 复制 `active_tiles` 的快照，跑一遍 B/C/D 但不 apply、不扣 RNG。因为逻辑纯函数化，预测与真实结算**零偏差**，玩家按 Alt 看到的就是下一 tick 会发生的事。

### 3.5 衰减参数表与"环境时间轴"

**时间轴设计**：`env_clock` 累计行动 tick（玩家/怪物动作耗 ticks），满 100 → 一次 `env_tick`。展示：HUD 显示"环境时钟 60/100"。效果：
- 加速/减速角色不改变环境绝对节奏（火不会因玩家加速而变慢），只改变"玩家能做几个动作"；这比"每玩家回合一次"更符合 ToME4 式能量制，也更容易做平衡。
- 延迟反应：每个状态可带 `delay`（火球落地 1 tick 后点燃、蒸汽 2 tick 后凝结）；**延迟期间强制显示预警**。
- 休息/等待照样推进环境时钟；在火里休息=找死，这是玩家能学会的规则。

| 状态 | 强度/层数 | 基础 TTL | 每 tick 蔓延 | 伤害/回合 | 视觉标记 |
|---|---|---|---|---|---|
| Fire（overlay） | 1..3 | 4 / 8 / 16 | I≥2 时 P=40%，I=1 时 P=15%；每 tick 最多 1 次 | 2 / 5 / 9（先扣护甲） | 3 帧循环 6fps；光半径 = I 格 |
| Smoke（medium） | 1..2 | 5 / 10 | P=25% | 0；视野 −2/−4 | 4×4 Bayer 抖动半透明 |
| Steam（medium） | 1..2 | 3 / 6 | P=30% | 0；遮挡 1 格视野 | 白色上飘＋加色混合 |
| ToxicGas（medium） | 1..2 | 8 / 16 | P=20% | 1 / 3 毒伤 | 绿紫、冒泡 |
| Acid（medium） | 1..2 | 6 / 12 | 不主动蔓延 | 2（腐蚀装备） | 亮绿、滴落 |
| Shock（overlay） | 1..2 | 2 / 4 | 跳跃 `3+I` 格（水/金属加成） | 4 / 8 | 2 帧闪、随机偏移 |
| 燃烧地面（surface.fuel） | fuel 0..10 | fuel/1 回合 | 与火同 | 1 | 焦黑＋火星粒子 |
| Wetness（surface） | 0..3 | 每 tick −1（干燥 3 tick） | — | 抗火；电伤害 ×1.5 | 高光/滴水 |
| Oil（surface） | 0..3 | 永久（除非燃烧） | — | 0 | 深棕反光；提示"易燃" |
| Ice/Frost（surface/overlay） | — | 温度决定（>0°C 每 tick 20% 融化） | — | 滑倒 | 蓝白高光、裂纹 |

**关键调参原则**：TTL 用**回合数**而不是毫秒，让"火还能烧 5 回合"可被玩家数出来；所有概率用整数百分比，方便写 UI 文案。

**端到端示例 A：火球术（把用户最关心的体验写成可验收的规格）**

| tick | 发生什么 | 数据变化 | 玩家看到 |
|---|---|---|---|
| 0 | 施法命中 | 事件进入 `pending` | 火球飞行轨迹、落点高亮 |
| 1 | 爆炸结算（相位 A/B） | 半径 1：`Overlay(Fire,2,ttl=8)`；半径 2：`Fire(1,ttl=4)`；命中格的草/油 `fuel+=4/+8` | 爆炸光、地面开始冒火 |
| 2-5 | 燃烧（相位 C/D） | 每 tick `fuel--` 且 `ttl++`；P=40% 向相邻可燃格点火（新火 `I=1,ttl=2`） | 火沿草丛/油渍蔓延，边缘有弱火苗 |
| 6-10 | 燃料耗尽 | `ttl--`，火逐级降到 1 级 | 火变小、烟变浓、留下焦黑地面 |
| 任意 | 玩家泼水/雨 | `Water` 进入 medium → 反应 #1：火 `ttl−2`、水消失、蒸汽 `I2,T=3+rand(3)` | 嘶声、白雾、火线断开 |
| +2-3 | 蒸汽遇冷/天花板 | 反应 #10 → `wetness=2`，10% 生成水洼 | 地面反光、水珠滴落 |

**端到端示例 B：水汽循环（"水汽变动"的最小闭环）**：水（medium）⇄ 湿润（surface.wetness 0-3）⇄ 蒸汽（medium）⇄ 雨（天气）。① 火/高温使水或 wetness 蒸发：`temp>60°C` 时每 tick 20% 把 wetness−1、蒸汽+1；② 蒸汽每 tick 上升 1 格，遇天花板/冰面/冷格按反应 #10 凝结回 wetness；③ wetness 每 tick −1（即踩过水后 3 tick 变干），湿润格抗火且导电；④ 雨按天气给室外 wetness+1/6s，并加速火/烟衰减。四者共用同一套"介质＋修饰位"，不需要单独的湿度场——**玩家只需学会"湿→干→蒸汽→水"四个状态图标**。

### 3.6 渲染分层与像素表现（2.5D 俯视）

**绘制顺序（从下到上，8 层）**：

| 层 | 内容 | 技术要点 |
|---|---|---|
| 0 地面 | terrain + Surface 修饰（焦黑/湿润/油光/冰） | palette swap / 叠加正片叠底贴图；湿润=加深+高光点 |
| 1 液体 | 水/酸/岩浆表面 | **3 档深度带**（浅/中/深＝1/3、2/3、满格高度）＋8 位邻接掩码自动拼接边 |
| 2 覆盖 | 火/电/网/霜 | 逐格贴图；火用 3 帧循环，帧偏移 `hash(tile,tick)%3` 防同步闪烁 |
| 3 角色/物件 | y 排序 | 火"吞噬中"时在角色下半身叠 1/3 火光；烟永远在角色上方 → 一眼区分"烧伤"与"遮挡" |
| 4 粒子 | 火星、蒸汽团、水滴、灰烬 | 池化 ≤512，纯表现不参与逻辑；steam 用 additive，灰烬用 normal |
| 5 光照 | 火光/电光/发光蘑菇 | 1/4 分辨率 lightmap，最近邻放大；与"环境光"相加 |
| 6 后处理 | 热浪（可选） | 热格用 2px 行位移/色调偏暖；像素纯度优先，不做全屏 shader |
| 7 UI | 危险轮廓、tooltip、预测虚线、状态图标 | 不受像素缩放影响，独立分辨率 |

**像素可读性手法（按性价比排序）**：
1. **每元素固定小色板**（火 5 色、水 4 色、毒 4 色），全局环境色 ≤32 色；颜色只用于"是什么"。
2. **强度用亮度/高度/帧数表达**：火 intensity 1 是小火苗（1 格高）、3 是大火（>1 格高，越出格子）；水深度用 3 档色带；不靠透明度。
3. **形状冗余**：火=尖、蒸汽=圆团、电=折线、毒=气泡、冰=棱形。色盲模式下只看形状也能分辨。
4. **dither 代替 alpha**：烟/蒸汽用 Bayer 4×4 抖动做半透明，像素风统一且省 GPU。
5. **动态只给"在变的东西"**：静止的水不播动画，流动/被加热才播 → 玩家视线自动被吸引到"有变化"的格子（DF 的 ≈/~ 闪烁同理）。
6. **2.5D 高度**：地面贴图按 elevation 做 1-2px 垂直偏移＋底部阴影；火焰/蒸汽在**格内**有 vertical offset（火苗向上拉 2-4px），但逻辑仍 2D 一格——够表达"2.5D"又不引入 z 轴流体。

### 3.7 UI 可读性（最大难点，单列）

**信息通道三层**：视觉（颜色/形状/动画）→ 数值（inspect 面板）→ 语言（战斗日志）。三者冗余，任一可独立理解。

1. **危险轮廓（Hazard Outline）**：所有"会造成伤害"的格子描 1px 边：火=橙红、毒=绿、电=青白、酸=黄绿；不伤人的（蒸汽/烟）只做半透明不描边。**描边亮度 = 伤害等级**。这是玩家在 2D 俯视下判断"能不能踩"的第一信号。
2. **预测模式（Hold Alt）**：用 dry-run 画出下一 env tick 的蔓延范围（虚线/斜纹），并给当前格加"→ 将变为 火 I2"箭头；这是把"环境时间轴"变成玩家可规划的资源。**任何会造成 ≥3 点伤害的变化必须有 1 tick 预警**（可写成团队规则）。
3. **Inspect 面板（光标/点击）**：一屏 5 行内给全：`火 强度 2/3｜还可燃 5 回合｜每回合 5 伤害｜风：北 → 蔓延 +10%｜可燃地面：干草`。分级命名直接抄 CDDA（小火/火/大火、薄烟/烟/浓烟）〔源：field_type.json:362-385,536-591〕——名字本身就是 UI。
4. **角色状态图标条**：`湿润/油污/燃烧/冻结/中毒` 5 个小图标 + 层数（Noita 的 wet/oil 图标经验：一个图标能把"隐藏机制"变成玩家会推理的系统）。
5. **日志只记跃迁**：`油渍被火焰点燃`、`蒸汽凝结成水洼`、`你被电击（导电：站在水中）`——把"原因"写进日志，玩家才能学会反应表。禁止每 tick 刷"你受到 2 点火焰伤害"。
6. **信息预算**：同屏危险色 ≤3 种；远处（>12 格）只画大色块+轮廓，细节 LOD；粒子不遮挡格子边界。
7. **无障碍**：色盲模式（形状/纹理优先）、字号 2 档、tooltip 可钉住、动画强度可关（防止光敏/晃眼）。

### 3.8 性能预算（按 128×128 可见区估算）

| 项 | 预算 | 说明 |
|---|---|---|
| 环境 tick CPU | ≤1.5 ms（60fps 一帧预算的 10%） | active_tiles 通常 <1k；满火 4k 时上限 2ms |
| 每 tick 状态变更 | ≤512 delta / ≤64 新火 / ≤512 粒子 | 超出排队到下一 tick，稳定排序 |
| active set 维护 | chunk 32×32，位图＋dirty rect | 参考 Noita 的 64×64 chunk + dirty rect〔二手〕，我们更小地图可再降 |
| 温度场 | 每 2 tick 一次，只算"热/冷 chunk" | 稀疏 map，冷区不参与 |
| 内存 | 基础 128²×~16B ≈ 256KB；medium/overlay 只存活跃格 | 一片火 4k 格 × 16B = 64KB |
| 渲染 | 8 层 × 合批，图集；lightmap 1/4 分辨率 | 禁止逐格 draw call；火焰/粒子用 instancing 或 chunk mesh |
| 重放/测试 | 每 tick 状态 hash 存 ring buffer（最近 300 tick） | 出 bug 可直接回放定位 |

**为什么不做全图更新**：SS13 的 LINDA 只算"活跃 turf"、Brogue 每 100 ticks 才扫一次、Noita 用 dirty rect——三者都指向同一结论：环境是"事件驱动"的，静止的格子不该花 CPU。

### 3.9 关卡/内容设计如何配合环境系统

- **材质语言一致**：草=黄绿（易燃）、油=深棕反光（易燃+火墙）、水=蓝（灭火+导电）、冰=蓝白（融化+滑）、金属=灰（导电）、沼泽=暗绿（毒+慢）。**同一视觉语言整局不换**，玩家才能迁移知识。
- **每个 biome 一个主 hazard**：森林=火蔓延、洞窟=瓦斯+爆炸、沼泽=毒气+水、冰窟=冻结+蒸汽、遗迹=电+金属。避免一张图同时教 5 种反应。
- **关键路径不可破坏**：给门/楼梯/任务物打 `unburnable/undestroyable` tag（Noita 的关卡被炸平教训）；可破坏区域用"可再生成/替代路线"兜底。
- **教学三段式**：教程关只教 水+火→蒸汽；第二关教 油+火→火墙（故意放一条油渍引线）；第三关用"必须导电开门"的谜题逼玩家组合。参考"谜题是为了展示系统"的思路〔二手：GDC 2024 Patrick's Parabox 报道〕。
- **Boss 用环境**：Boss 房间预置油/水/金属，让玩家用环境打出 3-5 倍伤害，环境伤害占比目标 20-35%（不喧宾夺主）。

### 3.10 反模式清单（从别人的坑里抄答案）

1. **无限链式**（Noita 的"两色涌现"）：必须有链长上限＋每 tick 反应上限＋收敛测试。
2. **同格状态堆叠**（CDDA）：必须单 medium/overlay 槽位；多种气体并存只允许在"设计上"通过修饰位表达（wetness/oil）。
3. **UI 欠账**（DF/CDDA 文档）：环境系统的工作量至少 40% 花在 inspect、预警、图标、日志上，不是花在模拟上。
4. **必死陷阱不可读**：任何"一步踩上去必死"的组合必须提前可见（颜色/描边/预告），否则玩家归因为"游戏 bug"。
5. **物理精度陷阱**：不要做压力、摩尔、密度分层；玩家感知不到，UI 也表达不了。
6. **性能悬崖**：满屏火时帧率崩 → 用 delta 上限 + LOD + 粒子池；环境 tick 与渲染帧解耦。

### 3.11 里程碑与验收清单

| 阶段 | 内容 | 验收 |
|---|---|---|
| P0（2 周） | Surface＋Overlay 火/油/草/水/蒸汽/烟/雨；inspect；预测模式；1 张验证图 | 火球→地面燃烧→水灭火→蒸汽→凝结 全链路可玩 |
| P1（2-3 周） | 温度（稀疏）、冰/冻结、电/导电、风、酸、毒气、爆炸残火 | 反应表 18 条全绿；连锁 ≤3 tick 收敛 |
| P2（2 周） | 天气、biome hazard、Boss 环境、环境击杀统计、色盲模式 | 同屏危险色 ≤3；环境伤害占比达标 |

**验收清单（7 条，缺一不可）**：① 100% 环境伤害有 ≥1 tick 预警；② 单次操作引发的连锁 ≤3 tick 收敛、无永久增长；③ 同 seed 同输入重放逐格一致；④ 128×128 满火 env tick <2ms；⑤ inspect 5 项信息一屏可读；⑥ 色盲模拟通过；⑦ 3 场内教会 水+火、油+火、电+水。

---

## 4. 参考链接清单

### 4.1 源码证据（本地，D:\work\rust\vx\research-env-sim）

**Cataclysm: DDA**（`cdda/`）
- `src/field_type.h:103-129,188-277`（field_type/intensity_level 参数）；`src/field.h:23-110,199-204`（field_entry/field）
- `src/field.cpp:100-132`（半衰期衰减、火焰特例）；`src/map_field.cpp:237-369`（气体蔓延/风）、`440-519`（每回合处理、newborn 跳过）、`963-1445`（火处理器）、`2132-2165`（风阻挡）、`2181-2245`（Dijkstra 同步前沿）、`2343-2346`（电的可见性变体）
- `src/game.cpp:1647-1746`（热辐射 6·I²/d、对流温度）；`src/weather.cpp:455-480`（雨加速衰减/wetness）、`804-829`（局地风力）；`src/weather.h:28-47`（体温阈值）
- `src/explosion.cpp:195-361`（blast 衰减与火焰强度）；`src/item_degrade.cpp:1118-1259`（材质燃烧/flammable）
- `data/json/field_type.json:358-395`（火）、`531-631`（烟）、`633-768`（毒气）、`1080-1102`（电）、`1905-2009`（冷/热空气）、`241-258`（酸）、`326-356`（污泥）
- `data/json/materials.json:1601-1605`（油）、`1667-1670`（纸）、`2762-2766`（水，负燃料＝灭火）、`2849-2866`（木）
- `doc/design-balance-lore/design-doc.md:31`（现实一致性信条）；`design-user-experience.md:104`（UI 门槛 > 深度）

**Brogue**（`brogue/src/brogue/`）
- `Rogue.h:1307-1322`（pcell：layers/volume/exposedToFire）、`1885-1901`（floorTileType）、`1903-1932`（terrain flags）
- `Time.c:1181-1244`（exposeTileToFire：exposedToFire≤12）、`1246-1345`（体积气体扩散）、`1435-1543`（updateEnvironment 顺序、两遍 promotion）、`2240-2242,2424-2425`（每 100 ticks 环境更新）
- `Globals.c:413-414`（水：灭火＋产蒸汽）、`442-447`（草/枯草/Lichen 点燃率）、`465`（蛛网 100%）、`497-502`（各类气体：易燃/消散）

**DCSS**（`dcss/crawl-ref/source/`）
- `cloud.h:10-43`（cloud_struct）；`cloud.cc:56-67`（云伤害）、`89-368`（云数据表）、`373-397`（spread_rate 默认值）、`448-495`（扩散与 decay/2+1）、`497-538`（森林火蔓延）、`540-561`（火+水→蒸汽）、`570-623`（消散/spread_rate 递减）、`667-696`（每回合 manage_clouds）、`883-884`（decay=range×10）
- `beam.cc:2999-3055`（火/冷遇云、火/水→蒸汽、BEAM_STEAM）、`3119-3129`（爆炸云）；`terrain.cc:569-595,688-692`（水/易燃判定）；`ray.cc:1-12`（diamond grid 射线）

### 4.2 二手资料（网络）

- Caves of Qud Wiki — [Liquid](https://wiki.cavesofqud.com/wiki/Liquid)｜[Temperature](https://wiki.cavesofqud.com/wiki/Temperature)｜[Gas](https://wiki.cavesofqud.com/wiki/Gas)
- Noita — [RPS 开发者访谈](https://www.rockpapershotgun.com/the-noita-devs-on-how-to-make-a-fun-game-when-everything-is-falling)｜[GDC "Exploring the Tech and Design of Noita" 记录（chunk/dirty rect/涌现两色/UI 沟通）](https://gameindustrylibrary.com/documents/exploring-the-tech-and-design-of-noita)
- Dwarf Fortress Wiki — [Flow](https://dwarffortresswiki.org/index.php/Flow)
- Space Station 13 (/tg/) — [Guide to Atmospherics（LINDA/active turfs/superconduction）](https://tgstation13.org/wiki/Guide_to_Atmospherics)
- Larian 官方 Mod 文档 — [Scripting surface types（Surface×State 列表）](https://docs.larian.game/index.php?title=Scripting_surface_types&oldid=4127)
- 系统化设计/可读性（综述性，未全文核实）：[GDC 2009 系统互锁与涌现总结](https://www.gamedeveloper.com/design/gdc-2009---day-3-1---hocking-s-faults-wu-s-momentum-dim-sum-13-17)、[GDC Vault: Minimal vs Elaborate（降低感知复杂度）](https://gdcvault.com/play/1015535/contactUs)、[Patrick's Parabox 系统展示型设计报道](https://puzzlebyrinth.com/zh/articles/roundup-20260620)

### 4.3 抓取失败/未核实（如实记录）

- `https://noita.wiki.gg/wiki/Reactions`、`/wiki/Materials`、`/wiki/Alchemy`：HTTP 404（wiki 路径可能变更），故 Noita 的材料反应细节仅用 GDC/RPS 二手描述，未引用其反应表数值。
- `https://new.dwarffortresswiki.org/index.php/Flow`：404；已改用 `dwarffortresswiki.org/index.php/Flow` 成功抓取。
- `https://rimworldwiki.com/wiki/Temperature`：抓取超时，本文未引用 RimWorld 具体数值（仅作"温度分级"设计参照，未落数）。
- GDC 2009 / GDC Vault 两篇仅基于搜索摘要，未取得全文，故只用于定性表述。
