-- Offline simulation test for the AntiFlag module.
-- The afBuild() block below is copied from repvape/games/bedwars.luau.
-- Run: /tmp/luau/luau tests/offline_antiflag.luau  (or: luau tests/offline_antiflag.luau)
-- Stubs replace the Roblox services; no Roblox client is started.

local Vec = {}
Vec.__index = Vec
function Vec.new(x,y,z) return setmetatable({x=x,y=y,z=z}, Vec) end
function Vec.__sub(a,b) return Vec.new(a.x-b.x,a.y-b.y,a.z-b.z) end
Vec.__index = function(t,k) if k=='Magnitude' then return math.sqrt(t.x*t.x+t.y*t.y+t.z*t.z) end return Vec[k] or rawget(Vec,'__index') end
function Vec:Dot(o) return self.x*o.x+self.y*o.y+self.z*o.z end
local hbFn, charFn, descFn, lastNoti = nil, nil, nil, nil
local root = {Position=Vec.new(0,0,0), AssemblyLinearVelocity=Vec.new(0,0,-20), Parent=true}
local function Conn(slot) return {Connect=function(self, fn) if slot=='hb' then hbFn=fn elseif slot=='char' then charFn=fn else descFn=fn end; return {Disconnect=function() end} end} end
workspace = {DescendantAdded=Conn('desc')}
local LP = {CharacterAdded=Conn('char')}
local Data = {Storage={MatchState=1}}
local Entity = {Alive=true, RootPart=root, Humanoid={Health=100}}
local function makeMod(name)
	local m = {Name=name, Enabled=false, Removed=false, Options={}, Maid={}, Def={Function=function() end}}
	function m:Toggle(v)
		local n = v
		if n==nil then n = not self.Enabled end
		if n==self.Enabled then return end
		self.Enabled = n
		self.Def.Function(n)
	end
	function m:Clean(c) table.insert(self.Maid, c) end
	function m:CreateSlider(spec)
		local o = {Name=spec.Name, Value=spec.Default}
		function o:SetValue(v) self.Value = v if spec.Function then spec.Function(v) end end
		self.Options[spec.Name] = o
		return o
	end
	function m:CreateToggle(spec)
		local o = {Name=spec.Name, Enabled=spec.Default==true}
		self.Options[spec.Name] = o
		return o
	end
	m.Options.Speed = {Name='Speed', Value=37, SetValue=function(o,v) o.Value=v end}
	return m
end
local Speed, Fly, LongJump = makeMod('Speed'), makeMod('Fly'), makeMod('LongJump')
local Rep = {Categories={Blatant={CreateModule=function(self, def) local m = makeMod(def.Name) m.Def = def return m end}},
	Modules={Speed=Speed, Fly=Fly, LongJump=LongJump},
	CreateNotification=function(self,title,msg,dur,kind) lastNoti=msg end}
