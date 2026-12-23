# 3D coin

The coin the dashboard and the Backpack show (ADR-075): a 3D version of
`src/assets/coins/coin.png`, modelled, animated and rendered in Blender 5.3.1
from code, with one animation per Coins/Backpack interaction. The app plays
the renders as sprite sheets in `src/assets/coins/sprites/`, written by
`export_app_sprites.py`. Only the scripts are committed: everything else here
is generated (see `.gitignore`).

| File | What |
| --- | --- |
| `build_coin.py` | Builds everything: model, materials, animations, baked textures, `coin.glb`, `coin.blend`, renders |
| `export_app_sprites.py` | The app's sheets into `src/assets/coins/sprites/`: for the seven animations it plays, the coin alone (192 px) and its shadow alone (96 px), each cut to what it draws on (ADR-084), and `sprites.json` |
| `make_previews.py`, `preview_template.html` | Sprite sheets, animated WebPs and `preview.html` (the model, every animation, both playgrounds) from the renders |
| `coin.glb` | The model with its eight animations and baked textures (glTF 2.0, Y up) |
| `coin.blend` | The Blender scene (lights, camera, shadow catcher, actions as NLA tracks) |
| `textures/` | Baked base colour, roughness and normal map (1024 px), used by `coin.glb` |
| `sprites/coin-<name>.webp` / `.png` | Sprite sheets: 256 px frames, 10 a row, 60 fps; `sprites.json` gives frame counts, loops and where the coin sits in a frame |
| `previews/coin-<name>.webp` | Each animation as an animated WebP |
| `renders/` | Model stills at 1024 px |

## Animations

Each starts and ends on a pose another one picks up from:

| Name | Frames | Loop | From → to | Interaction |
| --- | --- | --- | --- | --- |
| `spawn` | 71 | no | above → rest | a coin appears on the dashboard: falls, bounces, wobbles flat |
| `idle` | 180 | yes | rest | the coin waits to be clicked: floats up a little along `hover`'s path and sinks back |
| `hover` | 19 | no | rest → hover | pointer enters; play reversed when it leaves |
| `collect` | 43 | no | hover → gone | clicked: tossed up flipping, scale ends at 0 |
| `lift` | 17 | no | rest → held | Backpack: a stack is pressed and dragged |
| `held` | 96 | yes | held | Backpack: the stack follows the pointer |
| `drop` | 55 | no | held → rest | Backpack: released on a slot |
| `turntable` | 144 | yes | rest | the model turned once |

## Rebuild

```bash
~/opt/blender-5.3.1-linux-x64/blender -b --factory-startup --python build_coin.py -- <out> [--model-only | --anims-only | --no-render] [--only=name,name]
python export_app_sprites.py <out> ../../src/assets/coins/sprites   # needs Pillow
python make_previews.py <out> . ../../src/assets/coins/coin.png    # optional previews
```

Blender is not on this machine's PATH; it was unpacked from the official
tarball. Pillow can be installed for Blender's own Python
(`5.3/python/bin/python3.13 -m pip install --target <dir> pillow`, then
`PYTHONPATH=<dir>`).

Renders use Cycles on the GPU (OptiX or CUDA), with the procedural wear in the shaders.
`coin.glb` carries the same wear baked into textures, but none of the
lighting, so it looks flatter in a plain viewer.
