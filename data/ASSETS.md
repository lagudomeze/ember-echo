# 外部素材清单与署名

> 资产根是仓库 `data/`（`AssetPlugin.file_path`）。本文件记录**每个外部素材包的来源、
> 许可与使用范围**；新增/替换素材时同步更新。代码许可（MIT OR Apache-2.0）不自动覆盖素材。

| 目录 | 内容 | 来源 | 许可 |
|---|---|---|---|
| `spritesheet.png` / `tiled/` | 32×32 等距地形图块（352×352，11×11） | [scrabling · Pixel Isometric Tiles](https://scrabling.itch.io/pixel-isometric-tiles) | **CC BY 4.0** |
| `characters/3wizard/` | HD 8 方向法师：Idle / Walk / CastSpell，15×8、128px | [smallscaleint · HD 8 Directional Top Down Character Pack 1](https://smallscaleint.itch.io/hd-8-directional-top-down-character-pack-1) | 已购买；仓库内使用，对外发布前确认授权范围 |
| `characters/knight/` | HD 8 方向骑士：Idle / Walk / CastSpell，15×8、128px | 同上（Knight 子集） | 已购买；同上 |
| `critters/` | 狼/鹿/野猪/獾的 4 方向待机/移动帧 | [scrabling · Pixel Isometric Tiles](https://scrabling.itch.io/pixel-isometric-tiles)（同页 `critters.zip`） | **CC BY 4.0** |
| `spell_of_mastery/` | 19 个怪物 sprite sheet（128px 网格为主） | [NancyGold · Spell of Mastery](https://nancygold.itch.io/) | **CC BY 4.0**，署名 “NancyGold / Spell of Mastery” |
| `low_poly_blocks/` | 231 个 50×50 等距方块 | [Ajay Karat · Devil's Work.shop](https://devilsworkshop.itch.io/big-pixel-isometric-block-pack-free-2d-sprites) | 随包许可允许商用/修改（见 `low_poly_blocks/LICENSE.txt`） |
| `visuals/` | PixelForge 生成的程序化/像素素材 | 本仓库生成 | 同项目代码许可；生成参数见 `visuals/manifest.json` |

## 使用范围

> **正式游戏是 voxel / 2.5D 俯视，不使用等距瓦片。** `spritesheet.png` / `tiled/`、
> `critters/`、`low_poly_blocks/` 只服务 `crates/test_tiled` 的等距演示；正式游戏使用
> `data/characters/` 的 top-down HD 角色与 `data/visuals/` 的俯视素材。

- `spell_of_mastery/` 的 183 个原始文件只提交了 19 张怪物 sheet + 原始 `README.txt`；
  `character-layers/` 与 folder-mode 怪物（cyclops / demon）未入库。
- `low_poly_blocks/` 只提交 `assets_pixel_50x50`（231 个、约 1MB）；1024×1024 / 16×16 /
  angled 36×50 全套仍在外部素材包中，未提交（体积与当前 32px 瓦片管线不匹配）。
- `critters/` 只提交演示需要的待机/移动帧，未提交 Aseprite 源文件与 burrow/tunnel 动作。
- `characters/knight/` 只提交游戏用三态；完整 29 个动作仍在外部素材包中。

## 署名

- 等距瓦片 + critters：scrabling（CC BY 4.0）。
- 法师/骑士：smallscaleint（已购买）。
- 怪物：NancyGold / Spell of Mastery（CC BY 4.0）。
- 低多边形方块：Ajay Karat / Devil's Work.shop。

## 更新方式

当前是**筛选后直接入库**，没有自动导入脚本。需要新增素材时：

1. 把文件放到上表对应目录，保持“文件名 = id / 语义名”；
2. 更新 `crates/test_tiled/src/ambient.rs` 的路径常量（环境展示）或
   `crates/app-visuals/src/lib.rs` 的 `UNIT_ART_PATHS` / `idle_anim()`（正式游戏）；
3. 更新本文件与对应目录的 README；
4. 跑 `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`。
