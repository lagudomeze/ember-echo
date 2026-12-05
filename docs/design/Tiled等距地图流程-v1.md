# Tiled 等距地图流程 v1

> 本文回答：**用 Tiled 的规则集（Automapping）把「概念地形」自动铺成等距美术图块，
> 再交给 Bevy 加载**这条管线怎么跑通、怎么扩展、边界在哪。
>
> 落点：`data/tiled/`（资产）+ `tools/tiled_pipeline.py`（生成器）+
> `crates/app-render/src/iso_terrain.rs`（Bevy 等距渲染）。
>
> **2026-12-05 更新**：`crates/test_tiled` 已删除；本文 §7/§7.1 的 demo 代码仅作历史参考。
>
> 素材：**32 x 32 Pixel Isometric Tiles by scrabling**（<https://scrabling.itch.io/pixel-isometric-tiles>，
> CC BY 4.0，可商用/可修改，不要单独转售或打包素材本身）。图块语义是与官方图集总览和
> 三张官方场景截图逐像素比对后确定的。

---

## 0. 一句话

**人在 Tiled 里只画 4 种概念色块（泥土 / 草地 / 浅水 / 深水），Automapping 规则按顺序补全
随机变体、灌木、定向岸线泡沫、装饰，最终 `demo.tmx` 直接给 Bevy 加载；规则本身是 Tiled
项目的一部分，不进 Rust 代码。**

---

## 1. 边界：哪些事在 Tiled 做，哪些不在

| 环节 | 在哪里做 | 说明 |
|---|---|---|
| 图块语义（哪块是泥、哪块是水、高度几级） | `terrain.tsx` 的 tile 属性 | 生成器写入，只读使用 |
| 地形怎么摆 | Tiled `Concept` 层（人画） | 4 种概念图块，等价于"草图" |
| 随机变体 / 灌木 / 岸线泡沫 / 装饰 | Tiled Automapping 规则 | 规则地图 + `rules.txt` |
| 最终地图 | `Ground` / `Props` 层 | 规则输出，保存为 `.tmx` |
| 渲染 | Bevy `app-render`（`iso_terrain.rs`） | 主游戏按 voxel→等距图块渲染；历史 demo 曾用 `bevy_ecs_tiled` 直接读 `.tmx` |
| 运行期程序化生成（噪声/房间/地牢） | **暂不做** | 见 §8 的后续路线 |

**为什么不让 Rust 读规则集自己求值**：Automapping 的完整语义（input 索引、output 随机、
概率、DeleteTiles、顺序依赖）只在 Tiled 编辑器里实现；自己在 Rust 复刻一份必然漂移。
v1 先把「规则 = Tiled 资产」这条路走通，等规则稳定后再决定是否下沉（§8）。

---

## 2. 图集与等距几何

`data/spritesheet.png` 是 **352×352 = 11×11 个 32×32 图块**：

![图块索引总览](_wip/tiled-map/tileset_contact.png)

（棋盘格是透明区域；编号 = `row * 11 + col`，与 `terrain.tsx` 的 tile id 一致。）

这套图集是**等距方块**风格，一座"柱子"占一个格子，**高度写在图块美术里**，每级 8px：

| 高度 | 图块画法 | 用在哪 |
|---|---|---|
| `height=2` | 顶面菱形 32×16 在 y=8..24，下面 8px 侧面 | 陆地（泥土/草地）、浅水浪花(120) |
| `height=1` | 顶面菱形在 y=12..28，下面 4px 侧面 | **浅水 110–119**；深水高水位 88–96（备用） |
| `height=0` | 菱形贴在格子底部（y=16..32），无侧面 | **深水 99–107**；贴地草地(42，备用) |

由此得到三层地形关系（也是官方截图里的画法）：

```text
陆地(height 2)  ──4px 台阶──  浅水(height 1)  ──4px 台阶──  深水(height 0)
```

- 陆地挨着浅水时，陆地 8px 侧面露出 4px → 官方截图里的"草地小崖"；
- 浅水挨着深水时，浅水的 4px 侧面露出 → "浅水台地"的边缘；
- **水陆交界不需要额外的悬崖图块**，侧面是图块自带的。

