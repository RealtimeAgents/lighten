# /// script
# requires-python = ">=3.11"
# dependencies = ["fonttools==4.63.0", "icnsutil==1.1.0", "pillow==13.0.0", "resvg-py==0.6.0"]
# ///
"""Makes every file that shows the app's mark, from the drawings beside this script.

    uv run realtime-agent-ui/src/brand/make.py           writes them, on Linux and on a Mac alike
    uv run realtime-agent-ui/src/brand/make.py --check   names those that are not today's drawings

The drawings: bolt.svg is the character, arm.svg the arm and glove it points with, and small.svg the
character for 16 to 32 pixels, each on a tile of 824 points that is added here; menubar.svg is the
plain bolt for the Mac's menu bar. mark.svg beside them is made here. The avatar's page draws the
character itself, alive, around the outline of bolt.svg (../avatar/bolt/).
"""

import io
import math
import re
import sys
from pathlib import Path

from fontTools.pens.recordingPen import RecordingPen
from fontTools.svgLib.path import parse_path
from icnsutil import ArgbImage, IcnsFile
from PIL import Image, ImageChops
from resvg_py import svg_to_bytes

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
BLUE = "#2F7BFF"
# The pictures of an .icns by the names it has for them, in pixels. Two names have the same size
# where one is for a screen with two pixels a point.
ICNS = {
    "ic04": 16, "ic11": 32, "ic05": 32, "ic12": 64, "ic07": 128,
    "ic13": 256, "ic08": 256, "ic14": 512, "ic09": 512, "ic10": 1024,
}  # fmt: skip
ICO = [256, 128, 64, 48, 40, 32, 24, 20, 16]


def made() -> dict[Path, str | dict]:
    """Every file with what belongs in it: its text, or its pictures by name or size."""
    mark = svg(TILE + BOLT)
    return {
        HERE / "mark.svg": mark,
        ROOT / "docs/readme/mark.svg": mark,
        ROOT / "realtime-agent-mac/Sources/Overlay/MenuBarBolt.swift": swift(),
        ROOT / "realtime-agent-mac/Resources/AppIcon.icns": {k: mac(px) for k, px in ICNS.items()},
        ROOT / "realtime-agent-win/resources/app.ico": {
            px: render(svg(TILE + character(px)), px) for px in ICO
        },
        # iOS rounds the corners itself, and refuses an icon with an alpha channel.
        ROOT / "realtime-agent-ios/App/Assets.xcassets/AppIcon.appiconset/AppIcon.png": {
            1024: render(svg(f'<path fill="{BLUE}" d="M 0 0 H 824 V 824 H 0 Z"/>{POINTING}'), 1024)
            .convert("RGB")
        },
    }  # fmt: skip


def drawing(name: str) -> str:
    return re.search(r"<svg[^>]*>(.*)</svg>", (HERE / name).read_text(), re.S)[1]


def tile() -> str:
    """Apple's rounded square, 824 points wide with a radius of 185.4: each corner is an arc of 36
    degrees eased into the sides, so that the curvature has no step."""
    r, ease = 185.4, math.radians(27)
    arc = math.sqrt(2) * math.sin(math.radians(18)) * r
    c = r * math.tan(ease / 2) * math.cos(ease)
    d = c * math.tan(ease)
    b = 1.5 * (c * c + d * d) / (r * math.sin(ease))
    a = 1.6 * r - arc - b - c - d
    easing = [(a, 0), (a + b, 0), (a + b + c, d)]
    corner = [*easing, (arc, arc), (d, c), (d, b + c), (d, a + b + c)]
    flat = 824 - 3.2 * r
    path = f"M {1.6 * r:.1f} 0"
    for side, length in ("h", flat), ("v", flat), ("h", -flat), ("v", -flat):
        p = [f"{x:.1f} {y:.1f}" for x, y in corner]
        path += (
            f" {side} {length:.1f} c {' '.join(p[:3])} a {r} {r} 0 0 1 {p[3]} c {' '.join(p[4:])}"
        )
        corner = [(-y, x) for x, y in corner]
    return f'<path fill="{BLUE}" d="{path} Z"/>'


def svg(inner: str, size: float = 824) -> str:
    box = f'viewBox="0 0 {size:g} {size:g}"'
    return f'<svg xmlns="http://www.w3.org/2000/svg" {box}>{inner}</svg>\n'


def render(picture: str, pixels: int) -> Image.Image:
    data = svg_to_bytes(svg_string=picture, width=pixels, skip_system_fonts=True)
    return Image.open(io.BytesIO(bytes(data))).convert("RGBA")


TILE = tile()
BOLT = drawing("bolt.svg")
POINTING = f'{drawing("arm.svg")}<g transform="translate(-66 72) scale(.9)">{BOLT}</g>'


