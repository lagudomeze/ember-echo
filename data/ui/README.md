# data/ui —— UI 皮肤素材（Kenney）

> GitHub #57「接入 Kenney UI Pack」的资产层。这里只放**实际会用到的文件**：
> 面板、按钮、条、横幅、小图标、光标、滚动条。运行时接线（`UiSkin` 资源、九宫格组件）
> 由表现层负责，本文只定文件、映射、切片参数与回退规则。

## 1. 来源与许可

| 目录 | 素材包 | 上游 | 许可 | 入库 |
|---|---|---|---|---|
| `kenney/adventure/` | UI Pack - Adventure 1.1 | https://kenney.nl/assets/ui-pack-adventure | **CC0 1.0**（`LICENSE.txt`） | 5 张 PNG |
| `kenney/rpg-expansion/` | UI Pack: RPG Expansion | https://kenney.nl/assets/ui-pack-rpg-expansion | **CC0 1.0**（`LICENSE.txt`，上游文件名为 `license.txt`，内容未改） | 31 张 PNG |

两套包都自带 128/85 个文件与 spritesheet；本仓库只提交下面映射表里的 36 张，
其余（`Spritesheet/`、`Vector/`、`Double/` 变体、未用到的配色）不入库。

## 2. 目录约定

```text
data/ui/kenney/
  adventure/        # UI Pack - Adventure
    banner_hanging.png  banner_modern.png
    panel_border_brown.png
    scrollbar_brown.png  scrollbar_grey.png
    LICENSE.txt
  rpg-expansion/    # UI Pack - RPG Expansion
    panel_brown.png  panelInset_brown.png  panelInset_beige.png
    buttonLong_*.png  buttonSquare_*.png
    barBack_horizontal*.png  barRed/Blue/Yellow_horizontal*.png
    icon*_beige.png  cursor*.png
    LICENSE.txt
```

**按包分目录是硬约定**：两套包都有 `panel_brown.png`（视觉不同），同目录入库会互相覆盖。
代码侧用 `adventure/` / `rpg-expansion/` 前缀拼路径（`UiSkin` 字段或路径常量），
不要用裸文件名。当前入库集合里恰好没有同名文件（只取 RPG 的 `panel_brown`），
但目录约定保留——后续补 Adventure 的面板/按钮不会再撞名。

文件名保持上游原样（`panelInset_brown.png` 这类 camelCase 不改写），便于对照素材包与许可。

## 3. 文件 → 用途映射

尺寸为实际像素尺寸，校验脚本按此表核对。

