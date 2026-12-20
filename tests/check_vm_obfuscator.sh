#!/bin/sh
# Offline verification for the Rust Luau VM obfuscator workspace (vm-core, vm-obf, repvape-server)
# and vm-loader.lua. Uses LUAU and LUAU_COMPILE env vars (auto-detects local .bin if present).
set -eu

cd "$(dirname "$0")/.."

if [ -z "${LUAU:-}" ]; then
    if [ -x ".bin/luau" ]; then LUAU=".bin/luau"; else LUAU="luau"; fi
fi
if [ -z "${LUAU_COMPILE:-}" ]; then
    if [ -x ".bin/luau-compile" ]; then LUAU_COMPILE=".bin/luau-compile"; else LUAU_COMPILE="luau-compile"; fi
fi

TMP="$(mktemp -d)"
SERVER_PID=""
cleanup() {
    if [ -n "$SERVER_PID" ]; then
        kill "$SERVER_PID" 2>/dev/null || true
        wait "$SERVER_PID" 2>/dev/null || true
    fi
    rm -rf "$TMP"
}
trap cleanup EXIT

echo "=== 0. cargo test & release build (vm-core, vm-obf, repvape-server) ==="
cargo test --workspace
cargo build --release --workspace
VM_OBF="target/release/vm-obfuscate"
SERVER_BIN="target/release/repvape-server"

echo "=== 1. Check vm-loader.lua and loader.lua compile cleanly with luau-compile ==="
"$LUAU_COMPILE" --null vm-loader.lua > /dev/null
echo "OK: vm-loader.lua"
"$LUAU_COMPILE" --null loader.lua > /dev/null
echo "OK: loader.lua"

echo "=== 2. Comprehensive VM sample (client-side-only mode) ==="
cat << 'EOF' > "$TMP/sample.luau"
local sum = 0
for i = 1, 10 do
    if i == 3 then continue end
    if i == 8 then break end
    sum += i
end
print("numfor", sum)

local down = 0
for i = 10, 2, -2 do
    down += i
end
print("downfor", down)

local w = 0
while w < 5 do w += 1 end
print("while", w)

local r = 0
repeat
    local stp = 2
    r += stp
until r >= 6
print("repeat", r)

local fns = {}
for i = 1, 4 do
    local cap = i * 10
    fns[i] = function(d)
        cap += d
        return cap
    end
end
print("closures", fns[1](1), fns[2](2), fns[3](3), fns[4](4), fns[1](5))

local function multi(a, ...)
    local n = select("#", ...)
    local t = {...}
    return a, nil, t[2], n
end
local m1, m2, m3, m4 = multi("hi", "x", "y", nil, "z")
print("multi", m1, tostring(m2), m3, m4)

local function fact(n, acc)
    if n <= 1 then return acc end
    return fact(n - 1, acc * n)
end
print("tailcall", fact(6, 1))

local obj = { tag = "AntiFlag", mode = "Killaura", items = {10, 20, 30} }
function obj:describe(prefix)
    local total = 0
    for idx, val in ipairs(self.items) do
        total += val * idx
    end
    local s = prefix .. ":" .. self.tag:upper() .. ":" .. self.mode:sub(1, 4)
    return s, total
end
local d1, d2 = obj:describe("ok")
print("method", d1, d2)

local map = { a = 1, b = 2, c = 3 }
local msum = 0
for k, v in pairs(map) do
    msum += v + #k
end
print("pairs", msum)

local val = 17 // 3
local msg = `val={val},kind={if val > 4 then "big" else "small"}`
print("interp", msg)

local ok1, res1 = pcall(function() return 42, "good" end)
local ok2, err2 = pcall(function() error("boom_expected") end)
print("pcall", ok1, res1, ok2, string.find(tostring(err2), "boom_expected") ~= nil)
EOF

"$LUAU" "$TMP/sample.luau" > "$TMP/plain.out"

echo "=== 3. Test seeds 1..5 produce identical runtime output & pass luau-compile ==="
for seed in 1 2 3 4 5; do
    "$VM_OBF" "$TMP/sample.luau" "$TMP/obf_${seed}.luau" --seed "$seed" --stages 2
    "$LUAU_COMPILE" --null "$TMP/obf_${seed}.luau" > /dev/null
    "$LUAU" "$TMP/obf_${seed}.luau" > "$TMP/obf_${seed}.out"
    diff -u "$TMP/plain.out" "$TMP/obf_${seed}.out"
