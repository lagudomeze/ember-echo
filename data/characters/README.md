# data/characters —— 角色图集

| 目录 | 内容 | 来源 |
|---|---|---|
| `3wizard/` | 8 方向法师图集：`Idle.png` / `Walk.png` / `CastSpell.png`，每张 1920×1024 = 15 列 × 8 行、帧 128×128 | [smallscaleint · HD 8 Directional Top Down Character Pack 1](https://smallscaleint.itch.io/hd-8-directional-top-down-character-pack-1)（已购买） |
| `knight/` | 8 方向骑士图集：`Idle.png` / `Walk.png` / `CastSpell.png`，同规格 15×8 / 128px | 同上（Knight 子集，已购买） |
| `pack/` | 完整角色包（本地导入，约 189MB，**不入库**；`crates/test_tiled` 查看器用） | 同上，`crates/test_tiled/tools/import_character_pack.py` 导入 |

## 图集约定（15×8）

- 列 = 动作帧（15 帧）；行 = 8 方向，顺时针 `0=E / 1=SE / 2=S / 3=SW / 4=W / 5=NW / 6=N / 7=NE`；
- 帧内脚底点：帧坐标 `(64, 80)`（相对帧中心向下 16px），渲染层据此对齐格子中心；
- 游戏里玩家使用 HD 角色（`app-visuals::UnitLook::Player::hd_character`），
  三态 `Idle / Walk / Cast` 由 `app-render::animate_hd_units` 按玩法状态切换；
- 其他单位暂用 `data/visuals/` 的像素素材（三级回退：HD → 待机动画 → 静态立绘 → 程序化 token）。

## 许可

素材来自用户**已购买**的 smallscaleint 角色包（
<https://smallscaleint.itch.io/hd-8-directional-top-down-character-pack-1>）。
仅在本仓库内使用；对外发布前请按购买条款确认分发范围。完整素材清单见 `../ASSETS.md`。