#!/usr/bin/env python3
"""M1.1/M1.2 预览图生成器（无窗口环境下用真实素材合成游戏画面，供 Lead/用户查验）。

用途：
1. `scene_preview.png` —— 用 PixelForge 真素材 + 程序化地面纹理，按 app 实际渲染规则
   （TILE=32、y-sort z、bottom-center 锚点、单位/树影椭圆）合成 1280x720 游戏画面；
   单位取**待机动画第 0 帧**（M1.2）；没有动画的单位回退静态立绘；
2. `hud_preview.png` —— 在上面叠加 HUD 布局 mock（HP/MP 条、4 格真技能图标、日志等）；
3. `art_contact_sheet.png` —— 真素材清单（名称 + 像素尺寸）；
4. `idle_animation_strip.png` —— 4 个单位待机动画抽样帧（名称/帧号/格子尺寸/帧时长）。

前置（程序化地面/水纹理由 Rust 单测导出，保证和游戏内一致）：
    cargo test --offline -p app --lib -- --ignored dump_textures
（输出在 `target/visual-preview/material_*.ppm`。）

注意：这是**预览合成**，不是 Bevy 渲染结果；地面纹理变体/动效/光照等细节为近似。
坐标换算与 `crates/app/src/render.rs` 保持一致：
    world = (tile.x * TILE, -tile.y * TILE)，TILE = 32
    相机 FixedVertical(720)、窗口 1280x720 → 空地(24x16) 左上角落在屏幕 (256, 104)
"""

import json
import math
import os
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[4]
DATA = ROOT / "data"
VISUALS = DATA / "visuals"
PROC = ROOT / "target" / "visual-preview"
OUT = Path(__file__).resolve().parent

TILE = 32
WINDOW = (1280, 720)
ARENA_OFF = (256, 104)  # 空地(24*32=768, 16*32=512) 在窗口里的左上角
CLEAR = (9, 19, 11)  # render.rs 的 ClearColor 近似

# --- 颜色 / 字体 ------------------------------------------------------------


def hex_rgb(text):
    text = text.lstrip("#")
    return tuple(int(text[i : i + 2], 16) for i in (0, 2, 4))


def load_font(size):
    for candidate in (
        r"C:\Windows\Fonts\consola.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
    ):
        try:
            return ImageFont.truetype(candidate, size)
        except OSError:
            continue
    return ImageFont.load_default()


FONT_SMALL = load_font(13)
FONT_TINY = load_font(11)
FONT_TITLE = load_font(15)
FONT_BIG = load_font(30)


def rgba(color, alpha=255):
    return (color[0], color[1], color[2], alpha)


# --- 程序化地面纹理（读 Rust 导出的 PPM） -----------------------------------


def load_proc(name):
    path = PROC / f"material_{name}.ppm"
    if not path.exists():
        raise SystemExit(
            f"缺少 {path}；先运行：cargo test --offline -p app --lib -- --ignored dump_textures"
        )
    return Image.open(path).convert("RGBA").resize((TILE, TILE), Image.NEAREST)


GROUND_TEX = {
    "grass": load_proc("grass"),
    "dry_grass": load_proc("dry_grass"),
    "dirt": load_proc("dirt"),
    "water": load_proc("water"),
}
FALLBACK_TEX = GROUND_TEX["grass"]

# --- 真素材 -----------------------------------------------------------------

ASSETS = {entry["name"]: Image.open(VISUALS / entry["file"]).convert("RGBA") for entry in
          json.load(open(VISUALS / "manifest.json", encoding="utf-8"))}

UNIT_ART = {
    "player": ASSETS["player_pyromancer"],
    "wolf": ASSETS["wolf"],
    "goblin": ASSETS["goblin_archer"],
    "guard": ASSETS["shield_guard"],
    "dummy": ASSETS["training_dummy"],
}
TREE_ART = ASSETS["tree"]
ROCK_ART = ASSETS["rock"]
ICONS = {
    "spark": ASSETS["icon_spark"],
    "fireball": ASSETS["icon_fireball"],
    "ignite": ASSETS["icon_ignite"],
    "intercept": ASSETS["icon_intercept"],
}

# --- 待机动画 sprite sheet（PixelForge，规则网格；与 visuals.rs 的 IdleAnim 对应） ---

