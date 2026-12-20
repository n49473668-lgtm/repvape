# Changelog

## 0.4.8 (Rust VM obfuscator + server)

- Added the Rust workspace built from `obfuscator/VM_PROMPT.md`: `vm-core/` (Luau lexer/parser, bytecode compiler, protector, AEAD/HKDF/HMAC crypto, two-stage wrapper, Luau VM runtime generator), `obfuscator/` crate `vm-obf` (CLI `vm-obfuscate`), `server/` crate `repvape-server` (axum + tokio + SQLite; `/build`, `/pack`, `/chunk/<token>/<n>`, `/keys`, `/health`; Argon2id key hashes, HMAC HWID, 60 s tokens, rate limit).
- Added `vm-loader.lua` for the server pack flow and `tests/check_vm_obfuscator.sh`; `loader.lua` is back to the repvape one-line loader (Gemini had overwritten it).
- Checks passed: `cargo test --workspace`, release build, sample output equal for seeds 1-5, plaintext string grep = 0, tamper error, 1.5 MB selftest (len 1557483, hash 1556799048, 0.26 s), local server curl flow (403 wrong key/HWID, 403 expired token, 429 rate limit, AEAD chunk tamper fails), old `obfuscate.py` check, `feature_checks.py` 42/42. Not tested in Roblox.

## 0.4.7 (obfuscator kit folder + online VM prompt)

- Moved the obfuscator kit into `obfuscator/` next to the dist build: `obfuscate.py`, `VM_PROMPT.md`, `README.md`; tests and docs updated to the new path.
- `obfuscator/VM_PROMPT.md`: now allows and prefers a server-side part (Cloudflare Worker + KV/D1, or FastAPI + SQLite) with key/HWID gate, per-request keys, short-lived chunk tokens and chunked delivery, plus the client-side hardening layers. Client-only mode stays as a fallback.


## 0.4.6 (two-stage obfuscator)

- `obfuscator/obfuscate.py` rewritten to two nested stages: stage 0 (shipped file) decodes stage 1 and runs it; stage 1 decodes the real source and runs it. Each stage has its own random 32 byte RC4 key, key split into two random byte tables plus an offset, per-byte post cipher `((b XOR mask(i)) + i) mod 256` with random mask coefficients, shuffled custom base64 alphabet, chunk split (2.4-3.6 KB) with shuffled order table and random dummy chunks, random local identifiers, opaque no-op junk blocks.
- Stage 1 checks decoded length and rolling hash before loading; a modified payload fails with `integrity`.
- Output: `dist/repvape/games/bedwars.luau` 1,505,391 bytes; no plain strings such as `AntiFlag`, `Killaura`, `GameId` remain in the dist files.
- Checks: sample runs and prints right result for seeds 1-5; selftest for bedwars decodes 1,557,483 bytes with hash 1556799048 (same as source); `tests/check_obfuscator.sh` passes; all dist files compile.
- Limit: client code must decode before it runs; `loadstring` hooks or memory dumps can still recover the source. Not a VM obfuscator.


## 0.4.5 (offline obfuscator + obfuscated dist build)

- `obfuscator/obfuscate.py`: offline Luau obfuscator. Layers: LZ77-style compression (window 4096, match 3..18), RC4 stream encryption with a fresh random 32 byte key per build, custom shuffled base64 alphabet, payload split into 3 KB chunks, generated wrapper with random local names. `--selftest` writes a decoder-only script that prints the decoded byte count and hash. `--seed N` gives a repeatable build.
- `dist/repvape/`: obfuscated build of `games/bedwars.luau`, `init.lua` and `main.lua`, plus `dist/loader.lua`. Source sizes: bedwars 1,557,483 -> 987,225 bytes.
- `tests/check_obfuscator.sh`: obfuscates a sample, runs it in plain Luau, checks output and compiles the dist files.
- Limit: any client script must decode before it runs, so a memory dump or a `loadstring` hook can still recover the code. This is not a VM obfuscator.


