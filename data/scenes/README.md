# data/scenes —— 场景配置（地图 + 出生点 + 波次）

一个场景 = 一张体素地图 + 玩家出生点 + 波次编排。加载器在
`crates/content-data/src/loaders/scenario_loader.rs`，消费方是 `crates/app-sim/src/scene.rs`
的 `ArenaPlugin`；`app-render` 也从这里读 `voxel` 字段决定渲染哪张地图。

## 字段

| 字段 | 类型 | 说明 |
|---|---|---|
| `meta.id` / `id` | string | 场景 id（= 文件名 `{id}.scene.scn.json`） |
| `name` | string | 显示名（日志用） |
| `voxel` | string | 体素地图 id（`data/voxel/{id}.voxel.scn.json`） |
| `player` | `{ npc, at }` | 玩家 NPC id + 出生格 `[x, y]` |
| `waves[]` | `{ log, enemies[] }` | 按顺序生成的波次；最后一波清空 = CLEAR。当前两张手写场景都是 **6 波递增**（狼群 → 弓手/盾卫 → 混合 → 精英 → 精英混合 → Boss） |
| `waves[].enemies[]` | `{ npc, at }` | 敌人 NPC id + 出生格 |

文件名以 `.scene.scn.json` 结尾（复合扩展名），内容是 `{ meta, scenes }` 信封，
`scenes` 里的对象会合并成一个配置（见 `content_asset::compose_scene_file`）。

## 现有场景

| 场景 | 地图 | 说明 |
|---|---|---|
| `forest_clearing` | `voxel/forest_clearing`（90×51） | 森林空地，默认地图；西北保留 M1 老空地核心（遮挡墙/水池夹具），向东南扩出森林、湖泊与 Boss 空地 |
| `island_shallow` | `voxel/island_shallow`（90×51） | 浅滩群岛：出生小岛 → 陆桥 → 主岛 → 东岛 Boss 区 |

两张地图都由 `tools/generate_voxel_maps.ps1` 确定性生成（固定 seed，`-Check` 校验重跑
SHA-256 一致），场景 JSON 里的出生/波次坐标仍是手写，生成脚本会校验它们可走且与出生点连通。

## 切换地图

```powershell
cargo run -p app -- --map island_shallow                       # 窗口版
cargo run -p app -- --headless --frames 600 --map island_shallow
```

## 校验

`crates/content-bootstrap/tests/content_pipeline.rs` 会加载每个场景与它的体素地图：

- `scenarios_reference_walkable_spawn_tiles`：所有出生格都**可走**；
- `handwritten_large_maps_keep_fixtures_and_connectivity`：两张手写地图 ≥90×51、
  可走格全连通、有 2 格高岩石 + 液体夹具、Boss 区 5×5 开阔，且出生/波次坐标可达。

改地形后跑 `pwsh tools/generate_voxel_maps.ps1 -Check` 同时校验生成可重复与场景坐标。