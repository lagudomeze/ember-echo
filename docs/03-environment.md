# 03 · 环境交互系统：怎么把"水汽变动 / 火球后续燃 / 元素连锁"做进像素 2.5D 俯视回合制

> 这是整套设计里**最核心的差异化部分**，也是玩家最容易"看不懂就骂"的部分。
> 结论先给：**不要做 3D 流体/温度场。用「每格 3 槽位 + 18 条反应表 + 环境时钟」**，就能做出 90% 的体感，且可读、可预测、可调试。
> 本节的源码证据来自本地 `research-env-sim/`（CDDA / Brogue / DCSS，标注 `文件:行号`），二手资料见文末链接。

---

## 0. TL;DR（5 条）

1. **数据结构决定可读性**：CDDA 每格允许任意多 field 叠加（`field.h:199-204`），代价是"烟、火、毒气同格时根本读不出来"；Qud 官方 wiki 也承认多气体同格无法同时渲染。**我们做「每格 3 槽位」**（Surface 地面 / Medium 液气 / Overlay 覆盖），每槽 1 个——这既是"看得懂"的物理保证，也让渲染天然分 3 层。
2. **环境状态只需要 3 个数字**：类型、强度（1-3）、剩余时间（TTL 回合）。DCSS 的 `cloud_struct{type, decay, spread_rate}`（`cloud.h:10-43`）就用两个整数撑起了火云/冷云/蒸汽/毒气全部玩法——**参数越少越好调**。
3. **"火球后地面继续燃烧"的本质是「地面燃料时间」，不是火焰 DoT**。CDDA 把可燃物折算成"火还能活多少回合"（1 回合/燃料单位，`map_field.cpp:1143-1150`），且新火种故意做弱（强度 1、已老化 2 分钟，`map_field.cpp:1348`），于是火自己形成"蔓延—壮大—熄灭"的生态；**水/雨只是扣 TTL，不需要单独的灭火系统**。
4. **决定论靠三条规则**：① 双缓冲（读快照、写 delta、阶段末统一 apply）；② 同环同步 BFS（同距离同批结算，互相不可见）；③ 每格每 tick 至多 1 次反应 + 链深 ≤3 + `hash(seed, tick, tile)` 独立 RNG。Brogue 的 `exposedToFire≤12`（`Time.c:1188`）和 `CAUGHT_FIRE_THIS_TURN`（`Time.c:1528`）证明这套能防指数爆炸。
5. **2.5D 俯视"看得懂"靠冗余编码**：颜色 + 形状 + 动画 + 状态图标 + tooltip，五通道里至少用 3 个；任何 ≥3 点伤害的环境变化**必须提前 1 个 tick 预警**，按住 Alt 用同一套规则 dry-run 画出下场蔓延。

---

## 1. 为什么"环境"是这类游戏最强的差异化，也是最贵的坑

### 1.1 它满足了什么需求（对应 05 文档）

| 玩家需求 | 环境系统怎么满足 |
|---|---|
| 掌控感（Mastery） | "我预判了火势，把它引到敌人脚下"——**用脑子赢** |
| 创造力（Expression） | "油 + 火球 + 风"这套连锁是**我这局独有的解法** |
| 发现（Discovery） | 第一次看到"电在水里传 2 格"的惊喜 |
| 涌现故事（Narrative） | "我把自己烧死了"是能发帖的故事，不是 bug |

### 1.2 它贵在哪里

- **可读性**：Noita/Qud/矮人要塞的共同死因不是系统不深，而是**玩家看不懂**（CDDA 官方文档直言"UI 才是比深度更大的门槛"，`cdda/doc/design-balance-lore/design-user-experience.md:104`）。
- **决定论**：回合制要求"同一输入 → 同一结果"，否则玩家没法规划，环境就变成抽奖。
- **性能**：满屏火时不能掉帧，而且不能"烧一格算一次全图"。

> **设计信条**（来自 CDDA 的 `design-doc.md:31`）：**规则层面忠于直觉物理，表现层面极度简化。** 玩家能理解"火会烧、水会灭、电会传"，就够了；不需要真实的压力/摩尔/密度。

---

## 2. 四款标杆怎么做的（横向对比）