因此地图参数固定为：

```text
map:     orientation="isometric" tilewidth="32" tileheight="16"
tileset: tilewidth="32" tileheight="32" columns="11"
```

**为什么不写 `<tileoffset>`**：Tiled 会把图块按格子左下角对齐，而 `bevy_ecs_tilemap`
按格子中心对齐；`bevy_ecs_tiled` 读 map 的 `tilewidth/tileheight` 与 tileset 的
`tilewidth/tileheight` 后自动补这个偏移（`tilemap_offset()`），手写 tileoffset 反而会偏两次。

> 高度对齐提醒：美术是 **8px 一级**；`docs/design/空间模型-v1.md` 里 "y 偏移 -16px/级" 是
> 占位数值。若以后做多级高度，要么按 8px 校准，要么让美术出更厚的侧面。

### 2.1 图块分类（生成器里的唯一事实源）

| 分组 | tile id | 高度 | 用途 |
|---|---|---|---|
| 泥土变体 | 0–21, 25, 26 | 2 | 01 规则随机输出 |
| 草地变体 | 22, 23, 24, 37–40 | 2 | 01 规则随机输出 |
| 灌木/花丛整块 | 27–36, 41, 43 | 2 | 02 规则按概率替换草地 |
| **浅水** | **110** 平面、**111–119** 定向岸线、120 浪花 | 1（120 为 2） | 01 + 03 规则 |
| 深水 | 99–107 | 0 | 01 规则随机输出 |
| 深水（高水位，备用） | 88–96 | 1 | 暂未接入（与浅水同高的深色水，做"深水台地"时可用） |
| 陆地装饰 | 44–47 花、48–52 木/桩、53–67 石 | 2 | 06 规则随机摆放（放在 Props 层） |
| 水中礁石/冰岩 | 68–81 | 0 | 07/08 规则随机摆放（**放深水**，泡沫底座是浅色） |
| 雪粒/水花点 | 82–85 | 0 | 07 规则在深水上点缀（官方深水场景里的白色小点） |
| 贴地草地 | 42 | 0 | 预留（height=0 的草地，做"坑底/水底草"时可用） |
| 空白格 | 86, 87, 97, 98, 108, 109 | — | 图集里本就透明，不用 |

分类写在 `tiled_pipeline.py` 顶部的 `T_*` 常量里。**改分类只改这里，然后重新生成**，
不要手工去 `terrain.tsx` 里改 tile 属性。

### 2.2 浅水岸线泡沫是**定向**的（上一版最大的错误）

最后一排不是"冰"，而是浅水的**定向岸边图块**：泡沫画在菱形的某几条边上，对应水格的
4 个邻格里哪些是陆地。方向按等距 2:1 网格换算（`row/col` 方向与画面斜边的关系）：

| 邻格陆地方向 | 泡沫所在边 | tile |
|---|---|---|
| N `(0,-1)` | 右上边 | 111 |
| W `(-1,0)` | 左上边 | 112 |
| E `(1,0)` | 右下边 | 113 |
| S `(0,1)` | 左下边 | 114 |
| N + W | 上两条边 | 115 |
| S + E | 下两条边 | 116 |
| W + S | 左两条边 | 117 |
| N + E | 右两条边 | 118 |
| 三面 / 四面 / 对边 | 整圈泡沫 | 119（兜底） |
| 没有陆地邻居 | 无泡沫 | 110 |

![岸线方向测试](_wip/tiled-map/shore_single.png)

（单格陆地在浅水中央：四块水格分别应该用 111/112/113/114，泡沫拼成一圈；
这正是 `03_shore_foam.tmx` 要自动做的事。）

---

## 3. 三个图层（工作地图约定）

`maps/demo_concept.tmx` / `demo.tmx` 里只有三层，名字和顺序是规则的一部分：

| 层 | 谁写 | 内容 | 导出时 |
|---|---|---|---|
| `Ground` | 01/02/03 规则 | 地形美术图块 | 可见 |
| `Concept` | **人** | 4 种概念图块（半透明菱形，带 D/G/W/F 字母，高度也画出来了） | `demo.tmx` 里设为隐藏 |
| `Props` | 06/07 规则 | 装饰/礁石（透明背景） | 可见 |

