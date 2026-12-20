--!nocheck

if not game:IsLoaded() then
    game.Loaded:Wait()
end

local Directory: string = shared.repdev and "repdev" or "repvape"

local Options = ... or {}

local cloneref: (<T>(T) -> T) | (<a>(a) -> a) = cloneref or function(Reference: any) return Reference end
local isfile: (string) -> boolean = isfile or function(File: string): boolean
    local Success: boolean, Result = pcall(function()
        return readfile(File)
    end)

    return Success and Result ~= nil
end

local HttpService: HttpService = cloneref(game:GetService("HttpService"))

local REPO = "EyesOnAK/repvape"
local BRANCH = "main"

local function EnsureFolders(FilePath: string): ()
    local parts = string.split(FilePath, "/")
    local current = ""
    for i = 1, #parts - 1 do
        current = current == "" and parts[i] or (current .. "/" .. parts[i])
        if not isfolder(current) then
            makefolder(current)
        end
    end
end

local function DownloadFile(Commit: string, RepoPath: string, RelPath: string): boolean
    local Success: boolean, Body: string = pcall(function()
        return game:HttpGet(`https://raw.githubusercontent.com/{REPO}/{Commit}/{RepoPath}`, true)
    end)

    if Success and type(Body) == "string" then
        local FilePath: string = `{Directory}/{RelPath}`
        EnsureFolders(FilePath)
        if not isfile(FilePath) or readfile(FilePath) ~= Body then
            writefile(FilePath, Body)
        end
        return true
    end

    return false
end

for _, Folder: string in {
    Directory,
    `{Directory}/games`,
    `{Directory}/dropdown`,
    `{Directory}/dropdown/profiles`,
    `{Directory}/ui`,
    `{Directory}/ui/assets`,
    `{Directory}/ui/assets/dropdown`,
    `{Directory}/ui/assets/compacted`,
    `{Directory}/assets`,
} do
    if not isfolder(Folder) then
        makefolder(Folder)
    end
end

if not (shared.VapeDeveloper or shared.RepDeveloper) then
    local Commit: string? = Options.Commit
    if not Commit then
        local Success: boolean, Result: string = pcall(function()
            return game:HttpGet(`https://api.github.com/repos/{REPO}/commits/{BRANCH}`, true)
        end)

        if Success then
            local SuccessJSON, JSON = pcall(HttpService.JSONDecode, HttpService, Result)
            if SuccessJSON and type(JSON) == "table" and JSON.sha then
                Commit = JSON.sha
            end
        end
    end

    local NewUser: boolean = not isfile(`{Directory}/commit.txt`) or #listfiles(Directory) < 4 or not isfile(`{Directory}/main.lua`)
    if Commit and (NewUser or readfile(`{Directory}/commit.txt`) ~= Commit) then
        local Success: boolean, TreeResult: string = pcall(function()
            return game:HttpGet(`https://api.github.com/repos/{REPO}/git/trees/{Commit}?recursive=1`, true)
        end)

        local Updated = false
        if Success then
            local SuccessJSON, TreeJSON = pcall(HttpService.JSONDecode, HttpService, TreeResult)
            if SuccessJSON and type(TreeJSON) == "table" and type(TreeJSON.tree) == "table" then
                local AllOk = true
                for _, item in TreeJSON.tree do
                    if item.type ~= "blob" or type(item.path) ~= "string" then
                        continue
                    end

                    local relPath: string = item.path:gsub("^src/", ""):gsub("^repvape/", "")
                    local wanted = relPath == "main.lua"
                        or relPath:find("^games/") ~= nil
                        or relPath:find("^dropdown/") ~= nil
                        or relPath:find("^ui/") ~= nil
                        or relPath:find("^assets/") ~= nil

                    if not wanted then
                        continue
                    end
                    if not NewUser and relPath:find("/profiles/") then
                        continue
                    end
                    if relPath:find("^dropdown/") and isfile(`{Directory}/{relPath}`) then
                        continue
                    end

                    if not DownloadFile(Commit, item.path, relPath) then
                        AllOk = false
                    end
                end
                Updated = AllOk
            end
        end

        if Updated then
            warn(`[repvape] Successfully updated to {Commit}`)
            writefile(`{Directory}/commit.txt`, Commit)
        else
            warn(`[repvape] Failed to update to {Commit}`)
        end
    end
end

return loadstring(readfile(`{Directory}/main.lua`), "main")(Options)