ANIM_MANIFEST = json.load(
    open(VISUALS / "animations" / "manifest.json", encoding="utf-8")
)
ANIM = {}
for entry in ANIM_MANIFEST:
    name = entry["name"]
    cell_w, cell_h = map(int, entry["cell"].split("x"))
    sheet = Image.open(VISUALS / entry["sheet_png"]).convert("RGBA")
    ANIM[name] = {
        "sheet": sheet,
        "cell": (cell_w, cell_h),
        "columns": sheet.width // cell_w,
        "rows": sheet.height // cell_h,
        "frames": entry["frame_count"],
        "frame_ms": entry["duration_ms"],
    }


def anim_frame(name, index):
    """取 sheet 中第 `index` 帧（行优先，索引 = sheet.json frames[] 顺序）。"""
    data = ANIM[name]
    cell_w, cell_h = data["cell"]
    index %= data["frames"]
    x = (index % data["columns"]) * cell_w
    y = (index // data["columns"]) * cell_h
    return data["sheet"].crop((x, y, x + cell_w, y + cell_h))


# 场景里的单位 key → 动画目录名（木桩没有动画）。
UNIT_ANIM_NAME = {
    "player": "player_pyromancer",
    "wolf": "wolf",
    "goblin": "goblin_archer",
    "guard": "shield_guard",
}

VOXEL = json.load(open(DATA / "voxel" / "forest_clearing.voxel.scn.json", encoding="utf-8"))
MATERIALS = VOXEL["materials"]
ARENA_W, ARENA_H = VOXEL["size"]

# --- 阴影（与 render.rs 同一比例） ------------------------------------------


def shadow_image(size):
    """椭圆软阴影（近似 render.rs 的 16x16 椭圆 alpha 纹理）。"""
    width, height = max(2, int(size[0])), max(2, int(size[1]))
    image = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)
    for y in range(height):
        for x in range(width):
            nx = (x + 0.5 - width / 2) / (width / 2)
            ny = (y + 0.5 - height / 2) / (height / 2)
            d = nx * nx + ny * ny
            if d >= 1.0:
                continue
            alpha = int((1.0 - d) ** 0.7 * 0.45 * 255)
            draw.point((x, y), fill=(0, 0, 0, alpha))
    return image


def prop_shadow_size(art_size):
    return (
        min(64.0, max(24.0, art_size[0] * 0.62)),
        min(16.0, max(10.0, art_size[1] * 0.13)),
    )


def unit_shadow_size(art_size):
    return (
        min(44.0, max(20.0, art_size[0] * 0.62)),
        min(12.0, max(9.0, art_size[1] * 0.16)),
    )


SHADOW_CACHE = {}


def get_shadow(size):
    key = (int(size[0]), int(size[1]))
    if key not in SHADOW_CACHE:
        SHADOW_CACHE[key] = shadow_image(key)
    return SHADOW_CACHE[key]


def tile_center(tile):
    """格中心在窗口里的屏幕坐标（与 render.rs 的 tile_to_world + 相机偏移一致）。"""
    return (
        ARENA_OFF[0] + tile[0] * TILE + TILE // 2,
        ARENA_OFF[1] + tile[1] * TILE + TILE // 2,
    )


# --- 合成场景 ---------------------------------------------------------------


