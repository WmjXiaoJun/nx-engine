#requires -Version 5.1
<#
  smoke.ps1 - contract smoke test for nx-studio-server (mock provider path).

  Runs against an ALREADY RUNNING server (start it yourself):
      cargo run -p nx_studio_server --bin nx-studio-server -- --port 4180
      # or: engine\target\debug\nx-studio-server.exe --port 4180
      powershell -ExecutionPolicy Bypass -File engine\crates\nx_studio_server\scripts\smoke.ps1 -Base http://127.0.0.1:4180 -EngineRoot engine

  The script is ASCII-only (PowerShell 5.1 friendly), uses .NET HttpWebRequest
  so it can read non-2xx responses and binary PNG bodies, and leaves the
  server at its initial revision (every apply is undone). It covers:
    * static files, media files (PNG), 404/405/413
    * GET /api/state contract fields
    * POST /api/prompt: pending tool_call, no state/log/revision change
    * POST /api/apply: revision +1, before/after/diff PNGs, outcome, log, scene_after.json
    * POST /api/undo: revision rollback, artifacts refreshed, empty-stack 409
    * bad batches: C_PARSE / C_REVISION / C_MISSING / C_VALIDATION / E_DRY_RUN,
      including atomic rollback of a mid-batch failure
    * second prompt at revision 1 (expected_revision follows the real store)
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

Write-Output ("== nx-studio-server smoke @ {0}" -f $Base)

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

# ---------------------------------------------------------------- state contract
$s0 = Get-State
$rev0 = [int]$s0.revision
Check 'state.revision is a non-negative integer' ($s0.revision -ne $null -and $rev0 -ge 0)
Check 'state.scene_summary has real scene facts' ($s0.scene_summary.entities -eq 5 -and $s0.scene_summary.materials -eq 3 -and $s0.scene_summary.hero -eq 'hero_cube')
Check 'state.scene_summary.light is the real sun' ($s0.scene_summary.light.id -eq 'sun' -and $s0.scene_summary.light.type -eq 'directional' -and [int]$s0.scene_summary.light.intensity -eq 10000 -and $s0.scene_summary.light.color[1] -eq 0.93)
Check 'state.scene_summary.resolution/active_camera' ($s0.scene_summary.resolution.width -eq 640 -and $s0.scene_summary.resolution.height -eq 360 -and $s0.scene_summary.active_camera -eq 'camera')
Check 'state.files are same-origin paths' ($s0.files.before -eq '/files/before.png' -and $s0.files.after -eq '/files/after.png' -and $s0.files.diff -eq '/files/diff.png')
Check 'state.model + server contract' ($s0.model.provider -eq 'mock' -and $s0.model.mode -eq 'mock' -and $s0.server.contract -eq 'studio-v0' -and $s0.server.mode -eq 'engine')
Check 'state.can_undo/undo_depth/undo_limit' ($s0.can_undo -eq $false -and $s0.undo_depth -eq 0 -and [int]$s0.undo_limit -eq 128)
Check 'state.log has startup entries' (@($s0.log).Count -ge 2 -and (Find-LogEvent $s0 'studio.start').Count -eq 1 -and (Find-LogEvent $s0 'studio.mode').Count -eq 1)
$logCount0 = @($s0.log).Count

# ---------------------------------------------------------------- prompt (no state change)
$promptRes = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body '{"text":"warm the key light, warm the ground, rename the red cube to Ember Cube"}'
$p = $promptRes.Json
Check 'POST /api/prompt -> 200' ($promptRes.Status -eq 200) ("status=" + $promptRes.Status + " " + $promptRes.Text)
Check 'prompt.tool_call is apply with a batch' ($p.tool_call.name -eq 'apply' -and $p.tool_call.arguments.batch.ops -ne $null)
$batch = $p.tool_call.arguments.batch
Check 'prompt batch: expected_revision/current, dry_run=false, 3 ops' ([int]$batch.expected_revision -eq $rev0 -and $batch.dry_run -eq $false -and @($batch.ops).Count -eq 3)
Check 'prompt.requires_review is true' ($p.requires_review -eq $true)
Check 'prompt.preview diff/changed/revision_after' ($p.preview.revision_before -eq $rev0 -and $p.preview.revision_after -eq ($rev0 + 1) -and @($p.preview.diff.changed_entities).Count -eq 2 -and @($p.preview.diff.changed_materials).Count -eq 1)
Check 'prompt.plan has 4 steps + assistant_message + timing' (@($p.plan).Count -eq 4 -and $p.assistant_message.Length -gt 0 -and $p.timing.plan_ms -ge 0)
Check 'prompt.model is the mock planner' ($p.model.provider -eq 'mock' -and $p.model.model -eq 'nx-studio-mock' -and [int]$p.attempts -eq 1)
$s1 = Get-State
Check 'prompt leaves revision unchanged' ([int]$s1.revision -eq $rev0)
Check 'prompt leaves log unchanged' (@($s1.log).Count -eq $logCount0)
Check 'prompt leaves can_undo unchanged' ($s1.can_undo -eq $false)

