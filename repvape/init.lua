--!nocheck

if not game:IsLoaded() then
    game.Loaded:Wait()
end

local Directory: string = shared.repdev and "repdev" or "repvape"

local Options = ... or {}

local cloneref: (<T>(T) -> T) | (<a>(a) -> a) = cloneref or function(Reference: any) return Reference end

local readfile: (string) -> string = readfile or function(File: string): string
    return ""
end

local isfile: (string) -> boolean = isfile or function(File: string): boolean
    local Success: boolean, Result = pcall(function()
        return readfile(File)
    end)

    return Success and Result ~= nil
end

local isfolder: (string) -> boolean = isfolder or function(Folder: string): boolean
    return false
end

local makefolder: (string) -> () = makefolder or function(Folder: string): () end

local writefile: (string, string) -> () = writefile or function(File: string, Body: string): () end

local listfiles: (string) -> {string} = listfiles or function(Folder: string): {string}
    return {}
end

local HttpService: HttpService = cloneref(game:GetService("HttpService"))

local REPO = "n49473668-lgtm/repvape"
local BRANCH = "main"

local function EnsureFolders(FilePath: string): ()
    local parts = string.split(FilePath, "/")
    local current = ""
    for i = 1, #parts - 1 do
        current = current == "" and parts[i] or (current .. "/" .. parts[i])
        if not isfolder(current) then
            pcall(makefolder, current)
        end
    end
end

local function ReadFile(FilePath: string): string?
    local Success, Body = pcall(readfile, FilePath)
    if Success and type(Body) == "string" then
        return Body
    end

    return nil
end

local function WriteFileVerified(FilePath: string, Body: string): boolean
    EnsureFolders(FilePath)
    if isfile(FilePath) and ReadFile(FilePath) == Body then
        return true
    end

    if not pcall(writefile, FilePath, Body) then
        return false
    end

    return ReadFile(FilePath) == Body
end

local function DownloadFile(Commit: string, RepoPath: string, RelPath: string): boolean
    local Success: boolean, Body: string = pcall(function()
        return game:HttpGet(`https://raw.githubusercontent.com/{REPO}/{Commit}/{RepoPath}`, true)
    end)

    if not Success or type(Body) ~= "string" or Body == "" then
        return false
    end

    return WriteFileVerified(`{Directory}/{RelPath}`, Body)
end

local function FetchJSON(Url: string): any?
    local Success, Body = pcall(function()
        return game:HttpGet(Url, true)
    end)

    if not Success or type(Body) ~= "string" or Body == "" then
        return nil
    end

    local Ok, Data = pcall(HttpService.JSONDecode, HttpService, Body)
    if Ok and type(Data) == "table" then
        return Data
    end

    return nil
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
        pcall(makefolder, Folder)
    end
end

if not (shared.VapeDeveloper or shared.RepDeveloper) then
    local Commit: string? = Options.Commit
    if not Commit then
        local JSON = FetchJSON(`https://api.github.com/repos/{REPO}/commits/{BRANCH}`)
        if JSON and type(JSON.sha) == "string" then
            Commit = JSON.sha
        end
    end

    local CommitFile: string = `{Directory}/commit.txt`
    local Listed: {string} = {}
    local ListOk, Result = pcall(listfiles, Directory)
    if ListOk and type(Result) == "table" then
        Listed = Result
    end

    local NewUser: boolean = not isfile(CommitFile) or #Listed < 4 or not isfile(`{Directory}/main.lua`)
    if Commit and (NewUser or ReadFile(CommitFile) ~= Commit) then
        local Tree = FetchJSON(`https://api.github.com/repos/{REPO}/git/trees/{Commit}?recursive=1`)
        local Updated = false
        if Tree and type(Tree.tree) == "table" then
            local AllOk = true
            for _, item in Tree.tree do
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

        if Updated then
            if WriteFileVerified(CommitFile, Commit) then
                warn(`[repvape] Successfully updated to {Commit}`)
            else
                warn(`[repvape] Updated to {Commit} but could not write commit.txt`)
            end
        else
            warn(`[repvape] Failed to update to {Commit}`)
        end
    end
end

local Main: string? = ReadFile(`{Directory}/main.lua`)
if not Main then
    warn(`[repvape] {Directory}/main.lua is missing`)
    return
end

return loadstring(Main, "main")(Options)
