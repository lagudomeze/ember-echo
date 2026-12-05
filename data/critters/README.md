# critters —— 4 方向小动物素材

来源：[scrabling · Pixel Isometric Tiles](https://scrabling.itch.io/pixel-isometric-tiles)
同页的 `critters.zip`，**CC BY 4.0**。完整清单见 `../ASSETS.md`。

用途：**仅 `crates/test_tiled` 的等距场景环境展示**。正式游戏是 voxel / 2.5D 俯视，
不使用等距瓦片，也不使用这些 4 方向等距 critters。

## 目录与布局

| 目录 | 文件 | 帧布局 |
|---|---|---|
| `wolf/` | `wolf-idle.png` | 256×256 = **4 列 × 4 行**，64×64 帧；第一行 NE 方向 4 帧 |
| `wolf/` | `wolf-run.png` | 512×256 = **8 列 × 4 行**，64×64；第一行 NE 方向 8 帧 |
| `wolf/` | `wolf-bite.png` | 960×256 = **15 列 × 4 行**，64×64 |
| `stag/` | `critter_stag_{NE,NW,SE,SW}_{idle,walk,run}.png` | 单行条带，**32×41** 帧；idle 24 / walk 11 / run 10 帧 |
| `boar/` | `boar_{NE,NW,SE,SW}_idle_0..6.png` | 逐帧 PNG，**46×32**；idle 7 帧 |
| `boar/` | `boar_{NE,NW,SE,SW}_run_0..3.png` | 逐帧 PNG，**46×32**；run 4 帧 |
| `badger/` | `critter_badger_{NE,NW,SE,SW}_idle.png` | 924×32 = **22 帧 × 42×32**，单行 |
| `badger/` | `critter_badger_{NE,NW,SE,SW}_walk.png` | 378×32 = **9 帧 × 42×32**，单行 |

## 使用约定

- 所有方向都是屏幕方向；当前 demo 只播第一行/NE 方向，不做朝向切换。
- 狼的 idle sheet 额外包含 4 个方向；`TextureAtlasLayout` 用 4×4，动画只取前 4 帧（第一行），
  避免在主游戏里出现“转圈”。
- 野猪没有合并 sheet，`ambient.rs` 用 `AnimSource::Swap` 逐帧换 `sprite.image`。
- 新增 critter 时优先补“规则网格 + 明确帧数”，不要依赖 Aseprite 的自动打包尺寸。