- `Concept` 层在 `demo.tmx` 里 `visible="0"`：Bevy 不渲染它，只渲染生成结果。
- 回 Tiled 改地图时，先把 `Concept` 层点回可见（隐藏层不能编辑），画完再隐藏。
- 概念图块是半透明的（`concept.tsx` + `concept_tiles.png`），叠在 `Ground` 上面也能看见
  下面的生成效果；图层 opacity 固定 0.55，可在 Tiled 里调。
- 概念图块的字母/颜色：`D` 泥土（棕）、`G` 草地（绿）、`W` 浅水（亮蓝）、
  `F` 深水（深蓝，f = 深水/foredeep 的占位字母）。

**为什么单独一层 Concept 而不是原地替换**：`Concept` 是稳定输入，`Ground/Props` 是
可重算输出。这样重复 `AutoMap` 的结果只取决于 Concept + 随机种子，不会一层层叠加；
而且概念层天然就是以后 Rust 生成器的输出接口（生成器只要填 Concept 层）。

---

## 4. 规则集（Tiled Automapping）

### 4.1 文件

```text
assets/tiled/
├── ember-echo.tiled-project     # 项目属性 "Automapping rules" = rules/rules.txt
├── terrain.tsx                  # 121 块地形（image 指向 ../spritesheet.png）
├── concept.tsx / concept_tiles.png   # 4 块概念图块（D/G/W/F）
├── special.tsx / special_tiles.png   # Automapping 特殊图块（只用到 Empty）
├── rules/
│   ├── rules.txt                # 规则清单，Tiled 按顺序应用
│   ├── 01_ground_variants.tmx
│   ├── 02_grass_bushes.tmx
│   ├── 03_shore_foam.tmx
│   ├── 05_clear_props.tmx
│   ├── 06_props_land.tmx
│   ├── 07_props_water.tmx
│   └── 08_props_shore_rocks.tmx
└── maps/
    ├── demo_concept.tmx         # 只有 Concept 层（人画的输入）
    └── demo.tmx                 # 生成后的成品（Bevy 加载这个）
```

### 4.2 每条规则做了什么

| # | 输入（`input_Concept`） | 输出 | 关键属性 |
|---|---|---|---|
| 01 | 单格：泥土/草地/浅水/深水（4 条规则） | `outputN_Ground`：对应分组的全部变体（浅水先铺 110） | `DeleteTiles=true`（Ground 每次重算） |
| 02 | 单格：草地 | `outputN_Ground`：灌木/花丛整块 | `Probability=0.12` |
| 03 | 单格浅水 + 对应方向的邻格是陆地（泥土/草地都算） | 中心格换成 111–119 / 110 | 15 条规则，见 §4.3 |
| 05 | 单格：任意概念图块（4 层同格 = 四选一） | `output_Props`：Empty（空格） | 无（必中，负责清空装饰） |
| 06 | 单格：草地或泥土 | `outputN_Props`：花/木/石（花权重最高） | `Probability=0.12` |
| 07 | 单格：深水 | `outputN_Props`：水中礁石 + 雪粒点 | `Probability=0.08` |
| 08 | 单格深水 + 对应方向邻格是陆地 | 该格 `outputN_Props`：礁石（68–81，自带泡沫底座） | `Probability=0.45`，4 条方向规则 |

用到的 Automapping 语义（都在官方文档里，没有自创）：

- `input_<层名>` / `output<索引>_<层名>`：同名 input/output 指向工作地图里同名的层；
  `output1..N_` 是**随机候选**，每次匹配随机选一个索引的输出。
- 多层同名 `input_Concept`（同索引）= **同一格可以是这些图块中的任意一个**。06 就是靠
  两层同格（草地/泥土）实现"陆地都吃这条规则"。
- 规则地图的 map 属性：`DeleteTiles` 先清空该规则覆盖区域的输出层再写（保证重跑不叠加）；
  `Probability` 是**规则是否生效**的概率（控制密度），不是"选哪个输出"的权重。
- 规则地图之间按 `rules.txt` 顺序应用，后一个文件能看到前一个文件的输出。

