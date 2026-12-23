# Coin picture

`coin.png` (256 × 256 PNG with transparency) is the coin drawn by
`src/Coin.svelte` (ADR-063) in the sidebar beside the amount.

- **Source:** supplied by the maintainer on 2026-12-13 and copied
  unchanged. Its origin and licence are not recorded here; record them
  before a release ships it if the maintainer did not make it.

`coin.png` is now drawn only in the sidebar. The dashboard's coin and the
Backpack's are the 3D coin (ADR-075):

# Coin sprites

`sprites/coin-<name>.webp` are the 3D coin's animations as sprite sheets
(192 px frames with transparency, 10 a row, read left to right and top to
bottom, 60 fps), `sprites/shadow-<name>.webp` the same animations' shadow
alone (96 px frames, drawn at the coin's frame size), each cut to the part
of the frame its animation draws on (ADR-084), and
`sprites/sprites.json` their frame counts, their cuts, which ones loop, how long
`spawn`'s fall lasts, how far into `hover` the waiting coin floats and where the coin sits in a frame. `src/coinSprite.ts` and
`src/CoinSprite.svelte` play them.

- **Source:** made for sotyware on 2026-12-21, rendered again at 60 fps on
  2026-12-23: modelled, animated and
  rendered in Blender 5.3.1 by `design/coin-3d/build_coin.py`, exported by
  `design/coin-3d/export_app_sprites.py`
  ([how to rebuild](../../../design/coin-3d/README.md)). The model was made
  to look like `coin.png`; it uses no third-party asset (the studio
  lighting is Blender's bundled `studio.exr`, used only to render).
