"""一次性预览合成：把 Sculta 出品的立绘和游戏现有单位排在一起，检查画风是否同族。

不参与构建，只是给评审看的对照图；产物落在 tools/sculta/out/。
"""

from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "tools" / "sculta" / "out"
BG = (24, 22, 27, 255)
SCALE = 3
GAP = 14


def load_art(path: Path) -> Image.Image:
    """按 alpha 裁到内容边界。"""
    im = Image.open(path).convert("RGBA")
    box = im.getbbox()
    return im.crop(box) if box else im


def main() -> None:
    names = [
        ("ember_warden/ember_warden.png", "余烬守卫（Sculta 新建）"),
        ("spell_golem.png", "石魔像（现有 PixelForge）"),
        ("player_pyromancer.png", "余烬法师（现有 PixelForge）"),
        ("goblin_archer.png", "哥布林弓手（现有 PixelForge）"),
        ("wolf.png", "灰狼（现有 PixelForge）"),
    ]
    arts = []
    for file, _ in names:
        path = ROOT / "data" / "visuals" / "units" / file
        if not path.exists():
            path = OUT / file
        arts.append(load_art(path))

    width = sum(a.width * SCALE for a in arts) + GAP * (len(arts) + 1)
    height = max(a.height * SCALE for a in arts) + GAP * 2
    canvas = Image.new("RGBA", (width, height), BG)

    x = GAP
    for art in arts:
        up = art.resize((art.width * SCALE, art.height * SCALE), Image.Resampling.NEAREST)
        canvas.alpha_composite(up, (x, height - GAP - up.height))
        x += up.width + GAP

    canvas.save(OUT / "lineup.png")
    print(f"lineup: {canvas.width}x{canvas.height} -> tools/sculta/out/lineup.png")


if __name__ == "__main__":
    main()