| 维度 | CDDA | Brogue | DCSS | Caves of Qud |
|---|---|---|---|---|
| 单格表示 | **任意多 field 叠加**（同类型唯一） | 4 层地形 + GAS 体积 + 火计数 | **单云（强覆盖弱）** | 单气体对象带 density，可多类型并存 |
| 时间模型 | 每回合全量 | **每 100 ticks** | 每回合 | 每回合 |
| 蔓延模型 | 概率 + 风向 + Dijkstra 前沿 | 体积平均扩散（8 邻，跑两遍） | **decay/spread_rate 概率扩散** | density>10 时 25%/回合 |
| 可读性机制 | intensity 分级命名 + 警告文案 + 显示优先级 | 地形贴图/动画 + 气体体积 | **贴图随剩余 decay 变化** | Ctrl+Space 检查（承认渲染缺陷） |
| 最大教训 | 表达力强但同格状态爆炸 | 极简、决定论好 | **参数最省、扩散手感好** | 温度/液体最完整，UI 欠账 |

**我们要的组合**：
> **DCSS 的"类型 + TTL + spread_rate"抽象** × **Brogue 的"每 100 tick 环境时钟 + 曝光上限"** × **CDDA 的"燃料经济"** × **Qud 的"温度回归"** × **自己的"每格 3 槽位"约束**。

---

## 3. 落地方案（可直接写进代码）

### 3.1 数据结构：每格 3 槽位

```rust
// 每格环境 = 一个 Surface（地面） + 至多一个 Medium（液/气） + 至多一个 Overlay（覆盖）
#[derive(Clone, Copy)]
struct Surface {
    material: SurfaceMat,   // Dirt/Grass/DryGrass/Wood/Stone/Metal/Ice/Water/Swamp...
    wetness: u8,            // 0..=3，水汽系统的载体
    oil: u8,                // 0..=3，油污层
    fuel: u8,               // 0..=10，可燃地面剩余燃料（火能烧多久）
    scorched: bool,         // 烧焦（视觉 + 一段时间不可再燃）
    ice: bool,              // 结冰修饰
}

#[derive(Clone, Copy)]
struct Medium {             // 液体或气体，二选一
    kind: MedKind,          // Water/Steam/Smoke/ToxicGas/AcidPool...
    intensity: u8,          // 1..=3
    ttl: u16,               // 剩余回合；0 表示消失
    spread_rate: u8,        // 0..=100，每次扩散后递减（DCSS 手法）
}

#[derive(Clone, Copy)]
struct Overlay {            // 火/电/冰/网——"正在发生的事"
    kind: OvKind,           // Fire/Shock/Web/Frost
    intensity: u8,          // 1..=3
    ttl: u16,
    source: EntityId,
    phase_tick: u32,        // 仅渲染帧偏移，不影响逻辑
}

struct TileEnv {
    surface: Surface,
    medium: Option<Medium>,   // 单槽位：新介质覆盖旧介质（按优先级/强度）
    overlay: Option<Overlay>, // 单槽位：同上
    temperature: i16,         // 0.1°C；只有 != ambient 时才进稀疏表
}
```

**四条不变量（写进代码注释 + 单元测试）**：
1. 每格至多 1 个 `medium`、1 个 `overlay` —— **这是"能读懂"的物理保证**（对比 CDDA 的无限叠加）。
2. 槽位替换时保留"能量"：`新 ttl = max(旧.ttl/2, 新.ttl)`，别让玩家觉得"火被新火吞了"。
3. 读走快照、写走 delta，阶段末统一 apply（见 3.4）。
4. **状态种类全局 ≤12**（Surface 材质 ≤8、Medium ≤4、Overlay ≤4）；新点子优先做成修饰位（wetness/oil/fuel/ice），**不要加槽位**。

### 3.2 反应表（18 条，核心资产）

优先级：数字小先结算。`P` = 触发概率/回合；`T` = 结果持续回合。

