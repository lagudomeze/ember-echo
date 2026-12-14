# tools/sculta — 3D 硬表面建模 → 等距像素素材

用 [Sculta](https://sculta.org/zh/) 的 `.sculta` 脚本建 3D，再烤成游戏能用的像素立绘/待机图集。
完整背景、实测数据与接入步骤见 [`docs/design/美术资产-v1.md`](../../docs/design/美术资产-v1.md) §7。

## 目录

| 文件 | 说明 |
|---|---|
| `ember_warden.sculta` | 熔铁守卫（39 部件，重甲构装体 + 鸢盾 + 战锤） |
| `ember_brazier.sculta` | 余烬灯柱（10 部件，道具样例） |
| `out/` | 产物：立绘、`sheet.png` / `sheet.json`、预览、与现有单位的对照图 |
| `lineup.py` | 生成对照图 |
| `../sculta_to_sprite.py` | GLB → 正交等距 → 限色/抖动/描边 → 像素素材 |

## 跑一遍

```powershell
# node 不在 PATH 时先补（DSH 自带）
$env:PATH = "C:\Users\lagudomeze\.dsh\dsh-runtimes\dsh-primary-runtime\dependencies\node\bin;$env:PATH"

npx -y -p sculta-3d sculta eval --scene --out target/sculta/warden.glb `
    --render tools/sculta/out/warden_iso.png --view iso --size 640 tools/sculta/ember_warden.sculta

python tools/sculta_to_sprite.py target/sculta/warden.glb `
    --name ember_warden --height 69 --frames 6 --colors 26 --out-dir tools/sculta/out/ember_warden

python tools/sculta/lineup.py
```

## 语法注意（写新模型前先看）

- 注释用 `#`；`//` 会报错。
- `rot` / `scale` 绕**世界原点**，顺序必须 `造型 -> rot/scale -> move`。
- `color()` 会替换材质，发光件只能用 `mat(..., emissive=...)`，两者不要混用。
- 下划线开头的部件（`_visor_cut`）是布尔工具，不会进入 `--scene` 导出。
- 66px 立绘上 1px ≈ 33mm，小于 60mm 的细节不要建模。
