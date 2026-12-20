local Directory: string = shared.repdev and "repdev" or "repvape"
local Queue: ((string) -> ())? = queue_on_teleport or queueonteleport or (syn and syn.queue_on_teleport)
local REPO = "n49473668-lgtm/repvape"
local BRANCH = "main"

if game.GameId ~= 2619619496 then
	warn("[repvape] only BedWars is supported")
	return
end

if shared.vape then
	pcall(function()
		shared.vape:Uninject()
	end)
	shared.vape = nil
end

if Queue and not shared.RepTeleportQueued then
	shared.RepTeleportQueued = true

	local Source: string = `game:HttpGet("https://raw.githubusercontent.com/{REPO}/{BRANCH}/repvape/init.lua", true)`
	local Script: string = `loadstring({Source}, "init")()`
	if shared.repdev then
		Script = `shared.repdev = true\n{Script}`
	end

	pcall(Queue, Script)
end

local GameFile: string = `{Directory}/games/bedwars.luau`
if isfile and not isfile(GameFile) then
	warn(`[repvape] {GameFile} is missing`)
	return
end

loadstring(readfile(GameFile), "bedwars")()