shared = {RepModules={['ui/dropdown/init.luau']={Rep=Rep}, ['games/bedwars/main/init.luau']=Data, ['core/Services.luau']={Players={LocalPlayer=LP}, RunService={Heartbeat=Conn('hb')}}, ['core/entity/init.luau']=Entity}}
function v602(fn) return pcall(fn) end
function v603(v) return tostring(v) end
							local function afBuild()
								(function()
									local Rep = shared.RepModules["ui/dropdown/init.luau"].Rep
									local Data = shared.RepModules["games/bedwars/main/init.luau"]
									local Services = shared.RepModules["core/Services.luau"]
									local LocalPlayer = Services.Players.LocalPlayer
									local Entity = shared.RepModules["core/entity/init.luau"]
									local Blatant = Rep.Categories.Blatant
									local AntiFlag = nil
									local PauseTime, SlowTime, SlowFactor, Detect, MaxFlags, Alert, IgnoreLegit = nil, nil, nil, nil, nil, nil, nil
									local slowed = {}
									local paused = {}
									local flags = {}
									local enabledAt = {}
									local ignoreUntil = 0
									local lastPos, lastRoot, lastVel, lastTime = nil, nil, nil, 0
									local Candidates = { "Speed", "Fly", "LongJump" }
									local originalToggle = {}
									local enabledOrder = {}
									local enableCount = 0
									local pausing = false
									local function hookModule(Module)
										if not Module or originalToggle[Module] or type(Module.Toggle) ~= "function" then
											return
										end
										local Original = Module.Toggle
										originalToggle[Module] = Original
										Module.Toggle = function(self, ...)
											local Result = Original(self, ...)
											if self.Enabled and not self.Removed then
												enableCount += 1
												enabledOrder[self] = enableCount
											else
												enabledOrder[self] = nil
											end
											if not pausing and paused[self] then
												paused[self] = nil
											end
											return Result
										end
									end
									local function hookCandidates()
										for _, Name in Candidates do
											hookModule(Rep.Modules[Name])
										end
									end
									local function restoreSlow(Module, Rec)
										if not Module or Module.Removed then
											return
										end
										local Option = Module.Options and Module.Options.Speed
										if Option and type(Option.SetValue) == "function" then
											pcall(function()
												Option:SetValue(Rec.Value)
											end)
										end
									end
									local function resumePaused()
										for Module, Rec in paused do
											if Module and not Module.Removed and not Module.Enabled then
												pcall(function()
													Module:Toggle(true)
												end)
											end
										end
										table.clear(paused)
									end
									local function notify(Message)
										if Alert and Alert.Enabled then
											pcall(function()
												Rep:CreateNotification("AntiFlag", Message, 5, "warning")
											end)
										end
									end
									local function pickCulprit()
										local Culprit, BestOrder, BestAt = nil, -1, -1
										for _, Name in Candidates do
											local Module = Rep.Modules[Name]
											if Module and Module.Enabled and not Module.Removed then
												local Order = enabledOrder[Module] or 0
												local At = enabledAt[Module] or 0
												if Order > BestOrder or (Order == BestOrder and At > BestAt) then
													Culprit, BestOrder, BestAt = Module, Order, At
												end
											end
										end
										return Culprit
									end
									local function flag(Culprit, Now)
										local List = flags[Culprit]
										if not List then
											List = {}
											flags[Culprit] = List
										end
										for Index = #List, 1, -1 do
											if Now - List[Index] > 60 then
												table.remove(List, Index)
											end
										end
										table.insert(List, Now)
										if not paused[Culprit] and Culprit.Enabled then
											local Option = Culprit.Options and Culprit.Options.Speed
											if Option and type(Option.Value) == "number" and SlowFactor.Value < 100 and SlowTime.Value > 0 then
												local Original = slowed[Culprit] and slowed[Culprit].Value or Option.Value
												slowed[Culprit] = { Value = Original, Expire = Now + SlowTime.Value }
												local Scaled = math.max(1, Original * (SlowFactor.Value / 100))
												pcall(function()
													Option:SetValue(Scaled)
												end)
											end
											paused[Culprit] = { Until = Now + PauseTime.Value }
											pausing = true
											pcall(Culprit.Toggle, Culprit, false)
											pausing = false
											notify(string.format("%s paused for %.1fs after a pull-back", Culprit.Name, PauseTime.Value))
										end
										local Limit = math.max(1, math.floor(MaxFlags.Value + 0.5))
										if #List >= Limit then
											paused[Culprit] = nil
											if Culprit.Enabled then
												pcall(function()
													Culprit:Toggle(false)
												end)
											end
											notify(string.format("%s turned off after %d pull-backs in a minute", Culprit.Name, Limit))
											table.clear(List)
										end
									end
									local function step()
										local Now = os.clock()
										for Module, Rec in slowed do
											if Rec.Expire <= Now then
												slowed[Module] = nil
												restoreSlow(Module, Rec)
											end
										end
										for Module, Rec in paused do
											if Module and Module.Enabled then
												paused[Module] = nil
											elseif Rec.Until <= Now then
												paused[Module] = nil
												if Module and not Module.Removed and not Module.Enabled then
													pcall(function()
														Module:Toggle(true)
													end)
												end
											end
										end
										for _, Name in Candidates do
											local Module = Rep.Modules[Name]
											if Module then
												hookModule(Module)
												if Module.Enabled and not Module.Removed then
													enabledAt[Module] = enabledAt[Module] or Now
												else
													enabledAt[Module] = nil
												end
											end
										end
										if not AntiFlag.Enabled or Data.Storage.MatchState ~= 1 or not Entity.Alive then
											lastPos = nil
											return
										end
										local Root = Entity.RootPart
										if not Root or not Root.Parent then
											lastPos = nil
											return
										end
										local Pos = Root.Position
										local Vel = Root.AssemblyLinearVelocity
										if not lastPos or lastRoot ~= Root then
											lastPos, lastRoot, lastVel, lastTime = Pos, Root, Vel, Now
											return
										end
										local Delta = Pos - lastPos
										local Dt = Now - lastTime
										local Mag = Delta.Magnitude
										local PrevVel = lastVel
										lastPos, lastRoot, lastVel, lastTime = Pos, Root, Vel, Now
										if Now < ignoreUntil or Dt <= 0 or Dt > 0.35 then
											return
										end
										local Humanoid = Entity.Humanoid
										if Humanoid and Humanoid.Health <= 0 then
											return
										end
										if Mag <= Detect.Value then
											return
										end
										local Opposite = PrevVel ~= nil and Delta:Dot(PrevVel) < 0
										if not Opposite and Mag < Detect.Value * 2.2 then
											return
										end
										local Culprit = pickCulprit()
										if Culprit then
											flag(Culprit, Now)
										end
									end
									AntiFlag = Blatant:CreateModule({
										Name = "AntiFlag",
										Function = function(Enabled)
											if not Enabled then
												for Module, Rec in slowed do
													restoreSlow(Module, Rec)
												end
												table.clear(slowed)
												resumePaused()
												table.clear(flags)
												table.clear(enabledAt)
												table.clear(enabledOrder)
												lastPos, lastRoot, lastVel, lastTime = nil, nil, nil, 0
												return
											end
											table.clear(slowed)
											table.clear(paused)
											table.clear(flags)
											table.clear(enabledOrder)
											lastPos, lastRoot, lastVel, lastTime = nil, nil, nil, 0
											ignoreUntil = os.clock() + 0.5
											hookCandidates()
											AntiFlag:Clean(LocalPlayer.CharacterAdded:Connect(function()
												ignoreUntil = os.clock() + 2.5
												lastPos = nil
											end))
											AntiFlag:Clean(workspace.DescendantAdded:Connect(function(Instance)
												if not Instance:IsA("BasePart") then
													return
												end
												local Name = string.lower(Instance.Name)
												if string.find(Name, "pearl", 1, true) or string.find(Name, "ender", 1, true) or string.find(Name, "teleport", 1, true) then
													if IgnoreLegit.Enabled then
														ignoreUntil = os.clock() + 1.5
													end
												end
											end))
											AntiFlag:Clean(Services.RunService.Heartbeat:Connect(function()
												if AntiFlag.Enabled then
													pcall(step)
												end
											end))
										end,
										Tooltip = "Detects when the anticheat pulls you back\nSlows down the module that caused it\nand pauses it briefly\nTurns the module off after 3 pull-backs in a minute\nLegit teleports (respawn, your own ender pearls) are ignored",
									})
									PauseTime = AntiFlag:CreateSlider({
										Name = "Pause time",
										Min = 0.1,
										Max = 2,
										Default = 0.5,
										Decimal = 10,
										Suffix = "s",
										Tooltip = "How long the module stays paused after a pull-back",
									})
									SlowTime = AntiFlag:CreateSlider({
										Name = "Slow time",
										Min = 0,
										Max = 5,
										Default = 2,
										Decimal = 10,
										Suffix = "s",
										Tooltip = "How long the Speed slider of the module stays lowered",
									})
									SlowFactor = AntiFlag:CreateSlider({
										Name = "Slow factor",
										Min = 10,
										Max = 100,
										Default = 50,
										Decimal = 1,
										Suffix = "%",
										Tooltip = "Speed slider value while slowed; 100 turns slowing off",
									})
									Detect = AntiFlag:CreateSlider({
										Name = "Detect distance",
										Min = 6,
										Max = 40,
										Default = 14,
										Decimal = 10,
										Suffix = function(Value)
											return Value == 1 and "stud" or "studs"
										end,
										Tooltip = "How far you must snap in one frame to count as a pull-back",
									})
									MaxFlags = AntiFlag:CreateSlider({
										Name = "Pull-backs to disable",
										Min = 1,
										Max = 10,
										Default = 3,
										Decimal = 1,
										Tooltip = "Number of pull-backs in one minute before the module turns off",
									})
									Alert = AntiFlag:CreateToggle({
										Name = "Notifications",
										Default = true,
										Tooltip = "Show a notification on every pull-back",
									})
									IgnoreLegit = AntiFlag:CreateToggle({
										Name = "Ignore legit teleports",
										Default = true,
										Tooltip = "Ignore respawns and your own ender pearls",
									})
								end)()
							end
