-- Minimal VM pack loader for repvape-server (no script source included).
-- The normal repvape entry point stays in loader.lua at the repo root.
local SERVER = "https://your-server.example.com"
local KEY = "YOUR_LICENSE_KEY"
local HWID = (gethwid and gethwid()) or "YOUR_HWID"
local SCRIPT_ID = "default"

local function enc(s)
	return (tostring(s):gsub("([^%w%-_%.~])", function(c)
		return string.format("%%%02X", string.byte(c))
	end))
end

local url = SERVER:gsub("/+$", "")
	.. "/pack?key=" .. enc(KEY)
	.. "&hwid=" .. enc(HWID)
	.. "&script_id=" .. enc(SCRIPT_ID)
	.. "&raw=1"

local stage0 = game:HttpGet(url, true)
local fn, err = (loadstring or load)(stage0)
if not fn then
	error(err)
end
return fn()
