# AI prompt: build a Luraph-style Luau VM obfuscator in Rust (online or hybrid allowed)

Copy the block below into a coding AI. Offline-only obfuscation is weak against
memory dumps, so this prompt lets (and prefers) a server-side part: the master
source, build keys and per-user packs stay on a server, and the client only gets
a small loader plus encrypted VM packs.

Language rule: the generated client output MUST be Luau, because Roblox runs
Luau and nothing else. The obfuscator tool and the server MUST be Rust, because
Rust compiles to fast native code, has no GC pauses, strong audited crypto
crates, and gives a single static binary to deploy. No Python, Node, or Go in
the build or server path.

---

You are building a Luraph-style Luau obfuscator as a Rust project with a
(preferred) server component. Build the strongest practical design. Use
third-party Rust crates when they help. Use a cloud service if you are allowed,
otherwise provide a self-hosted server that runs the same way.

## Deliverables

1. Cargo workspace at repo root:
   - `obfuscator/Cargo.toml` + `obfuscator/src/` - crate `vm-obf`, binary
     `vm-obfuscate`. CLI:
     `vm-obfuscate INPUT.luau OUTPUT.luau [--seed N] [--stages 2] [--selftest]`.
   - `vm-core/` - library crate shared by CLI and server: Luau lexer, parser,
     bytecode compiler, packer, crypto. No I/O in this crate so both sides use
     the exact same code.
   - `server/` - crate `repvape-server` (binary), axum + tokio, SQLite via
     `rusqlite` (bundled) or sled, listening on `127.0.0.1:8787`. Can sit
     behind Cloudflare or nginx on a custom domain. Optional later step:
     compile the server to WASM with `workers-rs` for Cloudflare Workers; the
     Rust code must stay portable for that.
   - Endpoints: `POST /build` (auth required, takes source or a stored script
     id, compiles and stores a new VM pack), `POST /pack` (auth with key + HWID,
     returns stage 0 loader and pack id plus a short-lived token),
     `GET /chunk/<token>/<n>` (returns encrypted chunks one at a time, token
     expires in 60 s, rate limited, 403 without valid key), `GET /health`.
   - Master source, seeds and per-build keys stay only on the server. A pack is
     generated per user request with fresh random keys so two users never get
     the same file. Zeroize secret buffers on drop (`zeroize` crate).
2. `vm-loader.lua` - tiny plain loader the user gets: takes the server base URL,
   key and HWID, fetches stage 0 with `game:HttpGet`, runs it. No source text in
   the loader.
3. `tests/check_vm_obfuscator.sh` - offline checks with local `luau` and
   `luau-compile` (`LUAU`, `LUAU_COMPILE` env vars), `cargo test`, and a local
   HTTP server for the server flow (start the server on 127.0.0.1 in the test,
   use curl).
4. Do not break `obfuscator/obfuscate.py` (existing two-stage LZ+RC4 wrapper).

## Crypto rules (Rust side)

- Use `chacha20poly1305` (or `aes-gcm`), `sha2`, `hmac`, `hkdf`, `argon2`,
  `getrandom`/`rand`, `base64`, `zeroize`. No hand-rolled ciphers.
- Packs and chunks use AEAD: random 96-bit nonce per message, 128-bit tag,
  authenticated associated data = pack id + chunk index, so any flipped byte
  fails cleanly with an error, never a wrong run.
- Key derivation: HKDF-SHA256 from `master_secret` (server env var, never in
  code or git) plus per-pack random salt -> pack key; chunk key = HKDF(pack
  key, token, chunk index). Token = 32 random bytes, base64url, 60 s TTL,
  bound to key id + HWID hash.
- Store only Argon2id hashes of user keys and HMAC-SHA256(HWID) - never plain
  keys or raw HWIDs in the database or logs.
- Rate limit per key id and per IP (token bucket in memory, e.g. 20 req/min).
  Constant-time comparison for tokens and key hashes.

## Server-assisted design (the strong part)

- The full script never exists as plain text on the client before run time.
- `/pack` sends stage 0 only. Stage 0 fetches stage 1 chunks from
  `/chunk/<token>/<n>`, decrypts them in order, checks the integrity hash, then
  runs stage 1. Stage 1 assembles the VM program (opcodes, constants, nested
  function protos) and runs it on the VM.
- Keys: stage 0 key comes from `/pack`. Each chunk is encrypted with a key
  derived from the token plus a random per-pack key, so a captured chunk is
  useless without the token. Tokens are short lived and bound to the HWID.
- Optionally run the compiler only on the server (`/build`) and serve many
  users from stored packs, or rebuild per user. Add per-key build limits.
