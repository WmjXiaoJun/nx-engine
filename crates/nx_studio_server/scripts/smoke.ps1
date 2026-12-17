#requires -Version 5.1
<#
  smoke.ps1 - contract smoke test for nx-studio-server (v2 + P2-1 persistence/diagnostics, mock path).

  MAIN server (must be a FRESH, persistence-enabled mock server with an ISOLATED state file so
  the default out/studio/project_state.json is never touched):
      cd engine
      .\target\debug\nx-studio-server.exe --port 4180 --fresh --state-file out/studio/verify/smoke-state.json
      # (equivalent: ... --port 4180 --state-file out/studio/verify/smoke-state.json   if the file is absent/old)
      powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\smoke.ps1 -Base http://127.0.0.1:4180 -EngineRoot . -StateFile out/studio/verify/smoke-state.json

  --fresh makes startup ignore + overwrite any previous smoke state; the script requires the
  main server to start at revision 0 / generation 0 / 0 checkpoints / usage 0.

  RESTART-RESUME section (always appended): the script itself starts/stops isolated servers
  on a free port (default 4188, --port <ResumePort>), with its own out-dir and state file in
  out/studio/verify/resume/ (cleaned at the start of the section), using target/debug/nx-studio-server.exe.
  It verifies: startup save -> prompt/apply -> checkpoint -> direct edit -> stop -> restart ->
  /api/scene revision+content, checkpoint, usage, log and model restored (generation reset to 0,
  undo/redo empty, resumed_on_start true) -> prompt guard uses generation 0 -> new cp-2 continues
  after cp-1 -> restore cp-1 after resume -> undo/redo -> corrupt state file -> fallback to
  --scene + persistence.load_failed + repair -> --fresh resets/overwrites -> --no-persist reads
  and writes nothing -> failing state path (a directory) does not break successful requests.
  The isolated servers are stopped at the end; logs stay in out/studio/verify/resume/.

  The script is ASCII-only (PowerShell 5.1 friendly), uses .NET HttpWebRequest
  so it can read non-2xx responses and binary PNG bodies, and leaves the
  main server at its initial revision (every apply / redo / restore is undone). It covers:
    * v0/P1: static files, media PNGs, 404/405/413, /api/state, /api/prompt
      (pending tool_call, no scene/log/revision change), /api/apply (revision+1,
      before/after/diff, outcome, scene_after.json), /api/undo, bad batches,
      atomic rollback, routing errors.
    * v2: GET /api/scene (full scene + history + checkpoints);
      expected_generation in /api/apply (accepted + stale -> 409 C_GENERATION,
      including a stale prompt batch rejected after undo made the revision
      match again); POST /api/redo (+ empty-stack 409 C_NO_REDO); POST
      /api/checkpoint (default/custom label, FIFO contract, no revision /
      generation / undo change); POST /api/restore (revision advances,
      generation advances, content restored, undoable, unknown id 404);
      GET /api/models + POST /api/model (mock/deepseek/*/local/* readiness,
      not-ready/unknown 409/404, no-op switch, state untouched); GET /api/usage
      (requests/attempts counted, tokens 0 for mock); resolution change via
      `set settings.width/height` (before re-rendered at the new size, diff
      same dimensions, undo back to 640x360).
    * P2-1: GET /api/persistence (enabled/path/exists/resumed_on_start/saved_at/note +
      state_version/save_count/last_*_error); GET /api/diagnostics (version/api/pid/uptime/
      build/scene/state_file/resumed/model/history incl. redo_depth/checkpoint_count/usage/
      timings/errors counters); /api/state.persistence exact 5-field summary + links; state
      file v1 content; auto-save on mutations/prompts; restart-resume; --fresh; corrupted
      file fallback; --no-persist; failed-save resilience.
#>
param(
  [string]$Base = 'http://127.0.0.1:4180',
  [string]$EngineRoot = '',
  [string]$StateFile = '',
  [int]$ResumePort = 4188,
  [string]$ServerExe = ''
)

$ErrorActionPreference = 'Stop'
$script:pass = 0
$script:fail = 0

if ($EngineRoot -eq '') {
  $EngineRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
} else {
  $EngineRoot = (Resolve-Path $EngineRoot).Path
}
if ($ServerExe -eq '') { $ServerExe = Join-Path $EngineRoot 'target\debug\nx-studio-server.exe' }

function Check {
  param([string]$Name, [bool]$Condition, [string]$Detail = '')
  if ($Condition) {
    $script:pass++
    Write-Output ("PASS  {0}" -f $Name)
  } else {
    $script:fail++
    Write-Output ("FAIL  {0}  {1}" -f $Name, $Detail)
  }
}

function Invoke-Studio {
  param(
    [string]$Method,
    [string]$Path,
    [string]$Body = $null,
    [byte[]]$RawBody = $null
  )
  $uri = "{0}{1}" -f $Base, $Path
  $request = [System.Net.HttpWebRequest]::Create($uri)
  $request.Method = $Method
  $request.Timeout = 180000
  $request.ReadWriteTimeout = 180000
  $request.AllowAutoRedirect = $false
  $request.KeepAlive = $false
  $request.Proxy = $null
  # Note: a [string] parameter with a $null default becomes '', so use
  # IsNullOrEmpty rather than $null -ne $Body.
  $bytes = $null
  if ($null -ne $RawBody) {
    $bytes = $RawBody
  } elseif (-not [string]::IsNullOrEmpty($Body)) {
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($Body)
  }
  if ($null -ne $bytes) {
    $request.ContentType = 'application/json'
    $request.ContentLength = $bytes.Length
    $stream = $request.GetRequestStream()
    $stream.Write($bytes, 0, $bytes.Length)
    $stream.Close()
  }
  $response = $null
  try {
    $response = $request.GetResponse()
  } catch [System.Net.WebException] {
    if ($_.Exception.Response) { $response = $_.Exception.Response } else { throw }
  }
  $status = [int]$response.StatusCode
  $headers = @{}
  foreach ($key in $response.Headers.AllKeys) {
    $headers[$key.ToLowerInvariant()] = $response.Headers[$key]
  }
  $buffer = New-Object System.IO.MemoryStream
  $stream = $response.GetResponseStream()
  $stream.CopyTo($buffer)
  $stream.Close()
  $response.Close()
  $bytes = $buffer.ToArray()
  $buffer.Close()
  $text = [System.Text.Encoding]::UTF8.GetString($bytes)
  $json = $null
  $trimmed = $text.TrimStart()
  if ($trimmed.StartsWith('{') -or $trimmed.StartsWith('[')) {
    try { $json = $text | ConvertFrom-Json } catch { $json = $null }
  }
  return [pscustomobject]@{
    Status = $status
    Headers = $headers
    Bytes = $bytes
    Text = $text
    Json = $json
  }
}

function Get-State {
  $res = Invoke-Studio -Method 'GET' -Path '/api/state'
  if ($res.Status -ne 200) { throw ("GET /api/state failed: HTTP {0} {1}" -f $res.Status, $res.Text) }
  return $res.Json
}

function Get-Json {
  param([string]$Path)
  $res = Invoke-Studio -Method 'GET' -Path $Path
  if ($res.Status -ne 200) { throw ("GET {0} failed: HTTP {1} {2}" -f $Path, $res.Status, $res.Text) }
  return $res.Json
}

function Find-LogEvent {
  param($State, [string]$Event)
  # Unary comma keeps a single match an array so `.Count` is always available.
  return ,@($State.log | Where-Object { $_.event -eq $Event })
}

function Get-Hash {
  param([byte[]]$Bytes)
  $sha = [System.Security.Cryptography.SHA256]::Create()
  try {
    return [System.BitConverter]::ToString($sha.ComputeHash($Bytes))
  } finally {
    $sha.Dispose()
  }
}

# Reads the PNG IHDR width/height (big-endian u32 at offsets 16/20).
function Get-PngDims {
  param([byte[]]$Bytes)
  if ($null -eq $Bytes -or $Bytes.Length -lt 24) { return $null }
  $w = ([int]$Bytes[16] * 16777216) + ([int]$Bytes[17] * 65536) + ([int]$Bytes[18] * 256) + [int]$Bytes[19]
  $h = ([int]$Bytes[20] * 16777216) + ([int]$Bytes[21] * 65536) + ([int]$Bytes[22] * 256) + [int]$Bytes[23]
  return @{ Width = $w; Height = $h }
}

# `@($null).Count` is 1 in PowerShell; count optional arrays safely.
function Count-Of {
  param($Value)
  if ($null -eq $Value) { return 0 }
  return @($Value).Count
}

function Write-SceneAfter {
  param([string]$Label, [scriptblock]$Predicate)
  if ($EngineRoot -eq '') { return }
  $sceneAfter = Get-Content (Join-Path $EngineRoot 'out/studio/scene_after.json') -Raw -Encoding UTF8 | ConvertFrom-Json
  Check $Label (& $Predicate $sceneAfter)
}

Write-Output ("== nx-studio-server smoke (v2) @ {0}" -f $Base)

# ---------------------------------------------------------------- static / media
$index = Invoke-Studio -Method 'GET' -Path '/'
Check 'GET / -> 200 html' ($index.Status -eq 200 -and $index.Headers['content-type'] -like 'text/html*') ("status=" + $index.Status)
Check 'index references app.js/style.css' ($index.Text -like '*app.js*' -and $index.Text -like '*style.css*')
Check 'GET / -> nosniff + no-store' ($index.Headers['x-content-type-options'] -eq 'nosniff' -and $index.Headers['cache-control'] -eq 'no-store')
$css = Invoke-Studio -Method 'GET' -Path '/style.css'
Check 'GET /style.css -> 200 css' ($css.Status -eq 200 -and $css.Headers['content-type'] -like 'text/css*')
$js = Invoke-Studio -Method 'GET' -Path '/app.js'
Check 'GET /app.js -> 200 js' ($js.Status -eq 200 -and $js.Headers['content-type'] -like 'text/javascript*')

$beforeImg = Invoke-Studio -Method 'GET' -Path '/files/before.png'
Check 'GET /files/before.png -> 200 image/png' ($beforeImg.Status -eq 200 -and $beforeImg.Headers['content-type'] -eq 'image/png' -and $beforeImg.Bytes.Length -gt 1000) ("status=" + $beforeImg.Status + " bytes=" + $beforeImg.Bytes.Length)
Check 'before.png has PNG signature' ($beforeImg.Bytes.Length -ge 8 -and $beforeImg.Bytes[0] -eq 0x89 -and $beforeImg.Bytes[1] -eq 0x50 -and $beforeImg.Bytes[2] -eq 0x4E -and $beforeImg.Bytes[3] -eq 0x47)
$afterImg = Invoke-Studio -Method 'GET' -Path '/files/after.png'
$diffImg = Invoke-Studio -Method 'GET' -Path '/files/diff.png'
Check 'GET /files/after.png + diff.png -> 200' ($afterImg.Status -eq 200 -and $diffImg.Status -eq 200 -and $afterImg.Bytes.Length -gt 1000 -and $diffImg.Bytes.Length -gt 1000)
Check 'media headers expose key/source/file' ($beforeImg.Headers['x-studio-media-key'] -eq 'before' -and $beforeImg.Headers['x-studio-media-source'] -eq 'nx_bevy_render' -and $beforeImg.Headers['x-studio-media-file'] -like '*before.png')
Check 'initial before/after PNGs are 640x360' ((Get-PngDims $beforeImg.Bytes).Width -eq 640 -and (Get-PngDims $beforeImg.Bytes).Height -eq 360 -and (Get-PngDims $afterImg.Bytes).Width -eq 640 -and (Get-PngDims $afterImg.Bytes).Height -eq 360)

$fresh = (Get-State).revision
Check 'test starts at revision 0 (restart the server between smoke runs)' ([int]$fresh -eq 0) ("revision=" + $fresh)

# ---------------------------------------------------------------- state contract
$s0 = Get-State
$rev0 = [int]$s0.revision
$gen0 = [int]$s0.generation
$logCount0 = @($s0.log).Count
$usageStart = Get-Json '/api/usage'
$promptCalls = 0
Check 'state.revision/generation are non-negative integers' ($rev0 -eq 0 -and $s0.generation -ne $null -and $gen0 -ge 0)
Check 'state.scene_summary has real scene facts' ($s0.scene_summary.entities -eq 5 -and $s0.scene_summary.materials -eq 3 -and $s0.scene_summary.hero -eq 'hero_cube')
Check 'state.scene_summary.light is the real sun' ($s0.scene_summary.light.id -eq 'sun' -and $s0.scene_summary.light.type -eq 'directional' -and [int]$s0.scene_summary.light.intensity -eq 10000 -and $s0.scene_summary.light.color[1] -eq 0.93)
Check 'state.scene_summary.resolution/active_camera' ($s0.scene_summary.resolution.width -eq 640 -and $s0.scene_summary.resolution.height -eq 360 -and $s0.scene_summary.active_camera -eq 'camera')
Check 'state.files are same-origin paths' ($s0.files.before -eq '/files/before.png' -and $s0.files.after -eq '/files/after.png' -and $s0.files.diff -eq '/files/diff.png')
Check 'state.model + server contract (v2)' ($s0.model.id -eq 'mock' -and $s0.model.provider -eq 'mock' -and $s0.model.mode -eq 'mock' -and $s0.server.contract -eq 'studio-v0' -and [int]$s0.server.api_version -eq 2 -and $s0.server.mode -eq 'engine')
Check 'state.can_undo/can_redo/undo_depth/undo_limit' ($s0.can_undo -eq $false -and $s0.can_redo -eq $false -and $s0.undo_depth -eq 0 -and [int]$s0.undo_limit -eq 128)
Check 'state.checkpoints/checkpoint_limit' ((Count-Of $s0.checkpoints) -eq 0 -and [int]$s0.checkpoint_limit -eq 64)
Check 'state.usage starts at zero' ([int]$s0.usage.requests -eq 0 -and [int]$s0.usage.attempts -eq 0 -and [int]$s0.usage.prompt_tokens -eq 0)
Check 'state.log has startup entries' (@($s0.log).Count -ge 3 -and (Find-LogEvent $s0 'studio.start').Count -eq 1 -and (Find-LogEvent $s0 'studio.mode').Count -eq 1 -and (Find-LogEvent $s0 'studio.models').Count -eq 1)

# ---------------------------------------------------------------- P2-1 persistence + diagnostics (main server)
# The main server is documented to run with: --fresh --state-file out/studio/verify/smoke-state.json
$pkeys = (@($s0.persistence.PSObject.Properties.Name | Sort-Object) -join ',')
Check 'state.persistence is the exact 5-field summary (enabled,path,resumed_on_start,saved_at,note)' ($pkeys -eq 'enabled,note,path,resumed_on_start,saved_at' -and $s0.persistence.enabled -eq $true -and $s0.persistence.resumed_on_start -eq $false -and $s0.persistence.saved_at -ne $null -and $s0.persistence.note.Length -gt 0)
Check 'state.links point at /api/persistence and /api/diagnostics' ($s0.links.persistence -eq '/api/persistence' -and $s0.links.diagnostics -eq '/api/diagnostics')
$pers0 = Get-Json '/api/persistence'
Check 'GET /api/persistence -> enabled, exists, resumed false, saved_at, note, state_version 1' ($pers0.enabled -eq $true -and $pers0.exists -eq $true -and $pers0.resumed_on_start -eq $false -and $pers0.saved_at -ne $null -and $pers0.note.Length -gt 0 -and [int]$pers0.state_version -eq 1 -and [int]$pers0.save_count -ge 1 -and $pers0.last_save_error -eq $null -and $pers0.last_load_error -eq $null -and $pers0.saved_at -eq $s0.persistence.saved_at)
if ($StateFile -ne '') {
  Check 'persistence.path ends with the -StateFile basename (isolated state file)' ($pers0.path -like ('*' + (Split-Path -Leaf $StateFile))) ("path=" + $pers0.path)
  $sfPath = if ([System.IO.Path]::IsPathRooted($StateFile)) { $StateFile } else { Join-Path $EngineRoot $StateFile }
  Check 'state file exists at -StateFile' (Test-Path $sfPath)
  $sf0 = Get-Content $sfPath -Raw -Encoding UTF8 | ConvertFrom-Json
  $sf0Events = @($sf0.log | ForEach-Object { $_.event })
  Check 'state file v1 at startup: state_version 1, saved_at, model mock, scene rev 0, no checkpoints, usage 0' ([int]$sf0.state_version -eq 1 -and $sf0.saved_at -eq $s0.persistence.saved_at -and $sf0.model_id -eq 'mock' -and [int]$sf0.scene.revision -eq 0 -and @($sf0.checkpoints).Count -eq 0 -and [int]$sf0.usage.requests -eq 0)
  Check 'state file startup log has studio.start + persistence.fresh (or persistence.start without --fresh)' (($sf0Events -contains 'persistence.fresh') -or ($sf0Events -contains 'persistence.start')) -and ($sf0Events -contains 'studio.start') -and ($sf0Events -notcontains 'persistence.resumed')
}
$d0 = Get-Json '/api/diagnostics'
Check 'GET /api/diagnostics -> version/api/pid/uptime/build/scene' ($d0.server_version -eq '0.1.0' -and [int]$d0.api_version -eq 2 -and [int]$d0.pid -gt 0 -and $d0.uptime_ms -ge 0 -and $d0.build.debug_assertions -ne $null -and @('debug', 'release') -contains $d0.build.profile -and $d0.scene.path -like '*minimal_scene.json' -and [int]$d0.scene.revision -eq 0 -and [int]$d0.scene.generation -eq 0 -and [int]$d0.scene.entities -eq 5 -and [int]$d0.scene.resolution.width -eq 640)
Check 'GET /api/diagnostics -> state_file/resumed/model/history/checkpoint_count/usage/timings/errors' ($d0.resumed_on_start -eq $false -and $d0.state_file.enabled -eq $true -and $d0.state_file.exists -eq $true -and $d0.state_file.resumed_on_start -eq $false -and $d0.state_file.path -eq $s0.persistence.path -and $d0.model.id -eq 'mock' -and $d0.model.provider -eq 'mock' -and $d0.model.status -eq 'ready' -and $d0.model.ready -eq $true -and [int]$d0.history.undo_depth -eq 0 -and [int]$d0.history.redo_depth -eq 0 -and $d0.history.can_undo -eq $false -and $d0.history.can_redo -eq $false -and [int]$d0.checkpoint_count -eq 0 -and [int]$d0.usage.requests -eq 0 -and @($d0.timings.PSObject.Properties.Name) -contains 'last_apply_ms' -and @($d0.timings.PSObject.Properties.Name) -contains 'last_undo_ms' -and @($d0.timings.PSObject.Properties.Name) -contains 'last_redo_ms' -and @($d0.timings.PSObject.Properties.Name) -contains 'last_restore_ms' -and [int]$d0.errors.total -eq 0 -and $d0.errors.last -eq $null -and $d0.persistence.enabled -eq $true -and $d0.persistence.exists -eq $true)
Check 'diagnostics contains no secret-like strings' (-not (($d0 | ConvertTo-Json -Depth 8 -Compress) -match 'sk-[A-Za-z0-9_-]{20,}'))

# ---------------------------------------------------------------- prompt (no scene state change)
$promptText = 'warm the key light, warm the ground, rename the red cube to Ember Cube'
$promptRes = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body (@{ text = $promptText } | ConvertTo-Json -Compress)
$p = $promptRes.Json
if ($promptRes.Status -eq 200) { $promptCalls++ }
Check 'POST /api/prompt -> 200' ($promptRes.Status -eq 200) ("status=" + $promptRes.Status + " " + $promptRes.Text)
Check 'prompt.tool_call is apply with a batch' ($p.tool_call.name -eq 'apply' -and $p.tool_call.arguments.batch.ops -ne $null)
$batch = $p.tool_call.arguments.batch
Check 'prompt batch: expected_revision + expected_generation match store, dry_run=false, 3 ops' ([int]$batch.expected_revision -eq $rev0 -and [int]$batch.expected_generation -eq $gen0 -and $batch.dry_run -eq $false -and @($batch.ops).Count -eq 3)
Check 'prompt.requires_review is true' ($p.requires_review -eq $true)
Check 'prompt.preview diff/changed/revision+generation' ($p.preview.revision_before -eq $rev0 -and $p.preview.revision_after -eq ($rev0 + 1) -and $p.preview.generation_before -eq $gen0 -and $p.preview.generation_after -eq ($gen0 + 1) -and @($p.preview.diff.changed_entities).Count -eq 2 -and @($p.preview.diff.changed_materials).Count -eq 1)
Check 'prompt.plan has 4 steps + assistant_message + timing' (@($p.plan).Count -eq 4 -and $p.assistant_message.Length -gt 0 -and $p.timing.plan_ms -ge 0)
Check 'prompt.model is the mock planner' ($p.model.id -eq 'mock' -and $p.model.provider -eq 'mock' -and $p.model.model -eq 'nx-studio-mock' -and [int]$p.attempts -eq 1)
$s1 = Get-State
Check 'prompt leaves revision/generation unchanged' ([int]$s1.revision -eq $rev0 -and [int]$s1.generation -eq $gen0)
Check 'prompt leaves log unchanged' (@($s1.log).Count -eq $logCount0)
Check 'prompt leaves can_undo unchanged' ($s1.can_undo -eq $false)
Check 'prompt increments usage requests/attempts only (mock tokens 0)' ([int]$s1.usage.requests -eq ([int]$usageStart.requests + 1) -and [int]$s1.usage.attempts -eq ([int]$usageStart.attempts + 1) -and [int]$s1.usage.prompt_tokens -eq 0)

# ---------------------------------------------------------------- apply
$applyBody = (@{ batch = $batch; prompt = $promptText } | ConvertTo-Json -Depth 12 -Compress)
$applyRes = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $applyBody
$a = $applyRes.Json
Check 'POST /api/apply -> 200' ($applyRes.Status -eq 200) ("status=" + $applyRes.Status + " " + $applyRes.Text)
Check 'apply outcome: apply, 3 ops, revision+1, generation+1' ($a.outcome.kind -eq 'apply' -and [int]$a.outcome.applied_ops -eq 3 -and [int]$a.outcome.revision_before -eq $rev0 -and [int]$a.outcome.revision_after -eq ($rev0 + 1) -and [int]$a.outcome.generation_before -eq $gen0 -and [int]$a.outcome.generation_after -eq ($gen0 + 1))
Check 'apply state: revision+1, generation+1, can_undo, undo_depth 1' ([int]$a.revision -eq ($rev0 + 1) -and [int]$a.generation -eq ($gen0 + 1) -and $a.can_undo -eq $true -and $a.can_redo -eq $false -and [int]$a.undo_depth -eq 1)
Check 'apply response has nested state copy identical to top-level state' ($a.state.revision -eq $a.revision -and $a.state.generation -eq $a.generation -and $a.state.log.Count -eq $a.log.Count -and $a.state.scene_summary.entities -eq 5)
Check 'apply diff reports changed entities/materials' (@($a.outcome.diff.changed_entities).Count -eq 2 -and @($a.outcome.diff.changed_materials).Count -eq 1)
Check 'apply light color/intensity updated in state' ($a.scene_summary.light.color[1] -eq 0.62 -and $a.scene_summary.light.color[2] -eq 0.3 -and [int]$a.scene_summary.light.intensity -eq 12000)
Check 'apply outcome has image_diff metrics + resolution flags' ($a.outcome.image_diff.total_pixels -eq 230400 -and $a.outcome.image_diff.changed_pixels -gt 0 -and $a.outcome.render_ms -gt 0 -and $a.outcome.image_diff.threshold -eq 8 -and $a.outcome.resolution_changed -eq $false -and $a.outcome.before_rendered -eq $false)
Check 'apply log entry appended with ops/apply_ms/render_ms/generation' ((Find-LogEvent $a 'apply').Count -ge 1 -and @($a.log).Count -eq ($logCount0 + 1) -and $a.log[-1].generation -eq ($gen0 + 1))
Check 'apply outcome.artifacts lists the three PNGs + scene_after.json' ($a.outcome.artifacts.before -like '*before.png' -and $a.outcome.artifacts.after -like '*after.png' -and $a.outcome.artifacts.diff -like '*diff.png' -and $a.outcome.artifacts.scene_after -like '*scene_after.json')

$beforeAfter = Invoke-Studio -Method 'GET' -Path '/files/before.png'
$afterAfter = Invoke-Studio -Method 'GET' -Path '/files/after.png'
$diffAfter = Invoke-Studio -Method 'GET' -Path '/files/diff.png'
Check 'GET /files/* after apply -> 200' ($beforeAfter.Status -eq 200 -and $afterAfter.Status -eq 200 -and $diffAfter.Status -eq 200 -and $diffAfter.Bytes.Length -gt 1000)
Check 'before/after are distinct images' ((Get-Hash $beforeAfter.Bytes) -ne (Get-Hash $afterAfter.Bytes))

Write-SceneAfter 'scene_after.json: revision advanced + hero renamed' { param($sa) ([int]$sa.revision -eq ($rev0 + 1) -and $sa.entities.hero_cube.name -eq 'Ember Cube') }
Write-SceneAfter 'scene_after.json: sun light + ground material committed' { param($sa) ($sa.entities.sun.light.color[1] -eq 0.62 -and [int]$sa.entities.sun.light.intensity -eq 12000 -and $sa.materials.ground.base_color[0] -eq 0.3) }

# ---------------------------------------------------------------- prompt at revision 1
$p2Res = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body '{"text":"make it warm again"}'
$p2 = $p2Res.Json
if ($p2Res.Status -eq 200) { $promptCalls++ }
Check 'prompt at rev+1 -> expected_revision + expected_generation follow the store' ($p2Res.Status -eq 200 -and [int]$p2.tool_call.arguments.batch.expected_revision -eq ($rev0 + 1) -and [int]$p2.tool_call.arguments.batch.expected_generation -eq ($gen0 + 1) -and [int]$p2.preview.revision_before -eq ($rev0 + 1) -and [int]$p2.preview.revision_after -eq ($rev0 + 2) -and [int]$p2.preview.generation_before -eq ($gen0 + 1) -and [int]$p2.preview.generation_after -eq ($gen0 + 2))
$s2 = Get-State
Check 'second prompt still changes nothing (scene/log/revision)' ([int]$s2.revision -eq ($rev0 + 1) -and [int]$s2.generation -eq ($gen0 + 1) -and @($s2.log).Count -eq ($logCount0 + 1))

# ---------------------------------------------------------------- undo
$undoRes = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
$u = $undoRes.Json
Check 'POST /api/undo -> 200' ($undoRes.Status -eq 200) ("status=" + $undoRes.Status + " " + $undoRes.Text)
Check 'undo: revision back, generation+1, undo_depth 0, can_undo false, can_redo true' ([int]$u.revision -eq $rev0 -and [int]$u.outcome.revision_before -eq ($rev0 + 1) -and [int]$u.outcome.revision_after -eq $rev0 -and [int]$u.outcome.generation_before -eq ($gen0 + 1) -and [int]$u.outcome.generation_after -eq ($gen0 + 2) -and [int]$u.generation -eq ($gen0 + 2) -and $u.can_undo -eq $false -and $u.can_redo -eq $true -and [int]$u.undo_depth -eq 0)
Check 'undo restores light color/intensity' ($u.scene_summary.light.color[1] -eq 0.93 -and $u.scene_summary.light.color[2] -eq 0.84 -and [int]$u.scene_summary.light.intensity -eq 10000)
Check 'undo outcome has semantic diff + image_diff + undo_ms + generation' (@($u.outcome.diff.changed_entities).Count -eq 2 -and $u.outcome.image_diff.changed_pixels -gt 0 -and $u.outcome.undo_ms -gt 0 -and [int]$u.outcome.generation_after -eq ($gen0 + 2))
Check 'undo log entry appended' ((Find-LogEvent $u 'undo').Count -ge 1 -and @($u.log).Count -eq ($logCount0 + 2))
$beforeUndo = Invoke-Studio -Method 'GET' -Path '/files/before.png'
$afterUndo = Invoke-Studio -Method 'GET' -Path '/files/after.png'
Check 'undo refreshes artifacts: after == before == restored scene' ($beforeUndo.Status -eq 200 -and $afterUndo.Status -eq 200 -and (Get-Hash $beforeUndo.Bytes) -eq (Get-Hash $afterUndo.Bytes))
Write-SceneAfter 'scene_after.json back to rev0 + original names/values' { param($sa) ([int]$sa.revision -eq $rev0 -and $sa.entities.hero_cube.name -eq 'Hero Cube' -and $sa.entities.sun.light.color[1] -eq 0.93) }

# diagnostics after undo: redo_depth becomes 1, last_undo_ms recorded
$dUndo = Get-Json '/api/diagnostics'
Check 'diagnostics after undo: redo_depth 1, undo_depth 0, can_redo true, last_undo_ms + last_apply_ms set' ([int]$dUndo.history.redo_depth -eq 1 -and [int]$dUndo.history.undo_depth -eq 0 -and $dUndo.history.can_undo -eq $false -and $dUndo.history.can_redo -eq $true -and $dUndo.timings.last_undo_ms -ne $null -and $dUndo.timings.last_apply_ms -ne $null -and [int]$dUndo.scene.revision -eq $rev0 -and [int]$dUndo.scene.generation -eq ($gen0 + 2))
# empty undo stack
$undoEmpty = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
Check 'undo on empty stack -> 409 C_NO_UNDO + current_revision/generation' ($undoEmpty.Status -eq 409 -and $undoEmpty.Json.code -eq 'C_NO_UNDO' -and [int]$undoEmpty.Json.current_revision -eq $rev0 -and [int]$undoEmpty.Json.current_generation -eq ($gen0 + 2))
$dErr = Get-Json '/api/diagnostics'
Check 'diagnostics records last error (409 C_NO_UNDO); the error leaves the audit log unchanged' ($dErr.errors.total -ge 1 -and $dErr.errors.last.code -eq 'C_NO_UNDO' -and [int]$dErr.errors.last.status -eq 409 -and @((Get-State).log).Count -eq ($logCount0 + 2))

# ---------------------------------------------------------------- bad batches: state unchanged
$stateBeforeBad = Get-State
$badCases = @(
  @{ Name = 'unknown op -> 400 C_PARSE + op_index'; Body = '{"ops":[{"op":"nope","id":"x"}]}'; Status = 400; Code = 'C_PARSE'; OpIndex = 0 },
  @{ Name = 'unknown op field -> 400 C_PARSE'; Body = '{"ops":[{"op":"rename","id":"hero_cube","name":"x","extra":1}]}'; Status = 400; Code = 'C_PARSE'; OpIndex = 0 },
  @{ Name = 'ops not array -> 400 C_PARSE'; Body = '{"ops":"nope"}'; Status = 400; Code = 'C_PARSE'; OpIndex = $null },
  @{ Name = 'mixed batch/ops -> 400 E_BAD_REQUEST'; Body = '{"batch":{"ops":[]},"ops":[]}'; Status = 400; Code = 'E_BAD_REQUEST'; OpIndex = $null },
  @{ Name = 'mixed batch/expected_generation -> 400 E_BAD_REQUEST'; Body = '{"batch":{"ops":[]},"expected_generation":0}'; Status = 400; Code = 'E_BAD_REQUEST'; OpIndex = $null },
  @{ Name = 'bad expected_generation type -> 400 C_PARSE'; Body = '{"ops":[],"expected_generation":"0"}'; Status = 400; Code = 'C_PARSE'; OpIndex = $null },
  @{ Name = 'dry_run true -> 400 E_DRY_RUN'; Body = '{"ops":[],"dry_run":true}'; Status = 400; Code = 'E_DRY_RUN'; OpIndex = $null },
  @{ Name = 'stale revision -> 409 C_REVISION'; Body = ('{"batch":{"expected_revision":99,"expected_generation":' + ($gen0 + 2) + ',"ops":[{"op":"rename","id":"hero_cube","name":"Nope"}]}}'); Status = 409; Code = 'C_REVISION'; OpIndex = $null },
  @{ Name = 'stale generation -> 409 C_GENERATION'; Body = ('{"ops":[{"op":"rename","id":"hero_cube","name":"Nope"}],"expected_revision":' + $rev0 + ',"expected_generation":99}'); Status = 409; Code = 'C_GENERATION'; OpIndex = $null },
  @{ Name = 'missing entity -> 422 C_MISSING + op_index'; Body = '{"ops":[{"op":"delete","id":"ghost"}]}'; Status = 422; Code = 'C_MISSING'; OpIndex = 0 },
  @{ Name = 'empty rename -> 422 C_VALIDATION + details'; Body = '{"ops":[{"op":"rename","id":"hero_cube","name":""}]}'; Status = 422; Code = 'C_VALIDATION'; OpIndex = $null },
  @{ Name = 'set revision -> 422 C_FORBIDDEN_PATH'; Body = '{"ops":[{"op":"set","path":"revision","value":9}]}'; Status = 422; Code = 'C_FORBIDDEN_PATH'; OpIndex = 0 },
  @{ Name = 'set generation -> 422 C_PATH_NOT_FOUND (store-local, not a scene field)'; Body = '{"ops":[{"op":"set","path":"generation","value":9}]}'; Status = 422; Code = 'C_PATH_NOT_FOUND'; OpIndex = 0 },
  @{ Name = 'bad JSON -> 400 E_BAD_JSON'; Body = '{not json'; Status = 400; Code = 'E_BAD_JSON'; OpIndex = $null },
  @{ Name = 'missing body -> 400 C_PARSE'; Body = ''; Status = 400; Code = 'C_PARSE'; OpIndex = $null }
)
foreach ($case in $badCases) {
  $res = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $case.Body
  $ok = ($res.Status -eq $case.Status -and $res.Json.code -eq $case.Code -and $res.Json.error -is [string])
  if ($case.OpIndex -ne $null) { $ok = $ok -and ([int]$res.Json.op_index -eq [int]$case.OpIndex) }
  if ($case.Code -eq 'C_VALIDATION') { $ok = $ok -and (@($res.Json.details).Count -ge 1) }
  if ($case.Code -eq 'C_REVISION' -or $case.Code -eq 'C_GENERATION') { $ok = $ok -and ([int]$res.Json.current_revision -eq $rev0 -and [int]$res.Json.current_generation -eq ($gen0 + 2)) }
  if ($case.Code -eq 'C_GENERATION') { $ok = $ok -and ($res.Json.path -eq 'expected_generation') }
  Check ("apply " + $case.Name) $ok ("status=" + $res.Status + " body=" + $res.Text)
}

# atomic rollback: op 0 valid, op 1 fails -> nothing committed
$atomicBody = '{"ops":[{"op":"rename","id":"hero_cube","name":"Atomic Probe"},{"op":"delete","id":"ghost"}]}'
$atomic = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $atomicBody
Check 'mid-batch failure -> 422 C_MISSING op_index=1' ($atomic.Status -eq 422 -and $atomic.Json.code -eq 'C_MISSING' -and [int]$atomic.Json.op_index -eq 1)
$stateAfterBad = Get-State
Check 'all rejected batches leave state/log/undo/usage untouched' ([int]$stateAfterBad.revision -eq [int]$stateBeforeBad.revision -and [int]$stateAfterBad.generation -eq [int]$stateBeforeBad.generation -and @($stateAfterBad.log).Count -eq @($stateBeforeBad.log).Count -and $stateAfterBad.can_undo -eq $false -and [int]$stateAfterBad.usage.requests -eq [int]$stateBeforeBad.usage.requests)
Write-SceneAfter 'mid-batch failure did not touch scene_after.json' { param($sa) ($sa.entities.hero_cube.name -eq 'Hero Cube' -and [int]$sa.revision -eq $rev0) }

# ---------------------------------------------------------------- routing errors
$e405a = Invoke-Studio -Method 'GET' -Path '/api/apply'
Check 'GET /api/apply -> 405 + Allow: POST' ($e405a.Status -eq 405 -and $e405a.Json.code -eq 'E_METHOD_NOT_ALLOWED' -and $e405a.Headers['allow'] -eq 'POST')
$e405b = Invoke-Studio -Method 'POST' -Path '/' -Body '{}'
Check 'POST / -> 405 + Allow: GET' ($e405b.Status -eq 405 -and $e405b.Headers['allow'] -eq 'GET')
$e405c = Invoke-Studio -Method 'POST' -Path '/files/before.png' -Body '{}'
Check 'POST /files/before.png -> 405 + Allow: GET' ($e405c.Status -eq 405 -and $e405c.Headers['allow'] -eq 'GET')
$options = Invoke-Studio -Method 'OPTIONS' -Path '/api/state'
Check 'OPTIONS /api/state -> 405' ($options.Status -eq 405 -and $options.Json.code -eq 'E_METHOD_NOT_ALLOWED')
$e404a = Invoke-Studio -Method 'GET' -Path '/server.mjs'
Check 'GET /server.mjs -> 404 JSON' ($e404a.Status -eq 404 -and $e404a.Json.code -eq 'E_NOT_FOUND')
$e404b = Invoke-Studio -Method 'GET' -Path '/files/nope.png'
Check 'GET /files/nope.png -> 404 JSON' ($e404b.Status -eq 404 -and $e404b.Json.code -eq 'E_NOT_FOUND')
$e404c = Invoke-Studio -Method 'GET' -Path '/api/nope'
Check 'GET /api/nope -> 404 JSON' ($e404c.Status -eq 404 -and $e404c.Json.code -eq 'E_NOT_FOUND')
$e404d = Invoke-Studio -Method 'GET' -Path '/files/../server.mjs'
Check 'GET /files/../server.mjs -> 404 JSON' ($e404d.Status -eq 404 -and $e404d.Json.code -eq 'E_NOT_FOUND')
$e400b = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body '{"text":"hi","extra":1}'
Check 'prompt unknown field -> 400 E_BAD_REQUEST' ($e400b.Status -eq 400 -and $e400b.Json.code -eq 'E_BAD_REQUEST')

# v2 method guards
foreach ($case in @(
  @{ Method = 'GET'; Path = '/api/redo'; Body = $null; Allow = 'POST' },
  @{ Method = 'GET'; Path = '/api/checkpoint'; Body = $null; Allow = 'POST' },
  @{ Method = 'GET'; Path = '/api/restore'; Body = $null; Allow = 'POST' },
  @{ Method = 'GET'; Path = '/api/model'; Body = $null; Allow = 'POST' },
  @{ Method = 'POST'; Path = '/api/scene'; Body = '{}'; Allow = 'GET' },
  @{ Method = 'POST'; Path = '/api/models'; Body = '{}'; Allow = 'GET' },
  @{ Method = 'POST'; Path = '/api/usage'; Body = '{}'; Allow = 'GET' },
  @{ Method = 'POST'; Path = '/api/persistence'; Body = '{}'; Allow = 'GET' },
  @{ Method = 'POST'; Path = '/api/diagnostics'; Body = '{}'; Allow = 'GET' },
  @{ Method = 'POST'; Path = '/api/state'; Body = '{}'; Allow = 'GET' }
)) {
  $res = Invoke-Studio -Method $case.Method -Path $case.Path -Body $case.Body
  Check ("{0} {1} -> 405 + Allow: {2}" -f $case.Method, $case.Path, $case.Allow) ($res.Status -eq 405 -and $res.Json.code -eq 'E_METHOD_NOT_ALLOWED' -and $res.Headers['allow'] -eq $case.Allow)
}

# 413 body limit (70 KiB > 64 KiB)
$big = [System.Text.Encoding]::UTF8.GetBytes('{"text":"' + ('a' * 70000) + '"}')
$e413 = Invoke-Studio -Method 'POST' -Path '/api/prompt' -RawBody $big
Check 'oversized prompt body -> 413 E_BODY_TOO_LARGE' ($e413.Status -eq 413 -and $e413.Json.code -eq 'E_BODY_TOO_LARGE') ("status=" + $e413.Status)
$e413b = Invoke-Studio -Method 'POST' -Path '/api/model' -RawBody $big
Check 'oversized model body -> 413 E_BODY_TOO_LARGE' ($e413b.Status -eq 413 -and $e413b.Json.code -eq 'E_BODY_TOO_LARGE')

# ================================================================ v2 endpoints
Write-Output '--- v2: scene / generation CAS / redo / checkpoint / restore / models / usage / resolution'

$rev = $rev0
$gen = $gen0 + 2
$logCount = $logCount0 + 2
$cp1Rev = -1
$cp1Gen = -1

# ---- GET /api/scene at the restored rev0 (redo stack holds rev1)
$sc0 = Get-Json '/api/scene'
Check 'GET /api/scene -> revision/generation/scene/history/checkpoints' ($sc0.revision -eq $rev -and $sc0.generation -eq $gen -and $sc0.scene.revision -eq $rev -and $sc0.scene.settings.width -eq 640 -and $sc0.scene.settings.height -eq 360 -and $sc0.scene.entities.PSObject.Properties.Name.Count -eq 5 -and $sc0.scene.entities.hero_cube.name -eq 'Hero Cube' -and $sc0.history.can_undo -eq $false -and $sc0.history.can_redo -eq $true -and $sc0.history.undo_depth -eq 0 -and @($sc0.checkpoints).Count -eq 0)

# ---- checkpoint with an empty body (default label) at rev0
$cp1Res = Invoke-Studio -Method 'POST' -Path '/api/checkpoint' -Body ''
$cp1 = $cp1Res.Json
Check 'POST /api/checkpoint (empty body) -> 201 cp-1 with default label' ($cp1Res.Status -eq 201 -and $cp1.checkpoint.id -eq 'cp-1' -and $cp1.checkpoint.label -like ("rev $rev*gen $gen") -and [int]$cp1.checkpoint.revision -eq $rev -and [int]$cp1.checkpoint.generation -eq $gen)
Check 'checkpoint does not change revision/generation/undo, returns state + checkpoint' ([int]$cp1.revision -eq $rev -and [int]$cp1.generation -eq $gen -and $cp1.can_undo -eq $false -and $cp1.can_redo -eq $true -and $cp1.state.revision -eq $rev -and @($cp1.state.checkpoints).Count -eq 1 -and @($cp1.state.checkpoints)[0].id -eq 'cp-1' -and $cp1.log[-1].event -eq 'checkpoint')
$logCount += 1
$cp1Rev = [int]$cp1.checkpoint.revision
$cp1Gen = [int]$cp1.checkpoint.generation

# ---- prompt batch stale-generation proof: apply, undo (revision matches again), resubmit -> C_GENERATION
$p3Res = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body '{"text":"warm once more for the stale CAS check"}'
$p3 = $p3Res.Json
if ($p3Res.Status -eq 200) { $promptCalls++ }
$batch3 = $p3.tool_call.arguments.batch
Check 'prompt at rev0/gen+2 -> batch guards revision+generation' ($p3Res.Status -eq 200 -and [int]$batch3.expected_revision -eq $rev -and [int]$batch3.expected_generation -eq $gen)
$ap3Res = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body (@{ batch = $batch3; prompt = 'stale CAS check' } | ConvertTo-Json -Depth 12 -Compress)
$ap3 = $ap3Res.Json
Check 'apply prompt batch -> 200, revision+1, generation+1, redo stack cleared' ($ap3Res.Status -eq 200 -and [int]$ap3.revision -eq ($rev + 1) -and [int]$ap3.generation -eq ($gen + 1) -and $ap3.can_redo -eq $false)
$rev += 1; $gen += 1; $logCount += 1
$un3Res = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
$un3 = $un3Res.Json
Check 'undo -> revision back to rev0, generation+1, redo available again' ($un3Res.Status -eq 200 -and [int]$un3.revision -eq $rev0 -and [int]$un3.generation -eq ($gen + 1) -and $un3.can_redo -eq $true)
$rev = $rev0; $gen += 1; $logCount += 1
$staleRes = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body (@{ batch = $batch3; prompt = 'stale batch' } | ConvertTo-Json -Depth 12 -Compress)
Check 'stale prompt batch after undo -> 409 C_GENERATION (revision matches, generation does not)' ($staleRes.Status -eq 409 -and $staleRes.Json.code -eq 'C_GENERATION' -and $staleRes.Json.path -eq 'expected_generation' -and [int]$staleRes.Json.current_revision -eq $rev -and [int]$staleRes.Json.current_generation -eq $gen)
$staleState = Get-State
Check 'stale batch did not change state/log/undo' ([int]$staleState.revision -eq $rev -and [int]$staleState.generation -eq $gen -and @($staleState.log).Count -eq $logCount -and $staleState.can_undo -eq $false -and $staleState.can_redo -eq $true)

# ---- redo: re-applies the undone warm batch
$redo1Res = Invoke-Studio -Method 'POST' -Path '/api/redo' -Body '{}'
$r1 = $redo1Res.Json
Check 'POST /api/redo -> 200: restores undone rev1, generation+1, redo empty' ($redo1Res.Status -eq 200 -and [int]$r1.revision -eq ($rev + 1) -and $r1.outcome.kind -eq 'redo' -and [int]$r1.outcome.revision_before -eq $rev -and [int]$r1.outcome.revision_after -eq ($rev + 1) -and [int]$r1.outcome.generation_before -eq $gen -and [int]$r1.outcome.generation_after -eq ($gen + 1) -and $r1.can_redo -eq $false -and $r1.can_undo -eq $true -and [int]$r1.undo_depth -eq 1)
Check 'redo content: warm light restored (0.62/12000), image_diff delta present' ($r1.scene_summary.light.color[1] -eq 0.62 -and [int]$r1.scene_summary.light.intensity -eq 12000 -and $r1.outcome.image_diff.changed_pixels -gt 0 -and $r1.outcome.redo_ms -gt 0)
$rev += 1; $gen += 1; $logCount += 1
Check 'redo log entry appended' ((Find-LogEvent $r1 'redo').Count -ge 1 -and @($r1.log).Count -eq $logCount)
$beforeRedo = Invoke-Studio -Method 'GET' -Path '/files/before.png'
$afterRedo = Invoke-Studio -Method 'GET' -Path '/files/after.png'
Check 'redo refreshes artifacts: before == after == re-applied scene (640x360)' ($beforeRedo.Status -eq 200 -and $afterRedo.Status -eq 200 -and (Get-Hash $beforeRedo.Bytes) -eq (Get-Hash $afterRedo.Bytes) -and (Get-PngDims $afterRedo.Bytes).Width -eq 640 -and (Get-PngDims $afterRedo.Bytes).Height -eq 360)
Write-SceneAfter 'scene_after.json after redo: rev1 warm scene' { param($sa) ([int]$sa.revision -eq $rev -and $sa.entities.hero_cube.name -eq 'Ember Cube' -and $sa.entities.sun.light.color[1] -eq 0.62) }

$dRedo = Get-Json '/api/diagnostics'
Check 'diagnostics after redo: redo_depth 0, undo_depth 1, last_redo_ms set, checkpoint_count 1' ([int]$dRedo.history.redo_depth -eq 0 -and [int]$dRedo.history.undo_depth -eq 1 -and $dRedo.history.can_redo -eq $false -and $dRedo.history.can_undo -eq $true -and $dRedo.timings.last_redo_ms -ne $null -and [int]$dRedo.checkpoint_count -eq 1 -and [int]$dRedo.scene.revision -eq $rev -and [int]$dRedo.scene.generation -eq $gen)

# ---- redo on an empty stack
$redoEmpty = Invoke-Studio -Method 'POST' -Path '/api/redo' -Body '{}'
Check 'redo on empty stack -> 409 C_NO_REDO + current_revision/generation' ($redoEmpty.Status -eq 409 -and $redoEmpty.Json.code -eq 'C_NO_REDO' -and [int]$redoEmpty.Json.current_revision -eq $rev -and [int]$redoEmpty.Json.current_generation -eq $gen)
Check 'empty redo stack leaves log unchanged' (@((Get-State).log).Count -eq $logCount)

# ---- checkpoint cp-2 (custom label) at rev1
$cp2Res = Invoke-Studio -Method 'POST' -Path '/api/checkpoint' -Body '{"label":"before-direct-edit"}'
$cp2 = $cp2Res.Json
Check 'POST /api/checkpoint {label} -> 201 cp-2 with custom label' ($cp2Res.Status -eq 201 -and $cp2.checkpoint.id -eq 'cp-2' -and $cp2.checkpoint.label -eq 'before-direct-edit' -and [int]$cp2.checkpoint.revision -eq $rev -and [int]$cp2.checkpoint.generation -eq $gen)
Check 'checkpoints list keeps cp-1 and adds cp-2; revision/generation unchanged' (@($cp2.state.checkpoints).Count -eq 2 -and @($cp2.state.checkpoints)[0].id -eq 'cp-1' -and [int]$cp2.revision -eq $rev -and [int]$cp2.generation -eq $gen)
$logCount += 1

# ---- direct edit ops (no prompt): rename + set_transform with expected_revision + expected_generation
$directBody = (@{ ops = @(@{ op = 'rename'; id = 'hero_cube'; name = 'Manual Cube' }, @{ op = 'set_transform'; id = 'hero_cube'; translation = @(0.5, 0.8, 0.0) }); expected_revision = $rev; expected_generation = $gen; prompt = 'direct edit' } | ConvertTo-Json -Depth 12 -Compress)
$directRes = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $directBody
$de = $directRes.Json
Check 'POST /api/apply direct ops (expected_generation) -> 200, revision+1, generation+1' ($directRes.Status -eq 200 -and [int]$de.revision -eq ($rev + 1) -and [int]$de.generation -eq ($gen + 1) -and $de.outcome.kind -eq 'apply' -and [int]$de.outcome.applied_ops -eq 2 -and [int]$de.outcome.generation_before -eq $gen -and [int]$de.outcome.generation_after -eq ($gen + 1))
Check 'direct edit outcome: hero_cube changed, visual delta > 0, before reused (same dims)' ((Count-Of $de.outcome.diff.changed_entities) -eq 1 -and $de.outcome.diff.changed_entities -contains 'hero_cube' -and $de.outcome.image_diff.changed_pixels -gt 0 -and $de.outcome.resolution_changed -eq $false -and $de.outcome.before_rendered -eq $false)
Check 'direct edit log entry carries prompt + generation; light still warm' ($de.log[-1].event -eq 'apply' -and $de.log[-1].prompt -eq 'direct edit' -and $de.log[-1].generation -eq ($gen + 1) -and $de.scene_summary.light.color[1] -eq 0.62 -and (Find-LogEvent $de 'apply').Count -ge 1)
$rev += 1; $gen += 1; $logCount += 1
$scDirect = Get-Json '/api/scene'
Check 'GET /api/scene reflects direct edit: hero Manual Cube, translation [0.5,0.8,0], 2 checkpoints' ($scDirect.scene.entities.hero_cube.name -eq 'Manual Cube' -and $scDirect.scene.entities.hero_cube.transform.translation[0] -eq 0.5 -and $scDirect.scene.entities.hero_cube.transform.translation[1] -eq 0.8 -and [int]$scDirect.scene.entities.hero_cube.transform.translation[2] -eq 0 -and [int]$scDirect.revision -eq $rev -and [int]$scDirect.generation -eq $gen -and @($scDirect.checkpoints).Count -eq 2 -and $scDirect.history.can_undo -eq $true -and $scDirect.history.can_redo -eq $false -and [int]$scDirect.history.undo_depth -eq 2)
Write-SceneAfter 'scene_after.json after direct edit: Manual Cube + moved' { param($sa) ([int]$sa.revision -eq $rev -and $sa.entities.hero_cube.name -eq 'Manual Cube' -and $sa.entities.hero_cube.transform.translation[1] -eq 0.8) }

# ---- checkpoint cp-3 at rev2
$cp3Res = Invoke-Studio -Method 'POST' -Path '/api/checkpoint' -Body '{"label":"after-direct-edit"}'
$cp3 = $cp3Res.Json
Check 'POST /api/checkpoint -> 201 cp-3; checkpoints [cp-1, cp-2, cp-3]' ($cp3Res.Status -eq 201 -and $cp3.checkpoint.id -eq 'cp-3' -and @($cp3.state.checkpoints).Count -eq 3 -and @($cp3.state.checkpoints)[1].id -eq 'cp-2' -and @($cp3.state.checkpoints)[2].id -eq 'cp-3' -and [int]$cp3.revision -eq $rev -and [int]$cp3.generation -eq $gen)
$logCount += 1

# ---- expected_generation conflict on direct apply
$conflictBody = (@{ ops = @(@{ op = 'rename'; id = 'hero_cube'; name = 'Stale Gen' }); expected_revision = $rev; expected_generation = ($gen - 1) } | ConvertTo-Json -Depth 8 -Compress)
$conflictRes = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $conflictBody
$cg = $conflictRes.Json
Check 'stale expected_generation (revision matches) -> 409 C_GENERATION + current_generation' ($conflictRes.Status -eq 409 -and $cg.code -eq 'C_GENERATION' -and $cg.path -eq 'expected_generation' -and [int]$cg.current_revision -eq $rev -and [int]$cg.current_generation -eq $gen)
$cgState = Get-State
Check 'generation conflict leaves state/log/undo unchanged' ([int]$cgState.revision -eq $rev -and [int]$cgState.generation -eq $gen -and @($cgState.log).Count -eq $logCount -and $cgState.scene_summary.hero -eq 'hero_cube' -and (Get-Json '/api/scene').scene.entities.hero_cube.name -eq 'Manual Cube')

# ---- restore cp-1: content back to the rev0 original, revision advances (current+1), generation+1, undoable
$restore1Res = Invoke-Studio -Method 'POST' -Path '/api/restore' -Body '{"id":"cp-1"}'
$rs = $restore1Res.Json
Check 'POST /api/restore cp-1 -> 200: revision advances to current+1, generation+1, undoable, redo cleared' ($restore1Res.Status -eq 200 -and $rs.outcome.kind -eq 'restore' -and [int]$rs.outcome.revision_before -eq $rev -and [int]$rs.outcome.revision_after -eq ($rev + 1) -and [int]$rs.outcome.generation_before -eq $gen -and [int]$rs.outcome.generation_after -eq ($gen + 1) -and [int]$rs.revision -eq ($rev + 1) -and [int]$rs.generation -eq ($gen + 1) -and $rs.can_undo -eq $true -and $rs.can_redo -eq $false -and [int]$rs.undo_depth -eq 3 -and $rs.state.revision -eq ($rev + 1))
Check 'restore outcome names the checkpoint + advances revision (not cp-1 revision)' ($rs.outcome.checkpoint.id -eq 'cp-1' -and [int]$rs.outcome.checkpoint.revision -eq $cp1Rev -and [int]$rs.outcome.checkpoint.generation -eq $cp1Gen -and [int]$rs.outcome.checkpoint.revision -lt [int]$rs.outcome.revision_after -and $rs.outcome.resolution_changed -eq $false -and $rs.outcome.before_rendered -eq $false -and $rs.outcome.image_diff.changed_pixels -gt 0)
Check 'restore content: original scene (Hero Cube, sun 0.93/10000, ground base 0.22), diff back' ($rs.scene_summary.light.color[1] -eq 0.93 -and [int]$rs.scene_summary.light.intensity -eq 10000 -and $rs.outcome.diff.changed_entities -contains 'hero_cube' -and $rs.outcome.diff.changed_entities -contains 'sun' -and $rs.outcome.diff.changed_materials -contains 'ground')
$rev += 1; $gen += 1; $logCount += 1
Check 'restore log entry appended with checkpoint id' ((Find-LogEvent $rs 'restore').Count -eq 1 -and $rs.log[-1].checkpoint -eq 'cp-1' -and @($rs.log).Count -eq $logCount)
$scRestore = Get-Json '/api/scene'
Check 'GET /api/scene after restore: Hero Cube at original transform, checkpoints unchanged' ($scRestore.scene.entities.hero_cube.name -eq 'Hero Cube' -and $scRestore.scene.entities.hero_cube.transform.translation[1] -eq 0.75 -and [int]$scRestore.scene.entities.hero_cube.transform.translation[0] -eq 0 -and @($scRestore.checkpoints).Count -eq 3 -and [int]$scRestore.checkpoints[0].revision -eq $cp1Rev -and [int]$scRestore.checkpoints[1].revision -eq 1 -and [int]$scRestore.checkpoints[2].revision -eq 2)
Write-SceneAfter 'scene_after.json after restore: revision advanced + original content' { param($sa) ([int]$sa.revision -eq $rev -and $sa.entities.hero_cube.name -eq 'Hero Cube' -and $sa.entities.sun.light.color[1] -eq 0.93) }

# ---- undo after restore -> back to the pre-restore scene (rev2 Manual Cube), redo becomes available
$undoRestoreRes = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
$u2 = $undoRestoreRes.Json
Check 'undo after restore -> pre-restore scene (rev-1, generation+1, redo available)' ($undoRestoreRes.Status -eq 200 -and [int]$u2.revision -eq ($rev - 1) -and [int]$u2.outcome.revision_before -eq $rev -and [int]$u2.outcome.revision_after -eq ($rev - 1) -and [int]$u2.outcome.generation_before -eq $gen -and [int]$u2.outcome.generation_after -eq ($gen + 1) -and $u2.can_undo -eq $true -and $u2.can_redo -eq $true -and [int]$u2.undo_depth -eq 2)
Check 'undo-after-restore content: Manual Cube + warm light, visual delta > 0' ((Get-Json '/api/scene').scene.entities.hero_cube.name -eq 'Manual Cube' -and $u2.scene_summary.light.color[1] -eq 0.62 -and $u2.outcome.image_diff.changed_pixels -gt 0)
$rev -= 1; $gen += 1; $logCount += 1

# ---- redo after undo -> restored checkpoint snapshot again (rev3 original, redo cleared)
$redoRestoreRes = Invoke-Studio -Method 'POST' -Path '/api/redo' -Body '{}'
$r2 = $redoRestoreRes.Json
Check 'redo after undo -> restored checkpoint snapshot (rev+1, generation+1, redo cleared)' ($redoRestoreRes.Status -eq 200 -and [int]$r2.revision -eq ($rev + 1) -and [int]$r2.outcome.revision_before -eq $rev -and [int]$r2.outcome.revision_after -eq ($rev + 1) -and [int]$r2.outcome.generation_before -eq $gen -and [int]$r2.outcome.generation_after -eq ($gen + 1) -and $r2.can_redo -eq $false -and [int]$r2.undo_depth -eq 3)
Check 'redo-after-restore content: original scene again (Hero Cube, 0.93)' ($r2.scene_summary.light.color[1] -eq 0.93 -and (Get-Json '/api/scene').scene.entities.hero_cube.name -eq 'Hero Cube' -and $r2.outcome.image_diff.changed_pixels -gt 0)
$rev += 1; $gen += 1; $logCount += 1

# ---- restore errors: unknown id and bad bodies leave state untouched
$restoreUnknown = Invoke-Studio -Method 'POST' -Path '/api/restore' -Body '{"id":"cp-999"}'
Check 'restore unknown id -> 404 E_CHECKPOINT_NOT_FOUND + current_revision/generation' ($restoreUnknown.Status -eq 404 -and $restoreUnknown.Json.code -eq 'E_CHECKPOINT_NOT_FOUND' -and $restoreUnknown.Json.checkpoint -eq 'cp-999' -and [int]$restoreUnknown.Json.current_revision -eq $rev -and [int]$restoreUnknown.Json.current_generation -eq $gen)
foreach ($body in @('', '{}', '{"id":""}', '{"id":3}', '{"id":"cp-1","x":1}', '[]')) {
  $bad = Invoke-Studio -Method 'POST' -Path '/api/restore' -Body $body
  Check ("restore bad body -> 400 E_BAD_REQUEST ({0})" -f $(if ($body -eq '') { 'empty' } else { $body })) ($bad.Status -eq 400 -and $bad.Json.code -eq 'E_BAD_REQUEST')
}
foreach ($body in @('{"label":123}', '{"note":"x"}', '[]')) {
  $bad = Invoke-Studio -Method 'POST' -Path '/api/checkpoint' -Body $body
  Check ("checkpoint bad body -> 400 E_BAD_REQUEST ({0})" -f $body) ($bad.Status -eq 400 -and $bad.Json.code -eq 'E_BAD_REQUEST')
}
$afterErrors = Get-State
Check 'restore/checkpoint errors leave revision/generation/log/checkpoints untouched' ([int]$afterErrors.revision -eq $rev -and [int]$afterErrors.generation -eq $gen -and @($afterErrors.log).Count -eq $logCount -and @($afterErrors.checkpoints).Count -eq 3 -and $afterErrors.can_undo -eq $true -and $afterErrors.can_redo -eq $false)

# ---- models: GET /api/models (mock mode -> DeepSeek not_configured, local interface_only)
$modelsRes = Invoke-Studio -Method 'GET' -Path '/api/models'
$m = $modelsRes.Json
Check 'GET /api/models -> 200 with current mock + 5 entries' ($modelsRes.Status -eq 200 -and $m.current.id -eq 'mock' -and $m.current.provider -eq 'mock' -and $m.current.model -eq 'nx-studio-mock' -and $m.current.status -eq 'ready' -and @($m.models).Count -eq 5)
$modelIds = @($m.models | ForEach-Object { $_.id })
Check 'models list has mock + deepseek/deepseek-flash + deepseek/deepseek-v4-pro + 2 local placeholders' (($modelIds -join ',') -eq 'mock,deepseek/deepseek-flash,deepseek/deepseek-v4-pro,local/qwen2.5-0.5b-instruct,local/deepseek-r1-distill-qwen-1.5b')
$dsFlash = @($m.models | Where-Object { $_.id -eq 'deepseek/deepseek-flash' })[0]
$dsV4 = @($m.models | Where-Object { $_.id -eq 'deepseek/deepseek-v4-pro' })[0]
$local1 = @($m.models | Where-Object { $_.id -eq 'local/qwen2.5-0.5b-instruct' })[0]
$local2 = @($m.models | Where-Object { $_.id -eq 'local/deepseek-r1-distill-qwen-1.5b' })[0]
Check 'DeepSeek entries: not_configured + reason + capabilities (mock mode, no env key)' ($dsFlash.status -eq 'not_configured' -and $dsFlash.provider -eq 'deepseek' -and $dsFlash.model -eq 'deepseek-flash' -and $dsFlash.reason -like '*DEEPSEEK_API_KEY*' -and $dsV4.status -eq 'not_configured' -and $dsV4.model -eq 'deepseek-v4-pro' -and $dsFlash.capabilities.streaming -eq $true -and $dsFlash.capabilities.tools -eq $true -and $dsV4.capabilities.reasoning -eq $true)
Check 'local/... entries: provider local-wgpu, status interface_only, reason present, capabilities false' ($local1.provider -eq 'local-wgpu' -and $local1.status -eq 'interface_only' -and $local2.status -eq 'interface_only' -and $local1.reason.Length -gt 10 -and $local2.reason.Length -gt 10 -and $local1.capabilities.streaming -eq $false -and $local2.capabilities.tools -eq $false)

# ?probe=1 without a key is skipped cleanly (no network, list unchanged)
$probeRes = Invoke-Studio -Method 'GET' -Path '/api/models?probe=1'
Check 'GET /api/models?probe=1 (mock, no key) -> probe.ok false, models unchanged' ($probeRes.Status -eq 200 -and $probeRes.Json.probe.ok -eq $false -and @($probeRes.Json.models).Count -eq 5 -and $probeRes.Json.current.id -eq 'mock')
Check 'models GET never changes state/log' ([int]((Get-State).log).Count -eq $logCount -and [int]((Get-State).revision) -eq $rev)

# POST /api/model: not ready / unknown / bad body -> structured errors, state untouched
$mNotReady = Invoke-Studio -Method 'POST' -Path '/api/model' -Body '{"id":"deepseek/deepseek-flash"}'
Check 'POST /api/model deepseek without key -> 409 E_MODEL_NOT_READY (not_configured + reason)' ($mNotReady.Status -eq 409 -and $mNotReady.Json.code -eq 'E_MODEL_NOT_READY' -and $mNotReady.Json.model -eq 'deepseek/deepseek-flash' -and $mNotReady.Json.status -eq 'not_configured' -and $mNotReady.Json.reason -like '*DEEPSEEK_API_KEY*')
$mLocal = Invoke-Studio -Method 'POST' -Path '/api/model' -Body '{"id":"local/qwen2.5-0.5b-instruct"}'
Check 'POST /api/model local -> 409 E_MODEL_NOT_READY (interface_only)' ($mLocal.Status -eq 409 -and $mLocal.Json.code -eq 'E_MODEL_NOT_READY' -and $mLocal.Json.status -eq 'interface_only' -and $mLocal.Json.reason.Length -gt 10)
$mUnknown = Invoke-Studio -Method 'POST' -Path '/api/model' -Body '{"id":"nope/nothing"}'
Check 'POST /api/model unknown id -> 404 E_MODEL_NOT_FOUND' ($mUnknown.Status -eq 404 -and $mUnknown.Json.code -eq 'E_MODEL_NOT_FOUND' -and $mUnknown.Json.model -eq 'nope/nothing')
foreach ($body in @('', '{}', '{"id":""}', '{"id":3}', '{"id":"mock","x":1}', '[]')) {
  $bad = Invoke-Studio -Method 'POST' -Path '/api/model' -Body $body
  Check ("POST /api/model bad body -> 400 E_BAD_REQUEST ({0})" -f $(if ($body -eq '') { 'empty' } else { $body })) ($bad.Status -eq 400 -and $bad.Json.code -eq 'E_BAD_REQUEST')
}
$mAfterFails = Get-State
Check 'failed model switches leave selection/scene/revision/generation/log untouched' ($mAfterFails.model.id -eq 'mock' -and [int]$mAfterFails.revision -eq $rev -and [int]$mAfterFails.generation -eq $gen -and @($mAfterFails.log).Count -eq $logCount -and $mAfterFails.can_undo -eq $true -and $mAfterFails.can_redo -eq $false)

# no-op switch to the current mock: 200, same shape as /api/models, no log entry
$mMock = Invoke-Studio -Method 'POST' -Path '/api/model' -Body '{"id":"mock"}'
Check 'POST /api/model mock (no-op) -> 200 same shape, no log entry' ($mMock.Status -eq 200 -and $mMock.Json.current.id -eq 'mock' -and @($mMock.Json.models).Count -eq 5 -and @((Get-State).log).Count -eq $logCount)

# ---- resolution change: 640x360 -> 1280x360 (before re-rendered at the new size, diff same size)
$resBody = (@{ ops = @(@{ op = 'set'; path = 'settings.width'; value = 1280 }, @{ op = 'set'; path = 'settings.height'; value = 360 }); expected_revision = $rev; expected_generation = $gen; prompt = 'resolution change 640x360 -> 1280x360' } | ConvertTo-Json -Depth 8 -Compress)
$resRes = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $resBody
$ra = $resRes.Json
Check 'resolution-change apply -> 200 (before re-rendered at 1280x360, diff same dimensions)' ($resRes.Status -eq 200 -and [int]$ra.revision -eq ($rev + 1) -and [int]$ra.generation -eq ($gen + 1) -and $ra.outcome.kind -eq 'apply' -and $ra.outcome.resolution_changed -eq $true -and $ra.outcome.before_rendered -eq $true -and $ra.outcome.diff.settings_changed -eq $true -and [int]$ra.outcome.image_diff.total_pixels -eq 460800)
Check 'resolution-change diff: identical content at new size -> changed_pixels 0, no entity/material changes' ([int]$ra.outcome.image_diff.changed_pixels -eq 0 -and (Count-Of $ra.outcome.diff.changed_entities) -eq 0 -and (Count-Of $ra.outcome.diff.changed_materials) -eq 0 -and [int]$ra.scene_summary.resolution.width -eq 1280 -and [int]$ra.scene_summary.resolution.height -eq 360)
Check 'resolution-change log mentions new size + generation' ($ra.log[-1].event -eq 'apply' -and $ra.log[-1].message -like '*1280*' -and $ra.log[-1].generation -eq ($gen + 1))
$rev += 1; $gen += 1; $logCount += 1
$bRes = Invoke-Studio -Method 'GET' -Path '/files/before.png'
$aRes = Invoke-Studio -Method 'GET' -Path '/files/after.png'
$dRes = Invoke-Studio -Method 'GET' -Path '/files/diff.png'
Check 'resolution-change artifacts: before/after/diff PNGs are all 1280x360' ($bRes.Status -eq 200 -and $aRes.Status -eq 200 -and $dRes.Status -eq 200 -and (Get-PngDims $bRes.Bytes).Width -eq 1280 -and (Get-PngDims $bRes.Bytes).Height -eq 360 -and (Get-PngDims $aRes.Bytes).Width -eq 1280 -and (Get-PngDims $aRes.Bytes).Height -eq 360 -and (Get-PngDims $dRes.Bytes).Width -eq 1280 -and (Get-PngDims $dRes.Bytes).Height -eq 360)
Check 'resolution-change before/after images are identical content (hash equal), 1280x360' ((Get-Hash $bRes.Bytes) -eq (Get-Hash $aRes.Bytes))
Write-SceneAfter 'scene_after.json: settings 1280x360 at new revision' { param($sa) ([int]$sa.revision -eq $rev -and [int]$sa.settings.width -eq 1280 -and [int]$sa.settings.height -eq 360 -and $sa.entities.hero_cube.name -eq 'Hero Cube') }

# ---- undo the resolution change: back to 640x360; visual delta omitted when dimensions differ
$undoResRes = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
$ur = $undoResRes.Json
Check 'undo resolution change -> 200: back to 640x360, generation+1, redo available, image_diff omitted' ($undoResRes.Status -eq 200 -and [int]$ur.revision -eq ($rev - 1) -and [int]$ur.outcome.generation_after -eq ($gen + 1) -and [int]$ur.scene_summary.resolution.width -eq 640 -and [int]$ur.scene_summary.resolution.height -eq 360 -and $ur.can_redo -eq $true -and $ur.outcome.image_diff -eq $null -and $ur.outcome.diff.settings_changed -eq $true)
$rev -= 1; $gen += 1; $logCount += 1
$bUndo = Invoke-Studio -Method 'GET' -Path '/files/before.png'
$aUndo = Invoke-Studio -Method 'GET' -Path '/files/after.png'
Check 'undo-resolution artifacts: before/after are 640x360 and identical; diff is 640x360' ($bUndo.Status -eq 200 -and $aUndo.Status -eq 200 -and (Get-PngDims $bUndo.Bytes).Width -eq 640 -and (Get-PngDims $aUndo.Bytes).Height -eq 360 -and (Get-Hash $bUndo.Bytes) -eq (Get-Hash $aUndo.Bytes) -and (Get-PngDims (Invoke-Studio -Method 'GET' -Path '/files/diff.png').Bytes).Width -eq 640)
Write-SceneAfter 'scene_after.json back to 640x360 after undo' { param($sa) ([int]$sa.revision -eq $rev -and [int]$sa.settings.width -eq 640 -and [int]$sa.settings.height -eq 360) }

# ---- cleanup: undo 3x to return to rev0 (rev3 original -> rev2 Manual -> rev1 warm -> rev0 original)
for ($i = 0; $i -lt 3; $i++) {
  $uEnd = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
  if ($uEnd.Status -ne 200) {
    Check ("cleanup undo #{0} -> 200" -f ($i + 1)) $false ("status=" + $uEnd.Status + " body=" + $uEnd.Text)
  } else {
    $rev -= 1; $gen += 1; $logCount += 1
  }
}
Check 'cleanup: 3 undos brought the scene back to rev0' ([int]((Get-State).revision) -eq $rev0 -and [int]((Get-State).generation) -eq $gen -and (Get-Json '/api/scene').scene.entities.hero_cube.name -eq 'Hero Cube')

# ---- usage: 3 prompt requests in this run, mock tokens 0; state.usage mirrors /api/usage
$usageEnd = Get-Json '/api/usage'
Check 'GET /api/usage counts this run''s 3 prompt requests/attempts (mock tokens 0)' (([int]$usageEnd.requests - [int]$usageStart.requests) -eq $promptCalls -and $promptCalls -eq 3 -and ([int]$usageEnd.attempts - [int]$usageStart.attempts) -eq $promptCalls -and [int]$usageEnd.prompt_tokens -eq 0 -and [int]$usageEnd.completion_tokens -eq 0 -and [int]$usageEnd.reasoning_tokens -eq 0 -and [int]$usageEnd.cached_tokens -eq 0) ("delta_requests=" + ([int]$usageEnd.requests - [int]$usageStart.requests) + " expected=" + $promptCalls)

# final consistency
$final = Get-State
Check 'final state: rev0, generation tracked, undo empty, redo available, 3 checkpoints, original scene' ([int]$final.revision -eq $rev0 -and [int]$final.generation -eq $gen -and $final.can_undo -eq $false -and [int]$final.undo_depth -eq 0 -and $final.can_redo -eq $true -and @($final.checkpoints).Count -eq 3 -and @($final.log).Count -eq $logCount -and $final.scene_summary.light.color[1] -eq 0.93 -and [int]$final.scene_summary.light.intensity -eq 10000)
Check 'final: usage summary in state equals GET /api/usage' ([int]$final.usage.requests -eq [int]$usageEnd.requests -and [int]$final.usage.attempts -eq [int]$usageEnd.attempts -and [int]$final.usage.prompt_tokens -eq 0)
Check 'operation responses include a nested state copy identical to top-level state' ($rs.state.revision -eq $rs.revision -and $rs.state.generation -eq $rs.generation -and $rs.state.can_undo -eq $rs.can_undo -and @($rs.state.checkpoints).Count -eq @($rs.checkpoints).Count -and $rs.state.scene_summary.hero -eq 'hero_cube')
$finalBefore = Invoke-Studio -Method 'GET' -Path '/files/before.png'
$finalAfter = Invoke-Studio -Method 'GET' -Path '/files/after.png'
Check 'final artifacts: 640x360 before == after (original scene)' ((Get-PngDims $finalBefore.Bytes).Width -eq 640 -and (Get-PngDims $finalAfter.Bytes).Height -eq 360 -and (Get-Hash $finalBefore.Bytes) -eq (Get-Hash $finalAfter.Bytes))
Write-SceneAfter 'final scene_after.json: rev0 + original content' { param($sa) ([int]$sa.revision -eq 0 -and $sa.entities.hero_cube.name -eq 'Hero Cube' -and $sa.entities.sun.light.color[1] -eq 0.93 -and [int]$sa.settings.width -eq 640) }

# ---- final persistence/diagnostics consistency (main server)
$persEnd = Get-Json '/api/persistence'
$dEnd = Get-Json '/api/diagnostics'
Check 'final /api/persistence: enabled, exists, not resumed, saved_at == state, state_version 1, no errors' ($persEnd.enabled -eq $true -and $persEnd.exists -eq $true -and $persEnd.resumed_on_start -eq $false -and $persEnd.saved_at -eq $final.persistence.saved_at -and [int]$persEnd.state_version -eq 1 -and [int]$persEnd.save_count -ge 10 -and $persEnd.last_save_error -eq $null -and $persEnd.last_load_error -eq $null)
Check 'final diagnostics: rev0/gen tracked, redo_depth > 0 & can_redo, 3 checkpoints, usage == /api/usage, errors counted' ([int]$dEnd.scene.revision -eq $rev0 -and [int]$dEnd.scene.generation -eq $gen -and $dEnd.history.can_undo -eq $false -and $dEnd.history.can_redo -eq $true -and [int]$dEnd.history.redo_depth -ge 1 -and [int]$dEnd.history.undo_depth -eq 0 -and [int]$dEnd.checkpoint_count -eq 3 -and [int]$dEnd.usage.requests -eq [int]$usageEnd.requests -and [int]$dEnd.usage.attempts -eq [int]$usageEnd.attempts -and [int]$dEnd.errors.total -gt 0 -and $dEnd.errors.last.code -ne $null -and $dEnd.model.id -eq 'mock' -and $dEnd.state_file.enabled -eq $true -and $dEnd.state_file.exists -eq $true -and [int]$dEnd.timings.last_restore_ms -gt 0)
if ($StateFile -ne '') {
  $sfPathEnd = if ([System.IO.Path]::IsPathRooted($StateFile)) { $StateFile } else { Join-Path $EngineRoot $StateFile }
  $sfEnd = Get-Content $sfPathEnd -Raw -Encoding UTF8 | ConvertFrom-Json
  $sfEndEvents = @($sfEnd.log | ForEach-Object { $_.event })
  Check 'final state file v1 matches live state: rev0, 3 checkpoints, usage 3, model mock, log count == live cap <= 200' ([int]$sfEnd.state_version -eq 1 -and $sfEnd.saved_at -eq $final.persistence.saved_at -and [int]$sfEnd.scene.revision -eq $rev0 -and @($sfEnd.checkpoints).Count -eq 3 -and [int]$sfEnd.usage.requests -eq 3 -and $sfEnd.model_id -eq 'mock' -and @($sfEnd.log).Count -le 200 -and @($sfEnd.log).Count -eq $logCount)
  Check 'final state file audit log has apply/undo/redo/checkpoint/restore events' ($sfEndEvents -contains 'apply' -and $sfEndEvents -contains 'undo' -and $sfEndEvents -contains 'redo' -and $sfEndEvents -contains 'checkpoint' -and $sfEndEvents -contains 'restore' -and $sfEndEvents -contains 'persistence.fresh')
  Check 'final state file: checkpoints cp-1..cp-3; original scene (Hero Cube, 0.93, 640x360)' (@($sfEnd.checkpoints)[0].id -eq 'cp-1' -and @($sfEnd.checkpoints)[2].id -eq 'cp-3' -and $sfEnd.scene.entities.hero_cube.name -eq 'Hero Cube' -and $sfEnd.scene.entities.sun.light.color[1] -eq 0.93 -and [int]$sfEnd.scene.settings.width -eq 640)
}

# ================================================================ P2-1 runtime preview: minimal scene (available=false, 422) - read-only for the scene
Write-Output '--- P2-1 runtime preview (minimal scene: unavailable; full orbit bake is in runtime-smoke.ps1)'
$rtMain = Get-Json '/api/runtime'
$rtKeys = (@($rtMain.PSObject.Properties.Name | Sort-Object) -join ',')
Check 'GET /api/runtime -> frozen 15-field descriptor on minimal scene' ($rtKeys -eq 'available,dirty,duration_s,fps,frame_count,frames,loop,preview_ms,reason,rendered,rendered_at,rendered_generation,rendered_revision,scene_generation,scene_revision')
Check 'GET /api/runtime minimal: available=false + reason + frames=[], dirty=false, rendered=false, defaults 8/2/true/16' ($rtMain.available -eq $false -and $rtMain.reason -eq 'scene has no runtime or motion' -and @($rtMain.frames).Count -eq 0 -and $rtMain.dirty -eq $false -and $rtMain.rendered -eq $false -and $rtMain.rendered_revision -eq $null -and $rtMain.rendered_generation -eq $null -and $rtMain.rendered_at -eq $null -and $rtMain.preview_ms -eq $null -and $rtMain.fps -eq 8 -and $rtMain.duration_s -eq 2 -and $rtMain.loop -eq $true -and [int]$rtMain.frame_count -eq 16 -and [int]$rtMain.scene_revision -eq $rev0 -and [int]$rtMain.scene_generation -eq $gen)
$rtStateBefore = Get-State
Check 'state.runtime mirrors GET /api/runtime; links.runtime=/api/runtime' ((($rtStateBefore.runtime | ConvertTo-Json -Depth 8 -Compress) -eq ($rtMain | ConvertTo-Json -Depth 8 -Compress)) -and $rtStateBefore.links.runtime -eq '/api/runtime' -and $rtStateBefore.runtime.available -eq $false)
$rtPreviewEmpty = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body ''
Check 'POST /api/runtime/preview (empty body) on minimal scene -> 422 E_NO_RUNTIME + reason' ($rtPreviewEmpty.Status -eq 422 -and $rtPreviewEmpty.Json.code -eq 'E_NO_RUNTIME' -and $rtPreviewEmpty.Json.reason -eq 'scene has no runtime or motion' -and $rtPreviewEmpty.Json.error -is [string])
$rtPreviewEmptyObj = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '{}'
Check 'POST /api/runtime/preview {} on minimal scene -> 422 E_NO_RUNTIME' ($rtPreviewEmptyObj.Status -eq 422 -and $rtPreviewEmptyObj.Json.code -eq 'E_NO_RUNTIME')
$rtPreviewBad = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '{"fps":8}'
Check 'POST /api/runtime/preview with a non-empty object -> 400 E_BAD_REQUEST' ($rtPreviewBad.Status -eq 400 -and $rtPreviewBad.Json.code -eq 'E_BAD_REQUEST')
$rtPreviewArr = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '[]'
Check 'POST /api/runtime/preview with an array body -> 400 E_BAD_REQUEST' ($rtPreviewArr.Status -eq 400 -and $rtPreviewArr.Json.code -eq 'E_BAD_REQUEST')
$rtPreviewJson = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '{not-json'
Check 'POST /api/runtime/preview with malformed JSON -> 400 E_BAD_JSON' ($rtPreviewJson.Status -eq 400 -and $rtPreviewJson.Json.code -eq 'E_BAD_JSON')
$rtStateAfter = Get-State
Check 'runtime attempts (422/400) leave scene/rev/gen/undo/log/checkpoints/usage unchanged; no runtime.* log entry' ([int]$rtStateAfter.revision -eq [int]$rtStateBefore.revision -and [int]$rtStateAfter.generation -eq [int]$rtStateBefore.generation -and @($rtStateAfter.log).Count -eq @($rtStateBefore.log).Count -and @($rtStateAfter.log | Where-Object { $_.event -like 'runtime.*' }).Count -eq 0 -and @($rtStateAfter.checkpoints).Count -eq 3 -and [int]$rtStateAfter.usage.requests -eq [int]$usageEnd.requests -and $rtStateAfter.runtime.available -eq $false)
$rtFrame404 = Invoke-Studio -Method 'GET' -Path '/files/preview/frame-000.png'
Check 'GET /files/preview/frame-000.png on minimal scene -> 404 E_NOT_FOUND' ($rtFrame404.Status -eq 404 -and $rtFrame404.Json.code -eq 'E_NOT_FOUND')
# Note: HttpWebRequest normalizes literal `..` segments before sending, so traversal is covered by raw-request
# unit tests (`/files/preview/../before.png` etc. in server.rs); here use non-normalizing whitelist violations.
foreach ($badPath in @('/files/preview/frame-abc.png', '/files/preview/frame-0000.png', '/files/preview/frame-000.png/extra', '/files/preview/nope.png', '/files/preview/')) {
  $badFrame = Invoke-Studio -Method 'GET' -Path $badPath
  Check ("GET {0} -> 404 JSON (frame whitelist)" -f $badPath) ($badFrame.Status -eq 404 -and $badFrame.Json.code -eq 'E_NOT_FOUND')
}
$rtPostFrame = Invoke-Studio -Method 'POST' -Path '/files/preview/frame-000.png' -Body '{}'
Check 'POST /files/preview/frame-000.png -> 405 + Allow GET (GET-only)' ($rtPostFrame.Status -eq 405 -and $rtPostFrame.Json.code -eq 'E_METHOD_NOT_ALLOWED' -and $rtPostFrame.Headers['allow'] -eq 'GET')
$rtGetPreview = Invoke-Studio -Method 'GET' -Path '/api/runtime/preview'
Check 'GET /api/runtime/preview -> 405 + Allow POST' ($rtGetPreview.Status -eq 405 -and $rtGetPreview.Json.code -eq 'E_METHOD_NOT_ALLOWED' -and $rtGetPreview.Headers['allow'] -eq 'POST')
$rtPostRuntime = Invoke-Studio -Method 'POST' -Path '/api/runtime' -Body '{}'
Check 'POST /api/runtime -> 405 + Allow GET (GET-only descriptor)' ($rtPostRuntime.Status -eq 405 -and $rtPostRuntime.Json.code -eq 'E_METHOD_NOT_ALLOWED' -and $rtPostRuntime.Headers['allow'] -eq 'GET')
$rtDiag = Get-Json '/api/diagnostics'
Check 'diagnostics: runtime summary available=false, dirty=false; runtime attempts counted in errors.total' ($rtDiag.runtime.available -eq $false -and $rtDiag.runtime.dirty -eq $false -and [int]$rtDiag.errors.total -ge 1 -and $rtDiag.errors.last.code -ne $null)

# ================================================================ P2-1 restart-resume / --fresh / corrupt / --no-persist / failing save
Write-Output '--- P2-1 persistence lifecycle (isolated servers, state-file, out-dir)'
$mainBase = $Base
$resumeDir = Join-Path $EngineRoot 'out/studio/verify/resume'
if (Test-Path $resumeDir) { Remove-Item -Recurse -Force $resumeDir }
New-Item -ItemType Directory -Force -Path $resumeDir | Out-Null
$resumeState = Join-Path $resumeDir 'project_state.json'
$resumeOut = Join-Path $resumeDir 'out'
$resumeScene = Join-Path $EngineRoot 'examples/nx/minimal_scene.json'

$foundPort = $false
for ($i = 0; $i -lt 30; $i++) {
  $candidate = $ResumePort + $i
  $mainPort = ([uri]$mainBase).Port
  if ($candidate -eq $mainPort) { continue }
  if (-not (Get-NetTCPConnection -LocalPort $candidate -State Listen -ErrorAction SilentlyContinue)) { $ResumePort = $candidate; $foundPort = $true; break }
}
Check 'restart-resume: found a free isolated port' $foundPort
$Base = "http://127.0.0.1:$ResumePort"
Write-Output ("INFO  isolated port={0} state={1}" -f $ResumePort, $resumeState)

function Wait-ForBanner {
  param([string]$LogPath, $Process, [int]$TimeoutSec = 45)
  $deadline = (Get-Date).AddSeconds($TimeoutSec)
  while ((Get-Date) -lt $deadline) {
    if ((Test-Path $LogPath) -and ((Get-Content $LogPath -Raw -Encoding UTF8) -like '*Stop     Ctrl+C*')) { return $true }
    if ($Process.HasExited) { return $false }
    Start-Sleep -Milliseconds 250
  }
  return $false
}
function Start-IsoServer {
  param([string]$Tag, [string[]]$Extra = @())
  $outLog = Join-Path $resumeDir ("server-" + $Tag + ".out.log")
  $errLog = Join-Path $resumeDir ("server-" + $Tag + ".err.log")
  Remove-Item -Force $outLog,$errLog -ErrorAction SilentlyContinue
  $argList = @('--port', "$ResumePort", '--scene', $resumeScene, '--out-dir', $resumeOut, '--state-file', $resumeState) + $Extra
  $proc = Start-Process -FilePath $ServerExe -ArgumentList $argList -WorkingDirectory $EngineRoot -PassThru -RedirectStandardOutput $outLog -RedirectStandardError $errLog -WindowStyle Hidden
  $ready = Wait-ForBanner -LogPath $outLog -Process $proc -TimeoutSec 45
  if (-not $ready) {
    $tail = ''
    if (Test-Path $outLog) { $tail = (Get-Content $outLog -Raw -Encoding UTF8) }
    $errTail = ''
    if (Test-Path $errLog) { $errTail = (Get-Content $errLog -Raw -Encoding UTF8) }
    throw ("isolated server " + $Tag + " did not start; out=" + $tail + " err=" + $errTail)
  }
  return $proc
}
function Stop-IsoServer {
  param($Process)
  if ($null -ne $Process) {
    try { if (-not $Process.HasExited) { Stop-Process -Id $Process.Id -Force -ErrorAction SilentlyContinue } } catch {}
    try { $Process.WaitForExit(5000) | Out-Null } catch {}
  }
  for ($i = 0; $i -lt 50; $i++) {
    if (-not (Get-NetTCPConnection -LocalPort $ResumePort -State Listen -ErrorAction SilentlyContinue)) { break }
    Start-Sleep -Milliseconds 120
  }
}
function Read-StateFile {
  param([string]$Path)
  return (Get-Content $Path -Raw -Encoding UTF8 | ConvertFrom-Json)
}

$iso = $null
try {
  # ---------- A: prompt -> apply -> checkpoint -> direct edit; state file auto-saved
  $iso = Start-IsoServer 'a'
  $sa = Get-State
  Check 'isolated A: fresh start rev0/gen0, persistence enabled, not resumed, saved_at set' ([int]$sa.revision -eq 0 -and [int]$sa.generation -eq 0 -and $sa.persistence.enabled -eq $true -and $sa.persistence.resumed_on_start -eq $false -and $sa.persistence.saved_at -ne $null -and @($sa.checkpoints).Count -eq 0 -and [int]$sa.usage.requests -eq 0)
  $pa = Get-Json '/api/persistence'
  $da = Get-Json '/api/diagnostics'
  Check 'isolated A: /api/persistence enabled/exists/v1/save_count>=1; diagnostics pid == process, resumed false' ($pa.enabled -eq $true -and $pa.exists -eq $true -and $pa.resumed_on_start -eq $false -and [int]$pa.state_version -eq 1 -and [int]$pa.save_count -ge 1 -and $pa.last_load_error -eq $null -and $da.pid -eq $iso.Id -and $da.resumed_on_start -eq $false -and [int]$da.state_file.save_count -ge 1)
  $fa = Read-StateFile $resumeState
  Check 'isolated A: startup state file: state_version 1, saved_at == state, scene rev0, no checkpoints, usage 0' ([int]$fa.state_version -eq 1 -and $fa.saved_at -eq $sa.persistence.saved_at -and [int]$fa.scene.revision -eq 0 -and @($fa.checkpoints).Count -eq 0 -and [int]$fa.usage.requests -eq 0 -and $fa.model_id -eq 'mock')
  $rpA = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body '{"text":"warm the light for persistence resume"}'
  $rbA = $rpA.Json.tool_call.arguments.batch
  Check 'isolated A: prompt -> mock batch expected_revision 0 + expected_generation 0, 3 ops' ($rpA.Status -eq 200 -and [int]$rbA.expected_revision -eq 0 -and [int]$rbA.expected_generation -eq 0 -and @($rbA.ops).Count -eq 3)
  $apA = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body (@{ batch = $rbA } | ConvertTo-Json -Depth 12 -Compress)
  Check 'isolated A: apply warm batch -> rev1/gen1, light 0.62' ($apA.Status -eq 200 -and [int]$apA.Json.revision -eq 1 -and [int]$apA.Json.generation -eq 1 -and $apA.Json.scene_summary.light.color[1] -eq 0.62)
  $cpA = Invoke-Studio -Method 'POST' -Path '/api/checkpoint' -Body '{"label":"resume-cp"}'
  Check 'isolated A: checkpoint cp-1 (resume-cp) @ rev1/gen1 -> 201' ($cpA.Status -eq 201 -and $cpA.Json.checkpoint.id -eq 'cp-1' -and $cpA.Json.checkpoint.label -eq 'resume-cp' -and [int]$cpA.Json.checkpoint.revision -eq 1 -and [int]$cpA.Json.checkpoint.generation -eq 1)
  $directA = @{ ops = @(@{ op = 'rename'; id = 'hero_cube'; name = 'Persisted Hero' }, @{ op = 'set_transform'; id = 'hero_cube'; translation = @(0.4, 0.9, 0.0) }); expected_revision = 1; expected_generation = 1 } | ConvertTo-Json -Depth 12 -Compress
  $deA = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $directA
  Check 'isolated A: direct edit (rename+set_transform) after checkpoint -> rev2/gen2' ($deA.Status -eq 200 -and [int]$deA.Json.revision -eq 2 -and [int]$deA.Json.generation -eq 2 -and $deA.Json.outcome.applied_ops -eq 2)
  $sa2 = Get-State
  Check 'isolated A: state rev2/gen2, cp-1 kept, usage requests 1, can_undo true' ([int]$sa2.revision -eq 2 -and [int]$sa2.generation -eq 2 -and @($sa2.checkpoints).Count -eq 1 -and @($sa2.checkpoints)[0].label -eq 'resume-cp' -and [int]$sa2.usage.requests -eq 1 -and $sa2.can_undo -eq $true -and $sa2.can_redo -eq $false)
  $dA = Get-Json '/api/diagnostics'
  Check 'isolated A: diagnostics undo_depth 2, redo_depth 0, checkpoint_count 1, last_apply_ms > 0, errors 0' ([int]$dA.history.undo_depth -eq 2 -and [int]$dA.history.redo_depth -eq 0 -and $dA.history.can_undo -eq $true -and $dA.history.can_redo -eq $false -and [int]$dA.checkpoint_count -eq 1 -and [int]$dA.usage.requests -eq 1 -and $dA.timings.last_apply_ms -gt 0 -and [int]$dA.errors.total -eq 0)
  $fa2 = Read-StateFile $resumeState
  Check 'isolated A: state file after mutations: scene rev2 Persisted Hero, cp-1 snapshot rev1 Ember Cube, usage 1, log has apply/checkpoint' ([int]$fa2.scene.revision -eq 2 -and $fa2.scene.entities.hero_cube.name -eq 'Persisted Hero' -and $fa2.scene.entities.hero_cube.transform.translation[1] -eq 0.9 -and @($fa2.checkpoints).Count -eq 1 -and @($fa2.checkpoints)[0].id -eq 'cp-1' -and @($fa2.checkpoints)[0].label -eq 'resume-cp' -and @($fa2.checkpoints)[0].scene.entities.hero_cube.name -eq 'Ember Cube' -and [int]$fa2.checkpoints[0].revision -eq 1 -and [int]$fa2.usage.requests -eq 1 -and @($fa2.log | ForEach-Object { $_.event }) -contains 'apply' -and @($fa2.log | ForEach-Object { $_.event }) -contains 'checkpoint' -and $fa2.saved_at -eq $sa2.persistence.saved_at)
  Stop-IsoServer $iso; $iso = $null

  # ---------- B: restart with the same state file -> resume (generation 0, history empty)
  $iso = Start-IsoServer 'b'
  $sb = Get-State
  Check 'isolated B resume: rev2 restored, generation 0, history empty, checkpoints cp-1, usage 1' ([int]$sb.revision -eq 2 -and [int]$sb.generation -eq 0 -and $sb.can_undo -eq $false -and $sb.can_redo -eq $false -and [int]$sb.undo_depth -eq 0 -and @($sb.checkpoints).Count -eq 1 -and @($sb.checkpoints)[0].id -eq 'cp-1' -and @($sb.checkpoints)[0].label -eq 'resume-cp' -and [int]$sb.checkpoints[0].revision -eq 1 -and [int]$sb.checkpoints[0].generation -eq 1 -and [int]$sb.usage.requests -eq 1 -and [int]$sb.usage.attempts -eq 1)
  Check 'isolated B resume: persistence.resumed_on_start true, saved_at set, model mock' ($sb.persistence.resumed_on_start -eq $true -and $sb.persistence.saved_at -ne $null -and $sb.persistence.enabled -eq $true -and $sb.model.id -eq 'mock')
  $scB = Get-Json '/api/scene'
  Check 'isolated B resume: /api/scene restored (Persisted Hero, translation 0.4/0.9, light 0.62), rev2/gen0, empty history' ([int]$scB.revision -eq 2 -and [int]$scB.generation -eq 0 -and $scB.scene.entities.hero_cube.name -eq 'Persisted Hero' -and $scB.scene.entities.hero_cube.transform.translation[0] -eq 0.4 -and $scB.scene.entities.hero_cube.transform.translation[1] -eq 0.9 -and $scB.scene.entities.sun.light.color[1] -eq 0.62 -and $scB.history.can_undo -eq $false -and $scB.history.can_redo -eq $false -and @($scB.checkpoints).Count -eq 1)
  $evB = @($sb.log | ForEach-Object { $_.event })
  Check 'isolated B resume: old log restored (checkpoint/apply) + persistence.resumed + startup entries, <= 200' ($evB -contains 'checkpoint' -and $evB -contains 'apply' -and $evB -contains 'persistence.resumed' -and $evB -contains 'studio.start' -and @($sb.log).Count -le 200)
  $dB = Get-Json '/api/diagnostics'
  $pbB = Get-Json '/api/persistence'
  Check 'isolated B resume: diagnostics/persistence resumed true, checkpoint_count 1, history depths 0, saved_at matches' ($dB.resumed_on_start -eq $true -and $dB.state_file.resumed_on_start -eq $true -and [int]$dB.checkpoint_count -eq 1 -and [int]$dB.history.undo_depth -eq 0 -and [int]$dB.history.redo_depth -eq 0 -and [int]$dB.usage.requests -eq 1 -and $pbB.enabled -eq $true -and $pbB.exists -eq $true -and $pbB.resumed_on_start -eq $true -and $pbB.saved_at -eq $sb.persistence.saved_at -and $pbB.last_load_error -eq $null)

  # post-resume prompt guards use generation 0 (generation is not persisted)
  $rpB = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body '{"text":"warm again after resume"}'
  $rbB = $rpB.Json.tool_call.arguments.batch
  Check 'isolated B: post-resume prompt batch expected_revision 2 + expected_generation 0; usage becomes 2' ($rpB.Status -eq 200 -and [int]$rbB.expected_revision -eq 2 -and [int]$rbB.expected_generation -eq 0 -and [int]$rpB.Json.preview.generation_before -eq 0 -and [int]$rpB.Json.preview.generation_after -eq 1 -and [int]((Get-State).usage.requests) -eq 2)

  # new checkpoint continues after the restored cp-1
  $cpB = Invoke-Studio -Method 'POST' -Path '/api/checkpoint' -Body '{"label":"post-resume"}'
  Check 'isolated B: new checkpoint -> cp-2 (no collision with restored cp-1), 2 checkpoints' ($cpB.Status -eq 201 -and $cpB.Json.checkpoint.id -eq 'cp-2' -and $cpB.Json.checkpoint.label -eq 'post-resume' -and @($cpB.Json.state.checkpoints).Count -eq 2 -and @($cpB.Json.state.checkpoints)[0].id -eq 'cp-1' -and @($cpB.Json.state.checkpoints)[1].id -eq 'cp-2')

  # restore the restored cp-1 after resume: content from the persisted snapshot, revision advances, undoable
  $rsB = Invoke-Studio -Method 'POST' -Path '/api/restore' -Body '{"id":"cp-1"}'
  $rsBj = $rsB.Json
  Check 'isolated B: restore cp-1 after resume -> rev 2->3, gen 0->1, checkpoint cp-1, image_diff > 0' ($rsB.Status -eq 200 -and [int]$rsBj.revision -eq 3 -and [int]$rsBj.generation -eq 1 -and [int]$rsBj.outcome.revision_before -eq 2 -and [int]$rsBj.outcome.revision_after -eq 3 -and [int]$rsBj.outcome.generation_before -eq 0 -and [int]$rsBj.outcome.generation_after -eq 1 -and $rsBj.outcome.checkpoint.id -eq 'cp-1' -and $rsBj.outcome.image_diff.changed_pixels -gt 0 -and $rsBj.can_undo -eq $true -and $rsBj.can_redo -eq $false)
  $scRB = Get-Json '/api/scene'
  Check 'isolated B: restored content: Ember Cube, transform 0.75, light 0.62; checkpoints [cp-1,cp-2]; undo_depth 1' ($scRB.scene.entities.hero_cube.name -eq 'Ember Cube' -and $scRB.scene.entities.hero_cube.transform.translation[1] -eq 0.75 -and [int]$scRB.scene.entities.hero_cube.transform.translation[0] -eq 0 -and $scRB.scene.entities.sun.light.color[1] -eq 0.62 -and [int]$scRB.revision -eq 3 -and [int]$scRB.generation -eq 1 -and @($scRB.checkpoints).Count -eq 2 -and $scRB.history.undo_depth -eq 1 -and $scRB.history.can_undo -eq $true -and $scRB.history.can_redo -eq $false)
  $dRB = Get-Json '/api/diagnostics'
  Check 'isolated B: diagnostics after restore: undo_depth 1, redo_depth 0, restores 1, checkpoint_count 2, last_restore_ms > 0' ([int]$dRB.history.undo_depth -eq 1 -and [int]$dRB.history.redo_depth -eq 0 -and [int]$dRB.timings.restores -eq 1 -and [int]$dRB.checkpoint_count -eq 2 -and [int]$dRB.scene.revision -eq 3 -and $dRB.timings.last_restore_ms -gt 0)
  $fsB = Read-StateFile $resumeState
  Check 'isolated B: state file after restore: scene rev3 Ember Cube, 2 checkpoints, usage 2, log has persistence.resumed/restore/checkpoint' ([int]$fsB.scene.revision -eq 3 -and $fsB.scene.entities.hero_cube.name -eq 'Ember Cube' -and @($fsB.checkpoints).Count -eq 2 -and [int]$fsB.usage.requests -eq 2 -and @($fsB.log | ForEach-Object { $_.event }) -contains 'persistence.resumed' -and @($fsB.log | ForEach-Object { $_.event }) -contains 'restore' -and @($fsB.log | ForEach-Object { $_.event }) -contains 'checkpoint')

  # undo / redo after restore (both auto-save; redo_depth tracked)
  $unB = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
  $unBj = $unB.Json
  $dB2 = Get-Json '/api/diagnostics'
  Check 'isolated B: undo after restore -> rev2/gen2, Persisted Hero content, redo_depth 1' ($unB.Status -eq 200 -and [int]$unBj.revision -eq 2 -and [int]$unBj.generation -eq 2 -and [int]$unBj.outcome.revision_after -eq 2 -and $unBj.can_redo -eq $true -and [int]$dB2.history.redo_depth -eq 1 -and [int]$dB2.history.undo_depth -eq 0 -and (Get-Json '/api/scene').scene.entities.hero_cube.name -eq 'Persisted Hero')
  $reB = Invoke-Studio -Method 'POST' -Path '/api/redo' -Body '{}'
  $reBj = $reB.Json
  $dB3 = Get-Json '/api/diagnostics'
  Check 'isolated B: redo after undo -> rev3/gen3, cp-1 snapshot content, redo_depth 0' ($reB.Status -eq 200 -and [int]$reBj.revision -eq 3 -and [int]$reBj.generation -eq 3 -and $reBj.can_redo -eq $false -and [int]$dB3.history.redo_depth -eq 0 -and [int]$dB3.history.undo_depth -eq 1 -and (Get-Json '/api/scene').scene.entities.hero_cube.name -eq 'Ember Cube')
  Stop-IsoServer $iso; $iso = $null

  # ---------- C: --fresh ignores the saved state and overwrites it at startup
  $iso = Start-IsoServer 'fresh' @('--fresh')
  $sfc = Get-State
  $evC = @($sfc.log | ForEach-Object { $_.event })
  Check 'isolated C --fresh: rev0/gen0, no checkpoints/usage, not resumed, note mentions --fresh' ([int]$sfc.revision -eq 0 -and [int]$sfc.generation -eq 0 -and @($sfc.checkpoints).Count -eq 0 -and [int]$sfc.usage.requests -eq 0 -and $sfc.persistence.resumed_on_start -eq $false -and $sfc.persistence.note -like '*--fresh*' -and $sfc.model.id -eq 'mock')
  Check 'isolated C --fresh: log has persistence.fresh, no old checkpoint/apply/resume entries' ($evC -contains 'persistence.fresh' -and $evC -notcontains 'checkpoint' -and $evC -notcontains 'persistence.resumed' -and $evC -notcontains 'apply')
  $fc = Read-StateFile $resumeState
  Check 'isolated C --fresh: state file rewritten: rev0, 0 checkpoints, usage 0, log without checkpoint, saved_at == state' ([int]$fc.scene.revision -eq 0 -and $fc.scene.entities.hero_cube.name -eq 'Hero Cube' -and @($fc.checkpoints).Count -eq 0 -and [int]$fc.usage.requests -eq 0 -and @($fc.log | ForEach-Object { $_.event }) -notcontains 'checkpoint' -and $fc.saved_at -eq $sfc.persistence.saved_at)
  $saFresh = Get-Content (Join-Path $resumeOut 'scene_after.json') -Raw -Encoding UTF8 | ConvertFrom-Json
  Check 'isolated C --fresh: scene_after.json in isolated out-dir is the rev0 original (Hero Cube)' ([int]$saFresh.revision -eq 0 -and $saFresh.entities.hero_cube.name -eq 'Hero Cube')
  Stop-IsoServer $iso; $iso = $null

  # ---------- D: corrupt state file -> load_failed log, fallback to --scene, repaired at startup
  [System.IO.File]::WriteAllText($resumeState, '{ this is not a valid project state ', (New-Object System.Text.UTF8Encoding($false)))
  $iso = Start-IsoServer 'corrupt'
  $sd = Get-State
  $evD = @($sd.log | ForEach-Object { $_.event })
  $pd = Get-Json '/api/persistence'
  $dd = Get-Json '/api/diagnostics'
  Check 'isolated D corrupt: starts from --scene (rev0/gen0, no checkpoints/usage, Hero Cube), not resumed' ([int]$sd.revision -eq 0 -and [int]$sd.generation -eq 0 -and @($sd.checkpoints).Count -eq 0 -and [int]$sd.usage.requests -eq 0 -and $sd.persistence.resumed_on_start -eq $false -and (Get-Json '/api/scene').scene.entities.hero_cube.name -eq 'Hero Cube')
  Check 'isolated D corrupt: persistence.load_failed warning logged; last_load_error + note mention --scene fallback' ($evD -contains 'persistence.load_failed' -and $evD -notcontains 'persistence.resumed' -and $pd.last_load_error.Length -gt 0 -and $pd.resumed_on_start -eq $false -and $sd.persistence.note -like '*--scene*' -and $dd.resumed_on_start -eq $false -and $dd.state_file.last_load_error.Length -gt 0)
  $fd = Read-StateFile $resumeState
  Check 'isolated D corrupt: startup save repaired the file (valid v1, rev0, no checkpoints) and saved_at set' ($pd.exists -eq $true -and $pd.saved_at -ne $null -and [int]$fd.state_version -eq 1 -and [int]$fd.scene.revision -eq 0 -and @($fd.checkpoints).Count -eq 0 -and @($fd.log | ForEach-Object { $_.event }) -notcontains 'checkpoint')
  Stop-IsoServer $iso; $iso = $null

  # ---------- E: --no-persist neither reads nor writes the state file
  $nopersistBefore = Get-FileHash -Algorithm SHA256 -Path $resumeState
  $iso = Start-IsoServer 'nopersist' @('--no-persist')
  $se = Get-State
  $pe = Get-Json '/api/persistence'
  $evE = @($se.log | ForEach-Object { $_.event })
  Check 'isolated E --no-persist: enabled false, not resumed, saved_at null, note mentions --no-persist' ($se.persistence.enabled -eq $false -and $se.persistence.resumed_on_start -eq $false -and $se.persistence.saved_at -eq $null -and $se.persistence.note -like '*--no-persist*' -and $pe.enabled -eq $false -and $pe.resumed_on_start -eq $false -and $pe.saved_at -eq $null -and $evE -contains 'persistence.disabled')
  Check 'isolated E --no-persist: starts from --scene (rev0, no checkpoints, usage 0); /api/persistence.exists reflects the untouched file' ([int]$se.revision -eq 0 -and [int]$se.generation -eq 0 -and @($se.checkpoints).Count -eq 0 -and [int]$se.usage.requests -eq 0 -and $pe.exists -eq $true)
  $rpE = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body '{"text":"no persist mock prompt"}'
  $rbE = $rpE.Json.tool_call.arguments.batch
  $apE = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body (@{ batch = $rbE } | ConvertTo-Json -Depth 12 -Compress)
  $se2 = Get-State
  $nopersistAfter = Get-FileHash -Algorithm SHA256 -Path $resumeState
  Check 'isolated E --no-persist: prompt+apply work (rev1/gen1) but the state file is byte-identical (hash equal, still rev0)' ($apE.Status -eq 200 -and [int]$se2.revision -eq 1 -and [int]$se2.generation -eq 1 -and $se2.persistence.saved_at -eq $null -and $nopersistAfter.Hash -eq $nopersistBefore.Hash -and [int]((Read-StateFile $resumeState).scene.revision) -eq 0)
  Stop-IsoServer $iso; $iso = $null

  # ---------- F: a failing state path (a directory) is logged, never breaks successful requests
  $blockedState = Join-Path $resumeDir 'blocked_state_dir'
  New-Item -ItemType Directory -Force -Path $blockedState | Out-Null
  $blockedOut = Join-Path $resumeDir 'out_blocked'
  $iso = Start-IsoServer 'failing' @('--state-file', $blockedState, '--out-dir', $blockedOut)
  $sf = Get-State
  $pf = Get-Json '/api/persistence'
  $evF = @($sf.log | ForEach-Object { $_.event })
  Check 'isolated F failing save: server starts; persistence.save_failed logged; last_save_error set; saved_at null; note includes error' ($evF -contains 'persistence.save_failed' -and $sf.persistence.enabled -eq $true -and $sf.persistence.saved_at -eq $null -and $pf.exists -eq $false -and $pf.last_save_error.Length -gt 0 -and ([string]$sf.persistence.note).Contains([string]$pf.last_save_error))
  $rpF = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body '{"text":"prompt while save fails"}'
  $cpF = Invoke-Studio -Method 'POST' -Path '/api/checkpoint' -Body '{"label":"while-save-fails"}'
  $sf2 = Get-State
  $pf2 = Get-Json '/api/persistence'
  $evF2 = @($sf2.log | ForEach-Object { $_.event })
  Check 'isolated F failing save: prompt 200 + checkpoint 201 still succeed; in-memory state intact (usage 1, cp-1); saved_at stays null' ($rpF.Status -eq 200 -and $cpF.Status -eq 201 -and $cpF.Json.checkpoint.id -eq 'cp-1' -and @($sf2.checkpoints).Count -eq 1 -and [int]$sf2.usage.requests -eq 1 -and $sf2.persistence.saved_at -eq $null -and $pf2.last_save_error.Length -gt 0 -and ([string]$pf2.note).Contains([string]$pf2.last_save_error))
  Check 'isolated F failing save: diagnostics state_file.exists false + last_save_error; audit log has >=2 persistence.save_failed entries' ($evF2 -contains 'persistence.save_failed' -and @($sf2.log | Where-Object { $_.event -eq 'persistence.save_failed' }).Count -ge 2 -and (Get-Json '/api/diagnostics').state_file.exists -eq $false -and (Get-Json '/api/diagnostics').state_file.last_save_error.Length -gt 0)
  Stop-IsoServer $iso; $iso = $null
} catch {
  Check 'restart-resume section completed without exceptions' $false ("exception: " + $_.Exception.Message)
} finally {
  if ($null -ne $iso) { Stop-IsoServer $iso }
  $Base = $mainBase
}
Write-Output ("INFO  restart-resume evidence: {0}" -f $resumeDir)

Write-Output ("RESULT pass={0} fail={1}" -f $script:pass, $script:fail)
if ($script:fail -gt 0) { exit 1 }
exit 0
