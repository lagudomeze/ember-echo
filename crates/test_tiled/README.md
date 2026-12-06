# test_tiled

等距地图 + Tiled 规则集 + 8 方向角色的试验 crate，**不参与正式玩法**。目的：

1. 验证「Tiled 里画概念地形 → Automapping 规则集自动铺图 → 导出 TMX → Bevy 加载」这条管线；
2. 给后续地图生成（M2+）留一份可复制的资产/规则样板；
3. 用 8 方向角色包验证「等距地图 + 带高度图块 + 角色行走/攻击」的表现层效果。

## 目录

| 路径 | 作用 |
|---|---|
| **`data/spritesheet.png`**（仓库根） | 352×352 等距图集（11×11 个 32×32 图块），`terrain.tsx` 引用它 |
| **`data/tiled/`**（仓库根） | Tiled 项目：概念图块集、规则地图、样板地图（游戏共用资产根） |
| `tools/tiled_pipeline.py` | 生成 `data/tiled/` 下所有 tsx/tmx/规则（含布局自检 + 参考实现） |
| **`data/characters/3wizard/`**（仓库根） | 8 方向法师图集：`Idle / Walk / CastSpell`（128×128 帧，15 列 × 8 行）；正式游戏里用作玩家 HD 角色 |
| **`data/characters/knight/`**（仓库根） | 8 方向骑士图集，同规格 15×8 / 128px；demo 里按 `K` 切换 |
| **`data/critters/`**（仓库根） | 狼/鹿/野猪/獾的 4 方向待机/移动帧；等距场景环境展示 |
| **`data/spell_of_mastery/`**（仓库根） | 19 个 128px 网格怪物 sheet；环境展示与正式游戏 Boss 立绘 |
| **`data/low_poly_blocks/50x50/`**（仓库根） | 231 个 50×50 等距方块；demo 场景装饰 |
| `data/characters/pack/` | **本地导入**的完整角色包（9 角色 × 29~30 动作，约 189MB，**不入库**），查看器用 |
| `tools/import_character_pack.py` | 从 `tield/Spritesheets/With shadow` 导入完整角色包到 `data/characters/pack/` |
| `src/main.rs` | App 组装：插件、HUD、`DemoSet` 系统顺序 |
| `src/map.rs` | `MapPlugin`：地图加载、`MapGeometry`（格子 ↔ 世界坐标） |
| `src/character.rs` | `CharacterPlugin`：角色资产、实体层级、`bevy_tweening` 帧动画、`K` 切换法师/骑士 |
| `src/ambient.rs` | `AmbientPlugin`：critters、低多边形道具、Spell of Mastery 怪物的环境展示（不参与玩法） |
| `src/movement.rs` | `MovementPlugin`：按格移动（`Tween<Transform>`）、落格 |
| `src/controller.rs` | `ControllerPlugin`：键盘输入、自动演示（只产意图消息） |
| `src/viewer.rs` | `ViewerPlugin`：扫描角色包目录、按需加载 sheet、查看器模式 |
| `src/ui.rs` | `ViewerUiPlugin`：右侧查看器面板（角色/动作/方向/速度/播放） |

## 跑起来

```powershell
# 一次性：导入本地角色包（约 189MB，只有这个 demo 用；不提交到 git）
python crates/test_tiled/tools/import_character_pack.py

cargo run -p test_tiled
```

> 资产根由 `src/main.rs` 的 `AssetPlugin.file_path` 显式指向仓库 `data/`，
> 与正式 `app` 一致；不依赖 `crates/test_tiled/assets/`。

窗口里是 20×20 的等距小岛 + 一个按格走路的法师。默认自动演示，也可以自己操作：

