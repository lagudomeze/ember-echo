# Spell of Mastery —— 怪物 sprite sheet

来源：[NancyGold / Spell of Mastery](https://nancygold.itch.io/) 的
*Character + Monster Sprite Pack*。原始许可文本见同目录 `README.txt`：

> **CC-BY 4.0** — Credit "NancyGold / Spell of Mastery" in your game's credits or about box.

## 入库内容

- `monsters/*.png`：19 个怪物 sheet（blob / devil / dragon / gargoyle / golem / griffin /
  horse / hydra / ifrit / imp / lizard / minotaur / observer / oculus / orc / ratman /
  spider / wraith / zombie）。
- `README.txt`：随包原始说明与许可。

未入库：`character-layers/`（112 层角色部件）与 folder-mode 怪物
（`cyclops/`、`demon/` 的逐帧 PNG），当前展示用不到。

## 帧网格

随包**没有附带每个怪物的 manifest**，所以网格按实测尺寸推断：

| 怪物 | 图片尺寸 | 规则网格 |
|---|---|---|
| `golem.png` | 1280×640 | 10 列 × 5 行，128×128 |
| `ifrit.png` | 1280×1024 | 10 列 × 8 行，128×128 |
| `wraith.png` | 1280×768 | 10 列 × 6 行，128×128 |
| `orc.png` | 1024×640 | 8 列 × 5 行，128×128 |

当前只取**第一行前 6 帧**作为待机（`app-visuals::UnitLook::idle_anim` 与
`test_tiled/src/ambient.rs`）。不同怪物的动作段不同，没有 manifest 时不要跨行取帧。

## 署名

游戏内 credits / about box 需要写：**NancyGold / Spell of Mastery**。
