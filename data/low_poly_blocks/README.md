# Low-Poly 等距方块（50×50 子集）

来源：[Ajay Karat · Devil's Work.shop — Big Pixel Isometric Block Pack](https://devilsworkshop.itch.io/big-pixel-isometric-block-pack-free-2d-sprites)。

许可：随包 `LICENSE.txt` 允许复制、修改、分发与商用，无需额外授权；署名非必需但作者欢迎。

## 入库范围

只提交 `assets_pixel_50x50/` 的 **231 个 50×50 PNG**，文件名为
`isometric_pixel_XXXX.png`。这是与当前 32px 等距瓦片/64px 世界坐标最接近的一套，
可直接当场景装饰或搭建方块。

未入库：

| 目录 | 尺寸 | 未入库原因 |
|---|---|---|
| `assets_1024x1024/` | 1024×1024 | 单张 200–460KB，全套约 60MB，超出当前需要 |
| `assets_angled_36x50/` | 36×50 | 另一套透视，当前 demo 不使用 |
| `assets_pixel_16x16/` | 16×16 | 太小，与 64px 世界像素不匹配 |
| `assets_angled_pixel_16x16/` | 16×16 | 同上 |

需要时从原始素材包解压对应目录即可；不要手工改 `50x50/` 下的文件。

## 展示位置

- `crates/test_tiled/src/ambient.rs` 的 `PROP_PATHS` 选 6 个方块作为等距场景装饰；
- 正式游戏暂未接入（方块是“建筑材料”，不是单位立绘）。
