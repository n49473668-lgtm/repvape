#!/usr/bin/env python3
"""Offline Luau obfuscator for the repvape fork (two nested stages).

Usage:
    python3 tools/obfuscate.py INPUT.luau OUTPUT.luau [--seed N] [--selftest]

Each stage does, inside out:
    1. LZ77-style compression (window 4096 bytes, matches 3..18 bytes).
    2. RC4 stream encryption with a fresh random 32 byte key per stage.
    3. Per-byte post cipher: c = ((b XOR mask(i)) + i) mod 256 with random
       mask coefficients (a, b, c, m): mask(i) = (i*a + (i*i mod m)*b + c) mod 256.
    4. Custom shuffled base64 alphabet (random order per stage).
    5. Payload split into chunks, shuffled, with random dummy chunks; an order
       table rebuilds the real chunks at run time.
    6. Key stored as two random byte tables plus one offset (ka[i] + kb[i] + kc
       mod 256), never as the key itself.
    7. Generated Lua with random local names, random opaque no-op junk blocks, a
       length + rolling hash integrity check and no comments.

Two stages: stage 0 (the file you ship) decodes stage 1 and runs it with
loadstring; stage 1 decodes the real source and runs it. Stage 0 and stage 1
use different keys, alphabets, masks, chunk orders and names.

--selftest writes a build that runs both stages and prints the decoded final
source length and rolling hash, so the Luau decoder can be checked against the
original file without Roblox.

Limits (be honest): any client script must decode before it runs. A person who
hooks loadstring/load or dumps executor memory can still get the source. This
is much harder to read than the source, but it is not a virtual-machine
obfuscator like paid services.
"""
import argparse
import os
import random
import string
import sys
from string import Template

ALPHABET_POOL = string.ascii_uppercase + string.ascii_lowercase + string.digits + "+-_.~!@#$%^&*()[]{}<>:;,?/|"
RESERVED = {
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while", "goto", "continue",
}
GLOBALS_TO_AVOID = {
    "string", "table", "math", "bit32", "loadstring", "load", "error", "print", "pcall", "select",
    "type", "tostring", "tonumber", "pairs", "ipairs", "next", "setmetatable", "getmetatable", "rawget",
}

NAME_KEYS = [
    "sb", "cb", "tc", "unp", "cr", "fl", "al", "ka", "kb", "kc", "raw", "ord", "dc", "lut", "key", "klen",
    "nchunk", "parts", "s", "n", "enc", "en", "p", "c1", "c2", "c3", "c4", "rem", "S", "j", "i", "k", "t",
    "m", "mask", "win", "wp", "buf", "bn", "pn", "emit", "byte", "q", "ctrl", "bit", "lo", "hi", "v",
    "dist", "ln", "x", "idx", "src", "ld", "fn", "err", "h", "za", "zb", "zc", "zd",
]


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


def post_forward(data: bytes, ma: int, mb: int, mc: int, mm: int) -> bytes:
    out = bytearray(len(data))
    for idx, b in enumerate(data):
        i = idx + 1
        mask = (i * ma + ((i * i) % mm) * mb + mc) % 256
        out[idx] = ((b ^ mask) + i) % 256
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


