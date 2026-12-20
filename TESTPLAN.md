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

1. Killaura: `Range preset` defaults to `Insane`; expect `Swing range` = 35 and `Attack range` = 35. Pick `Legit` -> both 4. Pick `Custom` -> sliders stay where they are and can be dragged to 60. Killaura row shows `Insane 35`.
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
