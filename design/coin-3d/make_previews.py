"""Turn the rendered frames into sprite sheets, animated WebPs and preview.html.

    python make_previews.py <render out dir> <dest dir> <coin.png>

Needs Pillow. Sprite sheets are grids of 256 px frames, COLUMNS wide, read left
to right, top to bottom; the frame order and timing are in sprites.json.
"""

import base64
import io
import json
import os
import sys

from PIL import Image

SRC, DEST, REF = sys.argv[1:4]
FRAMES = os.path.join(SRC, "frames")
COLUMNS = 10
FPS = 30

# name: (loops, starts at, ends at, sotyware interaction)
ANIMS = {
    "spawn": (False, "above", "rest", "A coin appears on the dashboard: it falls, bounces and wobbles flat."),
    "idle": (True, "rest", "rest", "The coin waits to be clicked: it rocks a little, light sliding over it."),
    "hover": (False, "rest", "hover", "Pointer enters the coin (play it reversed when the pointer leaves)."),
    "collect": (False, "hover", "gone", "Clicked: tossed up flipping, then gone. +10 Coins."),
    "lift": (False, "rest", "held", "Backpack: a stack is pressed and dragged."),
    "held": (True, "held", "held", "Backpack: while the stack follows the pointer."),
    "drop": (False, "held", "rest", "Backpack: released on a slot: it lands and wobbles flat."),
    "turntable": (True, "rest", "rest", "The model turned once."),
}

os.makedirs(os.path.join(DEST, "sprites"), exist_ok=True)
os.makedirs(os.path.join(DEST, "previews"), exist_ok=True)


def frames_of(name):
    d = os.path.join(FRAMES, name)
    return [clean(Image.open(os.path.join(d, f)).convert("RGBA")) for f in sorted(os.listdir(d)) if f.endswith(".png")]


# The shadow catcher leaves a few percent of alpha over the whole floor, which
# shows as a box around the sprite on a dark page: drop it, rescale the rest.
ALPHA_FLOOR = 14
LUT = [0 if a <= ALPHA_FLOOR else round((a - ALPHA_FLOOR) * 255 / (255 - ALPHA_FLOOR)) for a in range(256)]


def clean(img):
    r, g, b, a = img.split()
    return Image.merge("RGBA", (r, g, b, a.point(LUT)))


def webp_bytes(img, **kw):
    buf = io.BytesIO()
    img.save(buf, "WEBP", **kw)
    return buf.getvalue()


meta = {"frameSize": 256, "columns": COLUMNS, "fps": FPS, "animations": {}}
embedded = {}
for name, (loops, start, end, what) in ANIMS.items():
    frames = frames_of(name)
    size = frames[0].width
    rows = (len(frames) + COLUMNS - 1) // COLUMNS
    sheet = Image.new("RGBA", (COLUMNS * size, rows * size), (0, 0, 0, 0))
    for i, f in enumerate(frames):
        sheet.paste(f, ((i % COLUMNS) * size, (i // COLUMNS) * size))
    data = webp_bytes(sheet, quality=88, method=6)
    with open(os.path.join(DEST, "sprites", f"coin-{name}.webp"), "wb") as fh:
        fh.write(data)
    sheet.save(os.path.join(DEST, "sprites", f"coin-{name}.png"), optimize=True)
    frames[0].save(
        os.path.join(DEST, "previews", f"coin-{name}.webp"),
        save_all=True,
        append_images=frames[1:] + ([] if loops else [frames[-1]] * 15),
        duration=round(1000 / FPS),
        loop=0,
        quality=85,
        method=4,
    )
    meta["animations"][name] = {"frames": len(frames), "loop": loops, "from": start, "to": end, "interaction": what}
    embedded[name] = "data:image/webp;base64," + base64.b64encode(data).decode()

# Where the coin sits in a frame at rest (its gold pixels, not the shadow), so
# a page can place the sprite on the spot the coin should be.
rest = frames_of("idle")[0]
px = rest.load()
xs, ys = [], []
for y in range(rest.height):
    for x in range(rest.width):
        r_, g_, b_, a_ = px[x, y]
        if a_ > 240 and r_ > 60:
            xs.append(x)
            ys.append(y)
meta["rest"] = {"x": (min(xs) + max(xs)) / 2, "y": (min(ys) + max(ys)) / 2, "width": max(xs) - min(xs) + 1}

with open(os.path.join(DEST, "sprites", "sprites.json"), "w") as fh:
    json.dump(meta, fh, indent=2)


def b64_png(path, size):
    img = Image.open(path).convert("RGBA")
    img.thumbnail((size, size))
    return "data:image/webp;base64," + base64.b64encode(webp_bytes(img, quality=90)).decode()


stills = {
    "ref": b64_png(REF, 512),
    "rest": b64_png(os.path.join(FRAMES, "model_rest.png"), 512),
    "face": b64_png(os.path.join(FRAMES, "model_face.png"), 512),
    "edge": b64_png(os.path.join(FRAMES, "model_edge.png"), 512),
}
textures = {
    n: b64_png(os.path.join(SRC, "textures", f"coin_{n}.png"), 256) for n in ("basecolor", "roughness", "normal")
}

template = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "preview_template.html")).read()
html = (
    template.replace("/*SHEETS*/{}", json.dumps(embedded))
    .replace("/*META*/{}", json.dumps(meta))
    .replace("/*STILLS*/{}", json.dumps(stills))
    .replace("/*TEXTURES*/{}", json.dumps(textures))
)
with open(os.path.join(DEST, "preview.html"), "w") as fh:
    fh.write(html)
print("previews: wrote", os.path.join(DEST, "preview.html"), f"{len(html) // 1024} KiB")
