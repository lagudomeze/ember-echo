# 外部素材清单与署名

> 资产根是仓库 `data/`（`AssetPlugin.file_path`）。本文件记录**每个外部素材包的来源、
> 许可与使用范围**；新增/替换素材时同步更新。代码许可（MIT OR Apache-2.0）不自动覆盖素材。
>
> 候选免费包、许可分级与场景起点见 [`docs/design/素材来源-v1.md`](../docs/design/素材来源-v1.md)；
> 是否入库与本文件为准。

| 目录 | 内容 | 来源 | 许可 |
|---|---|---|---|
| `spritesheet.png` / `tiled/` | 32×32 等距地形图块（352×352，11×11）；**旧渲染已停用（P6）**，文件保留仅作历史/署名 | [scrabling · Pixel Isometric Tiles](https://scrabling.itch.io/pixel-isometric-tiles) | **CC BY 4.0** |
| `characters/3wizard/` | HD 8 方向法师：Idle / Walk / CastSpell，15×8、128px | [smallscaleint · HD 8 Directional Top Down Character Pack 1](https://smallscaleint.itch.io/hd-8-directional-top-down-character-pack-1) | 已购买；仓库内使用，对外发布前确认授权范围 |
| `characters/knight/` | HD 8 方向骑士：Idle / Walk / CastSpell，15×8、128px | 同上（Knight 子集） | 已购买；同上 |
| `critters/` | 狼/鹿/野猪/獾的 4 方向待机/移动帧 | [scrabling · Pixel Isometric Tiles](https://scrabling.itch.io/pixel-isometric-tiles)（同页 `critters.zip`） | **CC BY 4.0** |
| `spell_of_mastery/` | 19 个怪物 sprite sheet（128px 网格为主） | [NancyGold · Spell of Mastery](https://nancygold.itch.io/) | **CC BY 4.0**，署名 “NancyGold / Spell of Mastery” |
| `low_poly_blocks/` | 231 个 50×50 等距方块；**当前未接入**（正交渲染不用等距方块） | [Ajay Karat · Devil's Work.shop](https://devilsworkshop.itch.io/big-pixel-isometric-block-pack-free-2d-sprites) | 随包许可允许商用/修改（见 `low_poly_blocks/LICENSE.txt`） |
| `visuals/` | AI 生成的像素素材（13 张 `legacy`、`iso45` 视角；2 张正交 `spec_v2`：`tiles/floor_ash_slate_ortho.png`、`units/ember_acolyte_ortho.png`） | 本仓库生成（ComfyUI + Qwen-Image） | AI 生成物随项目代码许可（MIT OR Apache-2.0）；模型与去背许可见 `visuals/manifest.json` 的 `spec` 块（Qwen-Image / u2net 均 Apache-2.0） |
| `ui/kenney/adventure/` | UI Pack - Adventure：横幅、边框、滚动条（5 张 PNG） | [Kenney · UI Pack - Adventure](https://kenney.nl/assets/ui-pack-adventure) | **CC0 1.0**，见 `ui/kenney/adventure/LICENSE.txt` |
| `ui/kenney/rpg-expansion/` | UI Pack: RPG Expansion：面板、按钮、条、小图标、光标（31 张 PNG） | [Kenney · UI Pack: RPG Expansion](https://kenney.nl/assets/ui-pack-rpg-expansion) | **CC0 1.0**，见 `ui/kenney/rpg-expansion/LICENSE.txt` |

## 使用范围

> **主游戏使用 voxel 权威 + 正交俯视渲染**（P2 起地形走 64×64 方格，P6 于 2026-12-14
> 切换为默认并删除等距渲染路径）：地形图块由 `app-visuals` 代码生成 32×32 正交图集
> 并整数 2× 放大，不使用外部等距图块；`spritesheet.png` / `tiled/` 是旧等距地图与作者
> 工具，文件保留但**不再被渲染引用**；`critters/`、`low_poly_blocks/` 在 `test_tiled`
> 删除后暂存，后续统一树/装饰或切正交时再用。
> 角色/怪物使用 `data/characters/` 与 `data/spell_of_mastery/`。

- `spell_of_mastery/` 的 183 个原始文件只提交了 19 张怪物 sheet + 原始 `README.txt`；
  `character-layers/` 与 folder-mode 怪物（cyclops / demon）未入库。
- `low_poly_blocks/` 只提交 `assets_pixel_50x50`（231 个、约 1MB）；1024×1024 / 16×16 /
  angled 36×50 全套仍在外部素材包中，未提交（体积与当前 32px 瓦片管线不匹配）。
- `critters/` 只提交演示需要的待机/移动帧，未提交 Aseprite 源文件与 burrow/tunnel 动作。
- `characters/knight/` 只提交游戏用三态；完整 29 个动作仍在外部素材包中。
- `ui/kenney/` 两套包**按包分目录**（两套都有 `panel_brown.png`，视觉不同，同目录会覆盖），
  代码侧带 `adventure/` / `rpg-expansion/` 前缀。只提交 UI 皮肤实际用到的 36 张：
  Adventure 取横幅/边框/滚动条，RPG 取面板/按钮/条/小图标/光标；spritesheet、SVG、二倍图未入库。
  文件映射、九宫格参数、采样与回退见 `ui/README.md`。

## AI 生成内容

- `visuals/` 下所有图片都是本地文生图模型（Qwen-Image）+ u2net 去背生成，**不是人工绘制**；
  seed 与提示词逐项记录在 `visuals/manifest.json`，`spec.ai_generated = true`。
- **Steam 披露**：商店页需勾选"预生成 AI 内容"（`spec.steam_disclosure`）。
- **禁止的模型**：RMBG-2.0 等 CC BY-NC 权重不得用于正式素材；当前只允许
  u2net / BiRefNet / isnet（Apache-2.0 / MIT），由 `tools/check_visual_assets.ps1` 强制。
- 规格与复现流程：[美术规格 v2](../docs/design/美术规格-v2.md)、
  [P5-素材管线复现记录](../docs/design/P5-素材管线复现记录.md)。

## 署名

- 等距瓦片 + critters：scrabling（CC BY 4.0；等距瓦片已停用，但文件仍在仓库，署名保留）。
- 法师/骑士：smallscaleint（已购买）。
- 怪物：NancyGold / Spell of Mastery（CC BY 4.0）。
- 低多边形方块：Ajay Karat / Devil's Work.shop。
- UI 皮肤：Kenney（CC0 1.0，署名非强制）。

## 更新方式

当前是**筛选后直接入库**，没有自动导入脚本。需要新增素材时：

1. 把文件放到上表对应目录，保持“文件名 = id / 语义名”；
2. 更新 `crates/app-render/src/terrain_ortho.rs` 的材质→图块映射（等距 `iso_terrain.rs`
   已在 P6 删除），或
   `crates/app-visuals/src/lib.rs` 的 `UNIT_ART_PATHS` / `idle_anim()`（单位），
   或 `data/ui/kenney/` 的 UI 皮肤路径（映射见 `ui/README.md`）；
3. 更新本文件与对应目录的 README；UI 素材还要同步 `tools/check_ui_assets.ps1` 的期望表并跑一次；
4. 跑 `cargo fmt --all`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`。
