"""等距地图 Tiled 管线生成器（样板/工具用途，不参与运行时）。

职责
----
从 `crates/test_tiled/assets/spritesheet.png`（352x352，11x11 个 32x32 图块，
素材：32x32 Pixel Isometric Tiles by scrabling, CC BY 4.0）生成一套可在 Tiled 1.12
打开、跑 Automapping 的资产：

    assets/tiled/
      ember-echo.tiled-project      项目文件（Automapping 规则指向 rules/rules.txt）
      terrain.tsx                   地形图块集（121 块，带 terrain/role/height 属性）
      concept.tsx + concept_tiles.png
                                    概念图块集（4 块半透明菱形：泥土/草地/浅水/深水）
      special.tsx + special_tiles.png
                                    Automapping 特殊图块（Empty，用于清空 Props 层）
      rules/rules.txt               规则地图清单（Tiled 按顺序应用）
      rules/01_ground_variants.tmx  概念 -> 随机美术变体
      rules/02_grass_bushes.tmx     草地 -> 概率替换为灌木整块
      rules/03_shore_foam.tmx       浅水 -> 按 4 邻域陆地情况选定向岸边泡沫
      rules/05_clear_props.tmx      清空装饰（重跑不叠加）
      rules/06_props_land.tmx       陆地 -> 概率摆放装饰
      rules/07_props_water.tmx      深水 -> 概率摆放水中礁石
      maps/demo_concept.tmx         样板地图（只有 Concept 层，即人工绘制的输入）
      maps/demo.tmx                 样板地图（生成后的 Ground/Props 层，供 Bevy 加载）

图集的高度模型（官方图的约定，8px 一级）：陆地 = 2，浅水 = 1（比陆地低 4px），
深水 = 0（比陆地低 8px）。水陆交界处的 4px 台阶靠图块自带的侧面表现。

同时用一份「参考实现」跑同样的规则，把生成结果写进 demo.tmx：没有 Tiled 的环境里
也能看到效果。参考实现只覆盖本文件用到的规则语义（单格/多格 input、随机 output
索引、rule Probability、DeleteTiles），完整语义以 Tiled 为准。

不负责：运行时地图生成、Bevy 加载（Bevy 侧见 crates/test_tiled/src/main.rs）。

用法：python crates/test_tiled/tools/tiled_pipeline.py
"""
from __future__ import annotations

import json
import math
import random
from dataclasses import dataclass, field
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

TILE = 32
COLS = 11
ROWS = 11

ASSETS = Path(__file__).resolve().parents[1] / "assets"
TILED = ASSETS / "tiled"
RULES_DIR = TILED / "rules"
MAPS_DIR = TILED / "maps"
SPRITESHEET = ASSETS / "spritesheet.png"

TILED_VERSION = "1.12.2"
CONCEPT_FIRSTGID = 1
TERRAIN_FIRSTGID = 5

# ---------------------------------------------------------------------------
# 图块分类（索引 = row * 11 + col）
#
# 高度模型（每级 8px，图块都按格子底部对齐）：
#   height=2：陆地顶面（菱形在 y=8..24，下面 8px 侧面）、浅水浪花(120)
#   height=1：浅水(110-119)、深水高水位(88-96)
#   height=0：深水(99-107)、贴地草地(42)
# ---------------------------------------------------------------------------
PH_LAND = 8
PH_SHALLOW = 12
PH_DEEP = 16

T_DIRT = list(range(0, 22)) + [25, 26]             # 泥土：两行共 22 个变体 + 2 个带草痕的
T_GRASS = [22, 23, 24, 37, 38, 39, 40]             # 草地：纯草顶
T_GRASS_BUSH = [27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 41, 43]  # 草顶+灌木/花的整块
T_GRASS_FLAT = [42]                                # 贴地草地菱形（height=0，暂只标注）

# 浅水（最后一排）：110 = 平面，111-119 = 定向岸边泡沫，120 = 浪花
T_WATER_PLAIN = 110
# 岸边泡沫：key 是「哪些方向的邻格是陆地」，value 是图块 id
# 方向 -> 菱形边：N=右上边、W=左上边、E=右下边、S=左下边（等距 2:1 网格）
T_WATER_SHORE = {
    frozenset({"N"}): 111,
    frozenset({"W"}): 112,
    frozenset({"E"}): 113,
    frozenset({"S"}): 114,
    frozenset({"N", "W"}): 115,   # 上方两条边
    frozenset({"S", "E"}): 116,   # 下方两条边
    frozenset({"W", "S"}): 117,   # 左侧两条边
    frozenset({"N", "E"}): 118,   # 右侧两条边
}
T_WATER_SURROUNDED = 119           # 四周都是陆地（或三面以上，没有专用图块时兜底）
T_WATER_WAVE = 120                 # 浪花/水花整块（高度 2，语义待确认，暂不自动放置）

# 深水：99-107 是最低一级（height=0）；88-96 是同高一级（height=1，暂留扩展）
T_DEEP = list(range(99, 108))
T_DEEP_HIGH = list(range(88, 97))

T_PROPS_LAND = {
    "flower": [44, 45, 46, 47],
    "log": [48, 49, 50, 51, 52],
    "rock": [53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67],
}
T_PROPS_WATER = list(range(68, 82))                # 水里礁石/冰岩，带浅色泡沫底座
T_PARTICLES = [82, 83, 84, 85]                     # 雪粒/水花点（散在深水上作细节）
T_EMPTY = [86, 87, 97, 98, 108, 109]