done
if cmp -s "$TMP/obf_1.luau" "$TMP/obf_2.luau"; then
    echo "FAIL: seed 1 and seed 2 produced identical output"
    exit 1
fi
echo "OK: seeds 1..5 identical behavior, distinct outputs"

echo "=== 4. grep -c for AntiFlag and Killaura returns 0 ==="
C1="$(grep -c "AntiFlag" "$TMP/obf_1.luau" || true)"
C2="$(grep -c "Killaura" "$TMP/obf_1.luau" || true)"
if [ "$C1" != "0" ] || [ "$C2" != "0" ]; then
    echo "FAIL: plaintext strings leaked (AntiFlag=$C1, Killaura=$C2)"
    exit 1
fi
echo "OK: AntiFlag=0, Killaura=0"

echo "=== 5. Tamper test: flip one byte in real payload chunk, expect error ==="
# Flip 1 byte in the first real chunk (using perl/awk? Use standard luau or awk? Let's use luau itself!)
cat << 'EOF' > "$TMP/tamper_gen.luau"
-- Not needed: use simple awk to flip a byte in the first non-dummy chunk
EOF
# Use perl (standard on macOS/Linux) to flip 1 byte in a real chunk
perl -0777 -e '
    local $/;
    open my $fh, "<", $ARGV[0] or die $!;
    my $t = <$fh>;
    close $fh;
    $t =~ /local [a-z0-9]+=\{(".*?")\} local [a-z0-9]+=\{([0-9,]+)\}/s or die "chunk table not found";
    my ($raw_s, $ord_s) = ($1, $2);
    my $raw_off = $-[1];
    my @ords = split /,/, $ord_s;
    my $real_idx = 0;
    for my $i (0..$#ords) { if ($ords[$i] > 0) { $real_idx = $i; last; } }
    my $ci = 0;
    while ($raw_s =~ /"([^"]+)"/g) {
        if ($ci == $real_idx) {
            my $pos = $raw_off + $-[1] + 10;
            my $ch = substr($t, $pos, 1);
            substr($t, $pos, 1) = ($ch eq "A" ? "B" : "A");
            last;
        }
        $ci++;
    }
    open my $out, ">", $ARGV[1] or die $!;
    print $out $t;
    close $out;
' "$TMP/obf_1.luau" "$TMP/tampered.luau"

if "$LUAU" "$TMP/tampered.luau" > "$TMP/tamper.out" 2> "$TMP/tamper.err"; then
    echo "FAIL: tampered file ran without error!"
    exit 1
fi
echo "OK: tampered file errored as expected"

echo "=== 6. Unsupported syntax fails with line and column ==="
printf 'local x = 1\nlocal y = @@@\n' > "$TMP/bad.luau"
if "$VM_OBF" "$TMP/bad.luau" "$TMP/bad_out.luau" 2> "$TMP/bad.err"; then
    echo "FAIL: bad syntax should have failed"
    exit 1
fi
grep -q "line 2, column 11" "$TMP/bad.err" || { cat "$TMP/bad.err"; echo "FAIL: missing line/column"; exit 1; }
echo "OK: bad syntax reported line 2, column 11"

echo "=== 7. Selftest on 1.5 MB file (length, rolling hash, < 2s in plain luau) ==="
"$VM_OBF" repvape/games/bedwars.luau "$TMP/bedwars_self.luau" --seed 42 --stages 2 --selftest | tee "$TMP/self_build.out"
"$LUAU_COMPILE" --null "$TMP/bedwars_self.luau" > /dev/null
T0="$(perl -MTime::HiRes=time -e 'print time')"
SELF_OUT="$("$LUAU" "$TMP/bedwars_self.luau")"
T1="$(perl -MTime::HiRes=time -e 'print time')"
echo "selftest luau output: $SELF_OUT"
perl -e '
    my ($build, $got, $t0, $t1) = @ARGV;
    $build =~ /:\s*(\d+) bytes \(hash (\d+)\)/ or die "cannot parse build line: $build";
    my ($exp_len, $exp_hash) = ($1, $2);
    my ($got_len, $got_hash) = split /\s+/, $got;
    my $dt = $t1 - $t0;
    printf "selftest: len=%d (exp %d), hash=%d (exp %d), time=%.3fs\n", $got_len, $exp_len, $got_hash, $exp_hash, $dt;
    die "length mismatch" if $got_len != $exp_len;
    die "hash mismatch" if $got_hash != $exp_hash;
    die "too slow: ${dt}s >= 2.0s" if $dt >= 2.0;