# ---------------------------------------------------------------- apply
$applyBody = (@{ batch = $batch; prompt = 'warm the key light, warm the ground, rename the red cube to Ember Cube' } | ConvertTo-Json -Depth 12 -Compress)
$applyRes = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $applyBody
$a = $applyRes.Json
Check 'POST /api/apply -> 200' ($applyRes.Status -eq 200) ("status=" + $applyRes.Status + " " + $applyRes.Text)
Check 'apply outcome: apply, 3 ops, revision +1' ($a.outcome.kind -eq 'apply' -and [int]$a.outcome.applied_ops -eq 3 -and [int]$a.outcome.revision_before -eq $rev0 -and [int]$a.outcome.revision_after -eq ($rev0 + 1))
Check 'apply state: revision +1, can_undo, undo_depth 1' ([int]$a.revision -eq ($rev0 + 1) -and $a.can_undo -eq $true -and [int]$a.undo_depth -eq 1)
Check 'apply diff reports changed entities/materials' (@($a.outcome.diff.changed_entities).Count -eq 2 -and @($a.outcome.diff.changed_materials).Count -eq 1)
Check 'apply light color/intensity updated in state' ($a.scene_summary.light.color[1] -eq 0.62 -and $a.scene_summary.light.color[2] -eq 0.3 -and [int]$a.scene_summary.light.intensity -eq 12000)
Check 'apply outcome has image_diff metrics' ($a.outcome.image_diff.total_pixels -eq 230400 -and $a.outcome.image_diff.changed_pixels -gt 0 -and $a.outcome.render_ms -gt 0 -and $a.outcome.image_diff.threshold -eq 8)
Check 'apply log entry appended with ops/apply_ms/render_ms' ((Find-LogEvent $a 'apply').Count -ge 1 -and @($a.log).Count -eq ($logCount0 + 1))
Check 'apply outcome.artifacts lists the three PNGs + scene_after.json' ($a.outcome.artifacts.before -like '*before.png' -and $a.outcome.artifacts.after -like '*after.png' -and $a.outcome.artifacts.diff -like '*diff.png' -and $a.outcome.artifacts.scene_after -like '*scene_after.json')

$beforeAfter = Invoke-Studio -Method 'GET' -Path '/files/before.png'
$afterAfter = Invoke-Studio -Method 'GET' -Path '/files/after.png'
$diffAfter = Invoke-Studio -Method 'GET' -Path '/files/diff.png'
Check 'GET /files/* after apply -> 200' ($beforeAfter.Status -eq 200 -and $afterAfter.Status -eq 200 -and $diffAfter.Status -eq 200 -and $diffAfter.Bytes.Length -gt 1000)
Check 'before/after are distinct images' ((Get-Hash $beforeAfter.Bytes) -ne (Get-Hash $afterAfter.Bytes))

if ($EngineRoot -ne '') {
  $sceneAfterPath = Join-Path $EngineRoot 'out/studio/scene_after.json'
  $sceneAfter = Get-Content $sceneAfterPath -Raw -Encoding UTF8 | ConvertFrom-Json
  Check 'scene_after.json: revision advanced + hero renamed' ([int]$sceneAfter.revision -eq ($rev0 + 1) -and $sceneAfter.entities.hero_cube.name -eq 'Ember Cube')
  Check 'scene_after.json: sun light + ground material committed' ($sceneAfter.entities.sun.light.color[1] -eq 0.62 -and [int]$sceneAfter.entities.sun.light.intensity -eq 12000 -and $sceneAfter.materials.ground.base_color[0] -eq 0.3)
}