| # | 输入 A | 输入 B | 条件 | 结果 | 参数 | 玩家可读提示 |
|---|---|---|---|---|---|---|
| 1 | Fire | Water(medium) | 同格 | 水消失；蒸汽 `I=2, T=3+rand(3)`；火 ttl −2 | 100% | "水被烧开，腾起蒸汽" |
| 2 | Fire | Surface(wetness≥1) | 同格 | wetness −1；火强度 −1（50%） | 每 tick | 地面滴水/嘶声 |
| 3 | Fire | Surface(oil) | 同格 | oil −1；火 `I=3`；fuel +8 | 100% | "油渍轰然爆燃" |
| 4 | Fire | Surface(Grass/DryGrass) | 同格且 fuel>0 | 火 ttl += fuel；fuel −1；干草 P=60%，鲜草 25% | 每 tick | 草由黄转黑 |
| 5 | Fire | Overlay(Frost)/Surface(ice) | 同格 | 冰→水(wetness=3)；蒸汽 T=2；火 I −1 | 100% | 白雾升腾 |
| 6 | Fire | Overlay(Web) | 同格 | 火 ttl+2；网消失；扩散 P +50% | 100% | 蛛网爆燃 |
| 7 | Shock | Water / wetness≥1 | 同格或相邻 | 电沿水/湿润格跳跃 `3+I` 格；伤害 ×1.5 | 每 tick | 水面电弧、蓝色链 |
| 8 | Shock | Surface(Metal) | 同格 | 跳跃 +2 格；可点燃 oil（P=30%） | 每 tick | 金属火花 |
| 9 | Shock | Surface(oil) | 同格 | oil −1 → 火 `I=1, T=3` | P=30% | 油面电弧→起火 |
| 10 | Steam | 冷源（冰/低温/寒系法术） | 同格 | 蒸汽消失；wetness=2；10% 生成水洼 | 50% | 凝结成水珠 |
| 11 | Steam | Fire | 相邻 | 蒸汽被推向远离火的方向 1 格 | 100% | 蒸汽上冲 |
| 12 | Acid | Surface(Metal/Corpse) | 同格 | 腐蚀 surface；产毒气 P=20% | 每 tick | 冒泡、绿色 |
| 13 | ToxicGas | Fire | 相邻/同格 | 爆燃：火 ttl+3、范围 P=50% 点燃、伤害 3 | 100% | 轰的一声、火球 |
| 14 | Fire | Surface(Wood/易燃家具) | 相邻（BFS） | 目标获燃烧（`I=1, ttl=2, fuel+=8`） | `P = 15% + 5%×I` | 木纹由内向外焦黑 |
| 15 | Wind | Medium/Overlay | 每 tick 全局 | 扩散按风向量偏置；迎风 ×0.3、顺风 ×1.5 | 常驻 | 烟/火苗倾斜 |
| 16 | Rain | Fire / Medium | 室外 | 火每 tick I −1（P=50%）；烟 ttl −2；气态扩散率减半 | 天气 | 雨幕、蒸汽遍地 |
| 17 | Fire | Explosion（一次性） | 半径内 | `I = (force>50)+(force>100)+(force>10)`；`I=1, ttl=2` | 事件 | 爆炸边缘留残火 |
| 18 | Ice | Fire | 同格 | 同 #5；冰面→水，水再过 2 tick 蒸发 | 100% | 融化水痕 |

**四条规则约束**：
1. 每格每 tick 只结算**优先级最高的一条**；
2. 反应**不直接改邻格**，只"申请"邻格 Delta（相位 C 统一执行）；
3. 同一反应每 tick 最多触发一次（`last_reaction_tick` 位图）；
4. 反应链深度 ≤3，超出进 `pending_chain` 下 tick。

### 3.3 时间轴：环境时钟（与生物回合解耦）

```text
env_clock 累计行动 tick（玩家/怪物动作耗 ticks），满 100 → 一次 env_tick
HUD 显示："环境时钟 60/100"
```

**为什么不用"每玩家回合一次"**：
- 玩家加速/减速**不会改变火的绝对节奏**，只改变"玩家能做几个动作"——更符合 ToME4 式能量制，也更好平衡；
- 休息/等待照样推进环境时钟：**在火里休息 = 找死**，这是玩家能学会的规则；
- 延迟反应（火球落地 1 tick 后点燃、蒸汽 2 tick 后凝结）期间**强制显示预警**。

### 3.4 每环境 tick 的更新顺序（决定论核心）