### 4.3 岸线规则怎么写（15 条，顺序即覆盖顺序）

`03_shore_foam.tmx` 里每条规则 = 「中心是浅水 + 某些方向的邻格是陆地」。
**只写"至少这些方向是陆地"，不写否定条件**；规则在规则地图里按 Y 从小到大应用，
后面的输出覆盖前面的，所以按"越具体越靠后"排：

```text
1 条  0 面陆地        -> 110（平面）
4 条  1 面陆地        -> 111/112/113/114
4 条  2 面相邻陆地    -> 115/116/117/118
2 条  2 面相对陆地    -> 119（兜底）
4 条  3 面陆地        -> 119（兜底）
```

某格同时满足多条时（比如 N、E 都是陆地），后应用的"N+E"规则覆盖前面单边规则，
结果正确；三面/四面虽然没有专用图块，统一兜底成"整圈泡沫"的 119，观感可以接受。

**深水没有定向过渡图块**：深水（height 0）与陆地（height 2）之间是 8px 悬崖。官方第 3 张
截图的做法是**在贴岸的深水格里摆礁石 68–81**（它们自带浅色泡沫底座），把崖脚盖住，
于是远看是一圈白沫、近看是石头。`08_props_shore_rocks.tmx` 就是这件事：深水格贴着
泥土/草地时，按 45% 概率随机放一块礁石。浅水岸线走 03 的 111–119，深水岸线走 08 的礁石，
两种处理不要混用。

### 4.4 规则地图的排版约定（改规则时必须遵守）

Tiled 把**8 邻接连通**的 input/output 图块算作同一条规则，所以：

- 每条规则占一个区块，**竖向间距 4 格**、横向以 `x=1` 为中心（宽 3 格）；
- 多格规则（03）的邻格只允许在 `(±1, 0)` / `(0, ±1)`；
- 生成器里 `RuleMap.check_layout()` 会在生成时自检"不同规则是否 8 邻接"，粘连直接报错；
- 不要手工在 Tiled 里拖规则图块，改 `tiled_pipeline.py` 重新生成更安全
  （生成器用同一套常量同时产出规则地图和 `demo.tmx` 的参考结果）。

### 4.5 特殊图块：只在"清空装饰"这一处用 Empty

官方规则地图常用 "Automapping Rules Tileset" 的 Empty/Ignore/Other 图块做清理和通配。
本管线只在 `05_clear_props.tmx` 用一次 **Empty**：输入是"任意概念图块"，输出是
`Props` 层的空格，等价于"每次 AutoMap 先把装饰层清干净"。

- Empty 图块来自自己的 `special.tsx`（tile 属性 `MatchType="Empty"`），不依赖官方内置图块集，
  规则地图里用 `firstgid=5` 引用。
- **为什么把清理单独拆成一条必中规则**：06/07 是概率规则，只负责"放"。如果它们同时负责清理，
  重跑 AutoMap 时没被抽中的格子会保留旧装饰，装饰密度会一轮轮累积；拆开后每次结果只取决于
  本轮随机，可以放心反复按 `AutoMap`。
- 其余"通配"需求（同一格接受多种图块）用"多层同名 `input_Concept` 放在同一格"表达，
  不需要 Ignore/Other。

---

## 5. 操作流程（在 Tiled 里）

1. 打开项目：`File > Open Project...` 选 `data/tiled/ember-echo.tiled-project`
   （项目属性里的 Automapping rules 已经指到 `rules/rules.txt`）。
2. 打开 `maps/demo_concept.tmx`，选中 `Concept` 层，用 4 种概念图块画地形：
   - `D` = 泥土（外圈/道路）、`G` = 草地（主体）、`W` = 浅水（池塘/河/环岛浅滩）、
     `F` = 深水（外海/深渊，画面里比浅水低一级）。
3. `Map > AutoMap`（菜单项；快捷键以本机 Tiled 显示为准）应用全部规则。
4. 检查结果：`Ground`/`Props` 层应该被填满；水面和陆地的交界处应出现定向泡沫；
   不满意就改 Concept 再 AutoMap 一次。
