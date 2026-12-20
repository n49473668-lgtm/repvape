#!/bin/sh
# Offline check for obfuscator/obfuscate.py. Needs python3, luau and luau-compile.
set -e
cd "$(dirname "$0")/.."
LUAU="${LUAU:-luau}"
LUAU_COMPILE="${LUAU_COMPILE:-luau-compile}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

printf 'local x = 0\nfor i = 1, 5 do x = x + i end\nprint("obf sample ok", x)\nreturn {sum = x}\n' > "$TMP/in.luau"
python3 obfuscator/obfuscate.py "$TMP/in.luau" "$TMP/out.luau"
"$LUAU_COMPILE" --null "$TMP/out.luau" > /dev/null
OUT="$("$LUAU" "$TMP/out.luau")"
echo "$OUT"
echo "$OUT" | grep -q "obf sample ok.*15" || { echo "FAIL sample output"; exit 1; }

python3 obfuscator/obfuscate.py repvape/games/bedwars.luau "$TMP/self.luau" --selftest
"$LUAU" "$TMP/self.luau"
for f in dist/repvape/games/bedwars.luau dist/repvape/init.lua dist/repvape/main.lua; do
	"$LUAU_COMPILE" --null "$f" > /dev/null
done
echo "OBFUSCATOR CHECKS PASSED"