# ---------------------------------------------------------------- prompt at revision 1
$p2Res = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body '{"text":"make it warm again"}'
$p2 = $p2Res.Json
Check 'prompt at rev+1 -> expected_revision follows the store' ($p2Res.Status -eq 200 -and [int]$p2.tool_call.arguments.batch.expected_revision -eq ($rev0 + 1) -and [int]$p2.preview.revision_before -eq ($rev0 + 1) -and [int]$p2.preview.revision_after -eq ($rev0 + 2))
$s2 = Get-State
Check 'second prompt still changes nothing' ([int]$s2.revision -eq ($rev0 + 1) -and @($s2.log).Count -eq ($logCount0 + 1))

# ---------------------------------------------------------------- undo
$undoRes = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
$u = $undoRes.Json
Check 'POST /api/undo -> 200' ($undoRes.Status -eq 200) ("status=" + $undoRes.Status + " " + $undoRes.Text)
Check 'undo: revision back, undo_depth 0, can_undo false' ([int]$u.revision -eq $rev0 -and [int]$u.outcome.revision_before -eq ($rev0 + 1) -and [int]$u.outcome.revision_after -eq $rev0 -and $u.can_undo -eq $false -and [int]$u.undo_depth -eq 0)
Check 'undo restores light color/intensity' ($u.scene_summary.light.color[1] -eq 0.93 -and $u.scene_summary.light.color[2] -eq 0.84 -and [int]$u.scene_summary.light.intensity -eq 10000)
Check 'undo outcome has semantic diff + image_diff + undo_ms' (@($u.outcome.diff.changed_entities).Count -eq 2 -and $u.outcome.image_diff.changed_pixels -gt 0 -and $u.outcome.undo_ms -gt 0)
Check 'undo log entry appended' ((Find-LogEvent $u 'undo').Count -ge 1 -and @($u.log).Count -eq ($logCount0 + 2))
$beforeUndo = Invoke-Studio -Method 'GET' -Path '/files/before.png'
$afterUndo = Invoke-Studio -Method 'GET' -Path '/files/after.png'
Check 'undo refreshes artifacts: after == before == restored scene' ($beforeUndo.Status -eq 200 -and $afterUndo.Status -eq 200 -and (Get-Hash $beforeUndo.Bytes) -eq (Get-Hash $afterUndo.Bytes))
if ($EngineRoot -ne '') {
  $sceneAfter2 = Get-Content (Join-Path $EngineRoot 'out/studio/scene_after.json') -Raw -Encoding UTF8 | ConvertFrom-Json
  Check 'scene_after.json back to rev0 + original names/values' ([int]$sceneAfter2.revision -eq $rev0 -and $sceneAfter2.entities.hero_cube.name -eq 'Hero Cube' -and $sceneAfter2.entities.sun.light.color[1] -eq 0.93)
}

# empty undo stack
$undoEmpty = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
Check 'undo on empty stack -> 409 C_NO_UNDO' ($undoEmpty.Status -eq 409 -and $undoEmpty.Json.code -eq 'C_NO_UNDO')