- Client-side hardening on top of the server: two nested wrapper stages, each
  with LZ77 (window 4096, match 3..18), RC4 with a random 32 byte key stored as
  `ka[i]+kb[i]+kc mod 256`, per-byte post cipher `((b XOR mask(i)) + i) mod 256`,
  shuffled custom base64 alphabet, chunk split with shuffled order table and
  dummy chunks, random short identifiers, opaque no-op junk, integrity hash
  check. Capture `loadstring`, `bit32`, `table`, `string`, `math` into locals.

## VM architecture

### Step 1: Front end (Rust, `vm-core`)
- Luau lexer and parser for: locals, assignments, calls, methods, tables,
  numbers, strings, if/elseif/else, while, repeat, numeric and generic for,
  break, continue, return, functions, closures, varargs, compound operators,
  and/or/not, comparisons, `#`, backtick interpolation if easy.
- Unsupported syntax fails with line and column. Never emit wrong code silently.
- AST with unique local IDs and alpha-renamed meaningless names.
- Use owned/borrowed Rust types cleanly: no `unsafe`, no panics on bad input
  (return `Result`), fuzz the parser a little in `cargo test`.

### Step 2: Bytecode compiler (Rust, `vm-core`)
- Own fixed-width instructions: LOADK, LOADBOOL, LOADNIL, MOVE, GETLOCAL, SETLOCAL,
  GETUPVAL, SETUPVAL, NEWTABLE, GETTABLE, SETTABLE, ADD, SUB, MUL, DIV, MOD, POW,
  UNM, NOT, LEN, CONCAT, EQ, LT, LE, JMP, JMPIF, JMPIFNOT, CALL, TAILCALL,
  RETURN, FORLOOP, FORINIT, TFORCALL, TFORLOOP, CLOSURE, VARARG, GETGLOBAL,
  SETGLOBAL.
- Registers are local slots. Closures, upvalues, multiple returns, nil holes,
  method calls and varargs must work.

### Step 3: VM protection
- String constants: XOR with per-build keystream, store as byte arrays, decode
  lazily in the VM and cache in a weak table.
- Number constants: store encoded, decode at load.
- Instruction stream: 4 numbers per instruction, XORed with a 32-bit xorshift
  keystream seeded per build. Decrypt one instruction at a time at run time; no
  plain opcode array in memory.
- Shuffle opcode numbers per build (`--seed N` repeatable) via a run-time
  permutation table.
- Handler dispatch: closure table indexed by opcode, built at run time from an
  obfuscated order array. No long if/elseif opcode chains.
- Flatten the fetch-decode-execute loop into blocks driven by a state variable.

### Step 4: Runtime (generated Luau)
- Generated Luau includes `vm_run(proto, env)`: function loop, frame stack with
  locals array, upvalue cells, vararg pack, multi-value RETURN.
- Globals come from the chunk env (`getfenv`/`_G` as available in the executor).
  Scripts must still see `game`, `workspace`, `task` and executor functions. Do
  not sandbox.
- `--selftest` prints decoded program length and rolling hash
  (`h = (h*131 + byte) % 2147483647`) instead of running.
- Output is minified Luau, built by the Rust packer from the user's source.

## Tests (all must pass before you report done)
- `cargo test` passes (parser, compiler, crypto round trip, tamper fails).
- `cargo build --release` produces `vm-obfuscate` and `repvape-server`.
- `luau-compile --null` on every generated file.
- Sample with loops, closures, varargs, table methods, string methods, numeric
  and generic for, multiple returns, pcall and an error path: stdout equals
  plain `luau sample.luau`.
- Seeds 1..5 behave the same.
- Tamper test: flip one byte in the pack, expect an error, not a wrong run.
- Server test with curl: 200 with valid key+HWID, 403 with wrong key, 403 after
  token expiry, rate limit returns 429.
- Selftest on a 1.5 MB file matches original length and hash and loads in under
  2 seconds in plain `luau`.
- `grep -c` for `AntiFlag` and `Killaura` in the obfuscated output returns 0.
- Also test the client-side-only mode still works (no server) so the tool is
  usable without cloud access.
- If the Rust toolchain is missing, say so and stop. Do not silently replace
  Rust with another language.

## Rules
- Report honestly: what ran in plain `luau`, what passed in `cargo test`, what
  failed, what was not tested in Roblox. Never say it is uncrackable. Any
  client script must decode before it runs, so `loadstring` hooks and memory
  dumps can still recover the code. The server part adds key/HWID gating and
  per-request keys, not magic.
- No telemetry, no Roblox launching. Offline tests only, plus a local HTTP test
  server. Luau only in generated client output.
- Rust sources readable; generated client output minified.
