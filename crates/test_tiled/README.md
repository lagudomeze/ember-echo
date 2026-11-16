# test_tiled

等距地图 + Tiled 规则集 + 8 方向角色的试验 crate，**不参与正式玩法**。目的：

1. 验证「Tiled 里画概念地形 → Automapping 规则集自动铺图 → 导出 TMX → Bevy 加载」这条管线；
2. 给后续地图生成（M2+）留一份可复制的资产/规则样板；
3. 用 8 方向角色包验证「等距地图 + 带高度图块 + 角色行走/攻击」的表现层效果。

## 目录

| 路径 | 作用 |
|---|---|
| `assets/spritesheet.png` | 352×352 等距图集（11×11 个 32×32 图块），`terrain.tsx` 引用它 |
| `assets/tiled/` | Tiled 项目：概念图块集、规则地图、样板地图 |
| `tools/tiled_pipeline.py` | 生成 `assets/tiled/` 下所有 tsx/tmx/规则（含布局自检 + 参考实现） |
| `assets/characters/3wizard/` | 8 方向角色图集：`Idle / Walk / CastSpell`（128×128 帧，15 列 × 8 行） |
| `src/main.rs` | App 组装：插件、HUD、`DemoSet` 系统顺序 |
| `src/map.rs` | `MapPlugin`：地图加载、`MapGeometry`（格子 ↔ 世界坐标） |
| `src/character.rs` | `CharacterPlugin`：角色资产、实体层级、`bevy_tweening` 帧动画 |
| `src/movement.rs` | `MovementPlugin`：按格移动（`Tween<Transform>`）、落格 |
| `src/controller.rs` | `ControllerPlugin`：键盘输入、自动演示（只产意图消息） |

## 跑起来

```powershell
cargo run -p test_tiled
```

窗口里是 20×20 的等距小岛 + 一个按格走路的法师。默认自动演示，也可以自己操作：

| 按键 | 作用 |
|---|---|
| `WASD` / 方向键 | **按一下走一格**（8 邻域；按住不放不会连续走；手动操作会自动关掉自动演示） |
| `空格` / `J` | 施法攻击（播完整段 CastSpell，期间不能走） |
| `Tab` | 自动演示 开 / 关 |
| `[` / `]` | 角色缩放（0.25 一档；默认 1.0 = 原生像素，角色约 2 格高） |

移动是**格子制**的：每次按键把角色从当前 `TilePos` 挪到 8 邻域之一，用 0.22s 插值过去，
落地时脚底正好落在目标格的菱形中心（世界坐标用 `TilePos::center_in_world` + `TilemapAnchor::Center` 算）。

## 实现结构（ECS / bevy_tweening）

按职责拆成四个 `Plugin`，系统用 `DemoSet` 排序：
`Input`（读输入/自动演示）→ `Intent`（起位移 tween）→ `CastIntent`（起施法）→ `AnimationUpdate`（tween 推进）→
`Completion`（tween 完成收尾）→ `Sync`（同步精灵偏移与帧动画）。

- **位移动画**：`Tween<Transform>` + `TransformPositionLens`，每格 0.22s；完成事件把逻辑格子落到目标格。
- **帧动画**：自定义 `Lens<Sprite>` 按播放比例取整选帧（图集 index = `row * 15 + frame`）；
  Idle/Walk 用 `RepeatCount::Infinite` 循环，Cast 播一次，靠 `AnimCompletedEvent` 收尾。
- **实体层级**：根节点（`Character`，逻辑格子/朝向/缩放）挂子实体（`CharacterSprite`，真正渲染 `Sprite`）。
  因为 `bevy_tweening` 每个实体只能挂一个 `TweenAnim`，位移要写 `Transform`、帧动画要写 `Sprite`，
  拆成父子两个实体后两个 tween 可以同时跑；脚底锚点偏移放在子实体的 `Transform` 上。
- 输入/自动演示只写意图消息（`MoveRequest` / `CastRequest`），起步、落格、施法状态机都在 ECS 系统里，
  手动操作和自动演示走完全相同的规则。

| 行走 | 施法 |
|---|---|
| ![walk](../../docs/design/_wip/character-demo/walk.png) | ![cast](../../docs/design/_wip/character-demo/cast.png) |

## 角色素材说明

- 来源：smallscaleint 的 *HD 8 Directional Top Down Character Pack 1*（用户本地素材，见 `tield/Spritesheets/`）。
- 图集布局：每张 1920×1024 = **15 列 × 8 行**，帧 128×128（官方说明也是 128×128）；实测行序为
  `E / SE / S / SW / W / NW / N / NE`（顺时针，0 = 东），是把逐帧 PNG 与图集逐行做像素比对得到的。
- **尺寸/像素**：帧 128×128 = 4×4 个 32px 图格，但角色**本体只有约 64×64**（帧中间，四周是动画留白）。
  地图图块是 32px、按 1 美术像素 = 1 世界像素贴图；角色默认 `scale = 1.0`（1 美术像素 = 1 世界像素），
  于是本体 ≈ 2 格高、角色像素和地图像素**一样大**（最锐利）。**缩放地图不会改变角色/格子的比例**，
  比例只由角色 scale 决定；想让角色 1 格高就按 `[` 调到 0.5（此时角色像素比地图细一倍）。
  ![scale comparison](../../docs/design/_wip/character-demo/scale_compare.png)
- **脚底对齐**：帧中心 (64,64) 并不是脚底。用的是「带阴影」图集，影子质心就是接地点，逐方向实测约在帧内
  `(60..73, 82..89)`（比帧中心低 18~25px）；`ANCHORS` 表存每个方向的影子质心，
  `anchor_translation()` 用 `sprite_pos = feet + (anchor - 64) * scale`（美术 y 向下、世界 y 向上）
  把「脚底世界坐标」换算成精灵中心，于是脚底 = 格子菱形中心，影子正好压在格子上。
  不按方向取锚点的话，切换方向时角色会上下“跳”（各方向影子位置差最多 ~7px）。
- 角色是独立 `Sprite`（z 高于地图），暂时没有和地图做 y-sort 遮挡，也没有碰撞（可以走到水里）。

## 改地图 / 改规则

完整流程（概念层怎么画、规则怎么排、怎么验证）见
[`docs/design/Tiled等距地图流程-v1.md`](../../docs/design/Tiled等距地图流程-v1.md)。

## 重新生成资产

```powershell
python crates/test_tiled/tools/tiled_pipeline.py
```

改图块分类、规则参数（`.py` 顶部常量）后必须重跑，不要手工改 `assets/tiled/` 下的生成物。

## Bevy 侧踩坑记录

1. **等距地图必须开 y-sort**：`TilemapRenderSettings { render_chunk_size: UVec2::new(64, 1), y_sort: true }`。
   不开的话前后遮挡顺序错乱，地形会被后面行的侧面盖住，看起来像"横条纹"。
   **chunk 高度必须是 1 格**（`y_sort` 以块为单位排序，高度 > 1 会错序）；宽度只影响 chunk 数量，
   官方示例是 `(64, 1)`。实测 `(1,1)` / `(2,1)` / `(64,1)` 渲染完全一致（20×20 地图分别 400 / 200 / 20 个 chunk）。
2. tileset 里的 `<grid orientation="isometric">` 只影响 Tiled 编辑器；Bevy 的等距几何由**地图**的
   `orientation/tilewidth/tileheight` 决定。
3. 图块高度画在美术里（陆地 2 级、浅水 1 级、深水 0 级，每级 8px），Bevy 只管按格子贴图。
