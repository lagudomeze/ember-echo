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
| `src/main.rs` | `bevy_ecs_tiled` 加载 `demo.tmx` + 角色移动/攻击演示 |

## 跑起来

```powershell
cargo run -p test_tiled
```

窗口里是 20×20 的等距小岛 + 一个会走路的法师。默认自动演示，也可以自己操作：

| 按键 | 作用 |
|---|---|
| `WASD` / 方向键 | 8 方向移动（按方向切换整行动画；手动操作会自动关掉自动演示） |
| `空格` / `J` | 施法攻击（播完整段 CastSpell，期间锁移动） |
| `Tab` | 自动演示 开 / 关 |

| 行走 | 施法 |
|---|---|
| ![walk](../../docs/design/_wip/character-demo/walk.png) | ![cast](../../docs/design/_wip/character-demo/cast.png) |

## 角色素材说明

- 来源：smallscaleint 的 *HD 8 Directional Top Down Character Pack 1*（用户本地素材，见 `tield/Spritesheets/`）。
- 图集布局：每张 1920×1024 = **15 列 × 8 行**，帧 128×128；实测行序为
  `E / SE / S / SW / W / NW / N / NE`（顺时针，0 = 东），是把逐帧 PNG 与图集逐行做像素比对得到的。
- 每个方向的脚底锚点不同（影子质心在帧内的位置有差异），`main.rs` 里的 `ANCHORS` 表就是按影子
  质心算出来的；不按方向取锚点的话，切换方向时角色会上下"跳"。
- 角色是独立 `Sprite`（z 高于地图），暂时没有和地图做 y-sort 遮挡，也没有碰撞。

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