# 深水随机装饰：礁石为主、粒子点作点缀（官方深水场景里两种都有）
T_PROPS_WATER_WEIGHTED = T_PROPS_WATER * 3 + T_PARTICLES * 2

# 装饰权重：花 3、木 2、石 1（以图块数为权重，石最多但整体仍偏花木）
T_PROPS_LAND_WEIGHTED = (
    T_PROPS_LAND["flower"] * 3 + T_PROPS_LAND["log"] * 2 + T_PROPS_LAND["rock"]
)

CONCEPT_DIRT, CONCEPT_GRASS, CONCEPT_WATER, CONCEPT_DEEP = 0, 1, 2, 3
CONCEPT_NAMES = {
    CONCEPT_DIRT: "dirt",
    CONCEPT_GRASS: "grass",
    CONCEPT_WATER: "shallow_water",
    CONCEPT_DEEP: "deep_water",
}
# 概念图块也用高度分层，方便在 Tiled 里一眼看出层级
CONCEPT_LEVEL_Y = {CONCEPT_DIRT: PH_LAND, CONCEPT_GRASS: PH_LAND,
                   CONCEPT_WATER: PH_SHALLOW, CONCEPT_DEEP: PH_DEEP}
CONCEPT_COLORS = {
    CONCEPT_DIRT: (163, 112, 79, 150),
    CONCEPT_GRASS: (96, 170, 74, 150),
    CONCEPT_WATER: (115, 190, 211, 150),
    CONCEPT_DEEP: (37, 58, 94, 170),
}
CONCEPT_LABELS = {CONCEPT_DIRT: "D", CONCEPT_GRASS: "G", CONCEPT_WATER: "W", CONCEPT_DEEP: "F"}

# 方向：等距 2:1 网格里，N=(0,-1) 对应菱形右上边，W=(-1,0) 左上边，
# E=(1,0) 右下边，S=(0,1) 左下边。
DIRS = {"N": (0, -1), "W": (-1, 0), "E": (1, 0), "S": (0, 1)}

# 规则参数（集中在这里，方便调密度）
RULE_GRASS_BUSH_CHANCE = 0.12
RULE_PROPS_LAND_CHANCE = 0.12
RULE_PROPS_WATER_CHANCE = 0.08
RULE_SHORE_ROCK_CHANCE = 0.45   # 深水贴着陆地时摆礁石的概率（官方深水场景的礁石环）


# ---------------------------------------------------------------------------
# 小工具
# ---------------------------------------------------------------------------
def terrain_meta(tile_id: int) -> tuple[str, str, int]:
    """返回 (terrain, role, height)。height 是美术层级：陆地 2 / 浅水 1 / 深水 0。"""
    if tile_id in T_DIRT:
        return "dirt", "variant", 2
    if tile_id in T_GRASS:
        return "grass", "variant", 2
    if tile_id in T_GRASS_BUSH:
        return "grass", "bush", 2
    if tile_id in T_GRASS_FLAT:
        return "grass", "flat", 0
    if tile_id == T_WATER_PLAIN:
        return "shallow_water", "plain", 1
    for sides, shore_tile in T_WATER_SHORE.items():
        if tile_id == shore_tile:
            role = "shore_" + "".join(sorted(sides))
            return "shallow_water", role, 1
    if tile_id == T_WATER_SURROUNDED:
        return "shallow_water", "shore_ring", 1
    if tile_id == T_WATER_WAVE:
        return "shallow_water", "wave", 2
    if tile_id in T_DEEP:
        return "deep_water", "variant", 0
    if tile_id in T_DEEP_HIGH:
        return "deep_water", "variant_high", 1
    for group, prop_ids in T_PROPS_LAND.items():
        if tile_id in prop_ids:
            return "prop", f"prop_land_{group}", 2
    if tile_id in T_PROPS_WATER:
        return "prop", "prop_water", 0
    if tile_id in T_PARTICLES:
        return "prop", "particle", 0
    if tile_id in T_EMPTY:
        return "none", "empty", 0
    raise ValueError(f"未分类的图块 {tile_id}")


def csv_data(width: int, height: int, cells: dict[tuple[int, int], int]) -> str:
    rows = []
    for r in range(height):
        rows.append(",".join(str(cells.get((c, r), 0)) for c in range(width)))
    return ",\n".join(rows)


def layer_xml(
    layer_id: int,
    name: str,
    width: int,
    height: int,
    cells: dict[tuple[int, int], int],
    visible: bool = True,
    opacity: float | None = None,
) -> str:
    attrs = f'id="{layer_id}" name="{name}" width="{width}" height="{height}"'
    if not visible:
        attrs += ' visible="0"'
    if opacity is not None:
        attrs += f' opacity="{opacity:g}"'
    return (
        f" <layer {attrs}>\n"
        f'  <data encoding="csv">\n{csv_data(width, height, cells)}\n</data>\n'
        f" </layer>\n"
    )


