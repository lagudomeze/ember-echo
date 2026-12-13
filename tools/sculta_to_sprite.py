#!/usr/bin/env python3
"""Sculta GLB -> 等距像素立绘 / sprite sheet（离线软件光栅化，零 GPU 依赖）。

为什么需要这一步：
    游戏（余烬回响）是 2D 等距像素画面，渲染层只吃 `Sprite` + `sheet.json`；
    Sculta 产出的却是三维水密实体（GLB/OBJ/STL）。本脚本把 3D 模型按游戏的
    等距取景（2:1 菱形，相机仰角 atan(0.5)≈26.57°）正交投影，再做限色与
    描边，直接烤成 `data/visuals/` 能用的像素素材。

负责什么：
    - 解析 GLB（二进制 glTF）里的节点、三角网格与材质基色；
    - 正交等距投影 + z-buffer + 平面光照（key/fill 两盏，来自屏幕左上）；
    - 4× 超采样后按面积降采样，边缘干净、没有锯齿噪点；
    - 全帧共用一套限色调色板（避免帧间闪色）+ 1px 外描边；
    - 输出单帧立绘、待机 sheet、Aseprite 风格 `sheet.json` 与放大预览。

不负责什么：
    - 不做骨骼动画；待机帧只有整身 1px 起伏 + 自发光呼吸；
    - 不碰 Rust 代码：接 `UnitLook` / 动画表仍是人工步骤。

用法：
    sculta eval --scene --out warden.glb warden.sculta
    python tools/sculta_to_sprite.py warden.glb --name ember_warden --height 68 --frames 6
"""

from __future__ import annotations

import argparse
import json
import math
import struct
from dataclasses import dataclass
from pathlib import Path

import numpy as np
from PIL import Image

# 相机仰角：等距 2:1 菱形 = atan(0.5)，与游戏 ISO_TILE_W/H = 64/32 一致。
CAMERA_PITCH_DEG = 26.565
# 相机方位：从角色右前方看（立绘的 iso45 视角，正面与右侧同时可见）。
CAMERA_YAW_DEG = 45.0
# 超采样倍率：4× 时 68px 高的立绘内部按 272px 渲染。
SUPERSAMPLE = 4
# 描边：近黑偏暖，纯黑在暗部会糊成一片。
OUTLINE_RGB = (18, 15, 17)
# 影调：ambient 越高越"平"，diffuse 越高体积感越强。
# pixel 阶段只有十来个色阶，正面必须够亮才看得清，所以环境光偏高、
# key 光偏正面（见 main 里的 light 权重）。
SHADE_AMBIENT = 0.56
SHADE_DIFFUSE = 0.52
# 自发光（余烬符文）的基础增亮。
EMISSIVE_BOOST = 1.45


# ---------------------------------------------------------------------------
# GLB 解析
# ---------------------------------------------------------------------------

_CTYPE = {5120: np.int8, 5121: np.uint8, 5122: np.int16, 5123: np.uint16, 5125: np.uint32, 5126: np.float32}
_NCOMP = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}
_GLB_MAGIC = 0x46546C67
_CHUNK_JSON = 0x4E4F534A
_CHUNK_BIN = 0x004E4942


def load_glb(path: Path) -> tuple[dict, bytes]:
    """读二进制 glTF，返回 (json 段, bin 段)。"""
    data = path.read_bytes()
    magic, version, total = struct.unpack_from("<III", data, 0)
    if magic != _GLB_MAGIC:
        raise ValueError(f"{path} 不是 GLB（magic={magic:#x}）")
    if version != 2:
        raise ValueError(f"{path} 的 glTF 版本是 {version}，只支持 2")
    offset, chunks = 12, {}
    while offset < total:
        length, kind = struct.unpack_from("<II", data, offset)
        chunks[kind] = data[offset + 8 : offset + 8 + length]
        offset += 8 + length
    return json.loads(chunks[_CHUNK_JSON].decode("utf-8")), chunks[_CHUNK_BIN]