```text
env_tick():                       # 每 100 ticks 一次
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
  spread_shock()     # 电：沿线/水跳跃，visited 去重
  apply(delta)       # 所有 delta 一次性落盘 —— 本 tick 状态定稿

  # D. 衰减
  for tile in active_tiles:
      ttl -= 1; if fuel>0 { ttl += 1; fuel -= 1 }      # 燃料拖住寿命
      wetness = wetness.saturating_sub(1)
      temperature += clamp(ambient - temperature, -5, 5) # Qud 式回归

  remove_dead(); recompute_active_set()

  # E. 结算到生物（必须在状态定稿后，避免"半格伤害"）
  for actor in actors_on_active_tiles: apply_env_damage(actor)

  # F. 事件/日志/脏标记：只在"状态跃迁"时发事件（点燃/熄灭/结冰/蒸发）
  emit_transition_events(); mark_dirty_chunks()
```

**决定论四件套**：
1. **双缓冲**：`state` 只读、`delta` 只写、阶段末 `apply`——杜绝"先改的格子影响后改的格子"。
2. **固定遍历顺序**：按 `tile_id` 升序（或 chunk 内 Morton 序），**不用 HashMap 迭代顺序**。
3. **同环同步**：BFS 按距离分层，同层互相不可见——保证"火不会一 tick 内跨 10 格"。
4. **RNG 可复现**：`rng = hash(world_seed, tick, tile_id, phase_id)`，每格每相位独立，不受调用顺序影响。

**溢出上限**：每 tick `delta ≤ 512`、新增火 ≤64、粒子 ≤512；超出的按 `(距离, 类型 id, tile_id)` 稳定排序进 `pending_next_tick`。

**Dry-run 预测（只读）**：`forecast(state) -> Vec<Highlight>` 复制活跃格快照，跑一遍 B/C/D 但不 apply、不扣 RNG。因为逻辑纯函数化，**预测与真实结算零偏差**——玩家按住 Alt 看到的就是下一 tick 会发生的事。

### 3.5 参数表（关键数字）

| 状态 | 强度/层数 | 基础 TTL | 每 tick 蔓延 | 伤害/回合 | 视觉标记 |
|---|---|---|---|---|---|
| Fire（overlay） | 1..3 | 4 / 8 / 16 | I≥2 时 P=40%，I=1 时 P=15%；每 tick 最多 1 次 | 2 / 5 / 9（先扣护甲） | 3 帧循环 6fps；光半径 = I 格 |
| Smoke（medium） | 1..2 | 5 / 10 | P=25% | 0；视野 −2/−4 | 4×4 Bayer 抖动半透明 |
| Steam（medium） | 1..2 | 3 / 6 | P=30% | 0；遮挡 1 格视野 | 白色上飘 + 加色混合 |
| ToxicGas（medium） | 1..2 | 8 / 16 | P=20% | 1 / 3 毒伤 | 绿紫、冒泡 |
| Acid（medium） | 1..2 | 6 / 12 | 不主动蔓延 | 2（腐蚀装备） | 亮绿、滴落 |
| Shock（overlay） | 1..2 | 2 / 4 | 跳跃 `3+I` 格（水/金属加成） | 4 / 8 | 2 帧闪、随机偏移 |
| 燃烧地面（surface.fuel） | fuel 0..10 | fuel/1 回合 | 与火同 | 1 | 焦黑 + 火星粒子 |
| Wetness（surface） | 0..3 | 每 tick −1 | — | 抗火；电伤害 ×1.5 | 高光/滴水 |
| Oil（surface） | 0..3 | 永久（除非燃烧） | — | 0 | 深棕反光；提示"易燃" |
| Ice/Frost | — | 温度决定（>0°C 每 tick 20% 融化） | — | 滑倒 | 蓝白高光、裂纹 |

**调参原则**：TTL 用**回合数**而不是毫秒，让"火还能烧 5 回合"可被玩家数出来；概率一律整数百分比，方便写 UI 文案。

### 3.6 端到端示例 A：火球术（把你最关心的体验写成验收规格）

| tick | 发生什么 | 数据变化 | 玩家看到 |
|---|---|---|---|
| 0 | 施法命中 | 事件进入 `pending` | 火球飞行轨迹、落点高亮 |
| 1 | 爆炸结算（相位 A/B） | 半径 1：`Overlay(Fire,2,ttl=8)`；半径 2：`Fire(1,ttl=4)`；命中格草/油 `fuel+=4/+8` | 爆炸光、地面开始冒火 |
| 2-5 | 燃烧（相位 C/D） | 每 tick `fuel--` 且 `ttl++`；P=40% 向相邻可燃格点火（新火 `I=1,ttl=2`） | 火沿草丛/油渍蔓延，边缘有弱火苗 |
| 6-10 | 燃料耗尽 | `ttl--`，火逐级降到 1 级 | 火变小、烟变浓、留下焦黑地面 |
| 任意 | 玩家泼水/下雨 | Water 进 medium → 反应 #1：火 `ttl−2`、水消失、蒸汽 `I2,T=3+rand(3)` | 嘶声、白雾、火线断开 |
| +2-3 | 蒸汽遇冷/天花板 | 反应 #10 → `wetness=2`，10% 生成水洼 | 地面反光、水珠滴落 |