def write_text(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")
    print(f"  write {path.relative_to(ASSETS.parent.parent.parent)}")


# ---------------------------------------------------------------------------
# 图块集 / 项目文件
# ---------------------------------------------------------------------------
def build_concept_tiles_png(path: Path) -> None:
    img = Image.new("RGBA", (TILE * 4, TILE), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    font = ImageFont.load_default()
    for concept_id in (CONCEPT_DIRT, CONCEPT_GRASS, CONCEPT_WATER, CONCEPT_DEEP):
        x0 = concept_id * TILE
        top = CONCEPT_LEVEL_Y[concept_id]
        diamond = [(x0 + 16, top), (x0 + 31, top + 8), (x0 + 16, top + 16), (x0 + 1, top + 8)]
        draw.polygon(diamond, fill=CONCEPT_COLORS[concept_id], outline=(20, 20, 24, 230))
        label = CONCEPT_LABELS[concept_id]
        bbox = draw.textbbox((0, 0), label, font=font)
        draw.text(
            (x0 + 16 - (bbox[2] - bbox[0]) / 2, top + 8 - (bbox[3] - bbox[1]) / 2),
            label,
            font=font,
            fill=(255, 255, 255, 240),
        )
    path.parent.mkdir(parents=True, exist_ok=True)
    img.save(path)
    print(f"  write {path.relative_to(ASSETS.parent.parent.parent)}")


def build_terrain_tsx() -> None:
    """地形图块集。

    图块集声明为 isometric 网格只是给 Tiled 编辑器看的（码放预览更直观）；
    Bevy 侧真正决定等距几何的是 **地图**（orientation=isometric + tilewidth/tileheight），
    所以 tileset 的 grid 不影响 bevy_ecs_tiled 渲染。
    """
    lines = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        f'<tileset version="1.10" tiledversion="{TILED_VERSION}" name="terrain" tilewidth="32" tileheight="32" tilecount="121" columns="11">',
        ' <grid orientation="isometric" width="32" height="16"/>',
        ' <image source="../spritesheet.png" width="352" height="352"/>',
    ]
    for tile_id in range(COLS * ROWS):
        terrain, role, height = terrain_meta(tile_id)
        lines += [
            f' <tile id="{tile_id}">',
            "  <properties>",
            f'   <property name="terrain" value="{terrain}"/>',
            f'   <property name="role" value="{role}"/>',
            f'   <property name="height" type="int" value="{height}"/>',
            "  </properties>",
            " </tile>",
        ]
    lines.append("</tileset>")
    write_text(TILED / "terrain.tsx", "\n".join(lines) + "\n")


def build_concept_tsx() -> None:
    lines = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        f'<tileset version="1.10" tiledversion="{TILED_VERSION}" name="concept" tilewidth="32" tileheight="32" tilecount="4" columns="4">',
        ' <grid orientation="isometric" width="32" height="16"/>',
        ' <image source="concept_tiles.png" width="128" height="32"/>',
    ]
    for concept_id in (CONCEPT_DIRT, CONCEPT_GRASS, CONCEPT_WATER, CONCEPT_DEEP):
        lines += [
            f' <tile id="{concept_id}">',
            "  <properties>",
            f'   <property name="terrain" value="{CONCEPT_NAMES[concept_id]}"/>',
            '   <property name="role" value="concept"/>',
            "  </properties>",
            " </tile>",
        ]
    lines.append("</tileset>")
    write_text(TILED / "concept.tsx", "\n".join(lines) + "\n")


def build_special_tiles_png(path: Path) -> None:
    """Automapping 特殊图块（这里只用 Empty）的占位图：画一个虚框 + E，方便在编辑器里认。"""
    img = Image.new("RGBA", (TILE, TILE), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    font = ImageFont.load_default()
    for x in range(2, TILE - 2, 4):
        draw.point((x, 2), fill=(255, 0, 255, 200))
        draw.point((x, TILE - 3), fill=(255, 0, 255, 200))
    for y in range(2, TILE - 2, 4):
        draw.point((2, y), fill=(255, 0, 255, 200))
        draw.point((TILE - 3, y), fill=(255, 0, 255, 200))
    draw.text((TILE / 2 - 3, TILE / 2 - 6), "E", font=font, fill=(255, 0, 255, 220))
    path.parent.mkdir(parents=True, exist_ok=True)
    img.save(path)
    print(f"  write {path.relative_to(ASSETS.parent.parent.parent)}")


def build_special_tsx() -> None:
    """Tiled 的 Automapping 特殊图块靠 tile 属性 MatchType 识别（Empty = 输出空格）。

    用自己的图块集复现官方 "Automapping Rules Tileset" 的 Empty，避免把官方内置
    图块集塞进规则地图；规则地图里用 firstgid=5 引用它。
    """
    lines = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        f'<tileset version="1.10" tiledversion="{TILED_VERSION}" name="special" tilewidth="32" tileheight="32" tilecount="1" columns="1">',
        ' <grid orientation="isometric" width="32" height="16"/>',
        ' <image source="special_tiles.png" width="32" height="32"/>',
        ' <tile id="0">',
        "  <properties>",
        '   <property name="MatchType" value="Empty"/>',
        "  </properties>",
        " </tile>",
        "</tileset>",
    ]
    write_text(TILED / "special.tsx", "\n".join(lines) + "\n")


def build_project() -> None:
    project = {
        "automappingRulesFile": "rules/rules.txt",
        "commands": [],
        "compatibilityVersion": 1100,
        "extensionsPath": "",
        "folders": ["."],
        "properties": [],
        "propertyTypes": [],
    }
    write_text(TILED / "ember-echo.tiled-project", json.dumps(project, indent=4, ensure_ascii=False) + "\n")