DECODER_TEMPLATE = Template("""local $sb,$cb,$tc,$unp,$cr,$fl=string.byte,string.char,table.concat,table.unpack,table.create,math.floor
local $al="$alphabet"
local $ka={$kadata}
local $kb={$kbdata}
local $kc=$kcdata
local $raw={
$chunks
}
local $ord={$orddata}
$junk
local function $dc()
 local $lut=$cr(256,0)
 for $i=1,64 do $lut[$sb($al,$i)]=$i-1 end
 local $klen=32
 local $key=$cr($klen,0)
 for $i=1,$klen do $key[$i]=($ka[$i]+$kb[$i]+$kc)%256 end
 local $nchunk=#$ord
 local $parts={}
 for $i=1,$nchunk do
  local $k=$ord[$i]
  if $k>0 then $parts[$k]=$raw[$i] end
 end
 local $s=$tc($parts)
 local $n=#$s
 local $enc=$cr($fl($n*3/4)+3,0)
 local $en=0
 local $p=1
 while $p<=$n do
  local $c1=$lut[$sb($s,$p)] or 0
  local $c2=$lut[$sb($s,$p+1)] or 0
  local $c3=$lut[$sb($s,$p+2)] or 0
  local $c4=$lut[$sb($s,$p+3)] or 0
  local $rem=$n-$p+1
  $en=$en+1 $enc[$en]=($c1*4+$fl($c2/16))%256
  if $rem>=3 then $en=$en+1 $enc[$en]= (($c2%16)*16+$fl($c3/4))%256 end
  if $rem>=4 then $en=$en+1 $enc[$en]= (($c3%4)*64+$c4)%256 end
  $p=$p+4
 end
 local $S=$cr(256,0)
 for $i=0,255 do $S[$i+1]=$i end
 local $j=0
 for $i=0,255 do
  $j=($j+$S[$i+1]+$key[($i%$klen)+1])%256
  $t=$S[$i+1] $S[$i+1]=$S[$j+1] $S[$j+1]=$t
 end
 $i=0 $j=0
 for $m=1,$en do
  $i=($i+1)%256
  $j=($j+$S[$i+1])%256
  $t=$S[$i+1] $S[$i+1]=$S[$j+1] $S[$j+1]=$t
  local $mask=($m*$ma+(($m*$m)%$mm)*$mb+$mc)%256
  $enc[$m]=bit32.bxor(($enc[$m]-$m)%256,$mask)
  $enc[$m]=bit32.bxor($enc[$m],$S[($S[$i+1]+$S[$j+1])%256+1])
 end
 local $win=$cr(4096,0)
 local $wp=1
 local $parts2={}
 local $pn=0
 local $buf=$cr(2048,0)
 local $bn=0
 local function $emit($byte)
  $bn=$bn+1 $buf[$bn]=$byte
  if $bn==2048 then $pn=$pn+1 $parts2[$pn]=$cb($unp($buf,1,$bn)) $bn=0 end
 end
 local $q=1
 while $q<=$en do
  local $ctrl=$enc[$q] $q=$q+1
  local $m=1
  for $bit=0,7 do
   if $q>$en then break end
   if $fl($ctrl/$m)%2==1 then
    local $byte=$enc[$q] $q=$q+1
    $win[$wp]=$byte $wp=$wp%4096+1 $emit($byte)
   else
    local $lo=$enc[$q]
    local $hi=$enc[$q+1]
    $q=$q+2
    local $v=$lo+$hi*256
    local $dist=$fl($v/16)+1
    local $ln=$v%16+3
    for $x=1,$ln do
     local $idx=($wp-$dist-1)%4096+1
     local $byte=$win[$idx]
     $win[$wp]=$byte $wp=$wp%4096+1 $emit($byte)
    end
   end
   $m=$m*2
  end
 end
 if $bn>0 then $pn=$pn+1 $parts2[$pn]=$cb($unp($buf,1,$bn)) end
 return $tc($parts2)
end
""")

# Note: the template above uses $mask and $parts2, $parts etc. They are mapped
# below through extra_name() to fresh random identifiers.
EXTRA_KEYS = ["mask", "parts2"]

TAIL_RUN = Template("""local $src=$dc()
if #$src~=$explen then error("integrity") end
local $h=0
for $i=1,#$src do $h=($h*131+$sb($src,$i))%2147483647 end
if $h~=$exphash then error("integrity") end
local $ld=loadstring or load
local $fn,$err=$ld($src,"repvape")
if not $fn then error($err) end
return $fn()
""")

TAIL_SELFTEST = Template("""local $src=$dc()
local $h=0
for $i=1,#$src do $h=($h*131+$sb($src,$i))%2147483647 end
print(#$src,$h)
""")


def obfuscator_names(rng):
    pool = [c for c in string.ascii_lowercase] + [a + b for a in string.ascii_lowercase for b in "xyzqk"]
    pool = [p for p in pool if p not in RESERVED and p not in GLOBALS_TO_AVOID]
    rng.shuffle(pool)
    keys = NAME_KEYS + EXTRA_KEYS + ["parts2", "mask"] + ["exp_%d" % i for i in range(1)]
    keys = list(dict.fromkeys(keys))
    if len(pool) < len(keys):
        raise RuntimeError("name pool too small")
    return {k: pool[i] for i, k in enumerate(keys)}


def make_junk(rng, nm, count):
    lines = []
    for _ in range(count):
        r1, r2, r3 = rng.randrange(2, 50), rng.randrange(2, 50), rng.randrange(2, 200)
        r4 = rng.randrange(0, 97)
        a, b = nm["za"], nm["zd"]
        lines.append(
            f"local {a},{b}={r1},{r2} if (({a}*{b}+{r3})%97)=={r4} then local {nm['zb']}=0 for {nm['zc']}=1,0 do {nm['zb']}+={nm['zc']} end end"
        )
    return "\n".join(lines)