### 3.7 端到端示例 B：水汽循环（"水汽变动"的最小闭环）

```text
水(medium) ⇄ 湿润(surface.wetness 0-3) ⇄ 蒸汽(medium) ⇄ 雨(天气)
```
① 火/高温使水或 wetness 蒸发：`temp>60°C` 时每 tick 20% 把 wetness−1、蒸汽+1；
② 蒸汽每 tick 上升 1 格，遇天花板/冰面/冷格按反应 #10 凝结回 wetness；
③ wetness 每 tick −1（踩过水后 3 tick 变干），湿润格抗火且导电；
④ 雨按天气给室外 wetness+1/6s，并加速火/烟衰减。

**四者共用同一套"介质 + 修饰位"，不需要单独的湿度场**——玩家只需学会 4 个状态图标：**湿 → 干 → 蒸汽 → 水**。

---

## 4. 像素 2.5D 俯视怎么"看得懂"（最大难点）

### 4.1 绘制顺序（8 层，从下到上）

| 层 | 内容 | 技术要点 |
|---|---|---|
| 0 地面 | terrain + Surface 修饰（焦黑/湿润/油光/冰） | palette swap / 叠加正片叠底贴图；湿润 = 加深 + 高光点 |
| 1 液体 | 水/酸/岩浆表面 | **3 档深度带**（1/3、2/3、满格）+ 8 位邻接掩码自动拼接边 |
| 2 覆盖 | 火/电/网/霜 | 逐格贴图；火 3 帧循环，帧偏移 `hash(tile,tick)%3` 防同步闪烁 |
| 3 角色/物件 | y 排序 | 火"吞噬中"时在角色下半身叠 1/3 火光；**烟永远在角色上方** → 一眼区分"烧伤"与"遮挡" |
| 4 粒子 | 火星、蒸汽团、水滴、灰烬 | 池化 ≤512，纯表现不参与逻辑；steam 用 additive，灰烬用 normal |
| 5 光照 | 火光/电光/发光蘑菇 | 1/4 分辨率 lightmap，最近邻放大；与环境光相加 |
| 6 后处理 | 热浪（可选） | 热格用 2px 行位移/色调偏暖；**像素纯度优先，不做全屏 shader** |
| 7 UI | 危险轮廓、tooltip、预测虚线、状态图标 | 不受像素缩放影响，独立分辨率 |

### 4.2 像素可读性手法（按性价比排序）

1. **每元素固定小色板**（火 5 色、水 4 色、毒 4 色），全局环境色 ≤32 色——**颜色只用于"是什么"**。
2. **强度用亮度/高度/帧数表达**：火 I1 是小火苗（1 格高）、I3 是大火（越出格子）；水深度用 3 档色带；**不靠透明度**。
3. **形状冗余**：火=尖、蒸汽=圆团、电=折线、毒=气泡、冰=棱形——色盲模式只看形状也能分辨。
4. **dither 代替 alpha**：烟/蒸汽用 Bayer 4×4 抖动做半透明，像素风统一且省 GPU。
5. **动态只给"在变的东西"**：静止的水不播动画，流动/被加热才播 → 玩家视线自动被吸引到"有变化"的格子。
6. **2.5D 高度**：地面按 elevation 做 1-2px 垂直偏移 + 底部阴影；火焰/蒸汽在**格内**有 vertical offset（火苗向上拉 2-4px），但逻辑仍 2D 一格——**够表达 2.5D，又不引入 z 轴流体**。

### 4.3 UI 三层信息通道

> 视觉（颜色/形状/动画）→ 数值（inspect 面板）→ 语言（战斗日志），三者冗余，任一可独立理解。

