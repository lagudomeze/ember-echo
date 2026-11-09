# M1.1 / M1.2 预览图（PixelForge 真素材 + 待机动画）

无窗口环境下用真实素材 + app 渲染规则合成的游戏画面，供 Lead/用户查验。**不是 Bevy 渲染截图**。

| 文件 | 内容 |
|---|---|
| `scene_preview.png` | 1280×720 游戏窗口画面：森林空地（程序化地面/水 + PixelForge 树/岩）、5 个单位（待机动画第 0 帧，native 1:1）、单位/树影椭圆、y-sort |
| `hud_preview.png` | 在 `scene_preview` 上叠加 HUD 布局 mock（HP/MP 条、4 格真技能图标、波次、战斗日志、操作说明） |
| `art_contact_sheet.png` | PixelForge 真素材清单（名称 + 像素尺寸，透明背景用棋盘格衬底） |
| `idle_animation_strip.png` | M1.2：4 个单位待机动画各抽 6 帧（3× 放大），标单位名/格子尺寸/帧数/帧时长/帧号 |

## 与游戏内渲染的对应关系

- `TILE = 32`，`world = (tile.x*32, -tile.y*32)`，相机 FixedVertical(720) + 窗口 1280×720
  → 24×16 空地左上角落在屏幕 `(256, 104)`；
- 单位：`Anchor::BOTTOM_CENTER` 锚在脚底（`feet = 格中心 + 10px`），native 像素 1:1；
  M1.2 起 body 用 `visuals/animations/<unit>/sheet.png` + `TextureAtlasLayout` 逐帧播放；
- 树/岩石：真素材 native 1:1，底边中点锚在格中心；y-sort `z = tile.y * 0.032`
  （装饰 +0.004、单位 +0.010、阴影略低）；
- 阴影：`render.rs` 的 `unit_shadow_size` / `prop_shadow_size` 同比例椭圆；
- 地面/水：`crates/app/src/visuals.rs` 的程序化 16×16 纹理（Rust 单测导出 PPM）。

## 待机动画数据（`visuals.rs` 的 `IdleAnim` 表）

| 单位 | sheet | cell | frames | frame | 布局 |
|---|---|---|---|---|---|
| player_pyromancer | 344×132 | 43×66 | 14 | 143ms | 8 列 × 2 行 |
| wolf | 528×132 | 66×66 | 14 | 143ms | 8 列 × 2 行 |
| goblin_archer | 448×198 | 56×66 | 17 | 118ms | 8 列 × 3 行 |
| shield_guard | 472×132 | 59×66 | 16 | 125ms | 8 列 × 2 行 |
| training_dummy | —（无动画，保持静态立绘） | 46×66 | — | — | — |

`IdleAnim.frame_at(elapsed_secs)`（`idle_frame` 纯函数）按毫秒循环取帧；
美术抽查结果显示各帧脚底对齐一致（无上下抖动）。

## 重新生成

```powershell
# 1) 导出程序化地面/水纹理（Rust 端，保证与游戏一致）
cargo test --offline -p app --lib -- --ignored dump_textures

# 2) 合成预览图（脚本依赖 Pillow；DSH 环境用 bundled python）
python docs/design/_wip/m1-preview/build_previews.py
```

输出同时写到 `docs/design/_wip/m1-preview/` 与 `target/visual-preview/`（后者带 `m1_` 前缀）。

> 说明：HUD 为布局 mock（非像素级精确）；真实窗口里中文姓名/日志受默认字体无 CJK 影响，
> 可能显示空白/方块（不 panic），HUD 自生成文案已全部英文、技能名回退 ASCII id。