| 用途 | 文件（相对 `data/ui/kenney/`） | 尺寸 | 用法 / 九宫格 |
|---|---|---|---|
| 主面板 | `rpg-expansion/panel_brown.png` | 100×100 | 四边 20 |
| 内嵌框（状态面板、战斗日志） | `rpg-expansion/panelInset_brown.png` | 93×94 | 四边 18 |
| 内嵌框（tooltip、浅色底） | `rpg-expansion/panelInset_beige.png` | 93×94 | 四边 18 |
| 细边框（tooltip 外圈） | `adventure/panel_border_brown.png` | 64×64 | 四边 8；中心镂空透明 |
| 长按钮 normal | `rpg-expansion/buttonLong_brown.png` | 190×49 | 左右 20 / 上下 12 |
| 长按钮 pressed | `rpg-expansion/buttonLong_brown_pressed.png` | 190×45 | 左右 20 / 上下 12 |
| 长按钮 hover | `rpg-expansion/buttonLong_beige.png` | 190×49 | 同上 |
| 长按钮 hover+pressed | `rpg-expansion/buttonLong_beige_pressed.png` | 190×45 | 同上 |
| 长按钮 disabled | `rpg-expansion/buttonLong_grey.png` | 190×49 | 同上 |
| 长按钮 disabled+pressed | `rpg-expansion/buttonLong_grey_pressed.png` | 190×45 | 同上 |
| 方按钮 normal（技能格） | `rpg-expansion/buttonSquare_brown.png` | 45×49 | 四边 12 |
| 方按钮 pressed / aiming | `rpg-expansion/buttonSquare_brown_pressed.png` | 45×45 | 四边 12 |
| 方按钮 hover | `rpg-expansion/buttonSquare_beige.png` | 45×49 | 四边 12 |
| 方按钮 disabled | `rpg-expansion/buttonSquare_grey.png` | 45×49 | 四边 12 |
| 条背景 左/中/右 | `rpg-expansion/barBack_horizontalLeft/Mid/Right.png` | 9×18 / 18×18 / 9×18 | 三段拼接，中段横向拉伸 |
| 条填充 红（HP） | `rpg-expansion/barRed_horizontalLeft/Mid/Right.png` | 9/18/9 ×18 | 同上 |
| 条填充 蓝（MP） | `rpg-expansion/barBlue_horizontalLeft/horizontalBlue/horizontalRight.png` | 9/18/9 ×18 | 同上；**中段文件名是 `horizontalBlue`** |
| 条填充 黄（ACT/行动） | `rpg-expansion/barYellow_horizontalLeft/Mid/Right.png` | 9/18/9 ×18 | 同上 |
| 横幅（Boss/波次，悬挂） | `adventure/banner_hanging.png` | 256×64 | 左右 24、上下 0，高度固定 |
| 横幅（YOUR TURN / 提示条） | `adventure/banner_modern.png` | 256×48 | 左右 24、上下 0，高度固定 |
| 小图标 勾/叉/圆点 | `rpg-expansion/iconCheck_beige.png`、`iconCross_beige.png`、`iconCircle_beige.png` | 16×15 / 16×15 / 17×17 | 原尺寸，不切片 |
| 光标 移动 | `rpg-expansion/cursorGauntlet_blue.png` | 30×30 | 原尺寸；热点取左上 (0,0) 附近 |
| 光标 攻击 | `rpg-expansion/cursorSword_silver.png` | 34×37 | 原尺寸；热点左上 (0,0) 附近 |
| 光标 UI/默认 | `rpg-expansion/cursorHand_blue.png` | 27×28 | 原尺寸；热点左上 (0,0) 附近 |
| 滚动条（战斗日志） | `adventure/scrollbar_brown.png`、`scrollbar_grey.png` | 16×64 | 原尺寸，纵向拉伸，不切片 |

### 组件 → 文件（对应 #57 §5）

| 组件 | 素材 |
|---|---|
| 状态面板 | `rpg/panel_brown` + `rpg/panelInset_brown`；HP/MP/ACT 用 `barBack_horizontal*` + `barRed/Blue/Yellow_horizontal*` |
| 技能栏 | `rpg/buttonSquare_brown`；hover `buttonSquare_beige`；aiming/pressed `buttonSquare_brown_pressed`；disabled `buttonSquare_grey` |
| tooltip | `rpg/panelInset_beige` + `adventure/panel_border_brown`；文本仍 ASCII |
| 暂停 / 奖励 / 商店 / 事件 / 结算 | `rpg/panel_brown` + `rpg/buttonLong_*` |
| 战斗日志 | `rpg/panelInset_brown` + `adventure/scrollbar_grey` |
| Boss / 波次 | `adventure/banner_hanging` / `banner_modern` |
| 光标 | `cursorGauntlet_blue`（移动）、`cursorSword_silver`（攻击/瞄准）、`cursorHand_blue`（UI） |

### 建议的 `UiSkin` 字段（余烬实现时可调整）

`#57` 列出的最小集合：`panel`、`inset`、`border`、`button_long`、`button_long_pressed`、
`button_square`、`button_square_pressed`、`bar_back`、`bar_fill_red`、`bar_fill_blue`、
`bar_fill_yellow`、`banner`、`cursor_move`、`cursor_attack`。

本表多入库了 hover / disabled 与光标第三态，建议补充：
`button_long_hover`、`button_long_disabled`、`button_square_hover`、`button_square_disabled`、
`cursor_ui`、`banner_modern`。条是三段拼接，`bar_back` / `bar_fill_*` 需要
left/mid/right 三个句柄（或一个三元组结构），不要当单张九宫格图用。

## 4. 九宫格切片参数

用 Bevy 0.20 当前的 sliced image API（`ImageNode` + `TextureSlicer` / `NodeImageMode`，
以编译为准）；下列数值是建议值，1280×720 与 1920×1080 下无接缝、无拉伸变形。

