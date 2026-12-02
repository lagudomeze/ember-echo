# data/tiled —— Tiled 地图管线（实验资产）

来源：`test-iso-map` 分支合并（2026-11-30）。这里保存 Tiled 工程与程序化生成的示例地图，
是后续「地图生成 / 地图作者流程」的样板；**与正式玩法脱钩**（正式地图仍是 `data/voxel/`）。

| 路径 | 内容 |
|---|---|
| `concept.tsx` / `concept_tiles.png` | 概念图块集（水/草/沙） |
| `terrain.tsx` + `../spritesheet.png` | 等距地形图块集（32×32 图块，352×352 图集） |
| `special.tsx` / `special_tiles.png` | 特殊图块（道具/装饰） |
| `rules/*.tmx` | Tiled Automapping 规则集 |
| `maps/*.tmx` | 生成的示例地图（20×20 等距小岛） |
| `ember-echo.tiled-project` | Tiled 工程文件 |

## 转成游戏地图（.voxel.scn.json）

```powershell
python crates/test_tiled/tools/tiled_to_voxel.py
```

把 `maps/example_02_island_shallow.tmx` 的 Concept（地面）+ Props（树/石）层转成
`data/voxel/island_shallow.voxel.scn.json`；场景配置见 `data/scenes/island_shallow.scene.scn.json`。

## 重新生成

```powershell
python crates/test_tiled/tools/tiled_pipeline.py
```

规则定义在脚本里（不要手改生成物）。`crates/test_tiled` 是这套管线的可运行查看器
（等距渲染 + 8 方向角色 + 按格移动），资产根与本目录共用（`AssetPlugin.file_path = 仓库 data/`）。