1. **危险轮廓**：所有"会造成伤害"的格子描 1px 边：火=橙红、毒=绿、电=青白、酸=黄绿；不伤人的（蒸汽/烟）只做半透明不描边。**描边亮度 = 伤害等级**——这是玩家在 2D 俯视下判断"能不能踩"的第一信号。
2. **预测模式（按住 Alt）**：dry-run 画出下一 env tick 的蔓延范围（虚线/斜纹），并给当前格加"→ 将变为 火 I2"箭头。**任何 ≥3 点伤害的变化必须有 1 tick 预警**（团队硬规则）。
3. **Inspect 面板（光标/点击）**，一屏 5 行给全：
   `火 强度 2/3｜还可燃 5 回合｜每回合 5 伤害｜风：北 → 蔓延 +10%｜可燃地面：干草`
   分级命名直接抄 CDDA（小火/火/大火、薄烟/烟/浓烟）——**名字本身就是 UI**。
4. **角色状态图标条**：`湿润/油污/燃烧/冻结/中毒` 5 个小图标 + 层数（Noita 的 wet/oil 图标经验：一个图标能把"隐藏机制"变成玩家会推理的系统）。
5. **日志只记跃迁**：`油渍被火焰点燃`、`蒸汽凝结成水洼`、`你被电击（导电：站在水中）`——把"原因"写进日志，玩家才能学会反应表。**禁止每 tick 刷"你受到 2 点火焰伤害"**。
6. **信息预算**：同屏危险色 ≤3 种；远处（>12 格）只画大色块 + 轮廓，细节 LOD；粒子不遮挡格子边界。
7. **无障碍**：色盲模式（形状/纹理优先）、字号 2 档、tooltip 可钉住、动画强度可关。

---

## 5. 性能与工程约束

| 项 | 预算 | 说明 |
|---|---|---|
| 环境 tick CPU | **≤1.5 ms**（60fps 一帧预算的 10%） | active_tiles 通常 <1k；满火 4k 时上限 2ms |
| 每 tick 状态变更 | ≤512 delta / ≤64 新火 / ≤512 粒子 | 超出排队到下一 tick，稳定排序 |
| active set 维护 | chunk 32×32，位图 + dirty rect | 参考 Noita 的 64×64 chunk + dirty rect |
| 温度场 | 每 2 tick 一次，只算"热/冷 chunk" | 稀疏 map，冷区不参与 |
| 内存 | 基础 128²×~16B ≈ 256KB；medium/overlay 只存活跃格 | 一片火 4k 格 × 16B = 64KB |
| 渲染 | 8 层 × 合批 + 图集；lightmap 1/4 分辨率 | 禁止逐格 draw call；火焰/粒子用 instancing 或 chunk mesh |
| 重放/测试 | 每 tick 状态 hash 存 ring buffer（最近 300 tick） | 出 bug 可直接回放定位 |

**为什么不做全图更新**：SS13 的 LINDA 只算"活跃 turf"、Brogue 每 100 ticks 才扫一次、Noita 用 dirty rect——三者都指向同一结论：**环境是"事件驱动"的，静止的格子不该花 CPU。**

---

## 6. 关卡/内容怎么配合环境系统

- **材质语言一致**：草=黄绿（易燃）、油=深棕反光（易燃+火墙）、水=蓝（灭火+导电）、冰=蓝白（融化+滑）、金属=灰（导电）、沼泽=暗绿（毒+慢）。**同一视觉语言整局不换**，玩家才能迁移知识。
- **每个 biome 一个主 hazard**：森林=火蔓延、洞窟=瓦斯+爆炸、沼泽=毒气+水、冰窟=冻结+蒸汽、遗迹=电+金属。**避免一张图同时教 5 种反应。**
- **关键路径不可破坏**：门/楼梯/任务物打 `unburnable/undestroyable` tag（Noita 关卡被炸平的教训）；可破坏区域用"可再生成/替代路线"兜底。
- **教学三段式**：教程关只教 水+火→蒸汽；第二关教 油+火→火墙（故意放一条油渍引线）；第三关用"必须导电开门"的谜题逼玩家组合。
- **Boss 用环境**：Boss 房预置油/水/金属，让玩家用环境打出 3-5 倍伤害，**环境伤害占比目标 20-35%**（不喧宾夺主）。

---

## 7. 反模式清单（别人的坑）

