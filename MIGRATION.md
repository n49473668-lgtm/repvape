# Migration: sync schema v2 -> v3

`sync.json` `__version` is now `3`. Old `gui.json` and profile files are unchanged: same `Section/Key` strings, same `{"Hue","Sat","Value","Opacity","Rainbow"}` colour shape, same `{"Keys","Hold"}` bind shape, same `{"Y","X","Expanded"}` / `{"Y","X","Pinned"}` window shapes. Unknown keys stay where they are. New keys (`Modules/Killaura/Range preset`, `Modules/Reach/Range preset`) fall back to their defaults when missing.

## What `am.Run` does when `__version < 3`

1. Reads `repvape/dropdown/sync.json`.
2. Takes `__ported` (or builds it from the current profile list when it is missing).
3. Rewrites every `__ported` key through `al.Clean` (strips `\ / : * ? " < > |` and control characters, trims, caps at 32 characters). This matches the key that `al.List()` produces from profile file names.
4. Keeps only `true` values. Drops keys that already match a current profile name.
5. Sets `__migrated = 3`.
6. `Run` always stamps `__version = 3` after the migration step, even when no old profile file is imported.

Old profile data files (`*.txt`) are still imported by the same `Run` pass when their profile is not in `__ported`. A failed write leaves `sync.json` readable because `al.Write` uses `al.Put`.

## `al.Put` order

Before: write `.bak` -> verify `.bak` -> write main file (no read-back).

Now: read previous main content -> write main -> read main back -> on mismatch or write error restore the previous content and return `false` -> on success refresh `.bak` with the verified content and verify it. A stale backup logs one warning and does not undo the saved main file.

## Rollback

No file format was removed or renamed. To go back to the upstream code, restore `__version` to `2` in `sync.json` (the upstream `am` only checks `__version == 2`).