def read_accessor(gltf: dict, blob: bytes, index: int) -> np.ndarray:
    """读 accessor（只处理 VEC3/SCALAR，够 GLB 导出用）。"""
    acc = gltf["accessors"][index]
    view = gltf["bufferViews"][acc["bufferView"]]
    dtype = np.dtype(_CTYPE[acc["componentType"]])
    count = acc["count"]
    ncomp = _NCOMP[acc["type"]]
    start = view.get("byteOffset", 0) + acc.get("byteOffset", 0)
    stride = view.get("byteStride") or dtype.itemsize * ncomp
    if stride == dtype.itemsize * ncomp:
        flat = np.frombuffer(blob, dtype=dtype, count=count * ncomp, offset=start)
        return flat.reshape(count, ncomp).astype(np.float64)
    rows = [np.frombuffer(blob, dtype=dtype, count=ncomp, offset=start + i * stride) for i in range(count)]
    return np.array(rows, dtype=np.float64)


def node_matrix(node: dict) -> np.ndarray:
    """节点局部矩阵：优先 matrix，否则 T*R*S（glTF 列主序）。"""
    if "matrix" in node:
        return np.array(node["matrix"], dtype=np.float64).reshape(4, 4).T
    t = np.array(node.get("translation", [0, 0, 0]), dtype=np.float64)
    q = np.array(node.get("rotation", [0, 0, 0, 1]), dtype=np.float64)
    s = np.array(node.get("scale", [1, 1, 1]), dtype=np.float64)
    x, y, z, w = q
    rot = np.array(
        [
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
        ]
    )
    m = np.eye(4)
    m[:3, :3] = rot * s
    m[:3, 3] = t
    return m


@dataclass
class Material:
    """一个材质：sRGB 基色 + 是否自发光（余烬符文用）。"""

    name: str
    rgb: np.ndarray
    emissive: bool


def srgb_from_linear(c: float) -> float:
    """glTF 的 baseColorFactor 是线性值；像素画要的是显示值。"""
    return 12.92 * c if c <= 0.0031308 else 1.055 * (c ** (1 / 2.4)) - 0.055


def collect_materials(gltf: dict) -> list[Material]:
    """材质表；缺失时补一个中性灰。"""
    mats: list[Material] = []
    for i, m in enumerate(gltf.get("materials", [])):
        pbr = m.get("pbrMetallicRoughness", {})
        lin = np.array(pbr.get("baseColorFactor", [0.8, 0.8, 0.8, 1.0])[:3], dtype=np.float64)
        rgb = np.array([srgb_from_linear(float(c)) for c in lin])
        emissive = bool(np.any(np.array(m.get("emissiveFactor", [0, 0, 0])) > 0.01))
        mats.append(Material(m.get("name", f"mat{i}"), rgb, emissive))
    if not mats:
        mats.append(Material("default", np.array([0.8, 0.8, 0.8]), False))
    return mats


def collect_triangles(gltf: dict, blob: bytes) -> tuple[np.ndarray, np.ndarray, list[str]]:
    """把所有节点下的三角面烘焙到世界坐标，返回 (tris[N,3,3], mat_index[N])。

    glTF 是 Y-up（Sculta 导出时带 `extras.sculta_yup` 已转换），本管线统一按
    Z-up 取景，因此这里做一次绕 X 轴 +90° 的换轴： (x, y, z) -> (x, -z, y)。
    """
    tris_out: list[np.ndarray] = []
    mat_out: list[np.ndarray] = []
    names: list[np.ndarray] = []
    yup_to_zup = np.array([[1, 0, 0, 0], [0, 0, -1, 0], [0, 1, 0, 0], [0, 0, 0, 1]], dtype=np.float64)

    def walk(node_index: int, parent: np.ndarray) -> None:
        node = gltf["nodes"][node_index]
        world = parent @ node_matrix(node)
        if "mesh" in node:
            for prim in gltf["meshes"][node["mesh"]]["primitives"]:
                if prim.get("mode", 4) != 4:
                    continue
                pos = read_accessor(gltf, blob, prim["attributes"]["POSITION"])
                if "indices" in prim:
                    idx = read_accessor(gltf, blob, prim["indices"]).astype(np.int64).reshape(-1)
                else:
                    idx = np.arange(len(pos))
                homo = np.hstack([pos, np.ones((len(pos), 1))])
                world_pos = (homo @ world.T)[:, :3]
                tri = world_pos[idx].reshape(-1, 3, 3)
                tris_out.append(tri)
                mat_out.append(np.full(len(tri), prim.get("material", 0), dtype=np.int64))
                names.append(np.full(len(tri), node.get("name", f"node{node_index}"), dtype=object))
        for child in node.get("children", []):
            walk(child, world)

    for root in gltf.get("scenes", [{}])[gltf.get("scene", 0)].get("nodes", []):
        walk(root, yup_to_zup)
    if not tris_out:
        raise ValueError("GLB 里没有三角面")
    return np.concatenate(tris_out), np.concatenate(mat_out), np.concatenate(names)


