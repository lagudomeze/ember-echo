# UI-01 · 接入 Kenney UI Pack（Adventure + RPG Expansion）

> **状态**：草案（2026-12-06）
> **优先级**：P1
> **规模**：L（素材导入 + 皮肤资源 + HUD 全部面板替换）
> **依赖**：UI-06（指针隔离）先落地，否则换皮后的可点击按钮仍会穿透到世界
> **对应反馈**：① 使用 Kenney 两套 UI 组件

---

## 1. 背景

当前 HUD 是“纯色矩形 + 文字”搭出来的：

- 面板、按钮、技能格、血条全靠 [`BackgroundColor` / `BorderColor`](../../crates/app-hud/src/widgets.rs#L7-L27)；
- 技能格只有 `Hovered` 悬停，没有按下/选中/禁用三态（[`spawn_skill_bar`](../../crates/app-hud/src/skill_bar.rs#L48-L114)）；
- 技能图标只有 4 张 PixelForge 真素材，其余是启动时程序化画的 16×16 牌面（[`VisualAssets`](../../crates/app-visuals/src/lib.rs#L443-L496)）；
- 面板、奖励、商店、结算、暂停各画各的，没有统一的边框、标题横幅、进度条样式。

用户希望直接用 Kenney 的两套 UI 包，把“能看懂、能点、有反馈”的控件统一起来。

---

## 2. 素材事实（2026-12-06 核对）

两套包都是 **CC0**，可商用、可修改、无强制署名；仍建议在仓库登记来源。

### 2.1 UI Pack - Adventure（2024，128 张独立 PNG + spritesheet）

来源：[kenney.nl/assets/ui-pack-adventure](https://kenney.nl/assets/ui-pack-adventure)
镜像：[OpenGameArt · UI Pack - Adventure](https://opengameart.org/content/ui-pack-adventure)

本 issue 会用到的文件：

| 类别 | 文件 | 源尺寸 | 用途 |
|---|---|---|---|
| 主面板 | `panel_brown.png` / `panel_brown_dark.png` | 128×128 | 暂停/奖励/商店/结算底板 |
| 带角面板 | `panel_brown_corners_a.png` / `_b.png` | 64/128 | 角落装饰、Boss 面板 |
| 灰蓝面板 | `panel_grey_bolts.png` / `panel_grey_red.png` / `panel_grey_green.png` | 128×128 | 商店/事件/词缀提示 |
| 边框 | `panel_border_brown.png` / `panel_border_grey.png` | 64×64 | tooltip、内嵌框 |
| 横幅 | `banner_hanging.png` | 512×128 | ACT/WAVE、Boss 标题 |
| 横幅 | `banner_modern.png` | 512×96 | 结算/失败横幅 |
| 小按钮 | `button_brown.png` / `button_red.png` / `button_grey.png` | 48×24 | 关闭、翻页、小操作 |
| 关闭按钮 | `button_brown_close.png` | 96×48 | 面板右上关闭 |
| 进度条 | `progress_red.png` / `progress_blue.png` / `progress_green.png` / `progress_white.png` | 16×32 | 前摇/蓄力/读条 |
| 滚动条 | `scrollbar_brown.png` / `scrollbar_grey.png` | 16×64 / 32×128 | 战斗日志/技能书 |
| 圆形 | `round_brown.png` / `round_brown_dark.png` | 64×64 | 头像底、目标环底 |
| 六边形 | `hexagon_brown.png` / `hexagon_grey_green.png` / `hexagon_grey_red.png` | 96×128 | 职业徽章、状态标记 |
| 小地图环 | `minimap_ring_brown.png` | 128×128 | 可选的迷你地图/锁定环 |
| 复选框 | `checkbox_brown_checked.png` / `_empty.png` / `_cross.png` | 24/48 | 档案成就列表 |

### 2.2 UI Pack (RPG Expansion)（2014，85 个文件）

来源：[kenney.nl/assets/ui-pack-rpg-expansion](https://kenney.nl/assets/ui-pack-rpg-expansion)
许可：CC0。

本 issue 会用到的文件：

| 类别 | 文件 | 源尺寸 | 用途 |
|---|---|---|---|
| 主面板 | `panel_brown.png` / `panel_beige.png` / `panel_blue.png` | 100×100 | 主 HUD 底板、弹窗 |
| 内嵌面板 | `panelInset_brown.png` / `panelInset_beige.png` / `panelInset_blue.png` | 93×94 | tooltip、技能说明、日志内框 |
| 长按钮 | `buttonLong_brown.png` / `buttonLong_beige.png` / `buttonLong_grey.png` | 190×49 | 奖励/商店/事件行、确认按钮 |
| 长按钮按下 | `buttonLong_brown_pressed.png` / `_beige_pressed.png` / `_grey_pressed.png` | 190×45 | 按下态 |
| 方按钮 | `buttonSquare_brown.png` / `_beige.png` / `_grey.png` | 45×49 | 技能格、栏位 |
| 方按钮按下 | `buttonSquare_brown_pressed.png` / `_beige_pressed.png` / `_grey_pressed.png` | 45×45 | 选中/瞄准态 |
| 圆按钮 | `buttonRound_brown.png` / `_beige.png` / `_grey.png` | 35×38 | 小图标按钮 |
| 条背景 | `barBack_horizontalLeft/Mid/Right.png` | 9/18/9 ×18 | 血条/蓝条/行动槽底 |
| 条填充 | `barRed_horizontal*` / `barBlue_horizontal*` / `barYellow_horizontal*` / `barGreen_horizontal*` | 9/18/9 ×18 | HP/MP/行动槽/前摇 |
| 箭头 | `arrowBeige_left/right.png` / `arrowBrown_*` | 22×21 | 翻页、目标切换 |
| 图标 | `iconCheck_beige.png` / `iconCross_beige.png` / `iconCircle_beige.png` | 16/17 | 已解锁/未解锁/状态点 |
| 光标 | `cursorGauntlet_blue.png` / `cursorSword_silver.png` / `cursorHand_blue.png` | 27–34 px | 移动/攻击/UI 三态光标 |

> 两套包都有 `panel_brown.png`，尺寸和画风不同；**必须分目录存放**，代码里用 `adventure::` / `rpg::` 前缀，不能只按文件名索引。

---

## 3. 目标

1. 所有“可交互/承载信息”的 HUD 元素都有统一皮肤：面板、内嵌框、按钮、条、横幅、tooltip、滚动条。
2. 按钮具备 **normal / hover / pressed / disabled** 四态；技能格具备 **ready / waiting / cooldown / no-res / chain / locked / aiming** 的视觉区分。
3. 素材缺失时回退到现有纯色样式，**不 panic、不空白**。
4. 更换皮肤不改变任何玩法判定；HUD 仍然只读。

---

## 4. 方案

### 4.1 目录与许可

建议入库路径：

```text
data/ui/kenney/
├── adventure/
│   ├── LICENSE.txt
│   ├── panel_brown.png
│   ├── banner_hanging.png
│   ├── progress_red.png
│   └── ...
└── rpg-expansion/
    ├── LICENSE.txt
    ├── panel_brown.png
    ├── buttonLong_brown.png
    ├── barRed_horizontalLeft.png
    └── ...
```

- 只提交实际用到的 PNG；原始 zip、PSD/SVG、未用到的 sheet 不入库。
- 在 [`data/ASSETS.md`](../../data/ASSETS.md) 增加两行：包名、来源 URL、CC0、入库目录、使用范围。
- 文件名保持 Kenney 原名，避免二次命名后无法回溯。

### 4.2 皮肤资源放在 `app-visuals`，不要散在 HUD

在 [`app-visuals`](../../crates/app-visuals/src/lib.rs) 增加 `UiSkin`（或 `KenneyUi`）资源：

```rust
/// 只做句柄与切片参数，不做布局；HUD 读它，不反向依赖。
#[derive(Resource, Default)]
pub struct UiSkin {
    pub panel: Handle<Image>,
    pub panel_inset: Handle<Image>,
    pub panel_border: Handle<Image>,
    pub button_long: Handle<Image>,
    pub button_long_pressed: Handle<Image>,
    pub button_square: Handle<Image>,
    pub button_square_pressed: Handle<Image>,
    pub bar_back: Handle<Image>,
    pub bar_red: Handle<Image>,
    pub bar_blue: Handle<Image>,
    pub bar_yellow: Handle<Image>,
    pub banner: Handle<Image>,
    pub cursor_move: Handle<Image>,
    pub cursor_attack: Handle<Image>,
    // ...
}
```

- `setup_visuals` 里一次性 `asset_server.load(...)`，与现有图标/立绘同一套“未就绪就回退”模式。
- 新增一个小工具函数 `sliced(image, border)` 生成 `ImageNode` + 九宫格模式，避免每个面板手写一遍。
- HUD 只负责“用哪个皮肤字段 + 多大 + 什么颜色 tint”，不关心文件路径。

> Bevy 0.20 的九宫格 API 以编译为准（`ImageNode` + `NodeImageMode::Sliced(TextureSlicer { .. })` 或当前版本对应类型）。如果 0.20 改名，只改 `app-visuals` 的 helper，不散到 HUD。

### 4.3 采样：UI 不要跟地形共用 nearest

[`build_windowed_app_with_plan`](../../crates/app/src/lib.rs#L79-L84) 设置了 `ImagePlugin::default_nearest()`，这是给像素地形用的。Kenney 的面板/按钮是扁平矢量风，放大后 nearest 会出现硬锯齿。

建议：

- 地形、角色、图标继续 nearest；
- UI 皮肤用 `asset_server.load_with_settings`（或 Bevy 0.20 对应 API）单独设 `ImageSampler::linear`；
- 九宫格缩放到**整数倍或接近整数倍**，避免细边框发虚；
- 截图时同时看 1280×720 与 1920×1080。

### 4.4 九宫格建议参数（截图后再调）

| 用途 | 文件 | 建议切片（左/右/上/下，源像素） | 备注 |
|---|---|---|---|
| 主面板 | `rpg-expansion/panel_brown` 100×100 | 20 / 20 / 20 / 20 | 圆角较大，最小尺寸 ≥ 48×48 |
| 内嵌框 | `rpg-expansion/panelInset_brown` 93×94 | 18 / 18 / 18 / 18 | tooltip、日志内框 |
| 长按钮 | `rpg-expansion/buttonLong_brown` 190×49 | 20 / 20 / 12 / 12 | 高度固定 49 左右，宽度拉伸 |
| 方按钮 | `rpg-expansion/buttonSquare_brown` 45×49 | 12 / 12 / 12 / 12 | 技能格 64×76 时放大 |
| 横幅 | `adventure/banner_hanging` 512×128 | 24 / 24 / 24 / 24 | 标题文字叠在中间 |
| 条背景/填充 | `barBack_horizontal*` / `barRed_horizontal*` | 9 / 9 / 0 / 0 | 三切片；高度随 Node 拉伸 |
| 小边框 | `adventure/panel_border_brown` 64×64 | 16 / 16 / 16 / 16 | tooltip 外框 |

### 4.5 组件映射（现有 HUD → Kenney）

| 现有元素 | 位置 | 换成 |
|---|---|---|
| 左上状态面板（HP/MP/ACT/状态） | [`spawn_status_panel`](../../crates/app-hud/src/status.rs#L47) 附近 | `rpg panel_brown` 九宫格 + `panelInset_brown` 内嵌；HP/MP/ACT 用 `barBack + barRed/barBlue/barYellow` |
| 技能栏（当前 18 格；UI-02 后 10 格） | [`spawn_skill_bar`](../../crates/app-hud/src/skill_bar.rs#L48-L114) | `buttonSquare_brown`；hover `buttonSquare_beige`；瞄准/按下 `buttonSquare_brown_pressed`；禁用 `buttonSquare_grey` |
| 技能说明 tooltip | [`spawn_skill_tooltip`](../../crates/app-hud/src/skill_tooltip.rs#L25-L52) | `panelInset_beige` + `panel_border_brown`；文字仍 ASCII |
| 暂停遮罩 | [`spawn_pause_overlay`](../../crates/app-hud/src/pause.rs#L16) | `panel_brown` + `banner_modern`；`ESC RESUME` 改成 `buttonLong_brown` 可点按钮 |
| 清波奖励 | `spawn_reward_panel` | `panel_brown` + 每行 `buttonLong_brown`；hover/pressed |
| 波间商店 / meta 商店 / 事件 | 各 `spawn_*_panel` | 同一套 `panel_brown` + `buttonLong_*` + 金币图标 |
| 战斗日志 | 右上 `panel_brown` | `panelInset_brown` + `scrollbar_grey`（如果做滚动） |
| 波次/ACT/Boss 标题 | 顶部 | `adventure banner_hanging` / `banner_modern` |
| 前摇/施法条 | 屏幕中上 | `barBack_horizontal* + barYellow_horizontal*` 或 `progress_*` |
| 目标锁定环 | [`targeting.rs`](../../crates/app-render/src/targeting.rs) | 保留 gizmo 逻辑，只在环中心加 `round_brown` / `hexagon_brown` 作为“目标牌” |
| 光标 | 全局 | UI-06 的指针上下文决定：移动 `cursorGauntlet_blue`、攻击 `cursorSword_silver`、UI `cursorHand_blue`；不支持自定义光标时退回 `CursorIcon::Pointer/Crosshair/NotAllowed` |

### 4.6 按钮三态

HUD 目前只有 `Hovered`（[`HudSkillSlot`](../../crates/app-hud/src/skill_bar.rs#L72-L74)），没有 `Button`/`Interaction`。建议：

1. 所有可点击节点加 `Button` + `Pickable` + `Interaction`（或 Bevy 0.20 的 picking observer，二选一，不要两套并存）。
2. 一个统一的 `update_skin_button` 系统按 `Interaction` 换 `ImageNode.image`：
   - `None` → normal
   - `Hovered` → hover（`buttonLong_beige` 或 tint 提亮）
   - `Pressed` → pressed
   - `Disabled`（业务状态）→ `buttonLong_grey` + 文字 DIM
3. 技能格的 disabled 由现有 `SkillState` 决定（[`skill_state_dims`](../../crates/app-hud/src/skill_bar.rs#L234-L236)），不要另写一套。

### 4.7 回退策略

- `UiSkin` 句柄对应 `Assets<Image>::get` 为空 → 继续用现有纯色样式；不要显示空白九宫格。
- 图标缺失仍走现有“隐藏图标、显示技能名”的回退（[`update_skill_bar`](../../crates/app-hud/src/skill_bar.rs#L266-L400)）。
- 皮肤加载失败只影响表现，不阻塞场景/战斗。

---

## 5. 验收

- [ ] `data/ui/kenney/**` 入库；`data/ASSETS.md` 有两行来源/许可/映射说明。
- [ ] 主 HUD、技能栏、tooltip、暂停、奖励、商店、事件、结算、Boss 条全部使用皮肤；代码里不再出现“面板专用的裸 `BackgroundColor`/`BorderColor`”（回退分支除外）。
- [ ] 技能格至少四态可截图为证：READY / WAIT / CD / HOVER；瞄准态用 pressed 图。
- [ ] 1280×720 与 1920×1080 下九宫格无接缝、无拉伸模糊；截图像素可辨。
- [ ] 素材移除/路径写错时 HUD 仍可读（回退纯色），日志不 panic。
- [ ] 色觉三档下按钮文字与背景对比度足够；不能只靠颜色区分按下/禁用。
- [ ] 截图基线更新：`combat` / `pause` / `reward` / `shop` / `metashop` / `event` / `result` / `profile` / `skillbar10`。

---

## 6. 不做 / 风险

**不做**

- 不重排 HUD 信息架构（那是 UI-08）；本 issue 只换皮肤与控件状态。
- 不换字体、不加中文 UI（另立 issue）。
- 不引入运行时 UI 编辑器/主题切换；先写死一套 Kenney 皮肤。

**风险**

| 风险 | 缓解 |
|---|---|
| 两套包画风不一致 | RPG Expansion 做主框/按钮，Adventure 只做条/横幅/小地图；统一描边与色温，截图评审 |
| 九宫格接缝 | 切片参数按上表起步，逐张截图调；避免非整数缩放 |
| 按钮点击穿透到世界 | 依赖 UI-06；本 issue 的验收必须包含“点按钮不施法” |
| 全局 nearest 让 UI 发糊 | UI 单独 linear sampler；必要时预缩放 2× |