| 素材 | 建议 border（左/右/上/下） | 说明 |
|---|---|---|
| `panel_brown`（100×100） | 20 / 20 / 20 / 20 | 剩下 60×60 拉伸区，四角花纹完整 |
| `panelInset_brown` / `panelInset_beige`（93×94） | 18 / 18 / 18 / 18 | 内嵌阴影在四边 18px 内 |
| `panel_border_brown`（64×64） | 8 / 8 / 8 / 8 | 图像本身是空心框；要保留外圈 2px 透明时用 10 |
| `buttonLong_*`（190×49，pressed 190×45） | 20 / 20 / 12 / 12 | 左右是圆头，上下是描边 |
| `buttonSquare_*`（45×49，pressed 45×45） | 12 / 12 / 12 / 12 | 四角铆钉在 12px 内 |
| 条（`bar*_horizontal*`） | 不切片 | 左 9px 固定 + 中段拉伸 + 右 9px 固定；**不要**对 9px 端片做九宫格（border 和等于宽度，退化） |
| `banner_hanging`（256×64） / `banner_modern`（256×48） | 24 / 24 / 0 / 0 | 只横向三段、高度固定。`banner_modern` 高 48，若上下各 24 会没有拉伸区；`banner_hanging` 上下是挂杆与穗，纵向拉伸会变形 |
| `scrollbar_*`（16×64）、`icon*`、`cursor*` | 不切片 | 固定尺寸/整体拉伸 |

pressed 版本比 normal 矮 4px（长按钮 45 vs 49、方按钮 45 vs 49），这是按下位移；
如果布局要求按下不抖动，给按钮节点固定高度，切片参数保持不变即可。

## 5. 采样

- 全局 `ImagePlugin::default_nearest()` 是给像素地形/单位用的；**UI 图必须用 linear**，
  否则九宫格放大后边缘锯齿、圆角断裂。
- 用 `load_with_settings` + `ImageLoaderSettings { sampler: ImageSampler::linear(), .. }`
  （Bevy 0.20 具体字段以编译为准），或加载后对 `Assets<Image>` 里的图像设 linear。
- 不要为了 UI 改全局 `ImagePlugin`，那会模糊地形。
- 图标/光标也走 linear（Kenney 是矢量风格，不是像素画）。

## 6. 回退清单（素材缺失 → 现有纯色样式）

判据是**句柄可用**（`Assets<Image>` 里已加载），不是"文件在仓库里"。加载中/路径错误
一律走回退：不 panic、不空白、不隐藏面板。

| 组件 | 正常素材 | 回退 |
|---|---|---|
| 主面板 | `panel_brown` | `HUD_PANEL` 纯色底 + `PANEL_BORDER` 描边 |
| 内嵌框 | `panelInset_brown` / `panelInset_beige` | 比主面板深/浅一档的纯色矩形 |
| 细边框 | `panel_border_brown` | `BorderColor` 描边 |
| 长按钮 / 方按钮 | `buttonLong_*` / `buttonSquare_*` | 现有 `GOLD` / `WHITE` / `DIM` 纯色；hover/pressed/disabled 仍用颜色变化区分 |
| 条 | `barBack_*` + `barRed/Blue/Yellow_*` | 现有纯色条（底部背景 + 顶部填充） |
| 横幅 | `banner_hanging` / `banner_modern` | 只画文字，无底图 |
| 小图标 | `iconCheck/Cross/Circle_beige` | 退回文字（勾/叉/圆点用 ASCII，或直接写状态词） |
| 光标 | `cursorGauntlet_blue` / `cursorSword_silver` / `cursorHand_blue` | `CursorIcon::Pointer` / `Crosshair` / `NotAllowed`；世界内小标记继续画 |
| 滚动条 | `scrollbar_*` | 不显示滚动条，日志截断到可视行数 |

技能图标不在本批素材：图标缺失仍回退技能名/程序化纹理（既有行为）。

## 7. 校验

```powershell
pwsh -File tools/check_ui_assets.ps1
```

检查四项：文件齐全（含两处 `LICENSE.txt` 且含 CC0）、PNG 尺寸、文件名（ASCII、
无空格）、跨包同名文件。通过时输出：

```text
[ui-assets] OK 36 PNG + 2 license files, sizes and names match data/ui/README.md
```

新增/替换素材时同步改脚本里的期望表与本文映射表；脚本失败即视为素材不完整。

## 8. 未入库的内容

`Spritesheet/`（图集与 XML）、`Vector/`（SVG/SWF）、`Double/` 二倍图、Adventure 的
其余面板/按钮/勾选框、RPG 的绿/蓝按钮等均未提交。需要时按同样的分目录约定补，
并更新映射表与校验脚本。
