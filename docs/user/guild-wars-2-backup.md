# Backing up your Guild Wars 2 add-ons

sotyware can keep your Guild Wars 2 add-ons, the add-on loader and their
settings in one of your storage accounts' buckets, as a backup like any
other (ADR-065, [design](../architecture/backup.md#backups-of-folders-on-this-computer-guild-wars-2)).
Only tested against local test servers so far
([limitations](../status/limitations.md#guild-wars-2-backups-adr-065)).

## Set it up

1. Add a storage account in **Cloud Storage** if you have none.
2. Open **Backups** and click **New Guild Wars 2 backup**. The form shows
   the game folder sotyware found (from the Windows registry or the usual
   places), your `Documents\Guild Wars 2` and `%APPDATA%\Guild Wars 2`.
   If it found no game folder, saving asks you to choose the folder that
   holds `Gw2-64.exe`.
3. Choose what else to keep: keybind profiles, graphics settings,
   screenshots (all on by default) and whether to back up when the game
   closes.
4. Choose where to store it: the **bucket** (one per storage account;
   nothing is chosen for you) and the **folder in that bucket**, typed or
   picked with **Browse…** (`guild-wars-2/` unless you change it). The form
   shows the result, for example `my-bucket/guild-wars-2/`. Use a folder
   that holds nothing else; then choose how many snapshots to keep.
5. **Save**, then **Back up now** for the first backup.

The first backup sends every file: about 400 MB and 4,000 files for a
setup with some 30 add-ons. At Backblaze each new file costs two class B
transactions; if your account keeps the free daily cap of 2,500, the first
backup stops at the cap and ends *partial*, and each later run carries on
where it stopped (nothing is sent twice), so it completes after a few
days, or the same day if you raise the class B cap in Backblaze's
**Caps & Alerts**. Later backups send only what changed and cost a
handful of transactions.

## What is kept

- From the game folder: `addons\` (every add-on and its settings: Nexus,
  arcdps, Taimi, reffect, …), the loader files at its top (`d3d11.dll`,
  `dxgi.dll`, `*_chainload.dll`, `addonLoader.dll`), ReShade's `.ini`
  files and `reshade-shaders\`.
- From `Documents\Guild Wars 2`: `addons\` (Blish HUD's settings, modules
  and markers, arcdps' mechanics logs), and if chosen `InputBinds\` and
  `Screens\`.
- From `%APPDATA%\Guild Wars 2`: the graphics settings, if chosen.

Never kept: the game itself (`Gw2.dat`, `Gw2-64.exe`, `bin64\`), arcdps
combat logs (`arcdps.cbtlogs`), logs, caches (`addons\common\`,
`Nexus\Temp\`), add-on update leftovers (`*.dll_0`, `*.dll_update`,
`*.old_0`), crash dumps, and `Local.dat`, which holds your saved login.

## When it runs

- **Back up now**, any time. Close the game first: a file the game is
  writing makes that run end "partial" (nothing is lost; the next run
  tries again).
- **When the game closes** (Windows only): 30 seconds after the game has
  closed, while **Scheduled backups** is on in Settings › Features.

Unchanged files are not read or sent again, so later backups are quick.
Each backup is verified; the Backups page shows its health.

## Restore

1. With the game closed, open **Backups**, **Snapshots…** on the Guild
   Wars 2 backup, and **Restore to a folder…** on the snapshot you want.
   Choose an empty folder.
2. The folder gets `install`, `documents` and `appdata`. Copy the content
   of `install` into the game folder, `documents` into
   `Documents\Guild Wars 2` and `appdata` into `%APPDATA%\Guild Wars 2`,
   replacing what is there.

Without sotyware, `scripts/recovery/sotyware-restore.py` restores a
snapshot the same way ([recovery.md](recovery.md)).

The backup stays on this computer's list: it is not synced to your other
computers through a sotyware account.
