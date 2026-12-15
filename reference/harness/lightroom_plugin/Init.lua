
local WORK_ROOT = "C:/c41ref"
local JOB_PATH = WORK_ROOT .. "/jobs/job.lua"
local LOG_PATH = WORK_ROOT .. "/plugin.log"
local RESULT_MARKER = "\n<<<C41_DONE>>>\n"
local LrApplication
local LrExportSession
local LrFileUtils
local LrTasks

local function writeFile(path, text)
  local ok, err = pcall(function()
    local f = assert(io.open(path, "w"))
    f:write(text)
    f:close()
  end)
  return ok, err
end

local function log(msg)
  pcall(function()
    local f = io.open(LOG_PATH, "a")
    if f then
      f:write(tostring(os.date("%Y-%m-%d %H:%M:%S")) .. " " .. tostring(msg) .. "\n")
      f:close()
    end
  end)
end

local initOk, initErr = pcall(function()
  LrApplication = import 'LrApplication'
  LrExportSession = import 'LrExportSession'
  LrFileUtils = import 'LrFileUtils'
  LrTasks = import 'LrTasks'
end)
log("plugin init imports=" .. tostring(initOk) .. " err=" .. tostring(initErr))

local function serialize(value, seen, indent)
  indent = indent or ""
  local valueType = type(value)
  if valueType == "table" then
    seen = seen or {}
    if seen[value] then return "<cycle>" end
    seen[value] = true
    local keys = {}
    for key in pairs(value) do keys[#keys + 1] = key end
    table.sort(keys, function(a, b) return tostring(a) < tostring(b) end)
    local parts = {}
    for _, key in ipairs(keys) do
      parts[#parts + 1] = indent .. "  [" .. serialize(key, seen, "") .. "] = " .. serialize(value[key], seen, indent .. "  ")
    end
    seen[value] = nil
    return "{\n" .. table.concat(parts, ",\n") .. "\n" .. indent .. "}"
  elseif valueType == "string" then
    return string.format("%q", value)
  elseif valueType == "number" or valueType == "boolean" then
    return tostring(value)
  elseif valueType == "nil" then
    return "nil"
  end
  return string.format("%q", tostring(value))
end

local function resultText(status, lines)
  local parts = { status }
  for _, line in ipairs(lines or {}) do parts[#parts + 1] = line end
  return table.concat(parts, "\n") .. RESULT_MARKER
end

local function failResult(resultPath, message)
  writeFile(resultPath, resultText("ERROR", { tostring(message) }))
end

local function processJob(job)
  local resultPath = job.result or (WORK_ROOT .. "/jobs/result.txt")
  log("job start " .. tostring(job.id))
  writeFile(resultPath, "RUNNING\n")

  local catalog = LrApplication.activeCatalog()
  local photo
  local ok, err = LrTasks.pcall(function()
    catalog:withWriteAccessDo("C41 import", function()
      photo = catalog:addPhoto(job.input)
    end, { timeout = 60 })
    if not photo then
      error("addPhoto returned nil for " .. tostring(job.input))
    end

    if job.develop and next(job.develop) ~= nil then
      catalog:withWriteAccessDo("C41 develop", function()
        photo:applyDevelopSettings(job.develop, "C41 reference", false)
      end, { timeout = 60 })
    end

    local settings = photo:getDevelopSettings()
    writeFile(resultPath, resultText("RUNNING", { "APPLIED" }))

    local exportSettings = job.export or {}
    local session = LrExportSession {
      photosToExport = { photo },
      exportSettings = exportSettings,
    }
    local paths = {}
    for _, rendition in session:renditions() do
      local rendered, pathOrMessage = rendition:waitForRender()
      if not rendered then
        error("render failed: " .. tostring(pathOrMessage))
      end
      paths[#paths + 1] = pathOrMessage
    end
    writeFile(resultPath, resultText("OK", {
      "PATHS",
      table.concat(paths, "\n"),
      "SETTINGS",
      serialize(settings),
    }))
    log("job ok " .. tostring(job.id))
  end)
  if not ok then
    log("job error: " .. tostring(err))
    failResult(resultPath, err)
  end
end

log("plugin init")
LrTasks.startAsyncTask(function()
  log("scheduler started")
  while true do
    if LrFileUtils.exists(JOB_PATH) == "file" then
      local ok, job = LrTasks.pcall(dofile, JOB_PATH)
      LrFileUtils.delete(JOB_PATH)
      if ok and type(job) == "table" then
        local ok2, err2 = LrTasks.pcall(processJob, job)
        if not ok2 then log("process error: " .. tostring(err2)) end
      else
        log("job parse failed: " .. tostring(job))
        local resultPath = WORK_ROOT .. "/jobs/result.txt"
        failResult(resultPath, "job parse failed: " .. tostring(job))
      end
    end
    LrTasks.sleep(0.5)
  end
end)