1. **无限链式**（Noita 的"两色涌现"）：必须有链长上限 + 每 tick 反应上限 + 收敛测试。
2. **同格状态堆叠**（CDDA）：必须单 medium/overlay 槽位。
3. **UI 欠账**（DF/CDDA 文档）：**环境系统的工作量至少 40% 花在 inspect、预警、图标、日志上**，不是花在模拟上。
4. **必死陷阱不可读**：任何"一步踩上去必死"的组合必须提前可见，否则玩家归因为"游戏 bug"。
5. **物理精度陷阱**：不要做压力、摩尔、密度分层——玩家感知不到，UI 也表达不了。
6. **性能悬崖**：满屏火帧率崩 → delta 上限 + LOD + 粒子池；环境 tick 与渲染帧解耦。

---

## 8. 里程碑与验收

| 阶段 | 内容 | 验收 |
|---|---|---|
| **P0（2 周）** | Surface + Overlay：火/油/草/水/蒸汽/烟/雨；inspect；预测模式；1 张验证图 | 火球→地面燃烧→水灭火→蒸汽→凝结 全链路可玩 |
| **P1（2-3 周）** | 温度（稀疏）、冰/冻结、电/导电、风、酸、毒气、爆炸残火 | 反应表 18 条全绿；连锁 ≤3 tick 收敛 |
| **P2（2 周）** | 天气、biome hazard、Boss 环境、环境击杀统计、色盲模式 | 同屏危险色 ≤3；环境伤害占比达标 |

**验收清单（7 条，缺一不可）**：
1. 100% 环境伤害有 ≥1 tick 预警；
2. 单次操作引发的连锁 ≤3 tick 收敛、无永久增长；
3. 同 seed 同输入重放逐格一致；
4. 128×128 满火 env tick <2ms；
5. inspect 5 项信息一屏可读；
6. 色盲模拟通过；
7. 3 场内教会 水+火、油+火、电+水。

---

## 9. 参考链接

**源码证据（本地）**
- CDDA：`src/field.h:23-110,199-204`（field_entry/field 任意叠加）、`src/map_field.cpp:963-1445`（火的燃料经济）、`1050-1052,1143-1150`（time_added 扣 age）、`1348`（新火种弱化）、`data/json/materials.json:1601-1605,1667-1670,2762-2766`（油/纸/水负燃料）、`src/game.cpp:1654-1687`（热辐射 `6·I²/d`）、`src/weather.cpp:455-480`（雨加速衰减）、`src/explosion.cpp:195-361`（爆炸残火）
- Brogue：`Rogue.h:1307-1322`（pcell 多层结构）、`Time.c:1181-1244`（`exposedToFire≤12`）、`1246-1345`（体积气体）、`1435-1543`（updateEnvironment 顺序与两遍 promotion）、`2240-2242,2424-2425`（每 100 ticks）、`Globals.c:413-447`（水灭火、草点燃率）
- DCSS：`cloud.h:10-43`（cloud_struct）、`cloud.cc:56-67`（云伤害）、`448-495`（扩散与 decay/2+1）、`540-561`（火+水→蒸汽）、`570-623`（spread_rate 递减）、`883-884`（decay=range×10）、`beam.cc:2999-3055`（火/冷遇云）

**二手资料**
- Caves of Qud Wiki：[Liquid](https://wiki.cavesofqud.com/wiki/Liquid)｜[Temperature](https://wiki.cavesofqud.com/wiki/Temperature)｜[Gas](https://wiki.cavesofqud.com/wiki/Gas)
- Noita：[RPS 开发者访谈](https://www.rockpapershotgun.com/the-noita-devs-on-how-to-make-a-fun-game-when-everything-is-falling)｜[GDC 技术/设计记录](https://gameindustrylibrary.com/documents/exploring-the-tech-and-design-of-noita)
- Dwarf Fortress Wiki：[Flow](https://dwarffortresswiki.org/index.php/Flow)
- Space Station 13：[Guide to Atmospherics](https://tgstation13.org/wiki/Guide_to_Atmospherics)
- Larian 官方 Mod 文档：[Scripting surface types](https://docs.larian.game/index.php?title=Scripting_surface_types&oldid=4127)

**未核实声明**：Noita 英文 wiki 的 Reactions/Materials 路径返回 404、RimWorld wiki 抓取超时，故这两块只用二手描述，未引用具体数值；DF 新版 wiki 404，已改用旧版 `dwarffortresswiki.org`。
