# repvape obfuscator kit

Files in this folder:

- `obfuscate.py` - the working offline obfuscator (two nested stages: LZ77 + RC4
  + post cipher + shuffled base64 + chunk shuffle with dummies + integrity hash).
  ```sh
  python3 obfuscator/obfuscate.py INPUT.luau OUTPUT.luau            # normal build
  python3 obfuscator/obfuscate.py INPUT.luau OUT.luau --seed 1234   # repeatable build
  python3 obfuscator/obfuscate.py INPUT.luau OUT.luau --selftest    # decoder check
  ```
- `VM_PROMPT.md` - prompt for a coding AI to build a Luraph-style VM obfuscator.
  It is allowed to use a server/cloud part, not only offline steps.
- `../dist/` - current obfuscated build (`dist/repvape/games/bedwars.luau`,
  `dist/repvape/init.lua`, `dist/repvape/main.lua`, `dist/loader.lua`).
- `../tests/check_obfuscator.sh` - offline checks. Run with:
  `LUAU=/tmp/luau/luau LUAU_COMPILE=/tmp/luau/luau-compile sh tests/check_obfuscator.sh`

Limits: any client script must decode before it runs. A `loadstring` hook or a
memory dump can still recover the code. For real protection use a private repo,
your own domain, and a server that checks a key or HWID before sending files.
