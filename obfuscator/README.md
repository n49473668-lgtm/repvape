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

Rust VM kit (built from `VM_PROMPT.md`):

- `../vm-core/` - library: Luau lexer/parser, bytecode compiler, protector,
  AEAD crypto, wrapper, runtime generator. No `unsafe`, no I/O.
- `obfuscator/` crate `vm-obf` - CLI `vm-obfuscate INPUT OUTPUT [--seed N]
  [--stages 2] [--selftest]` (`cargo build --release -p vm-obf`).
- `../server/` crate `repvape-server` - axum + SQLite build/serve service
  (see `../server/README.md`).
- `../vm-loader.lua` - small client loader for the server pack flow.
- `../tests/check_vm_obfuscator.sh` - full offline check: `cargo test`, cargo
  build, seeds 1-5, 1.5 MB selftest, local server flow with curl, AEAD tamper,
  token expiry, rate limit.
- `../dist/` - current obfuscated build (`dist/repvape/games/bedwars.luau`,
  `dist/repvape/init.lua`, `dist/repvape/main.lua`, `dist/loader.lua`).
- `../tests/check_obfuscator.sh` - offline checks. Run with:
  `LUAU=/tmp/luau/luau LUAU_COMPILE=/tmp/luau/luau-compile sh tests/check_obfuscator.sh`

Limits: any client script must decode before it runs. A `loadstring` hook or a
memory dump can still recover the code. For real protection use a private repo,
your own domain, and a server that checks a key or HWID before sending files.
