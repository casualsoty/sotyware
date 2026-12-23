"""Write the sprite sheets the app plays into src/assets/coins/sprites/.

    python export_app_sprites.py <render out dir> <repo>/src/assets/coins/sprites

Needs Pillow. For each animation the app uses, two WebP grids COLUMNS wide,
read left to right and top to bottom: `coin-<name>.webp`, the coin alone
(FRAME px), and `shadow-<name>.webp`, its shadow alone (SHADOW_FRAME px: it
is soft, and the page scales it to the coin's frame). build_coin.py renders
them as two passes so the page can move the coin without its shadow (the
fall from the top of the window) or show it without one (carried in the
Backpack). A sheet holds only the part of the frame its animation ever draws
on, cut on a GRID (ADR-084): a decoded picture takes 4 bytes a pixel, empty
or not. sprites.json gives the frame sizes, the grid, columns, fps, each
animation's frame count, whether it loops and where its two cuts lie in the
frame (in the coin's frame pixels), how long `spawn`'s fall
lasts (in frames), and where the coin sits in a frame at rest (its centre and
width), so src/CoinSprite.svelte can place and scale it.
"""

import json
import os
import sys

from PIL import Image, ImageDraw, ImageFilter, ImageMath

SRC, DEST = sys.argv[1:3]
FRAMES = os.path.join(SRC, "frames")
FRAME = 192
SHADOW_FRAME = 96
# Sheets are cut on multiples of this many of the coin's frame pixels: the page
# draws one such square as a whole number of device pixels, so every cut
# frame still starts on one (the coin shakes otherwise, ADR-075).
GRID = 48
COLUMNS = 10
FPS = 60
SPAWN_FALL = 0.4  # build_coin.py's SPAWN_FALL: the share of spawn that is the fall
IDLE_HOVER_SHARE = 0.12  # build_coin.py's IDLE_HOVER_SHARE: how far into hover idle floats up
# name: loops
APP = {"spawn": False, "idle": True, "hover": False, "collect": False, "lift": False, "held": True, "drop": False}

# The loops move slowly enough that the fine noise of separately denoised
# frames shows as sparkling: each frame is averaged with this many neighbours
# on each side (nearer ones count more). The coin moves far less than a pixel
# over them, so nothing blurs.
STEADY = {"idle": 4, "held": 2}

# Renders leave a few stray pixels of low alpha (noise, the floor far from
# the coin): drop them, rescale the rest.
ALPHA_FLOOR = 18
LUT = [0 if a <= ALPHA_FLOOR else round((a - ALPHA_FLOOR) * 255 / (255 - ALPHA_FLOOR)) for a in range(256)]


def edge_fade(size, border):
    """A mask that is 255 inside and fades to 0 over `border` px at the edges,
    so nothing in a frame ever ends on its square border."""
    m = Image.new("L", (size, size), 0)
    ImageDraw.Draw(m).rectangle((border, border, size - 1 - border, size - 1 - border), fill=255)
    return m.filter(ImageFilter.GaussianBlur(border / 2))


def load(name, size, border):
    d = os.path.join(FRAMES, name)
    fade = edge_fade(size, border)
    out = []
    for f in sorted(os.listdir(d)):
        if f.endswith(".png"):
            img = Image.open(os.path.join(d, f)).convert("RGBA").resize((size, size), Image.LANCZOS)
            r, g, b, a = img.split()
            a = Image.composite(a.point(LUT), Image.new("L", (size, size), 0), fade)
            out.append(Image.merge("RGBA", (r, g, b, a)))
    return out