# ---------------------------------------------------------------------------
# 规则模型 + 规则地图
#
# 规则地图布局：每条规则占一个 1 格的「区块」，区块竖向间距 4 格、横向以 x=1 为中心，
# 因此 4 邻域的邻居格也能落在区块内且不会和相邻区块粘连（Automapping 的规则区域
# 是 8 邻接连通，粘上就会并成一条规则）。
# ---------------------------------------------------------------------------
@dataclass
class Rule:
    """一条 Automapping 规则。

    input_layers 里每个 dict 对应一层 `input_Concept`；同一格在多层里出现表示
    「这些图块都算匹配」（Tiled 的同名同索引 input 层语义）。
    规则在同一张规则地图里按顺序应用：后面的规则输出会覆盖前面的。
    """

    input_layers: list[dict[tuple[int, int], int]]
    outputs: list[list[tuple[tuple[int, int], int]]]   # 每个随机 output 索引 -> [(cell, terrain tile id)]

    def cells(self) -> set[tuple[int, int]]:
        cells: set[tuple[int, int]] = set()
        for layer in self.input_layers:
            cells.update(layer)
        for output in self.outputs:
            cells.update(cell for cell, _ in output)
        return cells


@dataclass
class RuleMap:
    filename: str
    title: str
    rules: list[Rule]
    output_target: str = "Ground"
    delete_tiles: bool = False
    probability: float | None = None
    notes: list[str] = field(default_factory=list)

    def build(self) -> None:
        pitch = 4
        width = 3
        height = 4 * max(1, len(self.rules))
        output_count = max(len(rule.outputs) for rule in self.rules)
        input_layer_count = max(len(rule.input_layers) for rule in self.rules)
        input_layers: list[dict[tuple[int, int], int]] = [{} for _ in range(input_layer_count)]
        output_layers: list[dict[tuple[int, int], int]] = [{} for _ in range(output_count)]
        for rule_index, rule in enumerate(self.rules):
            base_y = 1 + pitch * rule_index
            for layer_index, layer in enumerate(rule.input_layers):
                for (x, y), concept_id in layer.items():
                    input_layers[layer_index][(x + 1, y + base_y)] = concept_id + CONCEPT_FIRSTGID
            for output_index, output in enumerate(rule.outputs):
                for (x, y), tile_id in output:
                    output_layers[output_index][(x + 1, y + base_y)] = tile_id + TERRAIN_FIRSTGID
        self.check_layout()

        comments = "".join(f"<!-- {note} -->\n" for note in self.notes)
        layer_count = input_layer_count + output_count
        parts = [
            '<?xml version="1.0" encoding="UTF-8"?>',
            comments,
            f'<map version="1.10" tiledversion="{TILED_VERSION}" orientation="isometric" renderorder="right-down" width="{width}" height="{height}" tilewidth="32" tileheight="16" infinite="0" nextlayerid="{layer_count + 1}" nextobjectid="1">',
        ]
        properties = []
        if self.delete_tiles:
            properties.append('  <property name="DeleteTiles" type="bool" value="true"/>')
        if self.probability is not None:
            properties.append(f'  <property name="Probability" type="float" value="{self.probability:g}"/>')
        if properties:
            parts.append(" <properties>\n" + "\n".join(properties) + "\n </properties>")
        parts.append(' <tileset firstgid="1" source="../concept.tsx"/>')
        parts.append(' <tileset firstgid="5" source="../terrain.tsx"/>')
        layer_id = 1
        for index, cells in enumerate(input_layers):
            parts.append(layer_xml(layer_id, "input_Concept", width, height, cells))
            layer_id += 1
        for index, cells in enumerate(output_layers):
            name = f"output{index}_{self.output_target}" if output_count > 1 else f"output_{self.output_target}"
            parts.append(layer_xml(layer_id, name, width, height, cells))
            layer_id += 1
        parts.append("</map>")
        write_text(RULES_DIR / self.filename, "\n".join(parts) + "\n")

    def check_layout(self) -> None:
        """Tiled 把 8 邻接连通的图块算成同一条规则，排版错了规则会被静默合并。

        这里在生成时自检：不同规则的格子不允许 8 邻接。
        """
        pitch = 4
        placed: dict[tuple[int, int], int] = {}
        for rule_index, rule in enumerate(self.rules):
            base_y = 1 + pitch * rule_index
            for (x, y) in rule.cells():
                placed[(x + 1, y + base_y)] = rule_index
        for (x, y), owner in placed.items():
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    other = placed.get((x + dx, y + dy))
                    if other is not None and other != owner:
                        raise SystemExit(
                            f"{self.filename}: 规则 {owner} 与 {other} 在 ({x + dx}, {y + dy}) "
                            "8 邻接，会被 Tiled 合并成一条规则；请调整规则间距"
                        )


def random_variant_rule(concept_id: int, variants: list[int]) -> Rule:
    return Rule(
        input_layers=[{(0, 0): concept_id}],
        outputs=[[((0, 0), tile_id)] for tile_id in variants],
    )


def coast_land_layers(sides: frozenset[str]) -> list[dict[tuple[int, int], int]]:
    """给「邻格是陆地」的每个方向生成两层 input（泥土/草地都算陆地）。"""
    layers: list[dict[tuple[int, int], int]] = []
    for side in sorted(sides):
        dx, dy = DIRS[side]
        layers.append({(dx, dy): CONCEPT_DIRT})
        layers.append({(dx, dy): CONCEPT_GRASS})
    return layers