5. 想看成品的干净画面：隐藏 `Concept` 层。
6. 另存为 `maps/demo.tmx`（保持 `Concept` 隐藏），Bevy 加载的永远是这个文件。
7. **想手工补装饰**（官方截图里的岩石堆、倒木摆法）：先选中 `Props` 层，点锁定图标再
   AutoMap——Tiled 1.10+ 的 Automapping 不会修改锁定层，`05_clear_props` 也会跳过它；
   想要"规则重算装饰"时再解锁。

> **注意**：Automapping 只在 Tiled GUI 内可用（没有命令行/无头模式，官方论坛确认过）。
> 批量处理只能用 Tiled 的脚本扩展 `tiled.trigger("AutoMap")`，仍需 GUI 窗口。

---

## 6. 生成 / 验证命令

```powershell
# 1) 重新生成整套 Tiled 资产（改图块分类、规则、密度后跑这个）
python tools/tiled_pipeline.py

# 2) 无头渲染验证（Tiled 自带光栅化器，不打开 GUI 就能检查 tmx 是否合法/效果如何）
New-Item -ItemType Directory -Force tmp | Out-Null
& 'C:\Program Files\Tiled\tmxrasterizer.exe' -s 3 `
  data/tiled/maps/demo_concept.tmx tmp/demo_concept.png
& 'C:\Program Files\Tiled\tmxrasterizer.exe' -s 3 `
  data/tiled/maps/demo.tmx tmp/demo_generated.png

# 3) 跑主游戏的等距渲染（窗口里应看到岛图）
cargo run -p app -- --map island_shallow
```

`tiled_pipeline.py` 里有一份**参考 Automapping 实现**（`apply_rules_reference`）：它按同样的
规则顺序生成 `demo.tmx`。作用是在没有 Tiled GUI 的环境里也能出图、在 CI 里也能验证规则
数据结构；**它只覆盖本管线用到的语义**，最终效果以 Tiled 的 AutoMap 为准。

生成后效果（20×20 样板：陆地 + 浅水环 + 外圈深水 + 内陆池塘 + 一格宽缺口，3 倍放大）：

| 概念层（人画） | 生成结果 |
|---|---|
| ![concept](_wip/tiled-map/demo_concept.png) | ![generated](_wip/tiled-map/demo_generated.png) |

### 6.1 三个官方标准用法（示例地图 + 对照）

`assets/tiled/maps/` 里另有三张示例，分别复刻官方 itch 页三张场景截图的用法：

| 示例地图 | 对应的官方用法 |
|---|---|
| `example_01_plateau.tmx` | 泥土高原（四周是空）+ 内部草地 + 浅水池塘 |
| `example_02_island_shallow.tmx` | 小岛整块泡在浅水里，岸线走 03 的定向泡沫 |
| `example_03_island_deep.tmx` | 小岛直接泡在深水里，贴岸礁石环走 08 |

同比例对照（官方截图都是 5× 像素，左边官方、右边规则生成）：

![高原 + 池塘对照](_wip/tiled-map/compare_01_plateau.png)

![浅水小岛对照](_wip/tiled-map/compare_02_island_shallow.png)

![深水小岛对照](_wip/tiled-map/compare_03_island_deep.png)

结论：**高度层级、水面层级、岸线泡沫/礁石环的位置和官方一致**。官方图里的岩石堆、
倒木、多级台地是手工摆的装饰（或手工分层），不在这套规则里——需要时按 §5 第 7 步
锁定 `Props` 层后手补。（官方截图来自 itch 页面，作者 scrabling，CC BY 4.0。）

---

## 7. Bevy 侧（历史 demo，已删除）

> **2026-12-05**：`crates/test_tiled` 已删除，下面的 `bevy_ecs_tiled`/`bevy_tweening` demo 代码
> 仅作历史参考。当前主游戏等距渲染见 `crates/app-render/src/iso_terrain.rs` + `lib.rs`。

`crates/test_tiled/src/` 按职责拆成四个插件：`map`（地图加载 + 格子 ↔ 世界坐标）、`character`
（角色资产 / 实体层级 / 帧动画）、`movement`（按格移动）、`controller`（键盘输入 + 自动演示）；
`main.rs` 只做 App 组装。系统按 `DemoSet::{Input, Intent, CastIntent, Completion, Sync}` 排序。