def compose_scene():
    canvas = Image.new("RGBA", WINDOW, rgba(CLEAR))

    # 地面层：cells 逐格（地面之间不重叠，先全部画）。
    for cell in VOXEL["cells"]:
        tex = GROUND_TEX.get(cell["material"], FALLBACK_TEX)
        x, y = cell["pos"]
        canvas.alpha_composite(tex, (ARENA_OFF[0] + x * TILE, ARENA_OFF[1] + y * TILE))

    # 可排序元素：(z, 绘制函数参数)。z 规则同 render.rs：
    # 装饰物 body z = y*0.032 + 0.004；单位 body z = y*0.032 + 0.01；阴影略低。
    sortables = []

    def add_prop(tile, art, kind):
        if kind == "tree":
            material = MATERIALS["tree"]
        else:
            material = MATERIALS["rock"]
        _ = hex_rgb(material["color"])  # 真素材已带颜色，这里只用于说明数据来源
        size = art.size
        cx, cy = tile_center(tile)
        z = tile[1] * 0.032 + 0.004
        shadow = get_shadow(prop_shadow_size(size))
        shadow_pos = (cx - shadow.width // 2, int(cy + shadow.height * 0.30) - shadow.height // 2)
        body_pos = (cx - size[0] // 2, cy - size[1])
        sortables.append((z - 0.002, shadow, shadow_pos))
        sortables.append((z, art, body_pos))

    # 体积装饰：树/岩石（其它 solid 材质直接忽略，真实渲染里是色块兜底）。
    for vol in VOXEL["volumes"]:
        ox, oy = vol["origin"]
        vw, vh = vol["size"]
        material = vol["material"]
        for dy in range(vh):
            for dx in range(vw):
                tile = (ox + dx, oy + dy)
                if material == "tree":
                    add_prop(tile, TREE_ART, "tree")
                elif material == "rock":
                    add_prop(tile, ROCK_ART, "rock")

    # 单位：scene.rs 的出生点（M1 第一波/第二波 + 玩家）。
    units = [
        ("player", (3, 12)),
        ("wolf", (18, 3)),
        ("wolf", (21, 8)),
        ("goblin", (20, 13)),
        ("guard", (12, 2)),
    ]
    for name, tile in units:
        # M1.2：单位用待机动画第 0 帧（动画缺失则回退静态立绘）。
        anim_name = UNIT_ANIM_NAME.get(name)
        art = anim_frame(anim_name, 0) if anim_name in ANIM else UNIT_ART[name]
        size = art.size
        cx, cy = tile_center(tile)
        feet_y = cy + 10  # render.rs：feet = world + (0, -TILE/2 + 6) → 屏幕 +10
        z = tile[1] * 0.032 + 0.01
        shadow = get_shadow(unit_shadow_size(size))
        sortables.append(
            (z - 0.002, shadow, (cx - shadow.width // 2, feet_y - shadow.height // 2))
        )
        sortables.append((z, art, (cx - size[0] // 2, feet_y - size[1])))

    for _, image, pos in sorted(sortables, key=lambda item: item[0]):
        canvas.alpha_composite(image, (int(pos[0]), int(pos[1])))

    return canvas.convert("RGB")


# --- HUD mock ---------------------------------------------------------------


def draw_text(draw, pos, text, font, color):
    draw.text(pos, text, font=font, fill=color)


def compose_hud(scene):
    image = scene.convert("RGBA")
    overlay = Image.new("RGBA", WINDOW, (0, 0, 0, 0))
    draw = ImageDraw.Draw(overlay)

    panel = (8, 10, 8, 180)
    border = (140, 115, 51, 200)
    gold = (242, 199, 82, 255)
    white = (240, 240, 230, 255)
    green = (140, 217, 115, 255)
    dim = (140, 140, 133, 255)

    # 左上：HP/MP
    draw.rectangle((16, 16, 316, 118), fill=panel, outline=border, width=1)
    draw_text(draw, (24, 22), "PYROMANCER  Lv.1", FONT_TITLE, gold)
    draw.rectangle((24, 46, 308, 62), fill=(26, 5, 5, 230))
    draw.rectangle((24, 46, 24 + int(284 * 37 / 60), 62), fill=(199, 51, 41, 255))
    draw.rectangle((24, 68, 308, 80), fill=(5, 10, 31, 230))
    draw.rectangle((24, 68, 24 + int(284 * 33 / 44), 80), fill=(56, 107, 217, 255))
    draw_text(draw, (24, 86), "HP 37/60    MP 33/44", FONT_SMALL, white)

    # 顶部：波次
    wave = "WAVE 1 / 2"
    wave_box = draw.textbbox((0, 0), wave, font=FONT_TITLE)
    draw_text(draw, ((WINDOW[0] - (wave_box[2] - wave_box[0])) // 2, 14), wave, FONT_TITLE, gold)

    # 右上：战斗日志（示例行，真实游戏是中文短句）
    log_x = WINDOW[0] - 16 - 340
    draw.rectangle((log_x, 16, log_x + 340, 170), fill=panel, outline=border, width=1)
    draw_text(draw, (log_x + 8, 22), "COMBAT LOG", FONT_SMALL, gold)
    for index, line in enumerate(
        [
            "wolf takes 7 damage",
            "ignite: burning 3 stacks",
            "guard starts guard_cleave!",
            "SPACE to interrupt",
            "goblin_archer is aiming",
            "spark hits shield_guard",
        ]
    ):
        draw_text(draw, (log_x + 8, 44 + index * 18), line, FONT_TINY, white)

    # 底部技能栏：4 格真图标
    slots = ["spark", "fireball", "ignite", "intercept"]
    slot_w, slot_h, gap = 112, 92, 8
    total = len(slots) * slot_w + (len(slots) - 1) * gap
    start_x = (WINDOW[0] - total) // 2
    start_y = WINDOW[1] - 14 - slot_h
    for index, talent in enumerate(slots):
        x = start_x + index * (slot_w + gap)
        draw.rectangle((x, start_y, x + slot_w, start_y + slot_h), fill=(8, 12, 8, 200),
                       outline=(158, 128, 56, 230), width=2)
        key = f"[{index + 1}]"
        key_box = draw.textbbox((0, 0), key, font=FONT_TINY)
        draw_text(draw, (x + (slot_w - (key_box[2] - key_box[0])) // 2, start_y + 5), key,
                  FONT_TINY, gold)
        icon = ICONS[talent]
        icon_h = 40
        icon_w = max(18, int(icon.size[0] * icon_h / icon.size[1]))
        icon_small = icon.resize((icon_w, icon_h), Image.NEAREST)
        overlay.alpha_composite(icon_small, (x + (slot_w - icon_w) // 2, start_y + 24))
        cd = "READY" if index != 1 else "CD 1.4s"
        cd_color = green if index != 1 else (242, 153, 51, 255)
        cd_box = draw.textbbox((0, 0), cd, font=FONT_TINY)
        draw_text(draw, (x + (slot_w - (cd_box[2] - cd_box[0])) // 2, start_y + 70), cd,
                  FONT_TINY, cd_color)

    # 左下：操作说明
    for index, line in enumerate(
        ["WASD  move", "1-4  cast", "Tab  target", "Space  react", "Esc  pause"]
    ):
        draw_text(draw, (16, WINDOW[1] - 100 + index * 18), line, FONT_TINY, dim)

    # 底部提示：这是 mock
    hint = "HUD mock (preview only)"
    hint_box = draw.textbbox((0, 0), hint, font=FONT_TINY)
    draw_text(draw, ((WINDOW[0] - (hint_box[2] - hint_box[0])) // 2, WINDOW[1] - 8), hint,
              FONT_TINY, (110, 110, 100, 255))

    image.alpha_composite(overlay)
    return image.convert("RGB")


# --- 素材清单 ---------------------------------------------------------------


def compose_contact_sheet():
    names = [
        "player_pyromancer",
        "wolf",
        "goblin_archer",
        "shield_guard",
        "training_dummy",
        "tree",
        "rock",
        "fireball",
        "impact_ring",
        "icon_spark",
        "icon_fireball",
        "icon_ignite",
        "icon_intercept",
    ]
    scale = 3
    pad = 18
    cols = 5
    cell_w = max(ASSETS[name].size[0] for name in names) * scale + pad
    cell_h = max(ASSETS[name].size[1] for name in names) * scale + pad + 36
    rows = math.ceil(len(names) / cols)
    sheet = Image.new("RGB", (cols * cell_w + pad, rows * cell_h + pad + 40), (24, 28, 24))
    draw = ImageDraw.Draw(sheet)
    draw_text(draw, (pad, 10), "PixelForge real pixel art (no window preview)", FONT_TITLE,
              (230, 230, 200))
    for index, name in enumerate(names):
        art = ASSETS[name]
        big = art.resize((art.size[0] * scale, art.size[1] * scale), Image.NEAREST)
        col, row = index % cols, index // cols
        x = pad + col * cell_w
        y = pad + 24 + row * cell_h
        # 透明棋盘格底，便于看 alpha
        checker = Image.new("RGBA", big.size, (44, 48, 44, 255))
        checker_draw = ImageDraw.Draw(checker)
        for cy in range(0, big.size[1], 12):
            for cx in range(0, big.size[0], 12):
                if (cx // 12 + cy // 12) % 2 == 0:
                    checker_draw.rectangle((cx, cy, cx + 11, cy + 11), fill=(38, 42, 38, 255))
        checker.alpha_composite(big, (0, 0))
        sheet.paste(checker.convert("RGB"), (x, y + (cell_h - 36 - big.size[1]) // 2))
        draw_text(draw, (x, y + cell_h - 30), f"{name}  {art.size[0]}x{art.size[1]}",
                  FONT_TINY, (215, 215, 195))
    return sheet


# --- 待机动画帧条 -----------------------------------------------------------


def compose_idle_strip():
    """4 个单位各抽 6 帧，3× 放大排列，标单位名/帧号/格子尺寸/帧时长。"""
    order = ["player_pyromancer", "wolf", "goblin_archer", "shield_guard"]
    picks = 6
    scale = 3
    pad = 14
    header_h = 46
    label_h = 20
    max_cell_w = max(ANIM[name]["cell"][0] for name in order)
    max_cell_h = max(ANIM[name]["cell"][1] for name in order)
    cell_w = max_cell_w * scale + pad
    cell_h = max_cell_h * scale + pad + label_h + 8
    width = picks * cell_w + pad
    height = header_h + len(order) * cell_h + pad
    sheet = Image.new("RGB", (width, height), (30, 34, 30))
    draw = ImageDraw.Draw(sheet)
    draw_text(
        draw,
        (pad, 12),
        "PixelForge idle animations — sampled frames from sheet.png (3x)",
        FONT_TITLE,
        (232, 232, 205),
    )
    for row, name in enumerate(order):
        data = ANIM[name]
        cell_w_px, cell_h_px = data["cell"]
        row_y = header_h + row * cell_h
        draw_text(
            draw,
            (pad, row_y),
            f'{name}   cell={cell_w_px}x{cell_h_px}   frames={data["frames"]}   '
            f'{data["frame_ms"]}ms   sheet={data["sheet"].width}x{data["sheet"].height}',
            FONT_SMALL,
            (238, 238, 220),
        )
        # 抽样帧号（0 .. frames-1 均匀取 6 个，含首尾）
        indices = sorted(
            {round(i * (data["frames"] - 1) / (picks - 1)) for i in range(picks)}
        )
        for col, frame_index in enumerate(indices):
            frame = anim_frame(name, frame_index)
            big = frame.resize((frame.width * scale, frame.height * scale), Image.NEAREST)
            col_x = pad + col * cell_w
            top = row_y + 20
            # 透明棋盘格底
            checker = Image.new("RGBA", big.size, (44, 48, 44, 255))
            checker_draw = ImageDraw.Draw(checker)
            for cy in range(0, big.size[1], 12):
                for cx in range(0, big.size[0], 12):
                    if (cx // 12 + cy // 12) % 2 == 0:
                        checker_draw.rectangle(
                            (cx, cy, cx + 11, cy + 11), fill=(38, 42, 38, 255)
                        )
            checker.alpha_composite(big, (0, 0))
            x = col_x + (cell_w - pad - checker.width) // 2
            sheet.paste(checker.convert("RGB"), (x, top))
            draw_text(
                draw,
                (col_x, top + big.size[1] + 2),
                f"frame {frame_index}",
                FONT_TINY,
                (205, 205, 190),
            )
        # 基线（脚底）
        draw.line(
            [(pad, row_y + 20 + max_cell_h * scale), (width - pad, row_y + 20 + max_cell_h * scale)],
            fill=(95, 95, 88),
        )
    return sheet


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    PROC.mkdir(parents=True, exist_ok=True)

    scene = compose_scene()
    scene.save(OUT / "scene_preview.png")
    scene.save(PROC / "m1_scene_preview.png")

    hud = compose_hud(scene)
    hud.save(OUT / "hud_preview.png")
    hud.save(PROC / "m1_hud_preview.png")

    contact = compose_contact_sheet()
    contact.save(OUT / "art_contact_sheet.png")
    contact.save(PROC / "m1_art_contact_sheet.png")

    strip = compose_idle_strip()
    strip.save(OUT / "idle_animation_strip.png")
    strip.save(PROC / "m1_idle_animation_strip.png")

    print(
        "saved:",
        OUT / "scene_preview.png",
        OUT / "hud_preview.png",
        OUT / "art_contact_sheet.png",
        OUT / "idle_animation_strip.png",
    )


if __name__ == "__main__":
    main()