| 按键 | 作用 |
|---|---|
| `WASD` / 方向键 | **按一下走一格**（8 邻域；按住不放不会连续走；手动操作会自动关掉自动演示） |
| `空格` / `J` | 施法攻击（播完整段 CastSpell，期间不能走） |
| `K` | 切换玩家外观：WIZARD（3wizard）/ KNIGHT（knight） |
| `Tab` | 自动演示 开 / 关 |
| `[` / `]` | 角色缩放（0.25 一档；默认 1.0 = 原生像素，本体约 1 格高） |
| `-` / `=`（也可 `Z` / `X`） | 相机 zoom（默认 2× 放大；调到 1× 可看整张地图） |
| `G` | 开关格子调试叠加层（每格边框 + 坐标标签；左下角常显角色当前格 + 当前 zoom） |
| `H` | 开关 sprite 结构框（128 帧 / 4×4 小格 / 中间 4 格 / 脚底两格 / 当前砖块菱形） |
| `V` | 开关**角色/动作查看器**（右侧 UI 面板；激活时禁用移动/施法/自动演示） |
| `1`~`9` | 查看器里直接选第 N 个角色 |
| `,` / `.`（或 ←/→） | 查看器里切上一个 / 下一个动作 |
| `↑` / `↓` | 查看器里切 8 个方向 |
| `P` | 查看器里播放 / 暂停 |

移动是**格子制**的：每次按键把角色从当前 `TilePos` 挪到 8 邻域之一，用 0.22s 插值过去，
落地时脚底正好落在目标格的菱形中心（世界坐标用 `TilePos::center_in_world` + `TilemapAnchor::Center` 算，
再乘地图放大系数，见下）。

## 环境展示（`src/ambient.rs`）

等距地图上额外摆了三类**不参与玩法**的展示物，用来验证外部素材进仓库后能正确加载：

| 类型 | 素材 | 位置 | 动画 |
|---|---|---|---|
| critters | `data/critters/` 狼 / 鹿 / 野猪 / 獾 | 四象限各一只 | 待机（狼 4 帧 / 鹿 24 帧 / 獾 22 帧 / 野猪 7 帧） |
| 低多边形道具 | `data/low_poly_blocks/50x50/` 6 个 | 地图边缘 | 静态 |
| Spell 怪物 | `data/spell_of_mastery/monsters/` golem / ifrit / wraith | 地图边缘 | 128px 网格第一行前 6 帧 |

素材来源与许可见 [`data/ASSETS.md`](../../data/ASSETS.md)。这些实体只在地图几何就绪后生成一次，
系统顺序为 `DemoSet::Input`（生成）→ `DemoSet::Sync`（推进图集/逐帧动画）。

> **这些等距素材只属于本 crate 的 demo**：正式游戏是 voxel / 2.5D 俯视，不使用等距瓦片，
> 也不使用 critters。正式游戏只接入了 top-down 的 HD 骑士与 Spell 怪物 Boss 立绘。

## 实现结构（ECS / bevy_tweening）

按职责拆成四个 `Plugin`，系统用 `DemoSet` 排序：
`Input`（读输入/自动演示）→ `Intent`（起位移 tween）→ `CastIntent`（起施法）→ `AnimationUpdate`（tween 推进）→
`Completion`（tween 完成收尾）→ `Sync`（同步精灵偏移与帧动画）。

- **三个「2 倍」要分清**：① 素材适配 MAP_SCALE = 2（32px 图块 → 64px 世界像素，坐标要乘 2）；
  ② 屏幕整体大小 DEFAULT_CAMERA_SCALE = 0.5（相机 zoom 2×，只看得到地图中间；-/= 可调，
  调回 1× 是总览）；③ 角色 scale = 1.0（1:1 像素、本体 1 格高，[/] 可调）。
  相机 zoom 只影响屏幕显示，**不影响世界坐标/移动逻辑**。
- **地图放大 2 倍**：图块是 32px 美术、角色帧 128px / 本体 64px，为了适配，把地图根实体的
  `Transform` 缩放 `MAP_SCALE = 2.0`（32px 图块 → 64px 世界像素），相机 `scale = 0.5 * MAP_SCALE = 1.0`
  保持原来的屏幕视野。**坐标换算必须同步乘这个系数**：
  `tile_world = center_in_world(...) * MAP_SCALE`（`center_in_world` 返回的是地图局部坐标，
  含 `TilemapAnchor::Center` 偏移；地图实体缩放时渲染层会把 anchor 偏移一起放大，所以直接乘即可）。
  漏掉这一步就会「角色只走到半格 / 和地图错开半张图」。