' "$(cat "$TMP/self_build.out")" "$SELF_OUT" "$T0" "$T1"
C3="$(grep -c "AntiFlag" "$TMP/bedwars_self.luau" || true)"
C4="$(grep -c "Killaura" "$TMP/bedwars_self.luau" || true)"
if [ "$C3" != "0" ] || [ "$C4" != "0" ]; then
    echo "FAIL: plaintext strings leaked in 1.5 MB selftest"
    exit 1
fi
echo "OK: 1.5 MB selftest matched length/hash in <2s and leaked 0 strings"

echo "=== 8. Local Rust server (repvape-server) flow test with curl + AEAD end-to-end ==="
PORT=8787
export OBF_BIND="127.0.0.1:${PORT}"
export OBF_DB_PATH="$TMP/test.db"
export OBF_MASTER_SECRET="test-master-secret-32-bytes-minimum-len"
export OBF_ADMIN_KEY="adm_rust_secret"
export OBF_TOKEN_TTL="2"
export OBF_RATE_LIMIT="12"
export OBF_RATE_WINDOW="60"
export OBF_CHUNK_SIZE="4096"

"$SERVER_BIN" > "$TMP/server.log" 2>&1 &
SERVER_PID=$!

READY=0
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
    if curl -fsS "http://127.0.0.1:${PORT}/health" > /dev/null 2>&1; then
        READY=1
        break
    fi
    sleep 0.2
done
if [ "$READY" != "1" ]; then
    cat "$TMP/server.log"
    echo "FAIL: repvape-server did not start"
    exit 1
fi

# Provision a user key
curl -fsS -X POST "http://127.0.0.1:${PORT}/keys" \
    -H "Content-Type: application/json" \
    -H "X-API-Key: adm_rust_secret" \
    -d '{"api_key":"user_rust_key_1","hwid":"HWID-RUST-111","build_limit":10}' > /dev/null

# Verify plaintext key and raw HWID are NOT stored in SQLite DB
if grep -a -q "user_rust_key_1" "$TMP/test.db"; then
    echo "FAIL: plaintext user key found in SQLite DB!"
    exit 1
fi
if grep -a -q "HWID-RUST-111" "$TMP/test.db"; then
    echo "FAIL: raw HWID found in SQLite DB!"
    exit 1
fi
echo "OK: SQLite DB stores Argon2id key hash and HMAC-SHA256 HWID only"

# Build sample on server
perl -MJSON::PP -e '
    local $/;
    open my $fh, "<", $ARGV[0] or die $!;
    my $src = <$fh>;
    print encode_json({ source => $src, script_id => "sample1" });
' "$TMP/sample.luau" > "$TMP/build_req.json"

curl -fsS -X POST "http://127.0.0.1:${PORT}/build" \
    -H "Content-Type: application/json" \
    -H "X-API-Key: adm_rust_secret" \
    --data-binary "@$TMP/build_req.json" > "$TMP/build_resp.json"
cat "$TMP/build_resp.json"; echo ""

# 403 with wrong key
CODE_WRONG="$(curl -s -o /dev/null -w "%{http_code}" -X POST "http://127.0.0.1:${PORT}/pack" \
    -H "Content-Type: application/json" \
    -d '{"key":"wrong_key","hwid":"HWID-RUST-111","script_id":"sample1"}')"
[ "$CODE_WRONG" = "403" ] || { echo "FAIL: expected 403 for wrong key, got $CODE_WRONG"; exit 1; }

# 403 with wrong HWID
CODE_HWID="$(curl -s -o /dev/null -w "%{http_code}" -X POST "http://127.0.0.1:${PORT}/pack" \
    -H "Content-Type: application/json" \
    -d '{"key":"user_rust_key_1","hwid":"HWID-WRONG-999","script_id":"sample1"}')"
[ "$CODE_HWID" = "403" ] || { echo "FAIL: expected 403 for wrong HWID, got $CODE_HWID"; exit 1; }

# 200 with valid key + HWID (two packs must differ)
curl -fsS -X POST "http://127.0.0.1:${PORT}/pack" \
    -H "Content-Type: application/json" \
    -d '{"key":"user_rust_key_1","hwid":"HWID-RUST-111","script_id":"sample1"}' > "$TMP/pack1.json"

curl -fsS -X POST "http://127.0.0.1:${PORT}/pack" \
    -H "Content-Type: application/json" \
    -d '{"key":"user_rust_key_1","hwid":"HWID-RUST-111","script_id":"sample1"}' > "$TMP/pack2.json"