## 0.4.4 (AntiFlag ownership + offline tests + lag trim)

- AntiFlag: wraps the `Toggle` method of `Speed`, `Fly` and `LongJump` once each. A toggle that does not come from AntiFlag clears that module's pause record, so the pause timer only resumes a module that AntiFlag itself paused. Turning a paused module on and off by hand no longer lets the timer turn it back on.
- AntiFlag: culprit choice now uses a toggle counter (`enabledOrder`) so the module enabled last wins even when two modules turn on between two frames; `enabledAt` stays as the fallback.
- AntiFlag lag trims: the candidate name list is built once instead of every frame; the `DescendantAdded` handler exits at once when `Ignore legit teleports` is off.
- Offline tests added: `tests/offline_antiflag.luau` (runs the real AntiFlag block in plain Luau with stub Roblox services, 12 cases) and `tests/feature_checks.py` (static wiring checks for every fork feature).


## 0.4.3 (Killaura limits + AntiFlag)

- Killaura: `Swing range` ceiling and default now 40 (was 60); `Attack range` ceiling and default now 45 (was 60); preset tooltip reads `Custom: swing up to 40, attack up to 45`; old saved values above the new ceilings are clamped when Killaura turns on.
- New Blatant module `AntiFlag` (format matches the other extra modules: `Blatant:CreateModule` + `CreateSlider`/`CreateToggle`, own `[repvape] ... Blatant/AntiFlag` load guard): watches the local root part per `Heartbeat`; a large snap that opposes the last velocity (or is more than 2.2x the detect distance) counts as an anticheat pull-back. On a pull-back it lowers the `Speed` slider of the enabled module that caused it (`Speed`, `Fly` or `LongJump`, newest enabled wins) by `Slow factor` for `Slow time`, pauses that module for `Pause time`, and turns it off once `Pull-backs to disable` (default 3) pull-backs happen inside 60 s. Respawns (`CharacterAdded`), dead characters, lobby state and parts named like ender pearls or teleports are ignored for a short window. Options: `Pause time`, `Slow time`, `Slow factor`, `Detect distance`, `Pull-backs to disable`, `Notifications`, `Ignore legit teleports`.


## 0.4.2 (repvape branding + visual customisation)

- Text GUI watermark: the Vape v4 logo images are hidden and replaced with a text brand (`repvape`) that follows the custom font and keeps the shadow clone.
- Main window header: the mini Vape v4 logo is replaced with a text brand (`repvape`).
- Floating open button: the Vape icon is replaced with a text initial of the brand (`R`).
- Settings: new `Brand text` text box (default `repvape`) renames the header and watermark text, and `Brand color` colour picker tints all brand labels.

## 0.4.1 (search)

- Module search now scores matches instead of one plain substring: exact prefix (3), substring (2), category name substring (1.5), then ordered-letter fuzzy match scored by gap count. Results are sorted by score, then name.
- Search with no hits shows one `No module matches "..."` row instead of an empty list.

## 0.4.0 (route fallback, motion, snapping, HUD, isolation)

- GUI route: `GuiRoute` tries `gethui` -> `protectgui` -> `PlayerGui`; `Auto` also re-homes to `protectgui` 0.5 s after inject if the hidden GUI is gone or has zero width. New Settings dropdown `GUI route` (Auto / gethui / protectgui / PlayerGui) re-parents the main GUI and touch GUI at any time.
- `Reduced motion` toggle in Settings: when on, `Context:Tween` applies the end properties at once instead of animating.
- Window drag: grid magnet of 8 px plus snapping to the left, top, right and bottom screen edges within 12 px; hold Shift for the fine 3 px grid as before.
- Killaura `Debug HUD` toggle: shows a small label with preset, attack range, swing range, swing count and rate, attack count and rate, and hook state.
- Module isolation: every module toggle already ran in `xpcall`; a failed toggle now sets `Error` on the module entry and shows `ERROR` next to its name until the next successful toggle.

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