```rust
app.add_plugins(DefaultPlugins.set(ImagePlugin::default_nearest()))
   .add_plugins(TiledPlugin::default())
   .add_plugins(TweeningPlugin);

commands.spawn((
    TiledMap(asset_server.load("tiled/maps/demo.tmx")),
    TilemapAnchor::Center,
    // 等距地图必须：y_sort + chunk 高度为 1 格（块内不排序，高度>1 会错序）
    TilemapRenderSettings { render_chunk_size: UVec2::new(64, 1), y_sort: true },
));
```

- `bevy_ecs_tiled` 0.15.x 对应 Bevy 0.20；`tiled` crate 负责解析，`bevy_ecs_tilemap` 负责渲染。
- **等距地图必须开 `y_sort`**，且 **chunk 高度必须是 1 格**（排序以 chunk 为单位，高度 > 1 会错序）。
  实测不开时：后面行的侧面会盖住前面行的顶面，整片地形看起来像"横条纹"；diag 验证里 6×6 全泥土地图最明显。
  chunk 宽度只影响 draw call 数量（`(1,1)` / `(2,1)` / `(64,1)` 渲染完全一致，20×20 地图分别是 400/200/20 个 chunk），
  官方示例取 `(64, 1)`。
- tileset 里的 `<grid orientation="isometric">` 只影响 Tiled 编辑器；Bevy 的等距几何由**地图**的
  `orientation/tilewidth/tileheight` 决定（插件 FAQ 里"不支持等距 tileset"指的是 tile 形状/UV 假设，
  我们这种"正交 32×32 图块贴到等距地图"的用法是正常的）。
- 资源路径：`.tmx` 在 `assets/tiled/maps/`，`.tsx` 在 `assets/tiled/`，图集在
  `assets/spritesheet.png`；`.tsx` 里写 `../spritesheet.png`，插件按"相对 tmx/tsx 的父目录"
  解析后交给 AssetServer，能正常读到（**这个相对路径约定不要在 Tiled 里改成绝对路径**）。
- 高度是**画在图块里的**，插件只管按格子贴图；不需要额外的 z 偏移或高度逻辑。
- 运行时 `Concept` 层是隐藏的，Bevy 不会渲染它；如果以后要读概念层做逻辑（碰撞/寻路），
  在 `MapCreated` 事件里用 `TiledMapStorage` 拿层和 tile 数据即可。
- 角色的**位移和帧动画都由 `bevy_tweening` 0.17 驱动**：位移用 `Tween<Transform>` +
  `TransformPositionLens`（0.22s/格），帧动画用自定义 `Lens<Sprite>`（按播放比例取整选帧；
  Idle/Walk 用 `RepeatCount::Infinite` 循环，Cast 播一次、由 `AnimCompletedEvent` 收尾）。
  `bevy_tweening` 每个实体只能挂一个 `TweenAnim`（一个动画实例只针对一个目标组件），
  所以角色拆成「根节点（位移写 `Transform`）+ 精灵子实体（帧动画写 `Sprite`）」两个实体。
- **三个「2 倍」要分清**：① 素材适配 `MAP_SCALE = 2`（32px 图块 → 64px 世界像素，坐标要乘 2）；
  ② 屏幕整体大小由相机 `Projection.scale` 控制（默认 0.5 = 屏幕上再放大 2×；`-`/`=` 或 Z/X 实时调，
  调回 1× 就是总览）；③ 角色 `scale = 1.0`（1:1 像素、本体 1 格高）。相机 zoom 只影响显示，
  **不影响世界坐标和移动逻辑**。
- **地图放大 2 倍适配角色**：图块是 32px 美术、角色帧 128px / 本体 64px，所以给地图根实体加
  `Transform::from_scale(2.0)`（32px 图块 → 64px 世界像素）。渲染层里 chunk 世界变换 =
  地图根变换 × 平移(anchor 偏移) × 格子局部变换，anchor 偏移会跟着一起放大，因此
  **格子 → 世界坐标要乘同一个系数**：`tile_world = center_in_world(...) * MAP_SCALE`。
  漏乘就会「角色差半张图 / 只走半格」。