def steady(frames, reach):
    """A loop's frames, each averaged with its neighbours (in premultiplied
    alpha and floating point, so edges and rounding stay clean)."""
    n = len(frames)
    channels = [[c.convert("F") for c in f.convert("RGBa").split()] for f in frames]
    near = [(k, reach + 1 - abs(k)) for k in range(-reach, reach + 1)]
    total = sum(weight for _, weight in near)

    def mean(i, c):
        acc = Image.new("F", frames[0].size, 0.5)  # rounds to the nearest when cut to 8 bits
        for k, weight in near:
            acc = ImageMath.lambda_eval(lambda v: v["a"] + v["b"] * v["w"], a=acc, b=channels[(i + k) % n][c], w=weight / total)
        return acc.convert("L")

    return [Image.merge("RGBa", [mean(i, c) for c in range(4)]).convert("RGBA") for i in range(n)]


def used_box(frames, grid):
    """The smallest box on the grid that holds everything any frame draws."""
    boxes = [b for b in (f.getchannel("A").getbbox() for f in frames) if b]
    x0, y0 = (min(b[i] for b in boxes) // grid * grid for i in (0, 1))
    x1, y1 = (-(-max(b[i] for b in boxes) // grid) * grid for i in (2, 3))
    return x0, y0, x1, y1


def sheet(frames, size):
    """The frames, cut to what they use, as one grid of COLUMNS; and where
    the cut lies in the coin's frame."""
    scale = FRAME // size
    box = used_box(frames, GRID // scale)
    w, h = box[2] - box[0], box[3] - box[1]
    rows = (len(frames) + COLUMNS - 1) // COLUMNS
    img = Image.new("RGBA", (COLUMNS * w, rows * h), (0, 0, 0, 0))
    for i, f in enumerate(frames):
        img.paste(f.crop(box), ((i % COLUMNS) * w, (i // COLUMNS) * h))
    return img, {"x": box[0] * scale, "y": box[1] * scale, "width": w * scale, "height": h * scale}


os.makedirs(DEST, exist_ok=True)
meta = {"frameSize": FRAME, "shadowFrameSize": SHADOW_FRAME, "grid": GRID, "columns": COLUMNS, "fps": FPS, "animations": {}}
sizes = {}
for name, loops in APP.items():
    coin = load(name, FRAME, 4)
    shadow = load(name + "-shadow", SHADOW_FRAME, 8)
    if name in STEADY:
        coin, shadow = steady(coin, STEADY[name]), steady(shadow, STEADY[name])
    if len(coin) != len(shadow):
        raise SystemExit(f"{name}: {len(coin)} coin frames but {len(shadow)} shadow frames")
    coin_sheet, coin_cut = sheet(coin, FRAME)
    shadow_sheet, shadow_cut = sheet(shadow, SHADOW_FRAME)
    coin_sheet.save(os.path.join(DEST, f"coin-{name}.webp"), "WEBP", quality=86, method=6)
    shadow_sheet.save(os.path.join(DEST, f"shadow-{name}.webp"), "WEBP", quality=80, method=6)
    meta["animations"][name] = {"frames": len(coin), "loop": loops, "coin": coin_cut, "shadow": shadow_cut}
    sizes[name] = sum(os.path.getsize(os.path.join(DEST, f"{k}-{name}.webp")) for k in ("coin", "shadow")) // 1024

# The fall lasts this many frames (build_coin.py: u = t / SPAWN_FALL with
# t = frame / (frames - 1)); the page continues it above the frame with the
# same ease, height * (1 - u^2).
n = meta["animations"]["spawn"]["frames"]
meta["spawnFallSpan"] = (n - 1) * SPAWN_FALL
meta["idleHoverShare"] = IDLE_HOVER_SHARE

# The coin's opaque pixels in the first idle frame: the rest pose.
rest = load("idle", FRAME, 4)[0].getchannel("A").point(lambda v: 255 if v > 200 else 0)
x0, y0, x1, y1 = rest.getbbox()
meta["rest"] = {"x": (x0 + x1) / 2, "y": (y0 + y1) / 2, "width": x1 - x0}

with open(os.path.join(DEST, "sprites.json"), "w") as fh:
    json.dump(meta, fh, indent=2)
    fh.write("\n")
print("app sprites (coin + shadow):", sizes, "KiB, total", sum(sizes.values()), "KiB")
