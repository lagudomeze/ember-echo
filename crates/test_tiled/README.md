# test_tiled

等距地图 + Tiled 规则集的试验 crate，**不参与正式玩法**。目的只有两个：

1. 验证「Tiled 里画概念地形 → Automapping 规则集自动铺图 → 导出 TMX → Bevy 加载」这条管线；
2. 给后续地图生成（M2+）留一份可复制的资产/规则样板。

## 目录

| 路径 | 作用 |
|---|---|
| `assets/spritesheet.png` | 352×352 等距图集（11×11 个 32×32 图块），`terrain.tsx` 引用它 |
| `assets/tiled/` | Tiled 项目：概念图块集、规则地图、样板地图 |
| `tools/tiled_pipeline.py` | 生成 `assets/tiled/` 下所有 tsx/tmx/规则（含布局自检 + 参考实现） |
| `src/main.rs` | 用 `bevy_ecs_tiled` 加载 `assets/tiled/maps/demo.tmx` 的最小示例 |

## 跑起来

```powershell
cargo run -p test_tiled
```

窗口里是 20×20 的等距小岛（泥土环 + 草地 + 池塘 + 冰湖 + 随机装饰）。

## 改地图 / 改规则

完整流程（概念层怎么画、规则怎么排、怎么验证）见
[`docs/design/Tiled等距地图流程-v1.md`](../../docs/design/Tiled等距地图流程-v1.md)。

## 重新生成资产

```powershell
python crates/test_tiled/tools/tiled_pipeline.py
```

改图块分类、规则参数（`.py` 顶部常量）后必须重跑，不要手工改 `assets/tiled/` 下的生成物。
