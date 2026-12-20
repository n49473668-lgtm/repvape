# AI prompt: build a Luraph-style Luau VM obfuscator

Copy the block below into a coding AI. It describes a Lua 5.1/Luau source-level
VM obfuscator in Python that emits a self-contained Luau file.

---

You are building an offline, source-to-source Luau VM obfuscator in Python 3
(no third-party Python packages). It must make a Luau script run on a custom
virtual machine instead of plain Lua code, in the style of commercial VM
obfuscators (constant encoding, instruction encryption, handler table
shuffling, control-flow flattening, anti-tamper), while still running in
Roblox executors that provide `loadstring`, `bit32`, `table`, `string`, `math`,
`table.create`, `table.unpack`, `table.concat`.

## Deliverables

1. `tools/vm_obfuscate.py` - CLI: `python3 tools/vm_obfuscate.py INPUT.luau OUTPUT.luau [--seed N] [--stages 2] [--selftest]`.
2. `tests/check_vm_obfuscator.sh` - offline checks using the local `luau` and
   `luau-compile` binaries (`LUAU` and `LUAU_COMPILE` env vars, default `luau`
   and `luau-compile`): obfuscate a sample with a for loop, a table, a closure,
   varargs and string operations, run it with `luau`, compare stdout with the
   plain sample; obfuscate `repvape/games/bedwars.luau` with `--selftest`,
   compile the result with `luau-compile --null`, confirm decoded byte length
   and rolling hash (`h = (h*131 + byte) % 2147483647`) equal the original.
3. Keep the existing `tools/obfuscate.py` (two-stage LZ+RC4 wrapper) untouched.

## Architecture (do it in this order)

### Step 1: Front end
- Write a Luau lexer and parser in Python for the subset needed:
  locals, assignments, function calls, methods, tables, numbers, strings,
  if/elseif/else, while, repeat, numeric and generic for, break, continue,
  return, functions, closures, varargs `...`, compound operators `+= -= *= /=`,
  `and/or/not`, comparisons, `#`, string interpolation backticks if easy.
- If a construct is not supported, fail with a clear error line and number. Never
  emit wrong code silently.
- Build an AST with unique local-variable IDs (alpha-renamed to meaningless
  names) and scope information.

### Step 2: Bytecode compiler
- Compile the AST to your own fixed-width VM instruction format. Suggested
  opcodes: LOADK, LOADBOOL, LOADNIL, MOVE, GETLOCAL, SETLOCAL, GETUPVAL, SETUPVAL,
  NEWTABLE, GETTABLE, SETTABLE, ADD, SUB, MUL, DIV, MOD, POW, UNM, NOT, LEN,
  CONCAT, EQ, LT, LE, JMP, JMPIF, JMPIFNOT, CALL, TAILCALL, RETURN, FORLOOP,
  FORINIT, TFORCALL, TFORLOOP, CLOSURE, VARARG, GETGLOBAL, SETGLOBAL.
- Registers are local slots; upvalues and parent local scopes must work for
  closures. `CALL` must support multiple returns, nil holes and method calls.
- Every constant (numbers, strings, booleans, nil) goes into one constant pool.

### Step 3: VM protection
- Encode every string constant: XOR with a per-build PRNG keystream and store as
  byte arrays; decode on first use inside the VM and cache (weak table).
- Encode every number constant: store as `(value * A + B) mod 2^32` style or XOR
  two halves, decode at load.
- Encrypt the instruction stream: each instruction stored as 4 numbers, then
  XORed with a keystream from a 32-bit xorshift PRNG seeded per build; decoder
  loop decrypts one instruction at a time at run time (no plain opcode array
  left in memory).
- Shuffle the opcode numbers per build (`--seed N` gives a repeatable build) and
  map them through a random permutation table built at run time.
- Handler dispatch: a table of closures indexed by opcode, built at run time
  from an obfuscated order array. No `if opcode == 1` chains.
- Control-flow flattening inside the VM fetch-decode-execute loop: split the
  loop into blocks and drive them with a state variable updated by a table.
- Two nested wrapper stages: stage 0 decodes stage 1 and runs it with
  `loadstring`; stage 1 decodes the VM program (opcode stream, constants, nested
  closure protos) and runs it. Each stage: LZ77 compression (window 4096,
  match 3..18), RC4 with a random 32 byte key split as `ka[i]+kb[i]+kc mod 256`,
  per-byte post cipher `((b XOR mask(i)) + i) mod 256` with random coefficients,
  shuffled custom base64 alphabet, chunk split with shuffled order table and
  random dummy chunks, random short identifiers, opaque no-op junk blocks, and a
  length + rolling-hash integrity check on the decoded program.
- Runtime must not use global names that scripts commonly hook: capture
  `loadstring`, `bit32`, `table`, `string`, `math` into locals at the top.

### Step 4: Runtime helpers
- The generated Luau file must include a `vm_run(proto, env)` function:
  a loop over functions, a stack frame per call with locals array, upvalue cells,
  vararg pack, and a `RETURN` that returns multiple values.
- Provide globals from the chunk env (`getfenv`/`_G` as available in the
  executor; fall back to `getfenv(0)`). Scripts must still be able to use Roblox
  globals (`game`, `workspace`, `task`, executor functions). Do not sandbox them.
- `--selftest` prints decoded program length and rolling hash instead of running.

### Step 5: Tests (all must pass before you report done)
- `luau-compile --null` on every generated file.
- Sample program with loops, closures, varargs, table methods, string methods,
  numeric for, generic for, multiple returns, `pcall`, error path: output must
  equal plain `luau sample.luau`.
- Seeds 1..5 give identical behaviour.
- Tamper test: flip one byte in the encoded payload, expect an error, not a
  wrong run.
- Selftest on a 1.5 MB Luau file (e.g. `repvape/games/bedwars.luau`) matches the
  original length and rolling hash, and loads in under 2 seconds in plain
  `luau`.
- Check that plain strings such as `AntiFlag` and `Killaura` do not appear in
  the obfuscated file (`grep -c`).

## Rules
- Be honest in your report: say what ran in plain `luau`, what failed, and what
  was not tested in Roblox. Do not claim it is uncrackable. A client script must
  decode before it runs; `loadstring` hooks and memory dumps still work.
- No network, no telemetry, no Roblox launching. Offline tests only.
- Luau only in generated output; do not use Roblox-only APIs in the output.
- Keep code readable in the Python sources, generated output is minified.
