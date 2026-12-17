#requires -Version 5.1
<#
  smoke.ps1 - contract smoke test for nx-studio-server (v2, mock provider path).

  Runs against an ALREADY RUNNING mock-mode server (start it yourself):
      cargo run -p nx_studio_server --bin nx-studio-server -- --port 4180
      # or: engine\target\debug\nx-studio-server.exe --port 4180
      powershell -ExecutionPolicy Bypass -File engine\crates\nx_studio_server\scripts\smoke.ps1 -Base http://127.0.0.1:4180 -EngineRoot engine

  The script is ASCII-only (PowerShell 5.1 friendly), uses .NET HttpWebRequest
  so it can read non-2xx responses and binary PNG bodies, and leaves the
  server at its initial revision (every apply / redo / restore is undone). It
  covers:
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
#>
param(
  [string]$Base = 'http://127.0.0.1:4180',
  [string]$EngineRoot = ''
)

$ErrorActionPreference = 'Stop'
$script:pass = 0
$script:fail = 0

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

# empty undo stack
$undoEmpty = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
Check 'undo on empty stack -> 409 C_NO_UNDO + current_revision/generation' ($undoEmpty.Status -eq 409 -and $undoEmpty.Json.code -eq 'C_NO_UNDO' -and [int]$undoEmpty.Json.current_revision -eq $rev0 -and [int]$undoEmpty.Json.current_generation -eq ($gen0 + 2))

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

Write-Output ("RESULT pass={0} fail={1}" -f $script:pass, $script:fail)
if ($script:fail -gt 0) { exit 1 }
exit 0