def encode_layer(data: bytes, rng, nm):
    """Encode one layer: returns dict of template fields for this layer."""
    key = bytes(rng.randrange(256) for _ in range(32))
    alphabet = "".join(rng.sample(ALPHABET_POOL, 64))
    ma = rng.randrange(7, 251)
    mb = rng.randrange(7, 251)
    mc = rng.randrange(0, 256)
    mm = rng.choice([199, 211, 223, 227, 229, 233, 239, 241, 251])
    packed = lz_compress(data)
    cipher = post_forward(rc4(key, packed), ma, mb, mc, mm)
    encoded = b64_encode(cipher, alphabet)
    chunk_size = rng.randrange(2400, 3601)
    real = [encoded[i:i + chunk_size] for i in range(0, len(encoded), chunk_size)]
    nchunks = len(real)
    ndummy = min(10, max(2, nchunks // 25)) if nchunks > 1 else 0
    entries = [(i + 1, c) for i, c in enumerate(real)]
    for _ in range(ndummy):
        dlen = rng.randrange(800, chunk_size + 1)
        dummy = "".join(rng.choice(alphabet) for _ in range(dlen))
        entries.append((0, dummy))
    rng.shuffle(entries)
    order = ",".join(str(e[0]) for e in entries)
    chunks = ",\n".join('"%s"' % e[1] for e in entries)
    ka = [rng.randrange(256) for _ in range(32)]
    kc = rng.randrange(256)
    kb = [(key[i] - ka[i] - kc) % 256 for i in range(32)]
    junk = make_junk(rng, nm, rng.randrange(3, 6))
    fields = {
        "alphabet": alphabet,
        "kadata": ",".join(str(v) for v in ka),
        "kbdata": ",".join(str(v) for v in kb),
        "kcdata": str(kc),
        "chunks": chunks,
        "orddata": order,
        "junk": junk,
        "ma": str(ma),
        "mb": str(mb),
        "mc": str(mc),
        "mm": str(mm),
    }
    stats = {"source": len(data), "packed": len(packed), "encoded": len(encoded)}
    return fields, stats


def render_layer(template: Template, fields, nm):
    mapping = {}
    # decoder names + extra keys share the same name map
    for k in NAME_KEYS + EXTRA_KEYS:
        mapping[k] = nm[k]
    mapping["parts2"] = nm["parts2"]
    mapping.update(fields)
    return template.substitute(mapping)


def obfuscate(src: bytes, seed=None, selftest=False):
    seed = seed if seed is not None else int.from_bytes(os.urandom(16), "big")
    rng = random.Random(seed)
    final_hash = fnv_roll(src)
    final_len = len(src)

    # ---- stage 1: decodes the real source and runs it ----
    nm1 = obfuscator_names(rng)
    fields1, stats1 = encode_layer(src, rng, nm1)
    stage1 = "-- repvape build (generated)\n" + render_layer(DECODER_TEMPLATE, fields1, nm1)
    if selftest:
        stage1 += TAIL_SELFTEST.substitute(dict(nm1))
    else:
        m = dict(nm1)
        m["explen"] = final_len
        m["exphash"] = final_hash
        stage1 += TAIL_RUN.substitute(m)

    # ---- stage 0: decodes stage 1 and runs it ----
    nm0 = obfuscator_names(rng)
    stage0_bytes = stage1.encode("utf-8")
    fields0, stats0 = encode_layer(stage0_bytes, rng, nm0)
    text = "-- repvape build (generated)\n" + render_layer(DECODER_TEMPLATE, fields0, nm0)
    # stage 0 passes the decoded stage 1 to loadstring, then returns its result
    text += Template("""local $src=$dc()
local $ld=loadstring or load
local $fn,$err=$ld($src,"repvape")
if not $fn then error($err) end
return $fn()
""").substitute(dict(nm0))

    stats = {
        "source": len(src),
        "packed": stats1["packed"],
        "encoded": stats1["encoded"],
        "stage1": len(stage0_bytes),
        "stage1_packed": stats0["packed"],
        "stage1_encoded": stats0["encoded"],
        "output": len(text),
    }
    return text, stats


def main():
    ap = argparse.ArgumentParser(description="Offline Luau obfuscator (two nested stages: LZ + RC4 + post cipher + base64)")
    ap.add_argument("input")
    ap.add_argument("output")
    ap.add_argument("--seed", type=int, default=None, help="fixed seed for repeatable builds")
    ap.add_argument("--selftest", action="store_true", help="write a build that prints decoded length and hash")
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
        f"{args.input}: {stats['source']} bytes -> stage1 packed {stats['packed']} / encoded {stats['encoded']}, "
        f"stage0 packed {stats['stage1_packed']} / encoded {stats['stage1_encoded']}, output {stats['output']} bytes; "
        f"source hash {fnv_roll(src)}"
    )


if __name__ == "__main__":
    main()
