#!/usr/bin/env python3
"""Static offline checks for the repvape fork features.
Run from the repo root: python3 tests/feature_checks.py
Reads the source files and asserts that each fork feature is still wired up.
"""
import json, re, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
bw = (ROOT / "repvape/games/bedwars.luau").read_text()
init = (ROOT / "repvape/init.lua").read_text()
main = (ROOT / "repvape/main.lua").read_text()
loader = (ROOT / "loader.lua").read_text()
sync = json.loads((ROOT / "repvape/dropdown/sync.json").read_text())

passed = 0
failed = 0
def check(name, ok, detail=""):
    global passed, failed
    if ok:
        passed += 1
        print(f"PASS  {name}")
    else:
        failed += 1
        print(f"FAIL  {name} {detail}")

def has(text, needle): return needle in text

# loader chain
check("init: repo pinned", 'local REPO = "n49473668-lgtm/repvape"' in init)
check("init: branch main", 'local BRANCH = "main"' in init)
check("init: repdev branch switch", 'shared.repdev and "repdev" or "repvape"' in init)
check("main: BedWars gate", "game.GameId ~= 2619619496" in main)
check("main: teleport queue flag", "shared.RepTeleportQueued" in main and "Queue, Script" in main)
check("main: loads bedwars.luau", 'loadstring(readfile(GameFile), "bedwars")()' in main)
check("loader.lua: raw init URL", "raw.githubusercontent.com/n49473668-lgtm/repvape/main/repvape/init.lua" in loader)
check("sync.json: version 3", sync.get("__version") == 3)
check("sync.json: profiles kept", "silent" in sync and sync.get("__ported", {}).get("default") is True)

# Killaura limits
check("Killaura: Swing range max/default 40", "bk=bh:CreateSlider{Name='Swing range',Min=1,Max=40,Default=40," in bw)
check("Killaura: Attack range max/default 45", "bl=bh:CreateSlider{Name='Attack range',Min=1,\nMax=45,Default=45,Decimal=10," in bw)
check("Killaura: preset tooltip mentions 40/45", "Custom: swing up to 40, attack up to 45" in bw)
check("Killaura: preset list", "List={'Legit','Semi','Blatant','Insane','Custom'}" in bw)
check("Killaura: old value clamp on enable", "if bk and bk.Value>40 then bk:SetValue(40)end if bl and bl.Value>45 then bl:SetValue(45)end" in bw)
check("Killaura: multi-target cap 8", "bq={Value=8}" in bw)
check("Killaura: Debug HUD", "Name='Debug HUD'" in bw)
check("Reach: Attack Range 60 kept", "be=bc:CreateSlider{Name='Attack Range',Min=1,Max=60,Default=60" in bw)

# AntiFlag module
check("AntiFlag: module exists", 'Name = "AntiFlag"' in bw)
blk = bw.find("local function afBuild()")
idx = bw.find("AntiFlag = Blatant:CreateModule")
check("AntiFlag: in Blatant category", blk > 0 and idx > blk and "local Blatant = Rep.Categories.Blatant" in bw[blk:idx])
check("AntiFlag: load guard", "games/bedwars/main/options/Blatant/AntiFlag - paid failed to load" in bw)
for opt in ["Pause time", "Slow time", "Slow factor", "Detect distance", "Pull-backs to disable", "Notifications", "Ignore legit teleports"]:
    check(f"AntiFlag: option {opt}", f'Name = "{opt}"' in bw)
check("AntiFlag: candidates Speed/Fly/LongJump", 'local Candidates = { "Speed", "Fly", "LongJump" }' in bw)
check("AntiFlag: toggle hook for manual overrides", "Module.Toggle = function(self, ...)" in bw and "enabledOrder[self] = enableCount" in bw)
check("AntiFlag: uses option Speed slider", "Module.Options and Module.Options.Speed" in bw)
check("AntiFlag: cleanup on disable", "local function resumePaused()" in bw and "restoreSlow(Module, Rec)" in bw)

# Branding + visual settings
check("Brand: text default repvape", "K.BrandText=K.BrandText or'repvape'" in bw)
check("Brand: textbox setting", "Name='Brand text',Default='repvape'" in bw)
check("Brand: colour setting", "Name='Brand color'" in bw)
check("Brand: old logo images hidden", "Image=aq:Icon'vapelogo',ImageTransparency=1" in bw and "Image=aq:Icon'vapelogomini',ImageColor3=m.new(1,1,1),ImageTransparency=1" in bw)

# GUI features
check("GUI: route fallback", "protectgui" in bw and "gethui" in bw and "Name='GUI route'" in bw)
check("GUI: reduced motion", "Name='Reduced motion'" in bw)
check("GUI: drag snap 8 px", "snap=8" in bw)
check("GUI: themes Midnight/Crimson", "Midnight" in bw and "Crimson" in bw)
check("GUI: self test button", "Name='Run self test'" in bw)
check("GUI: module ERROR state", "aD.Error=true" in bw and "'ERROR'" in bw)
check("Search: scored search + empty state", "No module matches" in bw)

print(f"\n{passed} passed, {failed} failed")
sys.exit(1 if failed else 0)