def shore_rules() -> list[Rule]:
    """浅水岸边泡沫：按 4 邻域的陆地情况选图块。

    规则按「越具体越靠后」排列（后面的输出覆盖前面的），所以只写「至少这些方向是
    陆地」，不需要写否定条件；三面/四面陆地与对边组合统一兜底到 119。
    """
    rules: list[Rule] = []

    # 0 面陆地：平面浅水
    rules.append(
        Rule(
            input_layers=[{(0, 0): CONCEPT_WATER}],
            outputs=[[((0, 0), T_WATER_PLAIN)]],
        )
    )
    # 1 面陆地：定向单边泡沫
    for sides in (frozenset({"N"}), frozenset({"W"}), frozenset({"E"}), frozenset({"S"})):
        rules.append(
            Rule(
                input_layers=[{(0, 0): CONCEPT_WATER}, *coast_land_layers(sides)],
                outputs=[[((0, 0), T_WATER_SHORE[sides])]],
            )
        )
    # 2 面相邻陆地：4 个拐角图块
    for sides in (frozenset({"N", "W"}), frozenset({"S", "E"}),
                  frozenset({"W", "S"}), frozenset({"N", "E"})):
        rules.append(
            Rule(
                input_layers=[{(0, 0): CONCEPT_WATER}, *coast_land_layers(sides)],
                outputs=[[((0, 0), T_WATER_SHORE[sides])]],
            )
        )
    # 2 面相对陆地：没有专用图块，兜底到「四周泡沫」
    for sides in (frozenset({"N", "S"}), frozenset({"E", "W"})):
        rules.append(
            Rule(
                input_layers=[{(0, 0): CONCEPT_WATER}, *coast_land_layers(sides)],
                outputs=[[((0, 0), T_WATER_SURROUNDED)]],
            )
        )
    # 3 面陆地（4 种缺角）：同样兜底
    for missing in ("N", "W", "E", "S"):
        sides = frozenset({"N", "W", "E", "S"}) - {missing}
        rules.append(
            Rule(
                input_layers=[{(0, 0): CONCEPT_WATER}, *coast_land_layers(sides)],
                outputs=[[((0, 0), T_WATER_SURROUNDED)]],
            )
        )
    return rules


def wave_rules() -> list[Rule]:
    """（保留函数但暂不启用）浅水挨着深水时按概率放 120。

    实测 120 是高度 2 的水块（比浅水高 4px、带灰紫色侧面），当成普通浪花撒在
    浅水里会像"漂浮的灰盒子"，所以先不自动放置，等确认它的真实用途。
    """
    rules = []
    for side, (dx, dy) in DIRS.items():
        rules.append(
            Rule(
                input_layers=[{(0, 0): CONCEPT_WATER, (dx, dy): CONCEPT_DEEP}],
                outputs=[[((0, 0), T_WATER_WAVE)]],
            )
        )
    return rules


def shore_rock_rules() -> list[Rule]:
    """深水贴着陆地 -> 概率摆一圈水中礁石（官方深水场景的"礁石环"）。

    深水（height=0）和陆地（height=2）之间是 8px 悬崖，没有专门的过渡图块；
    官方场景的做法是在水侧摆 68–81 的礁石（它们自带浅色泡沫底座），把崖脚盖住。
    """
    rules = []
    for dx, dy in DIRS.values():
        rules.append(
            Rule(
                input_layers=[{(0, 0): CONCEPT_DEEP, (dx, dy): CONCEPT_DIRT},
                              {(0, 0): CONCEPT_DEEP, (dx, dy): CONCEPT_GRASS}],
                outputs=[[((0, 0), tile_id)] for tile_id in T_PROPS_WATER],
            )
        )
    return rules


def land_props_rule() -> Rule:
    return Rule(
        input_layers=[{(0, 0): CONCEPT_GRASS}, {(0, 0): CONCEPT_DIRT}],
        outputs=[[((0, 0), tile_id)] for tile_id in T_PROPS_LAND_WEIGHTED],
    )


