#!/usr/bin/env python3
"""Offline Luau obfuscator for the repvape fork.

Usage:
    python3 tools/obfuscate.py INPUT.luau OUTPUT.luau [--seed N] [--selftest]

Layers, inside out:
    1. LZ77-style compression (window 4096 bytes, matches 3..18 bytes).
    2. RC4 stream encryption with a random 32 byte key (new key each build).
    3. Custom base64 alphabet (random order, safe printable chars only).
    4. Payload split into 3 KB string chunks, joined at run time.
    5. Generated Luau wrapper with random local names, key stored as a byte
       table, no readable strings of the original source.

With --selftest, OUTPUT.luau is a decoder-only script that prints the decoded
byte count and a rolling hash, so the Luau decoder can be checked against the
original file without Roblox.

Limits (be honest): any client script must decode before it runs. A person who
hooks loadstring/load or dumps the executor memory can still get the source.
This stops casual reading and string grepping. It is not a VM obfuscator.
"""
import argparse
import os
import random
import string
import sys

ALPHABET_POOL = string.ascii_uppercase + string.ascii_lowercase + string.digits + "+-_.~!@#$%^&*()[]{}<>:;,?/|"
RESERVED = {
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while", "goto", "continue",
}
GLOBALS_TO_AVOID = {
    "string", "table", "math", "bit32", "loadstring", "load", "error", "print", "pcall", "select",
    "type", "tostring", "tonumber", "pairs", "ipairs", "next", "setmetatable", "getmetatable", "rawget",
}


def lz_compress(data: bytes) -> bytes:
    out = bytearray()
    n = len(data)
    window = 4096
    max_len = 18
    table = {}
    tokens = []

    def flush():
        nonlocal tokens
        if not tokens:
            return
        ctrl = 0
        body = bytearray()
        for idx, tok in enumerate(tokens):
            if tok[0]:
                ctrl |= 1 << idx
                body.append(tok[1])
            else:
                v = ((tok[1] - 1) << 4) | (tok[2] - 3)
                body.append(v & 0xFF)
                body.append((v >> 8) & 0xFF)
        out.append(ctrl)
        out.extend(body)
        tokens = []

    i = 0
    while i < n:
        best_len = 0
        best_pos = 0
        if i + 3 <= n:
            key = data[i:i + 3]
            pos = table.get(key)
            if pos is not None and 0 < i - pos <= window:
                limit = min(max_len, n - i)
                length = 3
                while length < limit and data[pos + length] == data[i + length]:
                    length += 1
                best_len = length
                best_pos = pos
        if best_len >= 3:
            tokens.append((False, i - best_pos, best_len))
            for k in range(best_len):
                if i + k + 3 <= n:
                    table[data[i + k:i + k + 3]] = i + k
            i += best_len
        else:
            tokens.append((True, data[i]))
            if i + 3 <= n:
                table[data[i:i + 3]] = i
            i += 1
        if len(tokens) == 8:
            flush()
    flush()
    return bytes(out)


def rc4(key: bytes, data: bytes) -> bytes:
    s = list(range(256))
    j = 0
    for i in range(256):
        j = (j + s[i] + key[i % len(key)]) & 255
        s[i], s[j] = s[j], s[i]
    i = 0
    j = 0
    out = bytearray(len(data))
    for k, b in enumerate(data):
        i = (i + 1) & 255
        j = (j + s[i]) & 255
        s[i], s[j] = s[j], s[i]
        out[k] = b ^ s[(s[i] + s[j]) & 255]
    return bytes(out)


def b64_encode(data: bytes, alphabet: str) -> str:
    out = []
    n = len(data)
    i = 0
    while i < n:
        b0 = data[i]
        b1 = data[i + 1] if i + 1 < n else 0
        b2 = data[i + 2] if i + 2 < n else 0
        out.append(alphabet[b0 >> 2])
        out.append(alphabet[((b0 & 3) << 4) | (b1 >> 4)])
        if i + 1 < n:
            out.append(alphabet[((b1 & 15) << 2) | (b2 >> 6)])
        if i + 2 < n:
            out.append(alphabet[b2 & 63])
        i += 3
    return "".join(out)


def fnv_roll(data: bytes) -> int:
    h = 0
    for b in data:
        h = (h * 131 + b) % 2147483647
    return h


def make_names(rng):
    pool = [c for c in string.ascii_lowercase] + [a + b for a in string.ascii_lowercase for b in "xyzqk"]
    pool = [p for p in pool if p not in RESERVED and p not in GLOBALS_TO_AVOID]
    rng.shuffle(pool)
    keys = ["sb", "cb", "tc", "unp", "cr", "fl", "ld", "al", "ky", "pl", "dc", "s", "lut", "n", "out", "on",
            "enc", "en", "p", "c1", "c2", "c3", "c4", "rem", "key", "S", "j", "i", "k", "t", "win", "wp",
            "parts", "pn", "buf", "bn", "emit", "byte", "q", "ctrl", "m", "bit", "lo", "hi", "v", "dist",
            "ln", "x", "idx", "src", "fn", "err", "h", "ch"]
    return {k: pool[i] for i, k in enumerate(keys)}