local created
local realCreate = Rep.Categories.Blatant.CreateModule
Rep.Categories.Blatant.CreateModule = function(self, def) created = realCreate(self, def) return created end
afBuild()
assert(created and created.Name=='AntiFlag', 'module not created')
local function wait(t) local s=os.clock() while os.clock()-s < t do end end
created.Options['Pause time']:SetValue(0.1)
created.Options['Slow time']:SetValue(0.2)
created.Options['Slow factor']:SetValue(50)
created.Options['Detect distance']:SetValue(14)
created.Options['Pull-backs to disable']:SetValue(3)
local function frame(pos, vel)
	root.Position = pos
	root.AssemblyLinearVelocity = vel or Vec.new(0,0,-20)
	hbFn()
end
local z = 0
local function pullback()
	wait(0.02)
	z += 20
	frame(Vec.new(1,0,z))
end
local function fresh()
	created:Toggle(false)
	Speed:Toggle(false); Fly:Toggle(false); LongJump:Toggle(false)
	Speed.Options.Speed.Value = 37
	Fly.Options.Speed.Value = 23
	LongJump.Options.Speed.Value = 37
	z = 0
	created:Toggle(true)
	wait(0.55)
	root.Position = Vec.new(1,0,0); root.AssemblyLinearVelocity = Vec.new(0,0,-20); hbFn()
	lastNoti = nil
