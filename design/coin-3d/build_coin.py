"""Build the 3D coin, its animations, the glTF export and the rendered frames.

Run headless:
    blender -b --factory-startup --python build_coin.py -- <out dir> [--model-only | --no-render]

The coin follows src/assets/coins/coin.png: a thick, slightly irregular
hand-struck gold coin with a rounded raised rim, a faint worn relief and
scratches on the face, a dark weathered edge, lying on a surface and seen
from above in three-quarter view, with a dark shadow under it.

Everything is generated from code so the model can be rebuilt and tuned. The
worn relief, scratches and grime are procedural shaders for the renders; they
are baked into textures (base colour, roughness, normal map) for the glTF file.

One animation (Blender action, glTF animation) per sotyware interaction, each
starting and ending on a shared pose so they chain without a jump:

    REST ──idle──▶ REST                       dashboard coin waiting (loops)
    REST ──turntable──▶ REST                  the model turned once (loops)
    (above) ──spawn──▶ REST                   a coin appears: falls, bounces, wobbles flat
    REST ──hover──▶ HOVER                     pointer over the coin (play reversed on leave)
    HOVER ──collect──▶ (gone, scale 0)        clicked: tossed up spinning, +10 Coins
    REST ──lift──▶ HELD ──held──▶ HELD        Backpack: press and drag a stack (held loops)
    HELD ──drop──▶ REST                       Backpack: released on a slot

All motion is keyed on the coin object (location, rotation, scale), one key
per frame at 60 fps with linear interpolation, so any engine (or a sprite
sheet) plays exactly what was rendered.
"""

import math
import os
import sys

import bmesh
import bpy
from bpy_extras import anim_utils
from mathutils import Euler, Vector, noise

argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else []
OUT = os.path.abspath(argv[0] if argv else "out")
RENDER = "--no-render" not in argv
MODEL_ONLY = "--model-only" in argv
ANIMS_ONLY = "--anims-only" in argv
ONLY = next((a.split("=", 1)[1].split(",") for a in argv if a.startswith("--only=")), None)
SIZE = 256  # animation frame size in pixels
FPS = 60  # the app's animations play one rendered frame per screen refresh at 60 Hz