- **位移动画**：`Tween<Transform>` + `TransformPositionLens`，每格 0.22s；完成事件把逻辑格子落到目标格。
- **帧动画**：自定义 `Lens<Sprite>` 按播放比例取整选帧（图集 index = `row * 15 + frame`）；
  Idle/Walk 用 `RepeatCount::Infinite` 循环，Cast 播一次，靠 `AnimCompletedEvent` 收尾。
- **实体层级**：根节点（`Character`，逻辑格子/朝向/缩放）挂子实体（`CharacterSprite`，真正渲染 `Sprite`）。
  因为 `bevy_tweening` 每个实体只能挂一个 `TweenAnim`，位移要写 `Transform`、帧动画要写 `Sprite`，
  拆成父子两个实体后两个 tween 可以同时跑；脚底锚点偏移放在子实体的 `Transform` 上。
- 输入/自动演示只写意图消息（`MoveRequest` / `CastRequest`），起步、落格、施法状态机都在 ECS 系统里，
  手动操作和自动演示走完全相同的规则。
- **角色/动作查看器**（`src/viewer.rs` + `src/ui.rs`，`V` 开关）：
  启动时扫描 `data/characters/pack/` 得到「9 角色 × 29~30 动作」目录；
  没有 pack 时回退到已入库的 `characters/3wizard` + `characters/knight`（各 3 个动作）；
  选中项变化时按需加载对应 sheet（1920×1024、15×8 帧），一次只把当前一张图放显存；
  右侧 UI 面板可点选 角色 / 动作 / 8 方向 / 速度（0.25x~2x）/ 播放暂停，
  也支持键盘（`1..9`、`,` `.`、`↑` `↓`、`P`）。查看器激活时精灵由 `ViewerSprite` 标记接管，
  移动/施法/自动演示暂停；按 `V` 或面板 `BACK TO DEMO` 退出，演示动画会自动恢复。
- **调试叠加层**（`src/debug_overlay.rs`，`G` 开关）：用 `Gizmos` 画每格等距菱形边框、用 400 个
  `Text2d` 在每格中心标 **Tiled 坐标** `x,y`；左下角 HUD 常显角色当前格的 bevy `TilePos` 与 Tiled 坐标。
  用来核对「格子 ↔ 世界坐标」：如果坐标换算错了，边框/标签会和地图图块对不上。
  注意 bevy 的 `TilePos.y` 是**翻转**的（`tiled_y = 地图高度 - 1 - bevy_y`，bevy_ecs_tiled 的约定），
  所以看标签请以 Tiled 坐标为准（和 Tiled 编辑器一致）。叠加层默认关（`G`/`H` 打开）。

| 调试叠加层（每格边框 + Tiled 坐标） | 角色 sprite 帧边框（H） |
|---|---|
| ![overlay](../../docs/design/_wip/character-demo/overlay.png) | ![sprite frame](../../docs/design/_wip/character-demo/sprite_frame.png) |

| 行走 | 施法 |
|---|---|
| ![walk](../../docs/design/_wip/character-demo/walk.png) | ![cast](../../docs/design/_wip/character-demo/cast.png) |

## 角色素材说明

- 来源：smallscaleint 的 *HD 8 Directional Top Down Character Pack 1*（用户本地素材，见 `tield/Spritesheets/`）。
- **完整包导入**：`tools/import_character_pack.py` 把 `tield/Spritesheets/With shadow/<角色>/*.png` 复制到
  `data/characters/pack/`（9 角色、267 个 sheet、约 189MB）。该目录在 `.gitignore` 里（体积太大不入库），
  换机器跑查看器前重新执行一次导入即可；只跑「走路演示」不需要它（`3wizard` 三张图已入库）。
- 图集布局：每张 1920×1024 = **15 列 × 8 行**，帧 128×128（官方说明也是 128×128）；实测行序为
  `E / SE / S / SW / W / NW / N / NE`（顺时针，0 = 东），是把逐帧 PNG 与图集逐行做像素比对得到的。
  267 个 sheet 全部是 15×8，所以帧数统一 15。