# ---------------------------------------------------------------------------
# 相机与光栅化
# ---------------------------------------------------------------------------


@dataclass
class Camera:
    """正交等距相机：给出屏幕右向 / 上向 / 朝相机方向三个世界向量。"""

    yaw_deg: float = CAMERA_YAW_DEG
    pitch_deg: float = CAMERA_PITCH_DEG

    def basis(self) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
        yaw = math.radians(self.yaw_deg)
        pitch = math.radians(self.pitch_deg)
        eye = np.array([math.sin(yaw) * math.cos(pitch), math.cos(yaw) * math.cos(pitch), math.sin(pitch)])
        eye /= np.linalg.norm(eye)
        forward = -eye
        right = np.cross(forward, np.array([0.0, 0.0, 1.0]))
        right /= np.linalg.norm(right)
        up = np.cross(right, forward)
        return right, up, eye


def project(points: np.ndarray, cam: Camera) -> tuple[np.ndarray, np.ndarray]:
    """世界点 -> (屏幕 xy, 深度)；深度越大离相机越近。"""
    right, up, eye = cam.basis()
    return np.stack([points @ right, points @ up], axis=-1), points @ eye


def rasterize(
    tris: np.ndarray,
    tri_rgb: np.ndarray,
    screen: np.ndarray,
    depth: np.ndarray,
    width: int,
    height: int,
    tri_flat: np.ndarray,
) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """z-buffer 平面着色；screen 为 [N,3,2] 屏幕坐标，depth 为 [N,3]。

    tri_flat 标记自发光面：返回的 flat 图用来在后续步骤里跳过影调与抖动，
    保证符文/火光保持纯色，不会被抖成花点。
    """
    rgb = np.zeros((height, width, 3), dtype=np.float64)
    zbuf = np.full((height, width), -np.inf, dtype=np.float64)
    mask = np.zeros((height, width), dtype=bool)
    flat = np.zeros((height, width), dtype=bool)

    normals = np.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0])
    valid = np.linalg.norm(normals, axis=1) > 1e-9

    for i in range(len(tris)):
        if not valid[i]:
            continue
        xs, ys = screen[i, :, 0], screen[i, :, 1]
        min_x, max_x = max(int(np.floor(xs.min())), 0), min(int(np.ceil(xs.max())), width - 1)
        min_y, max_y = max(int(np.floor(ys.min())), 0), min(int(np.ceil(ys.max())), height - 1)
        if min_x > max_x or min_y > max_y:
            continue
        ax, ay, bx, by, cx, cy = xs[0], ys[0], xs[1], ys[1], xs[2], ys[2]
        denom = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy)
        if abs(denom) < 1e-9:
            continue
        gx, gy = np.meshgrid(np.arange(min_x, max_x + 1) + 0.5, np.arange(min_y, max_y + 1) + 0.5)
        w0 = ((by - cy) * (gx - cx) + (cx - bx) * (gy - cy)) / denom
        w1 = ((cy - ay) * (gx - cx) + (ax - cx) * (gy - cy)) / denom
        w2 = 1.0 - w0 - w1
        inside = (w0 >= -1e-6) & (w1 >= -1e-6) & (w2 >= -1e-6)
        if not np.any(inside):
            continue
        z = w0 * depth[i, 0] + w1 * depth[i, 1] + w2 * depth[i, 2]
        sub = zbuf[min_y : max_y + 1, min_x : max_x + 1]
        win = inside & (z > sub)
        if not np.any(win):
            continue
        sub[win] = z[win]
        rgb[min_y : max_y + 1, min_x : max_x + 1][win] = tri_rgb[i]
        mask[min_y : max_y + 1, min_x : max_x + 1][win] = True
        flat[min_y : max_y + 1, min_x : max_x + 1][win] = tri_flat[i]
    return rgb, mask.astype(np.float64), flat


def downsample(rgb: np.ndarray, mask: np.ndarray, factor: int) -> tuple[np.ndarray, np.ndarray]:
    """按面积降采样：线性空间取均值，覆盖率过半才算实心像素。"""
    h, w, _ = rgb.shape
    h2, w2 = h // factor, w // factor
    rgb = rgb[: h2 * factor, : w2 * factor]
    mask = mask[: h2 * factor, : w2 * factor]
    lin = np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4)
    lin = lin.reshape(h2, factor, w2, factor, 3).mean(axis=(1, 3))
    cov = mask.reshape(h2, factor, w2, factor).mean(axis=(1, 3))
    out = np.where(lin <= 0.0031308, 12.92 * lin, 1.055 * (lin ** (1 / 2.4)) - 0.055)
    return np.clip(out, 0.0, 1.0), cov


