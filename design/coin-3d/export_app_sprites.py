"""Write the sprite sheets the app plays into src/assets/coins/sprites/.

    python export_app_sprites.py <render out dir> <repo>/src/assets/coins/sprites

Needs Pillow. Only the animations the app uses, at FRAME px (the renders are
256 px), as WebP grids COLUMNS wide, read left to right and top to bottom, and
sprites.json: frame size, columns, fps, each animation's frame count and
whether it loops, and where the coin sits in a frame at rest (its centre and
width), so src/CoinSprite.svelte can place and scale it.
"""

import json
import os
import sys

from PIL import Image

SRC, DEST = sys.argv[1:3]
FRAMES = os.path.join(SRC, "frames")
FRAME = 192
COLUMNS = 10
FPS = 30
# name: loops
APP = {"spawn": False, "idle": True, "hover": False, "collect": False, "lift": False, "held": True, "drop": False}

# The shadow catcher leaves a few percent of alpha over the whole floor, which
# shows as a box around the sprite on a dark page: drop it, rescale the rest.
ALPHA_FLOOR = 14
LUT = [0 if a <= ALPHA_FLOOR else round((a - ALPHA_FLOOR) * 255 / (255 - ALPHA_FLOOR)) for a in range(256)]


def frames_of(name):
    d = os.path.join(FRAMES, name)
    out = []
    for f in sorted(os.listdir(d)):
        if f.endswith(".png"):
            img = Image.open(os.path.join(d, f)).convert("RGBA")
            r, g, b, a = img.split()
            img = Image.merge("RGBA", (r, g, b, a.point(LUT)))
            out.append(img.resize((FRAME, FRAME), Image.LANCZOS))
    return out


os.makedirs(DEST, exist_ok=True)
meta = {"frameSize": FRAME, "columns": COLUMNS, "fps": FPS, "animations": {}}
for name, loops in APP.items():
    frames = frames_of(name)
    rows = (len(frames) + COLUMNS - 1) // COLUMNS
    sheet = Image.new("RGBA", (COLUMNS * FRAME, rows * FRAME), (0, 0, 0, 0))
    for i, f in enumerate(frames):
        sheet.paste(f, ((i % COLUMNS) * FRAME, (i // COLUMNS) * FRAME))
    sheet.save(os.path.join(DEST, f"coin-{name}.webp"), "WEBP", quality=86, method=6)
    meta["animations"][name] = {"frames": len(frames), "loop": loops}

# The coin's gold pixels (not its shadow) in the first idle frame: the rest pose.
rest = frames_of("idle")[0]
px = rest.load()
xs, ys = [], []
for y in range(rest.height):
    for x in range(rest.width):
        r_, g_, b_, a_ = px[x, y]
        if a_ > 240 and r_ > 60:
            xs.append(x)
            ys.append(y)
meta["rest"] = {"x": (min(xs) + max(xs) + 1) / 2, "y": (min(ys) + max(ys) + 1) / 2, "width": max(xs) - min(xs) + 1}

with open(os.path.join(DEST, "sprites.json"), "w") as fh:
    json.dump(meta, fh, indent=2)
    fh.write("\n")
print("app sprites:", {n: os.path.getsize(os.path.join(DEST, f"coin-{n}.webp")) // 1024 for n in APP}, "KiB")