# ---------------------------------------------------------------- bad batches: state unchanged
$stateBeforeBad = Get-State
$badCases = @(
  @{ Name = 'unknown op -> 400 C_PARSE + op_index'; Body = '{"ops":[{"op":"nope","id":"x"}]}'; Status = 400; Code = 'C_PARSE'; OpIndex = 0 },
  @{ Name = 'unknown op field -> 400 C_PARSE'; Body = '{"ops":[{"op":"rename","id":"hero_cube","name":"x","extra":1}]}'; Status = 400; Code = 'C_PARSE'; OpIndex = 0 },
  @{ Name = 'ops not array -> 400 C_PARSE'; Body = '{"ops":"nope"}'; Status = 400; Code = 'C_PARSE'; OpIndex = $null },
  @{ Name = 'mixed batch/ops -> 400 E_BAD_REQUEST'; Body = '{"batch":{"ops":[]},"ops":[]}'; Status = 400; Code = 'E_BAD_REQUEST'; OpIndex = $null },
  @{ Name = 'dry_run true -> 400 E_DRY_RUN'; Body = '{"ops":[],"dry_run":true}'; Status = 400; Code = 'E_DRY_RUN'; OpIndex = $null },
  @{ Name = 'stale revision -> 409 C_REVISION'; Body = ('{"batch":{"expected_revision":99,"ops":[{"op":"rename","id":"hero_cube","name":"Nope"}]}}'); Status = 409; Code = 'C_REVISION'; OpIndex = $null },
  @{ Name = 'missing entity -> 422 C_MISSING + op_index'; Body = '{"ops":[{"op":"delete","id":"ghost"}]}'; Status = 422; Code = 'C_MISSING'; OpIndex = 0 },
  @{ Name = 'empty rename -> 422 C_VALIDATION + details'; Body = '{"ops":[{"op":"rename","id":"hero_cube","name":""}]}'; Status = 422; Code = 'C_VALIDATION'; OpIndex = $null },
  @{ Name = 'set revision -> 422 C_FORBIDDEN_PATH'; Body = '{"ops":[{"op":"set","path":"revision","value":9}]}'; Status = 422; Code = 'C_FORBIDDEN_PATH'; OpIndex = 0 },
  @{ Name = 'bad JSON -> 400 E_BAD_JSON'; Body = '{not json'; Status = 400; Code = 'E_BAD_JSON'; OpIndex = $null },
  @{ Name = 'missing body -> 400 C_PARSE'; Body = ''; Status = 400; Code = 'C_PARSE'; OpIndex = $null }
)
foreach ($case in $badCases) {
  $res = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $case.Body
  $ok = ($res.Status -eq $case.Status -and $res.Json.code -eq $case.Code -and $res.Json.error -is [string])
  if ($case.OpIndex -ne $null) { $ok = $ok -and ([int]$res.Json.op_index -eq [int]$case.OpIndex) }
  if ($case.Code -eq 'C_VALIDATION') { $ok = $ok -and (@($res.Json.details).Count -ge 1) }
  Check ("apply " + $case.Name) $ok ("status=" + $res.Status + " body=" + $res.Text)
}

# atomic rollback: op 0 valid, op 1 fails -> nothing committed
$atomicBody = '{"ops":[{"op":"rename","id":"hero_cube","name":"Atomic Probe"},{"op":"delete","id":"ghost"}]}'
$atomic = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $atomicBody
Check 'mid-batch failure -> 422 C_MISSING op_index=1' ($atomic.Status -eq 422 -and $atomic.Json.code -eq 'C_MISSING' -and [int]$atomic.Json.op_index -eq 1)
$stateAfterBad = Get-State
Check 'all rejected batches leave state/log/undo untouched' ([int]$stateAfterBad.revision -eq [int]$stateBeforeBad.revision -and @($stateAfterBad.log).Count -eq @($stateBeforeBad.log).Count -and $stateAfterBad.can_undo -eq $false)
if ($EngineRoot -ne '') {
  $sceneAfter3 = Get-Content (Join-Path $EngineRoot 'out/studio/scene_after.json') -Raw -Encoding UTF8 | ConvertFrom-Json
  Check 'mid-batch failure did not touch scene_after.json' ($sceneAfter3.entities.hero_cube.name -eq 'Hero Cube' -and [int]$sceneAfter3.revision -eq $rev0)
}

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

# 413 body limit (70 KiB > 64 KiB)
$big = [System.Text.Encoding]::UTF8.GetBytes('{"text":"' + ('a' * 70000) + '"}')
$e413 = Invoke-Studio -Method 'POST' -Path '/api/prompt' -RawBody $big
Check 'oversized prompt body -> 413 E_BODY_TOO_LARGE' ($e413.Status -eq 413 -and $e413.Json.code -eq 'E_BODY_TOO_LARGE') ("status=" + $e413.Status)

# final consistency
$final = Get-State
Check 'final state: original revision, undo empty, only audit log grew' ([int]$final.revision -eq $rev0 -and $final.can_undo -eq $false -and [int]$final.undo_depth -eq 0 -and @($final.log).Count -eq ($logCount0 + 2))

Write-Output ("RESULT pass={0} fail={1}" -f $script:pass, $script:fail)
if ($script:fail -gt 0) { exit 1 }
exit 0