# ---------------------------------------------------------------------------
# 像素化后处理
# ---------------------------------------------------------------------------


def quantize(
    frames: list[np.ndarray], colors: int, dither: float, flat_masks: list[np.ndarray]
) -> list[np.ndarray]:
    """全帧共用一套调色板（中位切分），逐像素映射到最近色。

    dither > 0 时用 4×4 Bayer 有序抖动，在最近两个色之间按距离比切换：
    平整的金属面上会出现像素画常见的点状过渡，避免大块死板的纯色。
    """
    pixels = np.concatenate([f[..., :3][f[..., 3] > 0] for f in frames if np.any(f[..., 3] > 0)])
    if len(pixels) == 0:
        return frames
    strip = Image.fromarray(pixels.reshape(-1, 1, 3).astype(np.uint8), "RGB")
    n_colors = max(2, min(colors, len(np.unique(pixels, axis=0))))
    palette = strip.quantize(colors=n_colors, method=Image.Quantize.MEDIANCUT).getpalette()[: n_colors * 3]
    palette = np.unique(np.array(palette, dtype=np.int32).reshape(-1, 3), axis=0)

    # 4×4 Bayer 阈值矩阵，归一化到 [0,1)
    bayer = np.array(
        [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]], dtype=np.float64
    ) / 16.0

    out: list[np.ndarray] = []
    for frame in frames:
        solid = frame[..., 3] > 0
        if not np.any(solid):
            out.append(frame)
            continue
        flat = frame[..., :3].astype(np.int32)[solid]
        d = ((flat[:, None, :] - palette[None, :, :]) ** 2).sum(axis=2)
        order = np.argsort(d, axis=1)
        nearest, second = order[:, 0], order[:, 1] if palette.shape[0] > 1 else order[:, 0]
        chosen = nearest
        if dither > 0.0 and palette.shape[0] > 1:
            d0 = d[np.arange(len(flat)), nearest]
            d1 = d[np.arange(len(flat)), second]
            ratio = d0 / np.maximum(d0 + d1, 1e-9) * dither
            ys, xs = np.nonzero(solid)
            threshold = bayer[ys % 4, xs % 4]
            # 自发光像素不参与抖动，否则火光会变成花点。
            threshold = np.where(flat_masks[len(out)][solid], 1e9, threshold)
            chosen = np.where(ratio > threshold, second, nearest)
        frame = frame.copy()
        frame[solid, :3] = palette[chosen].astype(np.uint8)
        out.append(frame)
    return out


def add_outline(frame: np.ndarray) -> np.ndarray:
    """在透明像素上画 1px 外描边（八邻域膨胀 - 本体）。"""
    solid = frame[..., 3] > 0
    grown = np.zeros_like(solid)
    for dy in (-1, 0, 1):
        for dx in (-1, 0, 1):
            if dx or dy:
                grown |= np.roll(np.roll(solid, dy, axis=0), dx, axis=1)
    ring = grown & ~solid
    out = frame.copy()
    out[ring, :3] = OUTLINE_RGB
    out[ring, 3] = 255
    return out


def crop(frame: np.ndarray) -> np.ndarray:
    """裁到内容边界（与既有 PixelForge 立绘一致，素材本身不留空白）。"""
    return frame[content_box(frame)]


def content_box(frame: np.ndarray) -> tuple[slice, slice]:
    """内容边界的 (行切片, 列切片)；空图返回全幅。"""
    ys, xs = np.nonzero(frame[..., 3])
    if len(ys) == 0:
        return slice(0, frame.shape[0]), slice(0, frame.shape[1])
    return slice(ys.min(), ys.max() + 1), slice(xs.min(), xs.max() + 1)


# ---------------------------------------------------------------------------
# 输出
# ---------------------------------------------------------------------------


