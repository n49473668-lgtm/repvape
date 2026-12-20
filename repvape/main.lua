local Directory: string = shared.repdev and "repdev" or "repvape"
local Queue: ((string) -> ())? = queue_on_teleport or queueonteleport or (syn and syn.queue_on_teleport)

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

	local Source: string = 'game:HttpGet("https://raw.githubusercontent.com/EyesOnAK/repvape/main/repvape/init.lua", true)'
	local Script: string = `loadstring({Source}, "init")()`
	if shared.repdev then
		Script = `shared.repdev = true\n{Script}`
	end

	pcall(Queue, Script)
end

loadstring(readfile(`{Directory}/games/bedwars.luau`), "bedwars")()