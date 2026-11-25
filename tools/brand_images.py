#!/usr/bin/env python3
"""Kyubi's mark for the installers, made from the logo at build time (never hand-made files).

    python3 tools/brand_images.py <out-folder>

From docs/designs/logo/kyubi-light.svg (the owner's fox, not recoloured) it writes:

- kyubi.ico           16 to 256 px: installer, uninstaller, kyubi.exe and the Start menu shortcut
- side.bmp            164x314: the installer's welcome and finish pages (mark and wordmark)
- header.bmp          150x57: the installer's page header (mark and wordmark)
- kyubi.icns          macOS
- hicolor/            Linux icon theme: <n>x<n>/apps/kyubi.png and scalable/apps/kyubi.svg

The ground and ink are the screens' light tokens (web/src/styles/tokens.css: --bg-1, --fg-1);
the wordmark is the screens' Jost. Quiet by design: flat ground, no gradient, no border.
The SVG is drawn here (Pillow only): the logo is plain absolute paths (M, L, C, Z), the fox with
the even-odd rule, so no SVG library or browser is needed on the build machines.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
LOGO = ROOT / "docs/designs/logo/kyubi-light.svg"
TOKENS = ROOT / "web/src/styles/tokens.css"
JOST = ROOT / "web/src/fonts/jost/Jost[wght].ttf"

ICO_SIZES = [16, 20, 24, 32, 48, 64, 128, 256]
HICOLOR_SIZES = [16, 24, 32, 48, 64, 128, 256, 512]
ICNS_SIZES = [16, 32, 64, 128, 256, 512, 1024]
SIDE = (164, 314)
HEADER = (150, 57)
SUPERSAMPLE = 4
CURVE_STEPS = 24
WORDMARK = "Kyubi"


def token(name: str) -> str:
    """The first (light) value of a colour token."""
    found = re.search(rf"--{re.escape(name)}:\s*(#[0-9a-fA-F]{{6}})", TOKENS.read_text(encoding="utf-8"))
    if not found:
        raise SystemExit(f"brand_images: {TOKENS} has no --{name}")
    return found.group(1)


def logo() -> tuple[tuple[float, float, float, float], list[tuple[str, bool, list[list[tuple[float, float]]]]]]:
    """The view box and each path: its fill, even-odd or not, and its subpaths as polygons."""
    text = LOGO.read_text(encoding="utf-8")
    box = tuple(float(v) for v in re.search(r'viewBox="([^"]+)"', text).group(1).split())
    paths = []
    for tag in re.findall(r"<path\b[^>]*>", text):
        fill = re.search(r'fill="([^"]+)"', tag).group(1)
        evenodd = 'fill-rule="evenodd"' in tag
        data = re.search(r'\sd="([^"]+)"', tag).group(1)
        paths.append((fill, evenodd, polygons(data)))
    if not paths:
        raise SystemExit(f"brand_images: {LOGO} has no path")
    return box, paths


def polygons(data: str) -> list[list[tuple[float, float]]]:
    """Absolute M, L, C, Z only (what the logo uses); anything else is refused, never guessed."""
    tokens = re.findall(r"[A-Za-z]|-?\d*\.?\d+(?:e-?\d+)?", data)
    out: list[list[tuple[float, float]]] = []
    current: list[tuple[float, float]] = []
    at = 0
    command = ""

    def number() -> float:
        nonlocal at
        value = float(tokens[at])
        at += 1
        return value

    while at < len(tokens):
        if tokens[at].isalpha():
            command = tokens[at]
            at += 1
            if command == "Z":
                if current:
                    out.append(current)
                current = []
                continue
        if command == "M":
            if current:
                out.append(current)
            current = [(number(), number())]
            command = "L"
        elif command == "L":
            current.append((number(), number()))
        elif command == "C":
            (x0, y0) = current[-1]
            x1, y1, x2, y2, x3, y3 = (number() for _ in range(6))
            for step in range(1, CURVE_STEPS + 1):
                t = step / CURVE_STEPS
                u = 1 - t
                current.append((
                    u**3 * x0 + 3 * u * u * t * x1 + 3 * u * t * t * x2 + t**3 * x3,
                    u**3 * y0 + 3 * u * u * t * y1 + 3 * u * t * t * y2 + t**3 * y3,
                ))
        else:
            raise SystemExit(f"brand_images: path command {command!r} is not drawn here")
    if current:
        out.append(current)
    return out


def mark(size: int) -> Image.Image:
    """The fox on a transparent square of `size` px, centred, its aspect kept."""
    box, paths = logo()
    big = size * SUPERSAMPLE
    scale = big / max(box[2], box[3])
    dx = (big - box[2] * scale) / 2 - box[0] * scale
    dy = (big - box[3] * scale) / 2 - box[1] * scale
    image = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    for fill, evenodd, shapes in paths:
        mask = Image.new("L", (big, big), 0)
        for shape in shapes:
            one = Image.new("L", (big, big), 0)
            ImageDraw.Draw(one).polygon([(x * scale + dx, y * scale + dy) for x, y in shape], fill=255)
            # Even-odd: each subpath flips what it covers; otherwise subpaths add up.
            mask = ImageChops.logical_xor(mask.convert("1"), one.convert("1")).convert("L") if evenodd \
                else ImageChops.lighter(mask, one)
        image.paste(Image.new("RGBA", (big, big), fill), (0, 0), mask)
    return image.resize((size, size), Image.Resampling.LANCZOS)


def wordmark_font(px: int) -> ImageFont.FreeTypeFont:
    font = ImageFont.truetype(str(JOST), px)
    try:
        font.set_variation_by_axes([400])
    except (OSError, ValueError):
        pass
    return font


def panel(size: tuple[int, int], mark_px: int, word_px: int, vertical: bool) -> Image.Image:
    """Ground, the fox and the word, nothing else."""
    ground = token("bg-1")
    ink = token("fg-1")
    image = Image.new("RGB", size, ground)
    fox = mark(mark_px)
    font = wordmark_font(word_px)
    draw = ImageDraw.Draw(image)
    left, top, right, bottom = draw.textbbox((0, 0), WORDMARK, font=font)
    word_w, word_h = right - left, bottom - top
    if vertical:
        # Upper third, centred: the fox, then the word under it.
        x = (size[0] - mark_px) // 2
        y = size[1] // 5
        image.paste(fox, (x, y), fox)
        draw.text(((size[0] - word_w) // 2 - left, y + mark_px + mark_px // 6 - top), WORDMARK, font=font, fill=ink)
    else:
        # Right-aligned, vertically centred: the fox, then the word (MUI's header sits right).
        gap = mark_px // 4
        total = mark_px + gap + word_w
        x = size[0] - total - 6
        image.paste(fox, (x, (size[1] - mark_px) // 2), fox)
        draw.text((x + mark_px + gap - left, (size[1] - word_h) // 2 - top), WORDMARK, font=font, fill=ink)
    return image


def main() -> None:
    if len(sys.argv) != 2:
        raise SystemExit(__doc__)
    out = Path(sys.argv[1]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    largest = mark(1024)
    largest.save(out / "kyubi.ico", sizes=[(s, s) for s in ICO_SIZES])
    largest.save(out / "kyubi.icns")
    panel(SIDE, 96, 26, vertical=True).save(out / "side.bmp")
    panel(HEADER, 40, 20, vertical=False).save(out / "header.bmp")
    for size in HICOLOR_SIZES:
        folder = out / "hicolor" / f"{size}x{size}" / "apps"
        folder.mkdir(parents=True, exist_ok=True)
        mark(size).save(folder / "kyubi.png")
    scalable = out / "hicolor" / "scalable" / "apps"
    scalable.mkdir(parents=True, exist_ok=True)
    (scalable / "kyubi.svg").write_bytes(LOGO.read_bytes())
    for name in ("kyubi.ico", "kyubi.icns", "side.bmp", "header.bmp"):
        print(f"{name}  {(out / name).stat().st_size} bytes")


if __name__ == "__main__":
    main()
