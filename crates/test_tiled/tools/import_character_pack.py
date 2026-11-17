#!/usr/bin/env python3
"""把本地角色包（tield/Spritesheets/With shadow）导入 test_tiled 的资产目录。

- 源：tield/Spritesheets/With shadow/<角色>/<动作>.png
- 目标：crates/test_tiled/assets/characters/pack/<角色>/<动作>.png
- 目标目录已加入 .gitignore（约 189MB，不入库）；换机器跑测试前重新执行一次即可。
- 已存在且大小一致的文件会跳过。

用法（仓库根目录）：
    python crates/test_tiled/tools/import_character_pack.py
"""

from __future__ import annotations

import shutil
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[3]
SRC = REPO_ROOT / "tield" / "Spritesheets" / "With shadow"
DST = REPO_ROOT / "crates" / "test_tiled" / "assets" / "characters" / "pack"
CHARACTER_ORDER = [
    "1Knight",
    "2Archer",
    "3Wizard",
    "4Paladin",
    "5CamoArcher",
    "6Mage",
    "7DeathKnight",
    "8DarkLord",
    "9Longbow",
]


def main() -> int:
    if not SRC.is_dir():
        print(f"找不到素材目录：{SRC}", file=sys.stderr)
        print("（tield/ 是本地外部素材，不入库；请确认已解压到该路径）", file=sys.stderr)
        return 1

    copied = skipped = 0
    total_bytes = 0
    for character in CHARACTER_ORDER:
        src_dir = SRC / character
        if not src_dir.is_dir():
            print(f"跳过缺失角色：{character}")
            continue
        dst_dir = DST / character
        dst_dir.mkdir(parents=True, exist_ok=True)
        for sheet in sorted(src_dir.glob("*.png")):
            target = dst_dir / sheet.name
            if target.exists() and target.stat().st_size == sheet.stat().st_size:
                skipped += 1
                continue
            shutil.copy2(sheet, target)
            copied += 1
            total_bytes += sheet.stat().st_size
        print(f"{character}: {len(list(src_dir.glob('*.png')))} 个 sheet")

    print(f"完成：复制 {copied} 个、跳过 {skipped} 个，共 {total_bytes / 1e6:.1f} MB -> {DST}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
