# repvape (overhaul fork)

Fork of `EyesOnAK/repvape`. Same folder layout, same injection chain, same config format.
Script root: `repvape/`. `loader.lua` at the repo root holds the same line. Loader line:

```lua
loadstring(game:HttpGet("https://raw.githubusercontent.com/n49473668-lgtm/repvape/main/repvape/init.lua", true))()
```

Dev mode: set `shared.repdev = true` to use the `repdev` folder instead of `repvape`.

VM kit (Rust): `vm-core/` (Luau compiler + protector), `obfuscator/` (`vm-obfuscate` CLI), `server/` (`repvape-server`, axum + SQLite, key/HWID gate, AEAD chunks). `vm-loader.lua` at the repo root is the small loader for the server pack flow. Check with `LUAU=/tmp/luau/luau LUAU_COMPILE=/tmp/luau/luau-compile sh tests/check_vm_obfuscator.sh`.

## Chain

`repvape/init.lua` -> `repvape/main.lua` -> `repvape/games/bedwars.luau`

- `init.lua` makes the folders, checks `commit.txt`, downloads changed files from this repo and verifies each write by reading it back. Profiles and existing `dropdown/` files are never overwritten by an update.
- `main.lua` keeps the BedWars gate (`GameId == 2619619496`) and the `queue_on_teleport` re-inject with the `shared.RepTeleportQueued` guard, then loads `games/bedwars.luau`.
- `games/bedwars.luau` holds the UI library and the game modules (one file, edit in place).

## Config

- `repvape/dropdown/gui.json` - settings, same `Section/Key` strings and value shapes as before.
- `repvape/dropdown/sync.json` - schema version 3, `__ported` keys normalised (see `MIGRATION.md`).
- `repvape/dropdown/profile.txt` - active profile.
- `repvape/dropdown/profiles/*.json` - profiles.

## State of the overhaul

Done: loader writes, `al.Put` write/verify/restore, sync schema v3 migration, Killaura and Reach range presets (Legit 4, Semi 10, Blatant 22, Insane 35, Custom up to 45 for Killaura, default Custom at 45 attack / 40 swing for Killaura), AntiFlag module (pull-back detector with slow, pause and auto-off), Killaura multi-target cap 8, Midnight and Crimson themes, `Run self test` button, `GUI route` setting with gethui -> protectgui -> PlayerGui fallback, `Reduced motion` toggle, window drag grid and edge snapping, Killaura `Debug HUD`, module `ERROR` state on failed toggle, scored module search, `loader.lua`.

Not done yet: more control state polish, module-by-module logic passes, connection counts. See `TESTPLAN.md` and `CHANGELOG.md`.