def build_rule_maps() -> None:
    rule_maps = [
        RuleMap(
            filename="01_ground_variants.tmx",
            title="概念地形 -> 随机美术变体",
            delete_tiles=True,
            rules=[
                random_variant_rule(CONCEPT_DIRT, T_DIRT),
                random_variant_rule(CONCEPT_GRASS, T_GRASS),
                random_variant_rule(CONCEPT_WATER, [T_WATER_PLAIN]),
                random_variant_rule(CONCEPT_DEEP, T_DEEP),
            ],
            notes=[
                "概念层(Concept)由人绘制，本规则把每种概念地形随机替换成美术图块。",
                "DeleteTiles=true：规则覆盖的格子在输出前先清空 Ground，重跑结果稳定。",
                "浅水先统一铺平面(110)，岸边泡沫交给 03。",
            ],
        ),
        RuleMap(
            filename="02_grass_bushes.tmx",
            title="草地 -> 概率替换为灌木整块",
            probability=RULE_GRASS_BUSH_CHANCE,
            rules=[random_variant_rule(CONCEPT_GRASS, T_GRASS_BUSH)],
            notes=[f"Probability={RULE_GRASS_BUSH_CHANCE}：约 12% 的草地在 01 之后换成灌木/花丛整块。"],
        ),
        RuleMap(
            filename="03_shore_foam.tmx",
            title="浅水 -> 按邻域陆地选定向岸边泡沫",
            rules=shore_rules(),
            notes=[
                "15 条规则，按「越具体越靠后」排列：0 面 -> 1 面 -> 相邻 2 面 -> 相对 2 面/3 面。",
                "方向与图块：N=右上边(111)、W=左上边(112)、E=右下边(113)、S=左下边(114)，",
                "拐角：N+W=115、S+E=116、W+S=117、N+E=118；三面以上/对边兜底 119。",
                "Output 覆盖顺序 = 规则在规则地图里的顺序（Y 小的先应用）。",
            ],
        ),
        RuleMap(
            filename="06_props_land.tmx",
            title="陆地 -> 概率摆放装饰",
            output_target="Props",
            probability=RULE_PROPS_LAND_CHANCE,
            rules=[land_props_rule()],
            notes=[
                f"Probability={RULE_PROPS_LAND_CHANCE}：控制装饰密度。",
                "本规则图只负责「放」，清空交给 05_clear_props（这样重跑 AutoMap 不会累积）。",
                "output 索引数量决定花样权重：花 3、木 2、石 1。",
            ],
        ),
        RuleMap(
            filename="07_props_water.tmx",
            title="深水 -> 概率摆放水中礁石",
            output_target="Props",
            probability=RULE_PROPS_WATER_CHANCE,
            rules=[random_variant_rule(CONCEPT_DEEP, T_PROPS_WATER_WEIGHTED)],
            notes=[
                f"Probability={RULE_PROPS_WATER_CHANCE}：深水上随机撒礁石/粒子点，"
                "贴岸那一圈由 08 负责。",
            ],
        ),
        RuleMap(
            filename="08_props_shore_rocks.tmx",
            title="深水贴着陆地 -> 概率摆礁石环",
            output_target="Props",
            probability=RULE_SHORE_ROCK_CHANCE,
            rules=shore_rock_rules(),
            notes=[
                f"Probability={RULE_SHORE_ROCK_CHANCE}：深水与陆地交界的格子概率出现礁石，",
                "礁石自带浅色泡沫底座，正好盖住 8px 崖脚，形成官方深水场景那种礁石环。",
            ],
        ),
    ]
    for rule_map in rule_maps:
        rule_map.build()
    build_clear_props_map()

    rules_txt = [
        "# Tiled Automapping 规则清单（路径相对本文件，Tiled 按顺序应用）",
        "# 顺序：地面 -> 灌木 -> 岸线泡沫 -> 清空旧装饰 -> 重放装饰。",
        "# 由 crates/test_tiled/tools/tiled_pipeline.py 生成；日常只需改概念层。",
        "",
        "./01_ground_variants.tmx",
        "./02_grass_bushes.tmx",
        "./03_shore_foam.tmx",
        "./05_clear_props.tmx",
        "./06_props_land.tmx",
        "./07_props_water.tmx",
        "./08_props_shore_rocks.tmx",
        "",
    ]
    write_text(RULES_DIR / "rules.txt", "\n".join(rules_txt))


def build_clear_props_map() -> None:
    """清空所有概念格上的 Props 层。

    为什么单独一条规则图：概率规则（06/07）只负责"放"，如果它们同时负责清理，
    重跑 AutoMap 时"没被抽中"的格子会保留旧装饰，密度会一次次累积。把清理拆成
    必中的一条规则，每次 AutoMap 都先清空再放，结果只取决于本次随机。

    清理用 Tiled 的 Empty 特殊图块（special.tsx，MatchType=Empty）：输入是"任意
    概念图块"（4 层同名 input_Concept 放在同一格 = 四选一），输出是 Props 层的空格。
    """
    width, height = 3, 4
    layer_id = 0
    parts = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        "<!-- 把 Ground/Props 里旧的装饰全部清空：输入任意概念图块，输出 Props=Empty。 -->\n",
        f'<map version="1.10" tiledversion="{TILED_VERSION}" orientation="isometric" renderorder="right-down" width="{width}" height="{height}" tilewidth="32" tileheight="16" infinite="0" nextlayerid="6" nextobjectid="1">',
        ' <tileset firstgid="1" source="../concept.tsx"/>',
        ' <tileset firstgid="5" source="../special.tsx"/>',
    ]
    for concept_id in (CONCEPT_DIRT, CONCEPT_GRASS, CONCEPT_WATER, CONCEPT_DEEP):
        layer_id += 1
        parts.append(
            layer_xml(layer_id, "input_Concept", width, height, {(1, 1): concept_id + CONCEPT_FIRSTGID})
        )
    parts.append(layer_xml(layer_id + 1, "output_Props", width, height, {(1, 1): 5}))
    parts.append("</map>")
    write_text(RULES_DIR / "05_clear_props.tmx", "\n".join(parts) + "\n")


# ---------------------------------------------------------------------------
# 样板地图 + 参考 Automapping 实现
# ---------------------------------------------------------------------------
def concept_island(width: int = 20, height: int = 20) -> dict[tuple[int, int], int]:
    """确定性地画出一张样板概念图：泥土地 + 草地 + 浅水环 + 外圈深水 + 内陆池塘。"""
    cells: dict[tuple[int, int], int] = {}
    cx, cy = (width - 1) / 2, (height - 1) / 2
    for y in range(height):
        for x in range(width):
            dx, dy = x - cx, y - cy
            radius = math.sqrt(dx * dx * 0.9 + dy * dy * 1.15)
            wobble = 0.8 * math.sin(x * 0.9) + 0.6 * math.cos(y * 1.1)
            edge = radius + wobble * 0.3
            if edge > 7.6:
                cells[(x, y)] = CONCEPT_DEEP
            elif edge > 6.4:
                cells[(x, y)] = CONCEPT_WATER
            elif edge > 5.2:
                cells[(x, y)] = CONCEPT_DIRT
            else:
                cells[(x, y)] = CONCEPT_GRASS
    # 内陆池塘：被陆地包围的浅水，用来验证「四周泡沫」(119)
    for y in range(height):
        for x in range(width):
            if (x - 13.5) ** 2 + (y - 5.5) ** 2 <= 2.3:
                cells[(x, y)] = CONCEPT_WATER
    # 一处 1 格宽的浅水缺口：验证 2 面相对陆地（N+S / E+W 兜底）
    for y in range(4, 9):
        cells[(7, y)] = CONCEPT_WATER
    return cells