os.makedirs(OUT, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.fps = FPS
D = math.radians

# --------------------------------------------------------------------------
# Geometry: a lathed, thick coin, made irregular by low-frequency noise
# --------------------------------------------------------------------------

R = 1.0  # radius
T = 0.20  # half thickness (the picture's coin is thick)
ZK = T / 0.15  # the profile below was drawn for T = 0.15
SEGMENTS = 160
FIELD = 0.090
# Profile of the top half, (radius, height), centre outwards; the bottom half
# mirrors it. Dense rings on the field so the hand-struck unevenness shows.
TOP = (
    [(0.0, FIELD)]
    + [(r / 100, FIELD - 0.004 * (r / 80) ** 2) for r in range(8, 81, 8)]
    + [
        (0.83, FIELD - 0.002),
        (0.86, 0.104),
        (0.895, 0.118),
        (0.935, 0.123),
        (0.968, 0.119),
        (0.99, 0.107),
        (1.00, 0.090),
        (1.004, 0.050),
        (1.006, 0.0),
    ]
)
TOP = [(r, z * ZK) for r, z in TOP]
PROFILE = TOP + [(r, -z) for r, z in reversed(TOP[:-1])]


def outline(a):
    """Radius factor around the coin: hand-struck, not a perfect circle."""
    return 1 + 0.016 * math.sin(2 * a + 0.5) + 0.011 * math.sin(3 * a + 2.1) + 0.005 * math.sin(7 * a + 0.3)


def lathe(bm):
    rings = []
    for r, z in PROFILE:
        if r == 0.0:
            rings.append([bm.verts.new((0.0, 0.0, z))])
            continue
        ring = []
        for i in range(SEGMENTS):
            a = 2 * math.pi * i / SEGMENTS
            rr = R * r * outline(a)
            p = Vector((rr * math.cos(a), rr * math.sin(a), z))
            # Uneven strike: the faces are not flat, the edge not straight.
            n = noise.noise(p * 1.6 + Vector((3.1, 0.0, 0.0)))
            if abs(z) > 0.06 * ZK:
                p.z += math.copysign(0.010 * n, z)
            else:
                p.x *= 1 + 0.006 * n
                p.y *= 1 + 0.006 * n
            ring.append(bm.verts.new(p))
        rings.append(ring)
    for a_ring, b_ring in zip(rings, rings[1:]):
        for i in range(SEGMENTS):
            j = (i + 1) % SEGMENTS
            if len(a_ring) == 1:
                bm.faces.new((a_ring[0], b_ring[i], b_ring[j]))
            elif len(b_ring) == 1:
                bm.faces.new((a_ring[i], b_ring[0], a_ring[j]))
            else:
                bm.faces.new((a_ring[i], b_ring[i], b_ring[j], a_ring[j]))


bm = bmesh.new()
lathe(bm)
bmesh.ops.recalc_face_normals(bm, faces=list(bm.faces))
mesh = bpy.data.meshes.new("Coin")
bm.to_mesh(mesh)
bm.free()
for p in mesh.polygons:
    p.use_smooth = True
mesh.set_sharp_from_angle(angle=math.radians(40))

coin = bpy.data.objects.new("Coin", mesh)
scene.collection.objects.link(coin)
bpy.context.view_layer.objects.active = coin
coin.select_set(True)

# --------------------------------------------------------------------------
# Material: worn gold with relief, scratches, grime and a dark edge
# --------------------------------------------------------------------------


class Nodes:
    """Small helpers to write shader graphs as expressions."""

    def __init__(self, tree):
        self.t = tree

    def __call__(self, kind, **inputs):
        n = self.t.nodes.new(kind)
        for k, v in inputs.items():
            if k.startswith("_"):
                setattr(n, k[1:], v)
            elif isinstance(v, bpy.types.NodeSocket):
                self.link(v, n.inputs[k])
            else:
                n.inputs[k].default_value = v
        return n

    def link(self, out, inp):
        self.t.links.new(out, inp)

    def _set(self, sock, v):
        if isinstance(v, bpy.types.NodeSocket):
            self.link(v, sock)
        else:
            sock.default_value = v

    def math(self, op, a, b=None, clamp=False):
        n = self.t.nodes.new("ShaderNodeMath")
        n.operation = op
        n.use_clamp = clamp
        self._set(n.inputs[0], a)
        if b is not None:
            self._set(n.inputs[1], b)
        return n.outputs[0]

    def vmath(self, op, a, b=None):
        n = self.t.nodes.new("ShaderNodeVectorMath")
        n.operation = op
        self._set(n.inputs[0], a)
        if b is not None:
            self._set(n.inputs[1], b)
        return n.outputs["Value" if op in ("LENGTH", "DOT_PRODUCT", "DISTANCE") else "Vector"]

    def ramp(self, value, lo, hi):
        """smoothstep(lo, hi, value)"""
        n = self.t.nodes.new("ShaderNodeMapRange")
        n.interpolation_type = "SMOOTHSTEP"
        n.inputs["From Min"].default_value = lo
        n.inputs["From Max"].default_value = hi
        self.link(value, n.inputs["Value"])
        return n.outputs["Result"]

    def mix(self, fac, a, b):
        n = self.t.nodes.new("ShaderNodeMix")
        n.data_type = "RGBA"
        self._set(n.inputs["Factor"], fac)
        self._set(n.inputs["A"], a)
        self._set(n.inputs["B"], b)
        return n.outputs["Result"]


def segment_distance(N, p, a, b):
    """Distance from p (z ignored) to the segment a–b, in object space."""
    ab = (b[0] - a[0], b[1] - a[1], 0.0)
    ap = N.vmath("SUBTRACT", p, (a[0], a[1], 0.0))
    t = N.math("DIVIDE", N.vmath("DOT_PRODUCT", ap, ab), ab[0] ** 2 + ab[1] ** 2, clamp=True)
    sc = N.t.nodes.new("ShaderNodeVectorMath")
    sc.operation = "SCALE"
    sc.inputs[0].default_value = ab
    N.link(t, sc.inputs["Scale"])
    return N.vmath("LENGTH", N.vmath("SUBTRACT", ap, sc.outputs["Vector"]))


def build_gold():
    mat = bpy.data.materials.new("Gold")
    mat.use_nodes = True
    nt = mat.node_tree
    N = Nodes(nt)
    bsdf = nt.nodes["Principled BSDF"]
    out = nt.nodes["Material Output"]
    bsdf.inputs["Metallic"].default_value = 1.0

    tc = N("ShaderNodeTexCoord")
    obj = tc.outputs["Object"]
    flat = N.vmath("MULTIPLY", obj, (1.0, 1.0, 0.0))
    rad = N.vmath("LENGTH", flat)
    # Object-space normal, to find the edge band (normal mostly horizontal).
    geo = N("ShaderNodeNewGeometry")
    vt = N("ShaderNodeVectorTransform", _vector_type="NORMAL", _convert_from="WORLD", _convert_to="OBJECT")
    N.link(geo.outputs["Normal"], vt.inputs["Vector"])
    sep = N("ShaderNodeSeparateXYZ")
    N.link(vt.outputs["Vector"], sep.inputs["Vector"])
    nz = N.math("ABSOLUTE", sep.outputs["Z"])
    edge = N.math("SUBTRACT", 1.0, N.ramp(nz, 0.35, 0.75))  # 1 on the edge band
    face = N.math("SUBTRACT", 1.0, edge)

    # Worn relief on the field: a distorted, swirling low design.
    swirl = N("ShaderNodeTexWave", _wave_type="RINGS", Scale=1.8, Distortion=3.0, Detail=2.0)
    N.link(obj, swirl.inputs["Vector"])
    blob = N("ShaderNodeTexNoise", Scale=1.4, Detail=2.0)
    N.link(obj, blob.inputs["Vector"])
    field = N.math("SUBTRACT", 1.0, N.ramp(rad, 0.62, 0.80))  # inside the rim
    relief = N.math(
        "MULTIPLY",
        N.math("ADD", N.math("MULTIPLY", swirl.outputs["Fac"], 0.15), N.ramp(blob.outputs["Fac"], 0.42, 0.66)),
        field,
    )

    # Scratches: thin Voronoi cell edges on stretched coordinates, masked.
    def scratches(scale, stretch, angle, width, seed):
        rot = N("ShaderNodeVectorRotate", _rotation_type="Z_AXIS", Angle=angle)
        N.link(obj, rot.inputs["Vector"])
        sv = N.vmath("MULTIPLY", rot.outputs["Vector"], (1.0, stretch, 1.0))
        sv = N.vmath("ADD", sv, (seed, seed * 0.7, 0.0))
        vor = N("ShaderNodeTexVoronoi", _feature="DISTANCE_TO_EDGE", Scale=scale)
        N.link(sv, vor.inputs["Vector"])
        line = N.math("SUBTRACT", 1.0, N.ramp(vor.outputs["Distance"], 0.0, width))
        mask = N("ShaderNodeTexNoise", Scale=3.0, Detail=1.0)
        N.link(N.vmath("ADD", obj, (seed, 0.0, 0.0)), mask.inputs["Vector"])
        return N.math("MULTIPLY", line, N.ramp(mask.outputs["Fac"], 0.58, 0.68))

    scr = N.math("MAXIMUM", scratches(3.0, 9.0, 0.5, 0.007, 1.7), scratches(4.0, 12.0, -0.9, 0.006, 5.3))
    scr = N.math("MAXIMUM", scr, scratches(2.0, 7.0, 2.2, 0.005, 9.1))
    # The picture's one long dark gouge across the right of the face.
    gouge = N.math("SUBTRACT", 1.0, N.ramp(segment_distance(N, flat, (0.22, 0.04), (0.90, 0.20)), 0.012, 0.045))
    gouge = N.math("MULTIPLY", gouge, face)

    # Grime: AO in the crevices plus blotchy dirt, stronger on the edge.
    ao = N("ShaderNodeAmbientOcclusion", Distance=0.12, _samples=12)
    dirt = N("ShaderNodeTexNoise", Scale=6.0, Detail=10.0, Roughness=0.65)
    N.link(obj, dirt.inputs["Vector"])
    grime = N.math(
        "ADD",
        N.math("SUBTRACT", 1.0, N.ramp(ao.outputs["AO"], 0.35, 0.95)),
        N.math("MULTIPLY", N.ramp(dirt.outputs["Fac"], 0.48, 0.70), 0.55),
    )
    grime = N.math("ADD", grime, N.math("MULTIPLY", edge, 0.55), clamp=True)

    streak = N("ShaderNodeTexNoise", Scale=1.0, Detail=6.0)
    N.link(N.vmath("MULTIPLY", obj, (14.0, 14.0, 0.6)), streak.inputs["Vector"])
    edge_dark = N.math("MULTIPLY", edge, N.ramp(streak.outputs["Fac"], 0.35, 0.65))
    bright = (1.0, 0.70, 0.16, 1.0)  # warm, deep gold
    deep = (0.62, 0.34, 0.05, 1.0)
    dark = (0.10, 0.065, 0.02, 1.0)
    edge_col = (0.24, 0.16, 0.04, 1.0)  # weathered olive-brown edge
    var = N("ShaderNodeTexNoise", Scale=2.5, Detail=4.0)
    N.link(obj, var.inputs["Vector"])
    col = N.mix(N.ramp(var.outputs["Fac"], 0.35, 0.7), deep, bright)
    col = N.mix(N.math("MULTIPLY", edge, 0.9), col, edge_col)
    col = N.mix(N.math("MULTIPLY", edge_dark, 0.85), col, dark)
    col = N.mix(grime, col, dark)
    col = N.mix(N.math("MULTIPLY", scr, 0.3), col, dark)
    col = N.mix(N.math("MULTIPLY", gouge, 0.95), col, (0.03, 0.02, 0.01, 1.0))
    N.link(col, bsdf.inputs["Base Color"])

    rough = N.math("ADD", 0.2, N.math("ADD", N.math("MULTIPLY", grime, 0.3), N.math("MULTIPLY", scr, 0.15)))
    rough = N.math("ADD", rough, N.math("ADD", N.math("MULTIPLY", edge, 0.3), N.math("MULTIPLY", gouge, 0.6)), clamp=True)
    N.link(rough, bsdf.inputs["Roughness"])

    # Height: relief up, scratches and gouge cut in, fine pitting everywhere.
    pit = N("ShaderNodeTexNoise", Scale=40.0, Detail=6.0)
    N.link(obj, pit.inputs["Vector"])
    height = N.math("ADD", N.math("MULTIPLY", relief, 0.9), N.math("MULTIPLY", pit.outputs["Fac"], 0.08))
    height = N.math("SUBTRACT", height, N.math("ADD", N.math("MULTIPLY", scr, 0.2), N.math("MULTIPLY", gouge, 2.5)))
    bump = N("ShaderNodeBump", Strength=0.28, Distance=0.02)
    N.link(height, bump.inputs["Height"])
    N.link(bump.outputs["Normal"], bsdf.inputs["Normal"])
    return mat, col, rough, bsdf, out


gold, color_out, rough_out, gold_bsdf, gold_out = build_gold()
mesh.materials.append(gold)

# --------------------------------------------------------------------------
# Poses and animations
# --------------------------------------------------------------------------


def tilt_z(rot):
    """Height of the centre when the coin, so rotated, touches the floor (z=0)."""
    n = Vector((0, 0, 1))
    n.rotate(Euler(rot, "XYZ"))
    nz = min(abs(n.z), 1.0)
    return R * math.sqrt(1 - nz * nz) + T * nz + 0.005


REST_ROT = (D(-7.0), D(10.0), D(-20.0))
REST = dict(loc=(0.0, 0.0, tilt_z(REST_ROT)), rot=REST_ROT, s=1.0)
HOVER = dict(loc=(0.0, 0.0, tilt_z(REST_ROT) + 0.32), rot=(D(22.0), D(6.0), D(-20.0)), s=1.06)
HELD = dict(loc=(0.0, 0.0, 0.95), rot=(D(34.0), D(-6.0), D(-30.0)), s=1.1)


def lerp(a, b, t):
    return a + (b - a) * t


def lerp3(a, b, t):
    return tuple(lerp(x, y, t) for x, y in zip(a, b))


def add(a, b):
    return tuple(x + y for x, y in zip(a, b))


def mix_pose(p, q, t, rot_t=None):
    rt = t if rot_t is None else rot_t
    return dict(loc=lerp3(p["loc"], q["loc"], t), rot=lerp3(p["rot"], q["rot"], rt), s=lerp(p["s"], q["s"], t))


def ease_out_cubic(t):
    return 1 - (1 - t) ** 3


def ease_in_out(t):
    return t * t * (3 - 2 * t)


def ease_out_back(t, k=1.7):
    t -= 1
    return 1 + (k + 1) * t**3 + k * t**2


def on_floor(rot, dz=0.0, s=1.0):
    return dict(loc=(0.0, 0.0, tilt_z(rot) + dz), rot=rot, s=s)


def wobble(u, amp, cycles, phase=0.0):
    """A settling coin: its tilt precesses and dies away, ending exactly at rest.
    It builds up over the first few frames, so the landing does not snap the
    coin from flat to tilted between two frames."""
    window = (1 - u) ** 2 * ease_in_out(min(u / 0.12, 1.0))
    ph = u * cycles * 2 * math.pi + phase
    return (amp * math.sin(ph) * window, amp * 0.8 * math.cos(ph) * window * (1 - u), 0.0)


# How far into `hover` the waiting coin floats up. export_app_sprites.py has
# the same number: the page uses it to start `hover` from where the coin is.
IDLE_HOVER_SHARE = 0.12


def idle(t):  # loops: it floats up a little toward the viewer and sinks back
    # Along hover's own path, one slow swell, still at rest where it loops: a
    # motion of a pixel or less (as rocking on the spot was) reads as shaking.
    pose = hover(IDLE_HOVER_SHARE * (1 - math.cos(2 * math.pi * t)) / 2)
    # It tilts less than hover does there: the face would go dark each time.
    return dict(pose, rot=lerp3(REST["rot"], pose["rot"], 0.4))


def turntable(t):
    return on_floor(add(REST_ROT, (0.0, 0.0, 2 * math.pi * t)))


SPAWN_FALL = 0.4  # share of spawn spent falling (the page continues the fall above the frame)
SPAWN_HEIGHT = 1.7  # where the fall starts: the whole coin still inside the frame


def spawn(t):
    fall_end = SPAWN_FALL
    if t < fall_end:
        u = t / fall_end
        rot = add(REST_ROT, (D(-150) * (1 - ease_out_cubic(u)), D(25) * (1 - u), D(-200) * (1 - ease_out_cubic(u))))
        return on_floor(rot, dz=SPAWN_HEIGHT * (1 - u * u))
    u = (t - fall_end) / (1 - fall_end)
    dz = 0.0
    for a, b, h in ((0.0, 0.30, 0.30), (0.30, 0.48, 0.07)):
        if a <= u < b:
            v = (u - a) / (b - a)
            dz = 4 * h * v * (1 - v)
    return on_floor(add(REST_ROT, wobble(u, D(13), 3.5)), dz=dz)


def hover(t):
    return mix_pose(REST, HOVER, ease_out_back(t, 1.3), rot_t=ease_out_cubic(t))


def collect(t):
    squash_end = 0.18
    low = dict(HOVER, loc=add(HOVER["loc"], (0, 0, -0.14)), s=1.0)
    if t < squash_end:
        return mix_pose(HOVER, low, ease_in_out(t / squash_end))
    u = (t - squash_end) / (1 - squash_end)
    # Tossed: flips end over end twice while it flies up, then shrinks away.
    rot = add(HOVER["rot"], (4 * math.pi * ease_out_cubic(u), 0.0, D(40) * u))
    grow = 1.0 + 0.3 * math.sin(min(u / 0.5, 1.0) * math.pi / 2)
    shrink = 1.0 if u < 0.5 else 1 - ease_in_out((u - 0.5) / 0.5)
    return dict(loc=add(low["loc"], (0, 0, 1.9 * ease_out_cubic(u))), rot=rot, s=grow * shrink)


def lift(t):
    return mix_pose(REST, HELD, ease_out_back(t, 1.5), rot_t=ease_out_cubic(t))


def held(t):  # loops: it sways, starting and ending still in the HELD pose
    w = 2 * math.pi * t
    swell = (1 - math.cos(w)) / 2
    sway = math.sin(w) - math.sin(2 * w) / 2
    return dict(
        loc=add(HELD["loc"], (0, 0, 0.08 * swell)),
        rot=add(HELD["rot"], (D(-6) * swell, D(4) * sway, D(6) * sway)),
        s=HELD["s"],
    )


def drop(t):
    fall_end = 0.22
    if t < fall_end:
        v = t / fall_end
        return mix_pose(HELD, REST, v * v, rot_t=ease_out_cubic(v))
    u = (t - fall_end) / (1 - fall_end)
    dz = 4 * 0.12 * (u / 0.25) * (1 - u / 0.25) if u < 0.25 else 0.0
    return on_floor(add(REST_ROT, wobble(u, D(11), 3.0, phase=1.2)), dz=dz)


# name: (function, frames, loops), at FPS. A one-shot has one frame more than
# its length in steps: both its ends are shown.
ANIMATIONS = {
    "idle": (idle, 180, True),
    "turntable": (turntable, 144, True),
    "spawn": (spawn, 71, False),
    "hover": (hover, 19, False),
    "collect": (collect, 43, False),
    "lift": (lift, 17, False),
    "held": (held, 96, True),
    "drop": (drop, 55, False),
}


def apply(obj, p):
    obj.location = p["loc"]
    obj.rotation_euler = p["rot"]
    obj.scale = (p["s"],) * 3


coin.animation_data_create()
actions = {}
for name, (fn, frames, loops) in ANIMATIONS.items():
    act = bpy.data.actions.new(name)
    act.use_fake_user = True
    coin.animation_data.action = act
    # Loops get a closing key equal to the first, so engines interpolate the wrap.
    keys = frames + 1 if loops else frames
    for k in range(keys):
        t = (k / frames) if loops else (k / (frames - 1))
        apply(coin, fn(t % 1.0 if loops else t))
        for path in ("location", "rotation_euler", "scale"):
            coin.keyframe_insert(path, frame=k + 1)
    bag = anim_utils.action_get_channelbag_for_slot(act, coin.animation_data.action_slot)
    for fc in bag.fcurves:
        for kp in fc.keyframe_points:
            kp.interpolation = "LINEAR"
    act.use_frame_range = True
    act.frame_start, act.frame_end = 1, keys
    act.use_cyclic = loops
    actions[name] = act

coin.animation_data.action = None
for name, act in actions.items():
    track = coin.animation_data.nla_tracks.new()
    track.name = name
    strip = track.strips.new(name, 1, act)
    strip.action_slot = act.slots[0]
    track.mute = True
apply(coin, REST)

# --------------------------------------------------------------------------
# Cycles on the GPU (renders and texture bakes)
# --------------------------------------------------------------------------

r = scene.render
r.engine = "CYCLES"
cy = scene.cycles
prefs = bpy.context.preferences.addons["cycles"].preferences
for backend in ("OPTIX", "CUDA"):
    try:
        prefs.compute_device_type = backend
        prefs.get_devices()
        devs = [d for d in prefs.devices if d.type == backend]
        if devs:
            for d in prefs.devices:
                d.use = d.type == backend
            cy.device = "GPU"
            print(f"coin: rendering on {backend}: {[d.name for d in devs]}")
            break
    except TypeError:
        continue

# --------------------------------------------------------------------------
# glTF: bake the procedural look into textures, export one animation per track
# --------------------------------------------------------------------------

BAKE = 1024
coin.rotation_euler, coin.location, coin.scale = (0, 0, 0), (0, 0, 0), (1, 1, 1)
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.uv.smart_project(angle_limit=D(60), island_margin=0.004)
bpy.ops.object.mode_set(mode="OBJECT")


def bake_target(name, non_color):
    img = bpy.data.images.new(name, BAKE, BAKE, alpha=False)
    img.colorspace_settings.name = "Non-Color" if non_color else "sRGB"
    node = gold.node_tree.nodes.new("ShaderNodeTexImage")
    node.image = img
    gold.node_tree.nodes.active = node
    return img, node


cy.samples = 64
r.bake.margin = 8
links = gold.node_tree.links
emit = gold.node_tree.nodes.new("ShaderNodeEmission")
links.new(emit.outputs["Emission"], gold_out.inputs["Surface"])
baked = {}
for name, src, non_color in (("coin_basecolor", color_out, False), ("coin_roughness", rough_out, True)):
    img, node = bake_target(name, non_color)
    links.new(src, emit.inputs["Color"])
    bpy.ops.object.bake(type="EMIT")
    baked[name] = (img, node)
links.new(gold_bsdf.outputs["BSDF"], gold_out.inputs["Surface"])
gold.node_tree.nodes.remove(emit)
img, node = bake_target("coin_normal", True)
bpy.ops.object.bake(type="NORMAL", normal_space="TANGENT")
baked["coin_normal"] = (img, node)
os.makedirs(os.path.join(OUT, "textures"), exist_ok=True)
for name, (img, node) in baked.items():
    img.filepath_raw = os.path.join(OUT, "textures", name + ".png")
    img.file_format = "PNG"
    img.save()
    gold.node_tree.nodes.remove(node)

pbr = bpy.data.materials.new("CoinGold")
pbr.use_nodes = True
pbr.use_fake_user = True
pn, pl = pbr.node_tree.nodes, pbr.node_tree.links
pb = pn["Principled BSDF"]
pb.inputs["Metallic"].default_value = 1.0
tex = {}
for name in baked:
    tex[name] = pn.new("ShaderNodeTexImage")
    tex[name].image = baked[name][0]
nmap = pn.new("ShaderNodeNormalMap")
pl.new(tex["coin_basecolor"].outputs["Color"], pb.inputs["Base Color"])
pl.new(tex["coin_roughness"].outputs["Color"], pb.inputs["Roughness"])
pl.new(tex["coin_normal"].outputs["Color"], nmap.inputs["Color"])
pl.new(nmap.outputs["Normal"], pb.inputs["Normal"])

mesh.materials[0] = pbr
for track in coin.animation_data.nla_tracks:
    track.mute = False
bpy.ops.object.select_all(action="DESELECT")
coin.select_set(True)
bpy.ops.export_scene.gltf(
    filepath=os.path.join(OUT, "coin.glb"),
    export_format="GLB",
    use_selection=True,
    export_animations=True,
    export_animation_mode="NLA_TRACKS",
    export_force_sampling=True,
    export_optimize_animation_size=False,
    export_optimize_animation_keep_anim_object=True,
    export_yup=True,
)
mesh.materials[0] = gold
for track in coin.animation_data.nla_tracks:
    track.mute = True
apply(coin, REST)

# --------------------------------------------------------------------------
# Scene for renders: camera from above, studio reflections, dark shadow
# --------------------------------------------------------------------------

world = bpy.data.worlds.new("Studio")
scene.world = world
world.use_nodes = True
wt = world.node_tree
env = wt.nodes.new("ShaderNodeTexEnvironment")
env.image = bpy.data.images.load(os.path.join(bpy.utils.system_resource("DATAFILES"), "studiolights", "world", "studio.exr"))
mapping = wt.nodes.new("ShaderNodeMapping")
mapping.inputs["Rotation"].default_value = (0, 0, D(200))
coord = wt.nodes.new("ShaderNodeTexCoord")
wt.links.new(coord.outputs["Generated"], mapping.inputs["Vector"])
wt.links.new(mapping.outputs["Vector"], env.inputs["Vector"])
bg = wt.nodes["Background"]
bg.inputs["Strength"].default_value = 0.8
# Reflections see the studio HDRI; diffuse light and shadows see an even dim
# sky, so the shadow comes from the key light alone and stays dark and close.
lp = wt.nodes.new("ShaderNodeLightPath")
gl = wt.nodes.new("ShaderNodeMath")
gl.operation = "MAXIMUM"
wmix = wt.nodes.new("ShaderNodeMix")
wmix.data_type = "RGBA"
wmix.inputs["A"].default_value = (0.12, 0.12, 0.125, 1.0)
wt.links.new(lp.outputs["Is Glossy Ray"], gl.inputs[0])
wt.links.new(lp.outputs["Is Camera Ray"], gl.inputs[1])
wt.links.new(gl.outputs["Value"], wmix.inputs["Factor"])
wt.links.new(env.outputs["Color"], wmix.inputs["B"])
wt.links.new(wmix.outputs["Result"], bg.inputs["Color"])


def light(name, loc, energy, size, color=(1, 1, 1)):
    data = bpy.data.lights.new(name, "AREA")
    data.energy, data.color, data.size = energy, color, size
    obj = bpy.data.objects.new(name, data)
    obj.location = loc
    # Lit and reflected, never seen: the overhead softbox would otherwise
    # show faintly in the frame's top.
    obj.visible_camera = False
    scene.collection.objects.link(obj)
    c = obj.constraints.new("TRACK_TO")
    c.target = coin
    return obj


# Key from the upper right, behind: the shadow falls toward the lower left, as
# in the picture; a warm light from the front left keeps the face bright.
# Nearly overhead, a little behind and to the right: the shadow falls just
# to the lower left as in the picture, and stays under a coin falling from
# high up instead of leaving the frame.
light("Key", (1.6, 2.0, 8.0), 950, 1.0, (1.0, 0.95, 0.85))
light("Front", (-3.0, -4.5, 4.0), 260, 3.0, (1.0, 0.9, 0.75))
light("Rim", (4.5, -1.0, 1.5), 140, 1.5, (1.0, 0.85, 0.6))
# An overhead softbox: what the face mirrors when it tilts toward the viewer
# (hover, held), seen from the camera's 38 degrees the reflection points
# almost straight up, where the studio HDRI is dark and a metal face goes black.
softbox = light("Softbox", (0.0, -1.2, 7.0), 1400, 9.0, (1.0, 0.93, 0.8))
softbox.data.shape = "RECTANGLE"
softbox.data.size_y = 6.0
# Only the key light casts a shadow: the others are large and low, and their
# soft shadows spread to the edges of the frame, where the frame's square
# border showed on the page.
for name in ("Front", "Rim", "Softbox"):
    bpy.data.lights[name].use_shadow = False

bpy.ops.mesh.primitive_plane_add(size=40, location=(0, 0, 0))
floor = bpy.context.active_object
floor.name = "ShadowCatcher"
floor.is_shadow_catcher = True

cam_data = bpy.data.cameras.new("Camera")
cam_data.type = "ORTHO"
cam = bpy.data.objects.new("Camera", cam_data)
scene.collection.objects.link(cam)
scene.camera = cam
ELEV = D(38)


def frame_camera(scale, target_z):
    cam_data.ortho_scale = scale
    dist = 20.0
    cam.location = (0.0, -dist * math.cos(ELEV), target_z + dist * math.sin(ELEV))
    cam.rotation_euler = (D(90) - ELEV, 0.0, 0.0)


r.film_transparent = True
r.image_settings.file_format = "PNG"
r.image_settings.color_mode = "RGBA"
scene.view_settings.view_transform = "Standard"
scene.view_settings.look = "None"
scene.view_settings.exposure = -0.2
cy.use_denoising = True
# Keep the scene and the denoiser on the GPU between frames: about 0.3 s a
# frame instead of 7 on a laptop GPU.
cy.denoising_use_gpu = cy.device == "GPU"
r.use_persistent_data = True
cy.max_bounces = 8
frame_camera(4.4, 0.75)
r.resolution_x = r.resolution_y = SIZE

bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT, "coin.blend"))

