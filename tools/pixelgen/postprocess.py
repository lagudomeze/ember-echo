#!/usr/bin/env python3
"""P5 后处理：把生成图收成 `美术规格 v2` 的入库 PNG。

流程与规格一一对应（`docs/design/美术规格-v2.md` §7）：

    生成图（已去背 RGBA）→ 缩放到目标美术分辨率 → 量化 shared32（无抖动）
    → 1px 深色描边（图块不描）→ 按锚点放进画布 → 校验 → 写 PNG + 记录

用法::

    python tools/pixelgen/postprocess.py --batch out/p5 --out data/visuals
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

from PIL import Image

CANVAS_UNIT = (64, 64)
CANVAS_TILE = (32, 32)
PIXEL_TARGET_H = 46
PIXEL_TARGET_H_RANGE = (40, 48)
ANCHOR = (32, 56)
OUTLINE_COLOR = (0x14, 0x10, 0x0E)
PALETTE_MAX = 32


def load_palette(path: Path) -> list[tuple[int, int, int]]:
    data = json.loads(path.read_text(encoding="utf-8"))
    colors = []
    for text in data["colors"]:
        text = text.lstrip("#")
        colors.append((int(text[0:2], 16), int(text[2:4], 16), int(text[4:6], 16)))
    return colors


def quantize(img: Image.Image, palette: list[tuple[int, int, int]]) -> Image.Image:
    """最近邻量化到共享色板，保留硬 alpha（不抖动）。"""
    alpha = img.getchannel("A").point(lambda value: 255 if value >= 128 else 0)
    table = Image.new("P", (1, 1))
    # 调色板表必须是 256 项；多出来的位用首色补满。补 0 会凭空多出一个纯黑
    # 可选色，暗部像素会被量化成色板外的 (0,0,0)。
    entries = list(palette) + [palette[0]] * (256 - len(palette))
    flat = [channel for color in entries for channel in color]
    table.putpalette(flat)
    rgb = img.convert("RGB").quantize(palette=table, dither=Image.Dither.NONE).convert("RGB")
    rgb.putalpha(alpha)
    return rgb


def add_outline(img: Image.Image, color: tuple[int, int, int]) -> Image.Image:
    """在不透明区域外扩 1 像素描边。"""
    out = img.copy()
    width, height = out.size
    src = img.load()
    dst = out.load()
    for y in range(height):
        for x in range(width):
            if src[x, y][3] != 0:
                continue
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                nx, ny = x + dx, y + dy
                if 0 <= nx < width and 0 <= ny < height and src[nx, ny][3] != 0:
                    dst[x, y] = (*color, 255)
                    break
    return out


def process_unit(img: Image.Image, palette: list[tuple[int, int, int]]) -> Image.Image:
    """单位：缩放到站立 46 美术像素（含描边），脚底锚点 (32,56)。"""
    bbox = img.getchannel("A").getbbox()
    if bbox is None:
        raise ValueError("单位图为空（alpha 全 0）")
    body = img.crop(bbox)

    inner_h = PIXEL_TARGET_H - 2  # 上下各 1px 描边
    scale = inner_h / body.height
    body = body.resize(
        (max(1, round(body.width * scale)), inner_h), Image.Resampling.BOX
    )
    body = quantize(body, palette)
    body = add_outline(body, OUTLINE_COLOR)

    canvas = Image.new("RGBA", CANVAS_UNIT, (0, 0, 0, 0))
    left = ANCHOR[0] - body.width // 2
    top = ANCHOR[1] - body.height
    if left < 0 or top < 0 or left + body.width > CANVAS_UNIT[0]:
        raise ValueError(f"单位 {body.size} 放不进 64x64 画布")
    canvas.alpha_composite(body, (left, top))
    return canvas


def wrap_blend(img: Image.Image, px: int) -> Image.Image:
    """左右/上下边缘互相靠拢，平铺时接缝两侧数值连续（美术资产-v1 §6.7）。

    两侧对称处理：最外圈各取 50% 对方，向内逐层递减（k=1 时 25%）；
    读原图、写副本，避免前一圈的结果被后一圈重复混合。
    """
    width, height = img.size
    out = img.copy()
    pixels = out.load()
    source = [pixels[x, y] for y in range(height) for x in range(width)]

    def get(x: int, y: int) -> tuple[int, ...]:
        return source[y * width + x]

    def mix(a: tuple[int, ...], b: tuple[int, ...], t: float) -> tuple[int, ...]:
        return tuple(round(a[c] * (1.0 - t) + b[c] * t) for c in range(4))

    for k in range(px):
        t = 0.5 * (1.0 - k / px)
        for y in range(height):
            left, right = get(k, y), get(width - 1 - k, y)
            pixels[k, y] = mix(left, right, t)
            pixels[width - 1 - k, y] = mix(right, left, t)
        for x in range(width):
            top, bottom = get(x, k), get(x, height - 1 - k)
            pixels[x, k] = mix(top, bottom, t)
            pixels[x, height - 1 - k] = mix(bottom, top, t)
    return out


def process_tile(
    img: Image.Image, palette: list[tuple[int, int, int]], wrap_px: int
) -> Image.Image:
    """图块：降到 32×32 美术像素，边缘 wrap 融合后量化。"""
    tile = img.convert("RGBA").resize(CANVAS_TILE, Image.Resampling.BOX)
    if wrap_px:
        tile = wrap_blend(tile, wrap_px)
    return quantize(tile, palette)


def check(img: Image.Image, kind: str, palette: list[tuple[int, int, int]]) -> list[str]:
    problems = []
    width, height = img.size
    expected = CANVAS_TILE if kind == "tile" else CANVAS_UNIT
    if (width, height) != expected:
        problems.append(f"画布应为 {expected[0]}x{expected[1]}（实际 {width}x{height}）")
    pixels = img.load()
    # 透明角只约束单位/道具/图标这类贴片；图块是无缝整幅面，四角本来就不透明。
    if kind != "tile":
        for x, y in ((0, 0), (width - 1, 0), (0, height - 1), (width - 1, height - 1)):
            if pixels[x, y][3] != 0:
                problems.append(f"角点 ({x},{y}) 不透明")
        bbox = img.getchannel("A").getbbox()
        if bbox is None:
            problems.append("整图全透明")
        else:
            standing = bbox[3] - bbox[1]
            if not PIXEL_TARGET_H_RANGE[0] <= standing <= PIXEL_TARGET_H_RANGE[1]:
                problems.append(f"站立高度 {standing} 不在 40..48")
    used = {
        pixels[x, y][:3]
        for y in range(height)
        for x in range(width)
        if pixels[x, y][3] != 0
    }
    if len(used) > PALETTE_MAX:
        problems.append(f"用了 {len(used)} 色，超过 {PALETTE_MAX}")
    outside = used - set(palette) - {OUTLINE_COLOR}
    if outside:
        problems.append(f"颜色不在 shared32: {sorted(outside)[:5]}")
    return problems


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="按美术规格 v2 后处理生成图")
    parser.add_argument("--batch", required=True, type=Path, help="generate.py 的输出根")
    parser.add_argument("--out", required=True, type=Path, help="入库根（data/visuals）")
    parser.add_argument(
        "--palette", type=Path, default=Path("data/visuals/palette/shared32.json")
    )
    parser.add_argument("--jobs", type=Path, default=Path("tools/pixelgen/jobs/p5_batch.json"))
    args = parser.parse_args(argv)

    palette = load_palette(args.palette)
    jobs = {
        job["name"]: job
        for job in json.loads(args.jobs.read_text(encoding="utf-8"))["jobs"]
    }
    failures = 0
    for name, job in jobs.items():
        source = args.batch / name / "generated.png"
        if not source.is_file():
            print(f"[postprocess] 跳过 {name}：没有 {source}")
            continue
        with Image.open(source) as raw:
            if job["kind"] == "tile":
                result = process_tile(
                    raw, palette, int(job["target"].get("wrap_px", 0))
                )
            else:
                result = process_unit(raw, palette)
        problems = check(result, job["kind"], palette)
        destination = args.out / job["output"]
        destination.parent.mkdir(parents=True, exist_ok=True)
        result.save(destination)
        print(f"[postprocess] {name} -> {destination} {result.size}")
        if problems:
            failures += 1
            for problem in problems:
                print(f"[postprocess] FAIL {name}: {problem}")
        else:
            print(f"[postprocess] OK {name}")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