def water_shore_tile(land_sides: frozenset[str]) -> int:
    if not land_sides:
        return T_WATER_PLAIN
    return T_WATER_SHORE.get(land_sides, T_WATER_SURROUNDED)


def _wobble(x: float, y: float) -> float:
    """确定性的小噪声，用来让示例地图的边界不那么"圆"。"""
    return (
        0.9 * math.sin(x * 0.8 + 1.7)
        + 0.7 * math.cos(y * 0.9 - 0.4)
        + 0.5 * math.sin((x + y) * 1.3)
    )


def concept_plateau(width: int = 24, height: int = 24) -> dict[tuple[int, int], int]:
    """官方图 1 的用法：一整块泥土高原（四周是空），内部草地，挖一个浅水池塘。"""
    cells: dict[tuple[int, int], int] = {}
    cx, cy = (width - 1) / 2, (height - 1) / 2
    for y in range(height):
        for x in range(width):
            dx, dy = x - cx, y - cy
            radius = math.sqrt(dx * dx * 0.95 + dy * dy * 1.05) + _wobble(x, y) * 0.55
            if radius > 8.4:
                continue
            cells[(x, y)] = CONCEPT_DIRT if radius > 6.6 else CONCEPT_GRASS
    for y in range(height):
        for x in range(width):
            if (x - 14.0) ** 2 + (y - 10.0) ** 2 <= 5.2:
                cells[(x, y)] = CONCEPT_WATER
    return cells


def concept_island_shallow(width: int = 20, height: int = 20) -> dict[tuple[int, int], int]:
    """官方图 2 的用法：小岛整块泡在浅水里（水面铺到地图边界）。"""
    cells: dict[tuple[int, int], int] = {}
    cx, cy = (width - 1) / 2, (height - 1) / 2
    for y in range(height):
        for x in range(width):
            dx, dy = x - cx, y - cy
            radius = math.sqrt(dx * dx + dy * dy * 1.1) + _wobble(x, y) * 0.6
            if radius < 2.6:
                cells[(x, y)] = CONCEPT_GRASS
            elif radius < 4.2:
                cells[(x, y)] = CONCEPT_DIRT
            else:
                cells[(x, y)] = CONCEPT_WATER
    return cells


def concept_island_deep(width: int = 20, height: int = 20) -> dict[tuple[int, int], int]:
    """官方图 3 的用法：小岛直接泡在深水里，岸边靠礁石（08 规则）过渡。"""
    cells: dict[tuple[int, int], int] = {}
    cx, cy = (width - 1) / 2, (height - 1) / 2
    for y in range(height):
        for x in range(width):
            dx, dy = x - cx, y - cy
            radius = math.sqrt(dx * dx + dy * dy * 1.1) + _wobble(x, y) * 0.6
            if radius < 2.4:
                cells[(x, y)] = CONCEPT_GRASS
            elif radius < 3.8:
                cells[(x, y)] = CONCEPT_DIRT
            else:
                cells[(x, y)] = CONCEPT_DEEP
    return cells


def build_example_maps() -> None:
    """三个官方标准用法示例（概念层 + 规则生成结果），用于回归对照和上手参考。"""
    examples = [
        ("example_01_plateau.tmx", 24, 24, concept_plateau(), 11),
        ("example_02_island_shallow.tmx", 20, 20, concept_island_shallow(), 22),
        ("example_03_island_deep.tmx", 20, 20, concept_island_deep(), 33),
    ]
    for name, width, height, concept, seed in examples:
        concept_gids = {cell: c + CONCEPT_FIRSTGID for cell, c in concept.items()}
        ground, props = apply_rules_reference(concept, seed=seed)
        ground_gids = {cell: t + TERRAIN_FIRSTGID for cell, t in ground.items()}
        props_gids = {cell: t + TERRAIN_FIRSTGID for cell, t in props.items()}
        write_text(
            MAPS_DIR / name,
            map_xml(
                width,
                height,
                [
                    ("Ground", ground_gids, True, None),
                    ("Concept", concept_gids, False, 0.55),
                    ("Props", props_gids, True, None),
                ],
            ),
        )