if not RENDER:
    sys.exit(0)

# Model stills at 1024 px: the rest pose (the picture's view), face on, edge.
r.resolution_x = r.resolution_y = 1024
cy.samples = 256
for name, pose, cam_scale, cam_z in (
    ("model_rest", REST, 2.6, 0.25),
    ("model_face", dict(loc=(0, 0, 1.0), rot=(D(52), 0, 0), s=1.0), 2.6, 1.0),
    ("model_edge", dict(loc=(0, 0, 1.0), rot=(D(80), D(10), D(70)), s=1.0), 2.6, 1.0),
):
    if ANIMS_ONLY:
        break
    apply(coin, pose)
    frame_camera(cam_scale, cam_z)
    r.filepath = os.path.join(OUT, "frames", name + ".png")
    bpy.ops.render.render(write_still=True)

if MODEL_ONLY:
    sys.exit(0)

# Animation frames.
frame_camera(4.4, 0.75)
r.resolution_x = r.resolution_y = SIZE
# Two passes per animation, so the page can move or hide the shadow on its
# own (the falling coin, a coin carried in the Backpack): the coin alone (the
# floor still lights and reflects in it, unseen), then the shadow alone (the
# coin unseen, still casting it).
for name, (fn, frames, loops) in ANIMATIONS.items():
    if ONLY and name not in ONLY:
        continue
    coin.animation_data.action = actions[name]
    coin.animation_data.action_slot = actions[name].slots[0]
    scene.frame_start, scene.frame_end = 1, frames
    for suffix, coin_seen in (("", True), ("-shadow", False)):
        coin.visible_camera = coin_seen
        floor.visible_camera = not coin_seen
        cy.samples = 384 if coin_seen else 192  # enough that the noise does not flicker between frames
        r.filepath = os.path.join(OUT, "frames", name + suffix, "")
        bpy.ops.render.render(animation=True)
coin.visible_camera = True
floor.visible_camera = True

coin.animation_data.action = actions["idle"]
coin.animation_data.action_slot = actions["idle"].slots[0]
bpy.ops.wm.save_as_mainfile(filepath=os.path.join(OUT, "coin.blend"))
print("coin: done")