- **调试叠加层**（`G` 开关）：`Gizmos` 画每格等距菱形边框 + 每格 `Text2d` 标签（Tiled 坐标），
  左下角 HUD 常显角色当前格的 bevy `TilePos`、Tiled 坐标与当前 zoom。bevy 的 `TilePos.y`
  与 Tiled 的 y 是翻转的（`bevy_y = 高度 - 1 - tiled_y`），对照时看标签的 Tiled 坐标；
  坐标换算正确时菱形边框正好压在地图图块边界上。

### 7.1 8 方向角色演示（`assets/characters/`）

- 素材：smallscaleint 的 HD 8 方向角色包，`Idle / Walk / CastSpell` 各一张 1920×1024 图集
  （15 列 × 8 行、帧 128×128），行序 **E/SE/S/SW/W/NW/N/NE**（逐帧 PNG 比对得出）。
  完整包（9 角色 × 29~30 动作，267 张 sheet，约 189MB）由
  `tools/import_character_pack.py` 从 `tield/Spritesheets/With shadow` 导入到
  `assets/characters/pack/`（`.gitignore` 里不入库；演示走路只需入库的 `3wizard` 三张）。
- 角色是独立 `Sprite`，**按格移动**：`WASD/方向键` 每次按键走一格（8 邻域，0.22s 插值过去），
  `空格/J` 施法，`Tab` 切自动演示，`[`/`]` 调角色缩放；按住方向键不会连续走。
- **角色/动作查看器**（`viewer.rs` + `ui.rs`，`V`）：扫描 `assets/characters/pack/` 得到角色→动作列表，
  按需加载当前 sheet（一次一张，1920×1024、15×8 帧）；右侧 UI 面板（以及 `1..9`、`,`/`.`、`↑/↓`、`P`）
  选 角色 / 动作 / 方向 / 速度 / 播放暂停。查看器激活时精灵打上 `ViewerSprite` 标记，演示动画系统跳过，
  移动/施法/自动演示暂停；退出后 `AnimationState` 标脏、下一帧恢复演示动画。
- **尺寸/像素**：帧 128×128、本体约 64×64（帧中间是动画留白）。地图图块 32px 美术按
  `MAP_SCALE = 2.0` 放大成 64px 世界像素渲染，所以角色 `scale = 1.0` 时**本体 ≈ 1 格高、
  帧 = 2×2 格**；角色美术像素 = 1 世界像素，地图像素被放大 2 倍，角色看起来更细腻。
  `[`/`]` 可调角色缩放（0.5 → 半格高）。
- **脚底对齐（结构对齐，不猜影子）**：128×128 帧切成 4×4 个 32px 小格，取中间 4 格里的
  下方两格（帧坐标 x∈[32,96)、y∈[64,96)，共 64×32）作为脚底 footprint——它正好是一个地图砖块的
  bbox（等距 64×32 菱形）。`SPRITE_ANCHOR = (64, 80)` 是这个矩形的中心，放置时让该中心对齐
  当前格中心。按 `H` 画出结构框核对：黄=128 帧框、灰=4×4 小格、洋红=中间 4 格、青=脚底两格、
  红=当前砖块菱形；菱形内切于青色框即为对齐。
- 目前只做表现层：角色 z 高于地图（不做 y-sort 遮挡）、不接碰撞/寻路（可以走到水里）。

| 行走 | 施法（CastSpell 带火焰） |
|---|---|
| ![walk](_wip/character-demo/walk.png) | ![cast](_wip/character-demo/cast.png) |

---

## 8. 已知限制与后续

