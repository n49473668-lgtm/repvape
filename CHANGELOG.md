# Changelog

## 0.3.4 (loader file)

- Added `loader.lua` at the repo root with the one-line `loadstring` loader and the `shared.repdev` variant.
- Theme table checked in plain Luau with stubs: 6 themes, all 9 tokens present for `Midnight` and `Crimson`.

## 0.3.3 (anti detection: hidden GUI)

- GUI root and touch root are no longer parented straight into `PlayerGui`. `SafeGuiParent` picks the first available route: `gethui()` hidden container (wrapped in a random-named Folder), else `syn.protect_gui` / `protectgui` / `protect_gui` with the ScreenGui protected before it goes to `PlayerGui`, else plain `PlayerGui`.
- `gui.json` and window layout are unchanged; the ScreenGui name is still a random GUID.

## 0.3.2 (themes + self test)

- Theme dropdown: added `Midnight` (AMOLED black) and `Crimson` (red accent) presets next to Dark, Light, Pink, Blue. They use the existing token table only.
- Settings: added `Run self test` button. It checks `gui.json` read, `sync.json` read, profile pointer, game services (`Controllers`, `Instances`, `Storage`) and counts enabled modules, then shows one notification.

## 0.3.1 (max range)

- Killaura: `Swing range` and `Attack range` default 60 (max 60), `Range preset` defaults to `Custom`, multi-target cap raised from 1 to 8 so one pass can swing at up to 8 valid targets.
- Reach: `Attack Range` default 60, `Range preset` defaults to `Custom`.

## 0.3.0 (overhaul, slices 1-2)

- `init.lua`: every executor call (`readfile`, `writefile`, `isfile`, `isfolder`, `makefolder`, `listfiles`, `HttpGet`, `JSONDecode`) goes through a guarded wrapper; each downloaded file and `commit.txt` is verified by reading it back; `commit.txt` is compared against the content read from disk; missing `main.lua` logs one warning and stops.
- `main.lua`: repo coordinate moved to `n49473668-lgtm/repvape`; queued teleport source uses the same coordinate; missing `games/bedwars.luau` logs one warning and stops. BedWars gate and `shared.RepTeleportQueued` guard unchanged.
- `dropdown/sync.json`: `__version` 2 -> 3.
- `games/bedwars.luau`, `am`: real v2 -> v3 migration of `__ported` (see `MIGRATION.md`); `Run` always stamps `__version`.
- `games/bedwars.luau`, `al.Put`: write main -> read back -> restore previous on failure -> refresh `.bak` from the verified write.
- `games/bedwars.luau`, Killaura: `Range preset` dropdown (Legit 4, Semi 10, Blatant 22, Insane 35, Custom up to 60, default Insane) drives `Swing range` and `Attack range`; both ceilings 60, defaults 35; tooltips added; module row shows `Preset Value`.
- `games/bedwars.luau`, Reach: `Range preset` dropdown drives `Attack Range`; ceiling 60, default 35; `Sync to legit range` switches the preset to Custom; module row shows `Preset Value`.
- `README.md`, `MIGRATION.md`, `CHANGELOG.md`, `TESTPLAN.md`.

## 0.2.0

- Imported `EyesOnAK/repvape` main as the base (commit `f128097`).

## Not yet in this tree

- UI token layer, themes, motion, control states, window snapping/docking, search upgrades.
- Per-module `pcall` isolation, self-test button, debug HUD counters (swings/sec, hits, misses).
- Remaining module passes (Combat, Blatant, Render, Utility, World, Inventory, Kits, Legit).
- Connection-count report.