- **尺寸/像素**：角色帧 128×128、本体约 64×64（帧中间，四周是动画留白）。地图图块是 32px 美术，
  按 `MAP_SCALE = 2.0` 放大成 64px 世界像素渲染，所以角色 `scale = 1.0` 时：
  **本体 ≈ 1 格高、帧 = 2×2 格**（一个格子的宽度正好是本体高度）。角色美术像素 = 1 世界像素，
  地图像素被放大 2 倍，因此角色看起来更细腻（HD 角色 + 放大后的 SD 地图）。
  `[` / `]` 可实时改角色缩放；`scale = 0.5` 时本体约半格高。
  ![scale comparison](../../docs/design/_wip/character-demo/scale_compare.png)
- **脚底对齐（结构对齐）**：128×128 帧切成 **4×4 个 32px 小格**；取**中间 4 格（中央 2×2）里的
  下方两格**（帧坐标 x∈[32,96)、y∈[64,96)，共 **64×32**）作为脚底 footprint——64×32 正好是
  一个地图砖块的 bbox（等距 64×32 菱形）。放置规则：让这个 64×32 矩形的中心（帧坐标
  `SPRITE_ANCHOR = (64, 80)`）对齐当前格中心，即 `sprite_center = feet + (anchor − 64) * scale`。
  不再按影子像素质心逐方向猜（影子在美术里各方向本身有偏移）；
  `H` 开关的结构框就是用来核对这件事的：
  **黄** = 128×128 帧框，**灰** = 4×4 小格，**洋红** = 中间 4 格（64×64），
  **青** = 脚底两格（64×32），**红** = 当前地图砖块的菱形——菱形正好内切于青色框 = 对齐。
- 角色是独立 `Sprite`（z 高于地图），暂时没有和地图做 y-sort 遮挡，也没有碰撞（可以走到水里）。

## 改地图 / 改规则

完整流程（概念层怎么画、规则怎么排、怎么验证）见
[`docs/design/Tiled等距地图流程-v1.md`](../../docs/design/Tiled等距地图流程-v1.md)。

## 重新生成资产

```powershell
python crates/test_tiled/tools/tiled_pipeline.py
```

改图块分类、规则参数（`.py` 顶部常量）后必须重跑，不要手工改 `data/tiled/` 下的生成物。

## Bevy 侧踩坑记录

1. **等距地图必须开 y-sort**：`TilemapRenderSettings { render_chunk_size: UVec2::new(64, 1), y_sort: true }`。
   不开的话前后遮挡顺序错乱，地形会被后面行的侧面盖住，看起来像"横条纹"。
   **chunk 高度必须是 1 格**（`y_sort` 以块为单位排序，高度 > 1 会错序）；宽度只影响 chunk 数量，
   官方示例是 `(64, 1)`。实测 `(1,1)` / `(2,1)` / `(64,1)` 渲染完全一致（20×20 地图分别 400 / 200 / 20 个 chunk）。
2. tileset 里的 `<grid orientation="isometric">` 只影响 Tiled 编辑器；Bevy 的等距几何由**地图**的
   `orientation/tilewidth/tileheight` 决定。
3. 图块高度画在美术里（陆地 2 级、浅水 1 级、深水 0 级，每级 8px），Bevy 只管按格子贴图。
4. **地图整体缩放时坐标要一起缩放**：`TilemapAnchor` 的偏移是渲染层在「地图局部坐标」里应用的
   （`chunk 世界变换 = 地图根变换 × 平移(anchor_offset) × 格子局部变换`），所以给地图根实体加
   `Transform::from_scale(2.0)` 后，渲染位置 = `2 × (center_in_world)`。角色/移动的目标坐标必须
   同样乘 2（`MapGeometry::tile_world`），否则差半张图；相机也要相应 `scale = 1.0` 才保持视野不变。
5. **bevy 的 `TilePos.y` 和 Tiled 的 y 是翻转的**（`bevy_y = 地图高度 - 1 - tiled_y`）：
   按 G 打开调试叠加层，标签显示 Tiled 坐标、左下角同时显示两种坐标，可直接和 Tiled 编辑器对照。