def write_sheet(frames: list[np.ndarray], out_dir: Path, duration_ms: int) -> None:
    """写 Aseprite 风格规则网格 sheet + sheet.json（8 列）。"""
    cell_h = max(f.shape[0] for f in frames)
    cell_w = max(f.shape[1] for f in frames)
    cols = 8
    rows = math.ceil(len(frames) / cols)
    canvas = Image.new("RGBA", (cell_w * cols, cell_h * rows), (0, 0, 0, 0))
    entries = []
    for i, frame in enumerate(frames):
        col, row = i % cols, i // cols
        x, y = col * cell_w, row * cell_h
        canvas.alpha_composite(Image.fromarray(frame, "RGBA"), (x, y))
        entries.append(
            {
                "filename": f"idle/{i + 1:04d}.png",
                "frame": {"x": x, "y": y, "w": cell_w, "h": cell_h},
                "rotated": False,
                "trimmed": False,
                "spriteSourceSize": {"x": 0, "y": 0, "w": cell_w, "h": cell_h},
                "sourceSize": {"w": cell_w, "h": cell_h},
                "duration": duration_ms,
            }
        )
    canvas.save(out_dir / "sheet.png")
    meta = {
        "frames": entries,
        "meta": {
            "app": "sculta_to_sprite",
            "version": "1.0",
            "image": "sheet.png",
            "format": "RGBA8888",
            "size": {"w": canvas.width, "h": canvas.height},
            "scale": "1",
            "frameTags": [{"name": "idle", "from": 0, "to": len(frames) - 1, "direction": "forward"}],
            "layers": [{"name": "idle", "opacity": 255, "blendMode": "normal"}],
        },
    }
    (out_dir / "sheet.json").write_text(json.dumps(meta, ensure_ascii=False, indent=2), encoding="utf-8")