def apply_rules_reference(concept: dict[tuple[int, int], int], seed: int = 20261115):
    """参考实现：按 rules.txt 顺序应用规则，返回 (ground, props)。

    只实现本管线用到的语义：DeleteTiles 用「直接覆盖」等价表达；概率规则先掷骰；
    同一条规则地图内按规则顺序覆盖。
    """
    rng = random.Random(seed)
    ground: dict[tuple[int, int], int] = {}
    props: dict[tuple[int, int], int] = {}

    variant_of = {
        CONCEPT_DIRT: T_DIRT,
        CONCEPT_GRASS: T_GRASS,
        CONCEPT_WATER: [T_WATER_PLAIN],
        CONCEPT_DEEP: T_DEEP,
    }
    # 01 地面变体
    for cell, concept_id in concept.items():
        ground[cell] = rng.choice(variant_of[concept_id])

    # 02 草地灌木
    for cell, concept_id in concept.items():
        if concept_id == CONCEPT_GRASS and rng.random() < RULE_GRASS_BUSH_CHANCE:
            ground[cell] = rng.choice(T_GRASS_BUSH)

    # 03 岸线泡沫
    land_cells = {cell for cell, c in concept.items() if c in (CONCEPT_DIRT, CONCEPT_GRASS)}
    for cell, concept_id in concept.items():
        if concept_id != CONCEPT_WATER:
            continue
        land_sides = frozenset(
            side for side, (dx, dy) in DIRS.items() if (cell[0] + dx, cell[1] + dy) in land_cells
        )
        ground[cell] = water_shore_tile(land_sides)

    # 04 浪花（120）暂不自动放置：它是高度 2 的水块，语义待确认，见 wave_rules()

    # 05 清空装饰（参考实现里 props 本来就是空的）

    # 06 陆地装饰
    for cell, concept_id in concept.items():
        if concept_id in (CONCEPT_DIRT, CONCEPT_GRASS) and rng.random() < RULE_PROPS_LAND_CHANCE:
            props[cell] = rng.choice(T_PROPS_LAND_WEIGHTED)

    # 07 深水随机装饰
    for cell, concept_id in concept.items():
        if concept_id == CONCEPT_DEEP and rng.random() < RULE_PROPS_WATER_CHANCE:
            props[cell] = rng.choice(T_PROPS_WATER_WEIGHTED)

    # 08 深水贴岸的礁石环
    for cell, concept_id in concept.items():
        if concept_id != CONCEPT_DEEP:
            continue
        touches_land = any(
            (cell[0] + dx, cell[1] + dy) in land_cells for dx, dy in DIRS.values()
        )
        if touches_land and rng.random() < RULE_SHORE_ROCK_CHANCE:
            props[cell] = rng.choice(T_PROPS_WATER)

    return ground, props


def map_xml(
    width: int,
    height: int,
    layers: list[tuple[str, dict[tuple[int, int], int], bool, float | None]],
) -> str:
    parts = [
        '<?xml version="1.0" encoding="UTF-8"?>',
        f'<map version="1.10" tiledversion="{TILED_VERSION}" orientation="isometric" renderorder="right-down" width="{width}" height="{height}" tilewidth="32" tileheight="16" infinite="0" nextlayerid="{len(layers) + 1}" nextobjectid="1">',
        ' <tileset firstgid="1" source="../concept.tsx"/>',
        ' <tileset firstgid="5" source="../terrain.tsx"/>',
    ]
    for layer_id, (name, cells, visible, opacity) in enumerate(layers, start=1):
        parts.append(layer_xml(layer_id, name, width, height, cells, visible=visible, opacity=opacity))
    parts.append("</map>")
    return "\n".join(parts) + "\n"


def build_demo_maps() -> None:
    width, height = 20, 20
    concept = concept_island(width, height)
    concept_gids = {(x, y): concept_id + CONCEPT_FIRSTGID for (x, y), concept_id in concept.items()}

    # 只有概念层：人工绘制阶段（Ground/Props 先留空且隐藏，AutoMap 会自动填）
    write_text(
        MAPS_DIR / "demo_concept.tmx",
        map_xml(
            width,
            height,
            [
                ("Ground", {}, False, None),
                ("Concept", concept_gids, True, 0.55),
                ("Props", {}, False, None),
            ],
        ),
    )

    # 生成后：Ground + Props 有内容；Concept 层隐藏，Bevy 只渲染结果
    ground, props = apply_rules_reference(concept)
    ground_gids = {cell: tile_id + TERRAIN_FIRSTGID for cell, tile_id in ground.items()}
    props_gids = {cell: tile_id + TERRAIN_FIRSTGID for cell, tile_id in props.items()}
    write_text(
        MAPS_DIR / "demo.tmx",
        map_xml(
            width,
            height,
            [
                ("Ground", ground_gids, True, None),
                ("Concept", concept_gids, False, 0.55),
                ("Props", props_gids, True, None),
            ],
        ),
    )
    shore_count = sum(1 for tile in ground.values() if tile in T_WATER_SHORE.values())
    print(f"  demo: 概念 {len(concept)} 格 / 地面 {len(ground)} 格 / 岸边泡沫 {shore_count} 格 / 装饰 {len(props)} 个")


def remove_obsolete_files() -> None:
    """删掉旧版本生成过、现在已改名/改语义的规则地图。"""
    for name in ("04_waves.tmx", "04_clear_props.tmx", "05_props_land.tmx", "06_props_water.tmx",
                 "03_coast_foam.tmx", "04_props_land.tmx", "05_props_water.tmx"):
        path = RULES_DIR / name
        if path.exists():
            path.unlink()
            print(f"  remove obsolete {name}")


def main() -> None:
    if not SPRITESHEET.exists():
        raise SystemExit(f"找不到图集：{SPRITESHEET}")
    for directory in (TILED, RULES_DIR, MAPS_DIR):
        directory.mkdir(parents=True, exist_ok=True)
    print("[1/4] 图块集与项目")
    build_concept_tiles_png(TILED / "concept_tiles.png")
    build_special_tiles_png(TILED / "special_tiles.png")
    build_terrain_tsx()
    build_concept_tsx()
    build_special_tsx()
    build_project()
    print("[2/4] 规则地图")
    remove_obsolete_files()
    build_rule_maps()
    print("[3/4] 样板地图")
    build_demo_maps()
    build_example_maps()
    print("[4/4] 完成")


if __name__ == "__main__":
    main()