TEMPLATE_DECODE = """local {sb},{cb},{tc},{unp},{cr},{fl}=string.byte,string.char,table.concat,table.unpack,table.create,math.floor
local {al}="{alphabet}"
local {ky}={{{keybytes}}}
local {pl}={{{chunks}}}
local function {dc}()
 local {s}={tc}({pl})
 local {n}=#{s}
 local {lut}={cr}(256,0)
 for {i}=1,64 do {lut}[{sb}({al},{i})]={i}-1 end
 local {enc}={cr}({fl}({n}*3/4)+3,0)
 local {en}=0
 local {p}=1
 while {p}<={n} do
  local {c1}={lut}[{sb}({s},{p})] or 0
  local {c2}={lut}[{sb}({s},{p}+1)] or 0
  local {c3}={lut}[{sb}({s},{p}+2)] or 0
  local {c4}={lut}[{sb}({s},{p}+3)] or 0
  local {rem}={n}-{p}+1
  {en}={en}+1 {enc}[{en}]=({c1}*4+{fl}({c2}/16))%256
  if {rem}>=3 then {en}={en}+1 {enc}[{en}]=(({c2}%16)*16+{fl}({c3}/4))%256 end
  if {rem}>=4 then {en}={en}+1 {enc}[{en}]=(({c3}%4)*64+{c4})%256 end
  {p}={p}+4
 end
 local {S}={cr}(256,0)
 for {i}=0,255 do {S}[{i}+1]={i} end
 local {j}=0
 local {k}={ky}
 for {i}=0,255 do
  {j}=({j}+{S}[{i}+1]+{k}[({i}%#{k})+1])%256
  {t}={S}[{i}+1] {S}[{i}+1]={S}[{j}+1] {S}[{j}+1]={t}
 end
 {i}=0 {j}=0
 for {m}=1,{en} do
  {i}=({i}+1)%256
  {j}=({j}+{S}[{i}+1])%256
  {t}={S}[{i}+1] {S}[{i}+1]={S}[{j}+1] {S}[{j}+1]={t}
  {enc}[{m}]=bit32.bxor({enc}[{m}],{S}[({S}[{i}+1]+{S}[{j}+1])%256+1])
 end
 local {win}={cr}(4096,0)
 local {wp}=1
 local {parts}={{}}
 local {pn}=0
 local {buf}={cr}(2048,0)
 local {bn}=0
 local function {emit}({byte})
  {bn}={bn}+1 {buf}[{bn}]={byte}
  if {bn}==2048 then {pn}={pn}+1 {parts}[{pn}]={cb}({unp}({buf},1,{bn})) {bn}=0 end
 end
 local {q}=1
 while {q}<={en} do
  local {ctrl}={enc}[{q}] {q}={q}+1
  local {m}=1
  for {bit}=0,7 do
   if {q}>{en} then break end
   if {fl}({ctrl}/{m})%2==1 then
    local {byte}={enc}[{q}] {q}={q}+1
    {win}[{wp}]={byte} {wp}={wp}%4096+1 {emit}({byte})
   else
    local {lo}={enc}[{q}]
    local {hi}={enc}[{q}+1]
    {q}={q}+2
    local {v}={lo}+{hi}*256
    local {dist}={fl}({v}/16)+1
    local {ln}={v}%16+3
    for {x}=1,{ln} do
     local {idx}=({wp}-{dist}-1)%4096+1
     local {byte}={win}[{idx}]
     {win}[{wp}]={byte} {wp}={wp}%4096+1 {emit}({byte})
    end
   end
   {m}={m}*2
  end
 end
 if {bn}>0 then {pn}={pn}+1 {parts}[{pn}]={cb}({unp}({buf},1,{bn})) end
 return {tc}({parts})
end
"""

TEMPLATE_RUN = """local {src}={dc}()
local {ld}=loadstring or load
local {fn},{err}={ld}({src},"repvape")
if not {fn} then error({err}) end
return {fn}()
"""

TEMPLATE_SELFTEST = """local {src}={dc}()
local {h}=0
for {i}=1,#{src} do {h}=({h}*131+{sb}({src},{i}))%2147483647 end
print(#{src},{h})
"""


def render(template: str, nm, **extra):
    data = dict(nm)
    data.update(extra)
    return template.format(**data)


def obfuscate(src: bytes, seed=None, selftest=False):
    rng = random.Random(seed if seed is not None else int.from_bytes(os.urandom(16), "big"))
    key = bytes(rng.randrange(256) for _ in range(32))
    alphabet = "".join(rng.sample(ALPHABET_POOL, 64))
    packed = lz_compress(src)
    encrypted = rc4(key, packed)
    encoded = b64_encode(encrypted, alphabet)
    chunks = [encoded[i:i + 3072] for i in range(0, len(encoded), 3072)]
    chunk_text = ",\n".join('"%s"' % c for c in chunks)
    nm = make_names(rng)
    body = render(TEMPLATE_DECODE, nm, alphabet=alphabet, keybytes=",".join(str(b) for b in key), chunks=chunk_text)
    tail = TEMPLATE_SELFTEST if selftest else TEMPLATE_RUN
    text = "-- repvape build (generated; do not edit)\n" + body + render(tail, nm)
    stats = {"source": len(src), "packed": len(packed), "encoded": len(encoded), "output": len(text)}
    return text, stats


def main():
    ap = argparse.ArgumentParser(description="Offline Luau obfuscator (LZ + RC4 + custom base64 wrapper)")
    ap.add_argument("input")
    ap.add_argument("output")
    ap.add_argument("--seed", type=int, default=None, help="fixed seed for repeatable builds")
    ap.add_argument("--selftest", action="store_true", help="write decoder-only script that prints length and hash")
    args = ap.parse_args()
    with open(args.input, "rb") as f:
        src = f.read()
    text, stats = obfuscate(src, seed=args.seed, selftest=args.selftest)
    out_dir = os.path.dirname(os.path.abspath(args.output))
    if out_dir:
        os.makedirs(out_dir, exist_ok=True)
    with open(args.output, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(
        f"{args.input}: {stats['source']} bytes -> packed {stats['packed']}, "
        f"encoded {stats['encoded']}, output {stats['output']} bytes; "
        f"source hash {fnv_roll(src)}"
    )


if __name__ == "__main__":
    main()