| # | 限制 | 现在的处理 | 后续 |
|---|---|---|---|
| 1 | 美术只有 3 级高度（2/1/0，每级 8px） | 陆地 2、浅水 1、深水 0 | 空间模型的 height 0..3 需要新美术或按 8px 校准；88–96 可做"深水台地" |
| 2 | 深水没有定向过渡图块 | 深水贴岸靠 08 摆 68–81 礁石（自带泡沫底座）盖住崖脚 | 想要连续白沫就加更多礁石密度/规则，或让美术补深水岸线 |
| 3 | 120（浪花整块）语义未确认 | **不自动放置**，只标注为 `role=wave` | 确认后可作为浅水/瀑布边的概率装饰（`wave_rules()` 里留了实现） |
| 4 | 官方场景里的"多级台地" | 规则只生成单层地形，台地要靠手工分层（每层 y 偏移 8px） | 若以后要做高度 0..3 的立体地形，需要"分层 + 每层概念层"的约定 |
| 5 | Tiled AutoMap 结果随机且不可复现 | 接受；样板图固定用参考实现生成 | 若要可复现：规则里少用随机索引，或未来下沉到 Rust 生成器（自己控制 RNG） |
| 6 | 规则地图由脚本生成 | 改分类/规则去改 `tiled_pipeline.py` | 若以后改成手工维护，删掉生成器里的规则部分并去掉"重新生成"步骤 |
| 7 | Automapping 无头不可用 | 用 `tmxrasterizer` 只做"加载是否合法"的验证 | 批量生成要么 GUI 脚本，要么 Rust 侧实现 |
| 8 | 屋顶/墙/道具等对象层 | 尚未接入（本图集只有地形+自然装饰） | 建筑/可交互物件走独立的 object 层与 `user_properties` |
| 9 | 仓库根目录旧的 `tield/` 实验项目 | 已被 `assets/tiled/` 取代，可删除 | 删之前确认没有别的引用 |

**下一步（按优先级）**：

1. 在 Tiled 里用 20×20 以外的尺寸（60×60/100×100）验证规则性能与观感。
2. 加"道路/河流"概念图块与规则（线状地形需要更多邻域规则；河道可以用浅水概念直接画）。
3. 决定是否把规则下沉到 Rust：若做运行时生成，Rust 只填 `Concept` 层，规则用查表实现，
   并用 `demo.tmx` 做回归对照。

---

## 9. 验收清单

- [ ] `ember-echo.tiled-project` 能打开，`Map > AutoMap` 不报错。
- [ ] 清空 `Ground`/`Props` 后连续 AutoMap 两次，结果**不会叠加**（01 的 `DeleteTiles` +
      05 的清空规则生效；装饰密度应保持一致量级，而不是越跑越多）。
- [ ] 水陆交界处泡沫朝向正确（陆地在水格北/西/东/南侧 → 泡沫在对应斜边）；
      被陆地包围的池塘是整圈泡沫；浅水与深水交界是浅水台地的 4px 台阶。
- [ ] 深水贴岸的格子出现"礁石环"（08 规则，礁石自带泡沫底座）。
- [ ] 灌木只长在草地；陆地装饰不落在水里；水中礁石只在深水。
- [ ] `tmxrasterizer` 渲染 `demo.tmx` 与三张 `example_*.tmx` 全部通过（退出码 0）。
- [ ] `cargo run -p app -- --map island_shallow` 窗口里能看到等距地图，像素无模糊（`default_nearest`）。
- [ ] `cargo fmt --check` / `cargo clippy --workspace --all-targets -- -D warnings` 通过。

---

## 10. 外部素材接入（2026-12-05）

等距 demo（`test_tiled`）已删除；主游戏只保留等距瓦片渲染、骑士 HD 与部分 Boss 立绘。
critters / 低多边形暂存。素材来源/许可/入库范围统一记录在 [`data/ASSETS.md`](../../data/ASSETS.md)。

- 等距瓦片：`data/spritesheet.png` 与外部 `isometric tileset/spritesheet.png` **sha256 一致**，
  不需要重复入库；分隔图块只是同一图集的源文件，Tiled 管线继续用 352×352 合并图集。
- critters：`data/critters/`，4 方向待机/移动帧；暂存，等距 demo 已删除。
- 低多边形：只取 `data/low_poly_blocks/50x50/`（231 个）；1024/16×16/angled 全套未入库。
- Spell 怪物：`data/spell_of_mastery/monsters/`（CC BY 4.0）；随包没有 manifest，
  只按实测的 128px 网格取第一行待机帧。

新增/替换素材时同步更新 `data/ASSETS.md` 与上表，不要只改代码路径。