def character(pixels: int) -> str:
    """The glove can be made out from 128 pixels on, the cheeks and the look of the eyes from 40."""
    return drawing("small.svg") if pixels <= 32 else BOLT if pixels < 128 else POINTING


def mac(pixels: int) -> Image.Image:
    """Apple's grid: the tile is 824 of 1024 points, here on whole pixels, and has a shadow."""
    wide = 2 * math.ceil(pixels * 412 / 1024)
    margin = (pixels / wide - 1) * 412
    shadow = (
        '<filter id="shadow" x="-10%" y="-10%" width="120%" height="125%">'
        '<feDropShadow dx="0" dy="10" stdDeviation="10" flood-opacity=".3"/></filter>'
    )
    inner = (
        f'{shadow}<g transform="translate({margin} {margin})"><g filter="url(#shadow)">{TILE}</g>'
    )
    return render(svg(f"{inner}{character(pixels)}</g>", 824 + 2 * margin), pixels)


def swift() -> str:
    """The menu bar's outline as Core Graphics draws it, sharp on every screen."""
    pen = RecordingPen()
    parse_path(re.search(r' d="([^"]*)"', drawing("menubar.svg"))[1], pen)
    body = ""
    for verb, points in pen.value:
        at = [f"CGPoint(x: {round(x, 3):g}, y: {round(y, 3):g})" for x, y in points]
        match verb:
            case "moveTo":
                line = f"move(to: {at[0]})"
            case "lineTo":
                line = f"addLine(to: {at[0]})"
            case "curveTo":
                line = f"addCurve(to: {at[2]}, control1: {at[0]}, control2: {at[1]})"
            case "closePath":
                line = "closeSubpath()"
        body += f"    path.{line}\n"
    return f"""\
// Made by realtime-agent-ui/src/brand/make.py from menubar.svg beside it: change that one.
import CoreGraphics

/// The plain bolt, in a square of 18 points with y going down.
func menuBarBolt() -> CGPath {{
    let path = CGMutablePath()
{body}    return path
}}
"""


def write(path: Path, content: str | dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    if isinstance(content, str):
        path.write_text(content)
    elif path.suffix == ".icns":
        file = IcnsFile()
        for key, image in content.items():
            png = io.BytesIO()
            image.save(png, "PNG", optimize=True)
            # The two smallest for one pixel a point are not PNGs, as `iconutil` writes them.
            plain = key in ("ic04", "ic05")
            file.add_media(
                key, data=ArgbImage(image=image).argb_data() if plain else png.getvalue()
            )
        file.write(str(path))
    else:
        first, *others = content.values()
        sizes = {"sizes": [i.size for i in content.values()], "append_images": others}
        first.save(path, optimize=True, **(sizes if path.suffix == ".ico" else {}))


def read(path: Path) -> str | dict:
    if path.suffix == ".icns":
        pictures = {}
        media = IcnsFile(str(path)).media
        for key, data in ((k, media[k]) for k in ICNS if k in media):
            if data.startswith(b"ARGB"):
                p = ArgbImage(data=data)
                channels = [Image.frombytes("L", p.size, bytes(c)) for c in (p.r, p.g, p.b, p.a)]
                pictures[key] = Image.merge("RGBA", channels)
            else:
                pictures[key] = Image.open(io.BytesIO(data))
        return pictures
    if path.suffix == ".ico":
        file = Image.open(path).ico
        return {size[0]: file.getimage(size) for size in file.sizes()}
    if path.suffix == ".png":
        image = Image.open(path)
        return {image.width: image}
    return path.read_text()


def same(a: str | dict, b: str | dict) -> bool:
    if isinstance(a, str) or isinstance(b, str):
        return a == b
    return a.keys() == b.keys() and all(alike(a[k], b[k]) for k in a)


def alike(a: Image.Image, b: Image.Image) -> bool:
    """The same picture, but for the rounding of another kind of processor."""
    if (a.size, a.mode) != (b.size, b.mode):
        return False
    # On a colour that no drawing has, so that what is clear counts too.
    seen = [
        Image.alpha_composite(Image.new("RGBA", i.size, "#ff00ff"), i.convert("RGBA"))
        for i in (a, b)
    ]
    return max(high for _, high in ImageChops.difference(*seen).getextrema()) <= 3


if __name__ == "__main__":
    files = made()
    if "--check" in sys.argv:
        old = [p for p, content in files.items() if not p.exists() or not same(read(p), content)]
        for path in old:
            print(f"{path.relative_to(ROOT)} is not made from today's drawings: run make.py")
        sys.exit(1 if old else 0)
    for path, content in files.items():
        write(path, content)
        print(f"wrote {path.relative_to(ROOT)}")
