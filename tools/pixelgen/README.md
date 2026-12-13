# pixelgen —— 正交素材生成工具（P5）

把「提示词 → 去背 → 像素化 → 入库」固化成两条命令，输出值一律服从
[美术规格 v2](../../docs/design/美术规格-v2.md)（64×64 画布、站立 40–48 美术像素、
shared32 色板、1px 描边、单密度 2×）。

> 工具只在**有 GPU 的生成机**上跑（ComfyUI `127.0.0.1:8300`）。仓库 CI 与
> `cargo test` 不调用它；入库结果由 `tools/check_visual_assets.ps1` 与
> `content-data::visual_manifest` 校验。

## 前置

| 项 | 要求 |
|---|---|
| 服务 | ComfyUI 0.48.0，`http://127.0.0.1:8300`（启动/停止见 `docs/design/美术资产-v1.md` §6.1） |
| 主模型 | `qwen-image-Q4_K_M.gguf`（Apache-2.0） |
| 去背 | `u2net`（Apache-2.0）；**不得用 RMBG-2.0**（CC BY-NC） |
| Python | 3.10+，`Pillow`（`postprocess.py` 用；`generate.py` 只用标准库） |

## 用法

```powershell
# 1) 生成（每个任务写 record.json：seed / 开始结束时间 / 耗时 / 显存峰值）
python tools/pixelgen/generate.py --jobs tools/pixelgen/jobs/p5_batch.json --out out/p5

# 只看工作流、不占 GPU
python tools/pixelgen/generate.py --jobs tools/pixelgen/jobs/p5_batch.json --out out/p5 --dry-run

# 2) 后处理：缩放 → 量化 shared32 → 1px 描边 → 按锚点放画布 → 自检
python tools/pixelgen/postprocess.py --batch out/p5 --out data/visuals

# 3) 入库校验
pwsh tools/check_visual_assets.ps1
cargo test -p content-data -p content-asset
```

`out/` 不进版本库；入库的是 `data/visuals/` 下的成品，并在
`data/visuals/manifest.json` 增加条目（`status = "spec_v2"`、`seed`、`pixel_size`）。

## 任务格式（`jobs/*.json`）

```json
{
  "comfy": { "base_url": "...", "width": 1328, "height": 1328, "steps": 20,
             "cfg": 4.0, "sampler": "euler", "scheduler": "simple", "shift": 3.1,
             "unet": "...", "clip": "...", "vae": "..." },
  "jobs": [{
    "name": "ember_acolyte_ortho", "kind": "unit", "seed": 20261215,
    "prompt": "...", "negative": "...", "debackground": true,
    "target": { "canvas": [64, 64], "pixel_target_h": 46, "anchor": [32, 56] },
    "output": "units/ember_acolyte_ortho.png"
  }]
}
```

- `kind = "unit"`：去背后按 alpha 包围盒缩放到站立 46（含上下描边），脚底贴 `(32,56)`。
- `kind = "tile"`：降到 32×32、边缘 wrap 融合（`wrap_px`）、不描边。
- 提示词写死"正交/俯视/透明底/无底座阴影"等约束；图块必须写
  `texture map … covers the entire image edge to edge, no single object`，
  否则 Qwen-Image 会画成等距菱形（见 `美术资产-v1.md` §6.6）。

## 已知依赖

- `generate.py` 的节点链按 `美术资产-v1.md` §6.5 拼：`UnetLoaderGGUF` / `CLIPLoader(qwen_image)`
  / `VAELoader` / `EmptySD3LatentImage` / `ModelSamplingAuraFlow` / `KSampler` /
  `VAEDecode` / `EmberRemoveBackground` / `SaveImage`。换了 ComfyUI 版本或自定义节点名，
  改 `build_workflow()` 即可；用 `--dry-run` 先核对 JSON。
- `EmberRemoveBackground` 直接输出 RGBA（内部对 MASK 取 `1 - alpha`）；不要再接
  `JoinImageWithAlpha`，否则透明底会反转。
