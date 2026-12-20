# Test plan

State: only syntax was checked on this machine (`luau-compile --null` on `init.lua`, `main.lua`, `games/bedwars.luau`). The migration block was also run as a standalone Luau script against synthetic `sync.json` data. Nothing below was run in Roblox.

## Loader

1. Fresh executor folder: run the loader line. Expect folders `repvape/games`, `repvape/dropdown/profiles`, `repvape/ui/assets/dropdown`, `repvape/ui/assets/compacted`, files `repvape/commit.txt`, `repvape/main.lua`, `repvape/games/bedwars.luau`, GUI open on BedWars.
2. Upstream user with existing `repvape/` folder: run the loader line. Expect `init.lua` and `main.lua` replaced, `dropdown/gui.json`, `dropdown/sync.json`, `dropdown/profiles/*` untouched, `git`-downloaded `repvape/init.lua` still works (upstream `init.lua` does not touch existing `dropdown/` files, but it does not know the new `REPO`; update by running the new loader line once, or set `shared.RepDeveloper`).
3. `game.GameId ~= 2619619496`: expect `[repvape] only BedWars is supported` and no script load.
4. Teleport: expect one queued re-inject (`shared.RepTeleportQueued` is true, no duplicate queue).
5. `shared.repdev = true`: expect files read from `repdev/`.

## Config and migration

1. Start with old `sync.json` `__version: 2`, `__ported` with spaced/cased keys (for example `" Silent "`): after startup expect `__version: 3`, `__migrated: 3`, keys cleaned (`"Silent"`), no `"<name> old"` profile created for a profile that was already ported.
2. Start with `__version: 2` and an unported old profile file `Legit.gui.txt`: expect one `"legit"` or `"legit old"` profile created, `gui.json.backup` written, `__version: 3`.
3. Load old `gui.json` and every file in `dropdown/profiles/`: expect same values, no parse error, missing `Modules/Killaura/Range preset` shows `Insane`.
4. Corrupt `gui.json` (truncated JSON): expect fallback to `gui.json.bak`, damaged copy saved as `gui.json.corrupt`.
5. Make `writefile` fail for one save: expect `[repvape] could not save ...`, in-memory setting kept, previous file content restored, client keeps running.

## Range engine

1. Killaura: `Range preset` defaults to `Insane`; expect `Swing range` = 35 and `Attack range` = 35. Pick `Legit` -> both 4. Pick `Custom` -> sliders stay where they are; `Swing range` drags up to 40 and `Attack range` drags up to 45. Killaura row shows `Insane 35`.
2. Reach: `Range preset` defaults to `Insane`; `Attack Range` = 35. `Sync to legit range` -> preset `Custom`, Attack 12.4, Break 18, Place 24.
3. Hit at Insane (35) in a real match must be measured in game; not verified here.

## Still to be built and tested

UI tokens/themes/motion, control states, layout snapping, module error isolation, self-test button, per-module changes.

## Anti-detection

1. Inject in an executor with `gethui`: open PlayerGui in a game script (or a DEX/Instance dump) and confirm the repvape ScreenGui is not a child of PlayerGui; `workspace`/CoreGui route shows it under a random Folder.
2. Inject without `gethui` but with `protectgui`: game scripts scanning `PlayerGui:GetChildren()` for ScreenGui should fail to list the GUI.
3. Inject in a bare executor: GUI still opens under PlayerGui and all controls work.
4. Confirm the GUI still receives mouse and keyboard input after moving to the hidden container.

## 0.4.0 checks

1. Settings -> `GUI route`: cycle Auto / gethui / protectgui / PlayerGui; clicks and the GUI must survive each change.
2. Settings -> `Reduced motion`: toggle on and confirm windows open and controls switch with no tween.
3. Drag a window near a screen edge (within 12 px) and confirm it snaps to the edge; drag free and confirm it lands on 8 px steps; hold Shift for 3 px steps.
4. Killaura -> `Debug HUD`: confirm the label shows preset, attack, swing, counters and rates, and clears on toggle off.
5. Force a module to error (bad state) and confirm the module row shows `ERROR` and the notification appears.

## 0.4.1 search

1. Type `ka` in search: Killaura should rank above modules that only contain the letters apart.
2. Type `render`: modules in the Render category should match by category.
3. Type `zzzz`: one `No module matches` row should show, and clear when the box is emptied.

## AntiFlag (Blatant)

1. Enable `AntiFlag`; turn on `Speed` (or `Fly`/`LongJump`). Expect a new row in the Blatant window with options `Pause time`, `Slow time`, `Slow factor`, `Detect distance`, `Pull-backs to disable`, `Notifications`, `Ignore legit teleports`.
2. Move normally: no notification, no pause.
3. Trigger a pull-back (let the anticheat snap you back): expect a notification `Speed paused for ... after a pull-back`, the module briefly turns off, its `Speed` slider halves for `Slow time`, then comes back.
4. Do 3 pull-backs within a minute: expect notification `Speed turned off after 3 pull-backs in a minute` and the module stays off.
5. Respawn and throw an ender pearl: no flag, no pause.
6. Turn `AntiFlag` off while a module is paused: the paused module comes back on and its `Speed` slider returns to the old value.
7. While a module is paused by AntiFlag, turn it on and off by hand: the pause timer must not turn it back on.
8. Turn on `Speed` and then `Fly`, trigger a pull-back: `Fly` (newest) is paused and `Speed` is untouched.

## Offline tests (no Roblox needed)

- `luau-compile --null` on `repvape/init.lua`, `repvape/main.lua`, `repvape/games/bedwars.luau`, `loader.lua`.
- `luau tests/offline_antiflag.luau`: 12 AntiFlag cases with stub services.
- `python3 tests/feature_checks.py`: 42 static checks across loader, Killaura limits, AntiFlag wiring, branding, settings, themes, self test, ERROR state and search.
- `sh tests/check_obfuscator.sh` (with `LUAU` and `LUAU_COMPILE` pointing at `luau` and `luau-compile`): checks the obfuscator and the `dist/repvape/` build.