end
-- T1 walk no flag
fresh(); Speed:Toggle(true)
wait(0.02) frame(Vec.new(1.5,0,0))
assert(lastNoti == nil, 'false positive on walk')
print('T1 walk no flag: ok')
-- T2 first pull-back: pause + slow
pullback()
assert(Speed.Enabled == false and lastNoti and lastNoti:find('paused'), 'T2 pause failed: '..tostring(lastNoti))
assert(Speed.Options.Speed.Value == 18.5, 'T2 slow failed: '..tostring(Speed.Options.Speed.Value))
print('T2 pullback pause+slow: ok')
-- T3 pause expiry resumes (our own pause)
wait(0.13) hbFn()
assert(Speed.Enabled == true, 'T3 auto resume failed')
assert(Speed.Options.Speed.Value == 18.5, 'T3 still slowed')
wait(0.10) hbFn()
assert(Speed.Options.Speed.Value == 37, 'T3 slow restore failed')
print('T3 pause then resume, slow restore: ok')
-- T4 3 flags -> off
pullback(); wait(0.13) hbFn()
assert(Speed.Enabled == true, 'T4 resume 2 failed')
wait(0.10) hbFn()
pullback()
assert(Speed.Enabled == false and lastNoti:find('turned off'), 'T4 off failed: '..tostring(lastNoti))
wait(0.2) hbFn()
assert(Speed.Enabled == false, 'T4 stayed off failed')
print('T4 3 pullbacks -> off and stays off: ok')
-- T5 user turns paused module ON by hand: timer must not resume/toggle later
fresh(); Speed:Toggle(true)
pullback()
assert(Speed.Enabled == false, 'T5 should be paused')
Speed:Toggle(true)            -- user turns it back on by hand
assert(Speed.Enabled == true, 'T5 manual on failed')
Speed:Toggle(false)           -- user turns it off by hand
assert(Speed.Enabled == false, 'T5 manual off failed')
wait(0.15) hbFn()
assert(Speed.Enabled == false, 'T5 BUG: timer re-enabled module user turned off')
print('T5 manual on+off during pause not touched: ok')
-- T6 user turns paused module ON and leaves it on: AntiFlag does not toggle it at expiry
fresh(); Speed:Toggle(true)
pullback()
Speed:Toggle(true)
assert(Speed.Enabled == true, 'T6 manual on failed')
wait(0.15) hbFn()
assert(Speed.Enabled == true, 'T6 should stay on')
print('T6 manual on stays on: ok')
-- T7 newest enabled culprit wins: Speed on then Fly on -> Fly paused, Speed untouched
fresh(); Speed:Toggle(true); wait(0.02); Fly:Toggle(true)
pullback()
assert(Fly.Enabled == false and lastNoti:find('Fly paused'), 'T7 Fly should be paused: '..tostring(lastNoti))
assert(Speed.Enabled == true and Speed.Options.Speed.Value == 37, 'T7 Speed should be untouched')
assert(Fly.Options.Speed.Value == 11.5, 'T7 Fly slow: '..tostring(Fly.Options.Speed.Value))
print('T7 newest culprit (Fly) paused, Speed untouched: ok')
-- T8 LongJump as culprit, SlowFactor 100 = no slow, SlowTime = 0 = no slow
fresh(); LongJump:Toggle(true)
created.Options['Slow factor']:SetValue(100)
pullback()
assert(LongJump.Enabled == false, 'T8 LongJump pause failed')
assert(LongJump.Options.Speed.Value == 37, 'T8 SlowFactor 100 must not slow: '..tostring(LongJump.Options.Speed.Value))
wait(0.13) hbFn()
assert(LongJump.Enabled == true, 'T8 resume failed')
created.Options['Slow factor']:SetValue(50)
created.Options['Slow time']:SetValue(0)
pullback()
assert(LongJump.Options.Speed.Value == 37, 'T8 SlowTime 0 must not slow')
print('T8 LongJump culprit + slow off switches: ok')
-- T9 legit teleports: respawn and pearl ignored
fresh(); Speed:Toggle(true)
charFn()
wait(0.02) pullback()
assert(lastNoti == nil, 'T9 respawn flagged')
wait(3.0)
z = 0; root.Position = Vec.new(1,0,0); hbFn(); lastNoti = nil
descFn({IsA=function() return true end, Name='EnderPearl'})
wait(0.02) pullback()
assert(lastNoti == nil, 'T9 pearl flagged')
wait(1.6)
z = 0; root.Position = Vec.new(1,0,0); hbFn(); lastNoti = nil
pullback()
assert(lastNoti and lastNoti:find('paused'), 'T9 should flag after ignore window')
print('T9 respawn + pearl ignored, then flags: ok')
-- T10 slow frame (dt > 0.35) not flagged; lobby state not flagged
fresh(); Speed:Toggle(true)
wait(0.4) pullback()
assert(lastNoti == nil, 'T10 slow frame flagged')
Data.Storage.MatchState = 0
z = 0; root.Position = Vec.new(1,0,0); hbFn(); lastNoti = nil
pullback()
assert(lastNoti == nil, 'T10 lobby flagged')
Data.Storage.MatchState = 1
print('T10 slow frame and lobby ignored: ok')
-- T11 disabling AntiFlag: paused module resumes, slow restores, user-off module not touched
fresh(); Fly:Toggle(true); wait(0.02); Speed:Toggle(true)
pullback()
assert(Speed.Enabled == false, 'T11 Speed paused')
created:Toggle(false)
assert(Speed.Enabled == true, 'T11 Speed should resume on AntiFlag off')
assert(Speed.Options.Speed.Value == 37, 'T11 Speed value restore failed')
assert(Fly.Enabled == true, 'T11 Fly untouched')
print('T11 AntiFlag off restores its paused module: ok')
-- T12 Notifications off -> no notification, logic still runs
created:Toggle(true); created.Options['Notifications'].Enabled = false
created.Options['Slow time']:SetValue(0.2); created.Options['Slow factor']:SetValue(50)
wait(0.55)
Speed:Toggle(true); root.Position = Vec.new(1,0,0); root.AssemblyLinearVelocity = Vec.new(0,0,-20); hbFn(); lastNoti=nil; z=0
pullback()
assert(lastNoti == nil, 'T12 notification should be off')
assert(Speed.Enabled == false, 'T12 pause should still work')
print('T12 notifications off: ok')
print('ALL 12 ANTIFLAG TESTS PASSED')
