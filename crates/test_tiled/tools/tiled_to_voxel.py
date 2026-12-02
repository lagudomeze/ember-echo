"""把 Tiled 示例地图转成游戏可用的体素场景（`.voxel.scn.json`）。

单向转换，只为把 test-iso-map 分支的岛图接进正式玩法：

- `Concept` 层 → 地面材质（dirt / grass / shallow_water / deep_water）；
- `Props` 层 → 树 / 岩石（land props 的 tile id 分类见下）；
- 输出：`<repo>/data/voxel/<id>.voxel.scn.json`（chunk + 逐格 cells + 装饰 volumes）。

用法：python crates/test_tiled/tools/tiled_to_voxel.py
"""

from __future__ import annotations

import json
import re
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
TILED = REPO / "data" / "tiled"
TILE = 32

# Tiled 图块集 firstgid（见 tiled_pipeline.py）
CONCEPT_FIRSTGID = 1
TERRAIN_FIRSTGID = 5

# Concept tile id（0 起）→ 体素材质
CONCEPT_MATERIAL = {
    0: "dirt",
    1: "grass",
    2: "water",
    3: "deep_water",
}

# 装饰图块（terrain tileset 的 tile id）→ 体素材质
LAND_FLOWER = set(range(44, 48))
LAND_LOG = set(range(48, 53))
LAND_ROCK = set(range(53, 68))
WATER_ROCK = set(range(68, 82))

MATERIALS = {
    "dirt": {
        "class": "passable",
        "color": "#6b4f2a",
        "occluder": False,
        "cover": 0.0,
        "structure_hp": 20,
    },
    "grass": {
        "class": "passable",
        "color": "#4a7c3f",
        "occluder": False,
        "cover": 0.0,
        "structure_hp": 10,
    },
    "water": {
        "class": "liquid",
        "color": "#2f6f8f",
        "occluder": False,
        "cover": 0.0,
        "structure_hp": 0,
    },
    "deep_water": {
        "class": "liquid",
        "color": "#1d4f6b",
        "occluder": False,
        "cover": 0.0,
        "structure_hp": 0,
    },
    "tree": {
        "class": "solid",
        "color": "#2f5d2f",
        "occluder": True,
        "cover": 0.5,
        "structure_hp": 120,
    },
    "rock": {
        "class": "solid",
        "color": "#7a7a7a",
        "occluder": True,
        "cover": 0.6,
        "structure_hp": 90,
    },
}


def parse_layer(text: str, name: str) -> list[int]:
    match = re.search(rf'<layer [^>]*name="{name}".*?</layer>', text, re.S)
    if not match:
        raise SystemExit(f"layer {name} not found")
    csv = re.search(r"<data[^>]*>(.*?)</data>", match.group(0), re.S)
    if not csv:
        raise SystemExit(f"layer {name} has no data")
    numbers = re.findall(r"-?\d+", csv.group(1))
    return [int(number) for number in numbers]


def load_map(path: Path) -> tuple[list[int], list[int], int, int]:
    text = path.read_text(encoding="utf-8")
    width = int(re.search(r'width="(\d+)"', text).group(1))
    height = int(re.search(r'height="(\d+)"', text).group(1))
    concept = parse_layer(text, "Concept")
    props = parse_layer(text, "Props")
    if len(concept) != width * height:
        raise SystemExit("Concept layer size mismatch")
    return concept, props, width, height


def convert(map_path: Path, out_id: str, out_path: Path) -> None:
    concept, props, width, height = load_map(map_path)
    cells: list[dict] = []
    volumes: list[dict] = []
    for y in range(height):
        for x in range(width):
            concept_id = concept[y * width + x] - CONCEPT_FIRSTGID
            material = CONCEPT_MATERIAL[concept_id]
            cells.append({"pos": [x, y], "material": material})
            prop_id = props[y * width + x]
            if prop_id == 0:
                continue
            prop = prop_id - TERRAIN_FIRSTGID
            if prop in LAND_FLOWER:
                continue
            if prop in LAND_LOG:
                material = "tree"
            elif prop in LAND_ROCK or prop in WATER_ROCK:
                material = "rock"
            else:
                continue
            volumes.append(
                {
                    "origin": [x, y],
                    "size": [1, 1],
                    "material": material,
                    "destructible": None,
                }
            )

    asset = {
        "meta": {"id": out_id},
        "scenes": [
            {"shape": "chunk"},
            {"origin": [0, 0]},
            {"size": [width, height]},
            {"materials": MATERIALS},
            {"cells": cells},
            {"volumes": volumes},
        ],
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(asset, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"write {out_path.relative_to(REPO)}: {width}x{height}, {len(volumes)} props")

    # 打印可通行候选格（供场景出生点使用；避免手算出错）
    passable = {"dirt", "grass"}
    open_cells = [
        (cell["pos"][0], cell["pos"][1])
        for cell in cells
        if cell["material"] in passable
    ]
    for wanted in [(4, 13), (14, 7), (13, 10), (16, 9), (9, 9)]:
        nearest = min(open_cells, key=lambda cell: (cell[0] - wanted[0]) ** 2 + (cell[1] - wanted[1]) ** 2)
        print(f"  {wanted} -> open {nearest}")


if __name__ == "__main__":
    convert(
        TILED / "maps" / "example_02_island_shallow.tmx",
        "island_shallow",
        REPO / "data" / "voxel" / "island_shallow.voxel.scn.json",
    )