# Fetch all AEAD chunks for pack1 and run stage0 in plain luau via mocked game:HttpGet
perl -MJSON::PP -e '
    local $/;
    open my $f1, "<", "$ARGV[0]/pack1.json" or die $!;
    my $p1 = decode_json(<$f1>);
    open my $f2, "<", "$ARGV[0]/pack2.json" or die $!;
    my $p2 = decode_json(<$f2>);
    die "two /pack responses had identical stage0!" if $p1->{stage0} eq $p2->{stage0};
    die "two /pack responses had identical token!" if $p1->{token} eq $p2->{token};
    my $tok = $p1->{token};
    my $nch = $p1->{chunks};
    open my $tf, ">", "$ARGV[0]/tok1.txt" or die $!; print $tf $tok; close $tf;
    open my $s0, ">", "$ARGV[0]/stage0.luau" or die $!; print $s0 $p1->{stage0}; close $s0;

    open my $run, ">", "$ARGV[0]/run_staged.luau" or die $!;
    open my $bad, ">", "$ARGV[0]/run_staged_tampered.luau" or die $!;
    print $run "local __chunks = {\n";
    print $bad "local __chunks = {\n";
    for my $i (1..$nch) {
        my $u = "http://127.0.0.1:$ARGV[1]/chunk/$tok/$i";
        my $body = `curl -fsS -H "X-HWID: HWID-RUST-111" "$u"`;
        die "chunk fetch failed" if $? != 0;
        my $bjson = encode_json($body);
        print $run "  [\"$u\"] = $bjson,\n";
        if ($i == 1) {
            my $t = $body;
            my $ch = substr($t, 20, 1);
            substr($t, 20, 1) = ($ch eq "A" ? "B" : "A");
            my $tbjson = encode_json($t);
            print $bad "  [\"$u\"] = $tbjson,\n";
        } else {
            print $bad "  [\"$u\"] = $bjson,\n";
        }
    }
    print $run "}\ngame = { HttpGet = function(_, u) return __chunks[u] or error(\"missing \"..u) end }\n";
    print $run $p1->{stage0};
    print $bad "}\ngame = { HttpGet = function(_, u) return __chunks[u] or error(\"missing \"..u) end }\n";
    print $bad $p1->{stage0};
    close $run; close $bad;
    print "fetched $nch AEAD-encrypted chunks for pack $p1->{pack_id}\n";
' "$TMP" "$PORT"

"$LUAU_COMPILE" --null "$TMP/stage0.luau" > /dev/null
"$LUAU" "$TMP/run_staged.luau" > "$TMP/staged.out"
diff -u "$TMP/plain.out" "$TMP/staged.out"
echo "OK: AEAD server-staged pack verified & executed end-to-end in Luau!"

# AEAD tamper test on chunk 1: must fail authentication!
if "$LUAU" "$TMP/run_staged_tampered.luau" > /dev/null 2>&1; then
    echo "FAIL: tampered AEAD chunk did not error!"
    exit 1
fi
echo "OK: tampered AEAD chunk rejected with error"

# 403 after token expiry (OBF_TOKEN_TTL=2)
TOK1="$(cat "$TMP/tok1.txt")"
sleep 3
CODE_EXP="$(curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:${PORT}/chunk/${TOK1}/1")"
[ "$CODE_EXP" = "403" ] || { echo "FAIL: expected 403 after token expiry, got $CODE_EXP"; exit 1; }
echo "OK: expired token returned 403"

# 429 on rate limit (OBF_RATE_LIMIT=12)
GOT_429=0
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16; do
    RC="$(curl -s -o /dev/null -w "%{http_code}" -X POST "http://127.0.0.1:${PORT}/pack" \
        -H "Content-Type: application/json" \
        -d '{"key":"user_rust_key_1","hwid":"HWID-RUST-111","script_id":"sample1"}')"
    if [ "$RC" = "429" ]; then
        GOT_429=1
        break
    fi
done
[ "$GOT_429" = "1" ] || { echo "FAIL: rate limit did not return 429"; exit 1; }
echo "OK: rate limit returned 429"

echo "=== 9. Verify existing obfuscator/obfuscate.py is unbroken ==="
LUAU="$LUAU" LUAU_COMPILE="$LUAU_COMPILE" sh tests/check_obfuscator.sh

echo "ALL RUST VM OBFUSCATOR & SERVER CHECKS PASSED"
