# 等距渲染重构 · Phase 1 截图

Phase 1 只替换**地图/投影/相机**：voxel 仍是玩法权威，渲染层把材质映射到
`data/spritesheet.png` 的等距图块；单位/特效尺寸与遮挡留到 Phase 2 校准。

| 截图 | 地图 | 说明 |
|---|---|---|
| `forest_warden.png` | `forest_clearing` | 森林空地：草地/泥土/水/树/岩石；树木很密，中心单位容易被树冠和 HUD 操作提示遮挡 |
| `island_warden.png` | `island_shallow` | 浅水环 + 深水外海 + 定向岸线；验证 `water` 邻域推断与相机取景 |
| `gen42_warden.png` | `gen:42` | 程序化地图：验证 `VoxelAsset` 动态注入后的同一套 iso 渲染 |

生成命令：

```bash
cargo run -p app --offline -- --screenshot target/shots/iso-forest-warden.png --class warden
cargo run -p app --offline -- --screenshot target/shots/iso-island-3.png --map island_shallow --class warden
cargo run -p app --offline -- --screenshot target/shots/iso-gen42.png --map gen:42 --class warden
```

已知（Phase 2 处理）：

- 单位 HD/静态 sprite 仍按旧 `TILE=32` 偏移与 `HD_SCALE=0.7`，在 64×32 等距格上偏小；
- 树木 prop 仍是 PixelForge 97×114 原生尺寸，密集森林会遮住中心单位；
- 投射物/命中环/telegraph/surface/danger 仍是 32px 方形/圆形，未按菱形重调；
- HUD 世界文字会跟随新投影，但抬升偏移未重调。