def write_preview(frame: np.ndarray, out_dir: Path, scale: int = 4) -> None:
    """放大预览：深色棋盘底 + 最近邻放大，方便肉眼检查像素。"""
    up = Image.fromarray(frame, "RGBA").resize((frame.shape[1] * scale, frame.shape[0] * scale), Image.Resampling.NEAREST)
    board = Image.new("RGBA", (up.width + 16, up.height + 16), (26, 24, 30, 255))
    for y in range(0, board.height, 8):
        for x in range(0, board.width, 8):
            if (x // 8 + y // 8) % 2 == 0:
                board.paste((34, 31, 38, 255), (x, y, min(x + 8, board.width), min(y + 8, board.height)))
    board.alpha_composite(up, (8, 8))
    board.save(out_dir / "preview.png")


# ---------------------------------------------------------------------------
# 主流程
# ---------------------------------------------------------------------------


def main() -> int:
    parser = argparse.ArgumentParser(description="Sculta GLB -> 等距像素 sprite")
    parser.add_argument("glb", type=Path)
    parser.add_argument("--name", required=True, help="输出文件名（不需要扩展名）")
    parser.add_argument("--height", type=int, default=68, help="立绘像素高度（含头饰/武器投影）")
    parser.add_argument("--frames", type=int, default=1, help="待机帧数（1 = 只出单张立绘）")
    parser.add_argument("--colors", type=int, default=22, help="限色板大小")
    parser.add_argument("--dither", type=float, default=0.5, help="有序抖动强度 0–1（0 关闭）")
    parser.add_argument("--gradient", type=float, default=0.14, help="上亮下暗的竖向影调 0–0.4")
    parser.add_argument("--yaw", type=float, default=CAMERA_YAW_DEG)
    parser.add_argument("--pitch", type=float, default=CAMERA_PITCH_DEG)
    parser.add_argument("--glow", type=float, default=0.18, help="自发光逐帧呼吸幅度（0 关闭）")
    parser.add_argument("--only", default=None, help="只画名字含该子串的节点（调试用，逗号分隔）")
    parser.add_argument("--hide", default=None, help="跳过名字含该子串的节点（调试用，逗号分隔）")
    parser.add_argument("--out-dir", type=Path, default=Path("target/sculta/out"))
    args = parser.parse_args()

    gltf, blob = load_glb(args.glb)
    materials = collect_materials(gltf)
    tris, mat_id, names = collect_triangles(gltf, blob)

    if args.only or args.hide:
        keep = np.ones(len(tris), dtype=bool)
        if args.only:
            keep &= np.array([any(tok in n for tok in args.only.split(",")) for n in names])
        if args.hide:
            keep &= ~np.array([any(tok in n for tok in args.hide.split(",")) for n in names])
        if not np.any(keep):
            raise SystemExit("--only/--hide 过滤后没有剩下任何面")
        tris, mat_id = tris[keep], mat_id[keep]

    base_rgb = np.stack([m.rgb for m in materials])[mat_id]
    emissive = np.array([m.emissive for m in materials], dtype=bool)[mat_id]
    normals = np.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0])
    normals /= np.maximum(np.linalg.norm(normals, axis=1, keepdims=True), 1e-12)

    cam = Camera(args.yaw, args.pitch)
    right, up, eye = cam.basis()
    # key 光：屏幕左上前方。eye 分量大 -> 朝镜头的正面不会掉进暗部。
    light = -(0.42 * right) + 0.58 * up + 0.80 * eye
    light /= np.linalg.norm(light)
    lambert = np.clip(normals @ light, 0.0, 1.0)
    shade = np.clip(SHADE_AMBIENT + SHADE_DIFFUSE * lambert, 0.0, 1.12)[:, None]

    screen, depth = project(tris.reshape(-1, 3), cam)
    screen = screen.reshape(-1, 3, 2)
    depth = depth.reshape(-1, 3)
    lo, hi = screen.reshape(-1, 2).min(axis=0), screen.reshape(-1, 2).max(axis=0)
    center = (lo + hi) * 0.5

    render_h = args.height * SUPERSAMPLE
    render_w = int(math.ceil((hi[0] - lo[0]) / (hi[1] - lo[1]) * render_h)) + SUPERSAMPLE * 4
    scale = (render_h * 0.96) / (hi[1] - lo[1])

    frames: list[np.ndarray] = []
    flat_frames: list[np.ndarray] = []
    for i in range(args.frames):
        pulse = 1.0 + args.glow * math.sin(2 * math.pi * i / max(args.frames, 1))
        # 待机：整身 1px 起伏（脚部由引擎投影分离，允许轻微浮空）
        bob = 0.0 if args.frames == 1 else (1.0 - math.cos(2 * math.pi * i / args.frames)) * 0.5 * SUPERSAMPLE
        tri_rgb = np.clip(base_rgb * shade, 0.0, 1.0)
        tri_rgb[emissive] = np.clip(base_rgb[emissive] * EMISSIVE_BOOST * pulse, 0.0, 1.0)

        sx = (screen[..., 0] - center[0]) * scale + render_w * 0.5
        sy = render_h * 0.5 - (screen[..., 1] - center[1]) * scale - bob
        tri_flat = emissive
        rgb_buf, mask_buf, flat_buf = rasterize(
            tris, tri_rgb, np.stack([sx, sy], axis=-1), depth, render_w, render_h, tri_flat
        )
        rgb_ds, cov_ds = downsample(rgb_buf, mask_buf, SUPERSAMPLE)
        fh, fw = flat_buf.shape[0] // SUPERSAMPLE, flat_buf.shape[1] // SUPERSAMPLE
        flat_ds = (
            flat_buf[: fh * SUPERSAMPLE, : fw * SUPERSAMPLE]
            .astype(np.float64)
            .reshape(fh, SUPERSAMPLE, fw, SUPERSAMPLE)
            .mean(axis=(1, 3))
            > 0.5
        )

        # 竖向影调：顶部提亮、脚下压暗，像素画里用来把大块平面"画"出体积。
        if args.gradient > 0.0:
            ys_norm = np.linspace(1.0, 0.0, rgb_ds.shape[0])[:, None, None]
            ramp = 1.0 + args.gradient * (2.0 * ys_norm - 1.0)
            rgb_ds = np.clip(rgb_ds * np.where(flat_ds[..., None], 1.0, ramp), 0.0, 1.0)

        rgba = np.zeros((*rgb_ds.shape[:2], 4), dtype=np.uint8)
        rgba[..., :3] = np.clip(rgb_ds * 255.0, 0, 255).astype(np.uint8)
        rgba[..., 3] = np.where(cov_ds > 0.5, 255, 0).astype(np.uint8)
        box = content_box(rgba)
        frames.append(rgba[box])
        flat_frames.append(flat_ds[box])

    frames = quantize(frames, args.colors, args.dither, flat_frames)
    frames = [crop(add_outline(f)) for f in frames]

    out_dir = args.out_dir
    out_dir.mkdir(parents=True, exist_ok=True)
    Image.fromarray(frames[0], "RGBA").save(out_dir / f"{args.name}.png")
    write_preview(frames[0], out_dir)
    if len(frames) > 1:
        write_sheet(frames, out_dir, duration_ms=143)
    print(f"{args.name}: {frames[0].shape[1]}x{frames[0].shape[0]}px, {len(frames)} 帧 -> {out_dir}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
