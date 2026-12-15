#requires -Version 5.1
<#
  live.ps1 - real-provider (DeepSeek) verification for nx-studio-server.

  PRECONDITION: the server must already be running in live mode, i.e. started
  with a non-empty DEEPSEEK_API_KEY in its environment. This script never reads,
  prints or stores the key; it only talks HTTP to the local server.

  Flow (one prompt -> review batch -> apply -> render + diff -> undo):
      GET  /api/state                  (provider/model must be deepseek/live)
      POST /api/prompt                 (real tool loop; prints model, attempts, timing, ops)
      POST /api/apply                  (real transaction + render + nx_image_diff)
      GET  /files/{before,after,diff}.png
      POST /api/undo                   (restore + re-render)
  Full JSON responses are saved under -OutDir for evidence (no secrets are
  present in them; state contains only the model name and provider label).

  Usage:
      powershell -ExecutionPolicy Bypass -File engine\crates\nx_studio_server\scripts\live.ps1 -Base http://127.0.0.1:4181 -EngineRoot engine
#>
param(
  [string]$Base = 'http://127.0.0.1:4181',
  [string]$EngineRoot = '',
  [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'
$script:pass = 0
$script:fail = 0
if ($OutDir -eq '') {
  if ($EngineRoot -ne '') { $OutDir = Join-Path $EngineRoot 'out/studio/verify' } else { $OutDir = Join-Path (Get-Location) 'out/studio/verify' }
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$promptText = 'Make the scene feel warm: warm the sunlight, warm the ground, and rename the hero cube to "Ember Cube".'

function Check {
  param([string]$Name, [bool]$Condition, [string]$Detail = '')
  if ($Condition) { $script:pass++; Write-Output ("PASS  {0}" -f $Name) }
  else { $script:fail++; Write-Output ("FAIL  {0}  {1}" -f $Name, $Detail) }
}

function Save-Json {
  param([string]$Name, [string]$Text)
  $path = Join-Path $OutDir $Name
  $utf8 = New-Object System.Text.UTF8Encoding($false)
  [System.IO.File]::WriteAllText($path, $Text, $utf8)
  return $path
}

function Invoke-Studio {
  param([string]$Method, [string]$Path, [string]$Body = $null)
  $uri = "{0}{1}" -f $Base, $Path
  $request = [System.Net.HttpWebRequest]::Create($uri)
  $request.Method = $Method
  $request.Timeout = 300000
  $request.ReadWriteTimeout = 300000
  $request.AllowAutoRedirect = $false
  $request.KeepAlive = $false
  $request.Proxy = $null
  if (-not [string]::IsNullOrEmpty($Body)) {
    $bytes = [System.Text.Encoding]::UTF8.GetBytes($Body)
    $request.ContentType = 'application/json'
    $request.ContentLength = $bytes.Length
    $stream = $request.GetRequestStream()
    $stream.Write($bytes, 0, $bytes.Length)
    $stream.Close()
  }
  $response = $null
  try { $response = $request.GetResponse() }
  catch [System.Net.WebException] {
    if ($_.Exception.Response) { $response = $_.Exception.Response } else { throw }
  }
  $status = [int]$response.StatusCode
  $buffer = New-Object System.IO.MemoryStream
  $stream = $response.GetResponseStream()
  $stream.CopyTo($buffer)
  $stream.Close()
  $response.Close()
  $bytes = $buffer.ToArray()
  $buffer.Close()
  $text = [System.Text.Encoding]::UTF8.GetString($bytes)
  $json = $null
  if ($text.TrimStart().StartsWith('{')) { try { $json = $text | ConvertFrom-Json } catch { $json = $null } }
  return [pscustomobject]@{ Status = $status; Bytes = $bytes; Text = $text; Json = $json }
}

function Get-State {
  $res = Invoke-Studio -Method 'GET' -Path '/api/state'
  if ($res.Status -ne 200) { throw ("GET /api/state failed: HTTP {0}" -f $res.Status) }
  return $res.Json
}

# `@($null).Count` is 1 in PowerShell; count optional diff arrays safely.
function Count-Of {
  param($Value)
  if ($null -eq $Value) { return 0 }
  return @($Value).Count
}

Write-Output ("== nx-studio-server LIVE verification @ {0}" -f $Base)

$stateRes = Invoke-Studio -Method 'GET' -Path '/api/state'
$state0 = $stateRes.Json
$rev0 = [int]$state0.revision
$logCount0 = @($state0.log).Count
Check 'GET /api/state -> 200' ($stateRes.Status -eq 200)
Check 'provider is live DeepSeek' ($state0.model.provider -eq 'deepseek' -and $state0.model.mode -eq 'live')
Write-Output ("INFO  model={0} provider={1} revision={2}" -f $state0.model.model, $state0.model.provider, $rev0)
$save0 = Save-Json 'live-state-before.json' $stateRes.Text

# ---- prompt through the real provider
$promptStarted = Get-Date
$promptRes = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body (@{ text = $promptText } | ConvertTo-Json -Compress)
$promptElapsed = [math]::Round(((Get-Date) - $promptStarted).TotalMilliseconds, 0)
$save1 = Save-Json 'live-prompt.json' $promptRes.Text
$p = $promptRes.Json
Check 'POST /api/prompt -> 200' ($promptRes.Status -eq 200) ("status=" + $promptRes.Status + " http_elapsed_ms=" + $promptElapsed)
if ($promptRes.Status -ne 200) {
  Write-Output ("FAIL  live prompt body: " + $promptRes.Text)
} else {
  $batch = $p.tool_call.arguments.batch
  $ops = @($batch.ops)
  $opLabels = @($ops | ForEach-Object { $_.op })
  Check 'tool_call is apply with a batch' ($p.tool_call.name -eq 'apply' -and $ops.Count -ge 1)
  Check 'requires_review is true' ($p.requires_review -eq $true)
  Check 'model is the configured DeepSeek model' ($p.model.provider -eq 'deepseek' -and $p.model.mode -eq 'live')
  Check 'batch is guarded by the snapshot revision' ([int]$batch.expected_revision -eq $rev0 -and $batch.dry_run -eq $false)
  Check 'plan/preview/timing present' (@($p.plan).Count -ge 3 -and $p.preview.revision_before -eq $rev0 -and $p.preview.revision_after -eq ($rev0 + 1) -and $p.timing.plan_ms -ge 0)
  Write-Output ("INFO  model={0} attempts={1} provider_ms={2} plan_ms={3} http_elapsed_ms={4}" -f $p.model.model, $p.attempts, $p.timing.provider_ms, $p.timing.plan_ms, $promptElapsed)
  Write-Output ("INFO  tool_call_id={0} ops=[{1}]" -f $p.tool_call_id, ($opLabels -join ', '))
  Write-Output ("INFO  diff: entities +{0}/-{1}/~{2} [{3}] materials +{4}/-{5}/~{6} [{7}]" -f (Count-Of $p.preview.diff.added_entities), (Count-Of $p.preview.diff.removed_entities), (Count-Of $p.preview.diff.changed_entities), ($p.preview.diff.changed_entities -join ','), (Count-Of $p.preview.diff.added_materials), (Count-Of $p.preview.diff.removed_materials), (Count-Of $p.preview.diff.changed_materials), ($p.preview.diff.changed_materials -join ','))
  $state1 = Get-State
  Check 'prompt did not change revision/log' ([int]$state1.revision -eq $rev0 -and @($state1.log).Count -eq $logCount0)

  # ---- apply the model's batch
  $applyBody = (@{ batch = $batch; prompt = $promptText } | ConvertTo-Json -Depth 12 -Compress)
  $applyStarted = Get-Date
  $applyRes = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $applyBody
  $applyElapsed = [math]::Round(((Get-Date) - $applyStarted).TotalMilliseconds, 0)
  $save2 = Save-Json 'live-apply.json' $applyRes.Text
  $a = $applyRes.Json
  Check 'POST /api/apply -> 200' ($applyRes.Status -eq 200) ("status=" + $applyRes.Status + " body=" + $applyRes.Text)
  if ($applyRes.Status -eq 200) {
    $outcome = $a.outcome
    Check 'apply revision +1, outcome matches' ([int]$a.revision -eq ($rev0 + 1) -and $outcome.kind -eq 'apply' -and [int]$outcome.revision_before -eq $rev0 -and [int]$outcome.revision_after -eq ($rev0 + 1))
    Check 'changed diff + image_diff metrics reported' ($outcome.diff -ne $null -and $outcome.image_diff.total_pixels -eq 230400 -and $outcome.render_ms -gt 0)
    Write-Output ("INFO  apply: revision {0} -> {1}, applied_ops={2}, apply_ms={3}, tx_ms={4}, render_ms={5}, http_elapsed_ms={6}" -f $outcome.revision_before, $outcome.revision_after, $outcome.applied_ops, $outcome.apply_ms, $outcome.tx_ms, $outcome.render_ms, $applyElapsed)
    Write-Output ("INFO  apply changed: entities +{0}/-{1}/~{2} [{3}] materials +{4}/-{5}/~{6} [{7}] settings_changed={8}" -f (Count-Of $outcome.diff.added_entities), (Count-Of $outcome.diff.removed_entities), (Count-Of $outcome.diff.changed_entities), ($outcome.diff.changed_entities -join ','), (Count-Of $outcome.diff.added_materials), (Count-Of $outcome.diff.removed_materials), (Count-Of $outcome.diff.changed_materials), ($outcome.diff.changed_materials -join ','), $outcome.diff.settings_changed)
    Write-Output ("INFO  apply image_diff: changed_pixels={0}/{1} ({2}%), mean_abs_error={3}, max_abs_error={4}, threshold={5}" -f $outcome.image_diff.changed_pixels, $outcome.image_diff.total_pixels, [math]::Round($outcome.image_diff.changed_ratio * 100, 3), [math]::Round($outcome.image_diff.mean_abs_error, 4), $outcome.image_diff.max_abs_error, $outcome.image_diff.threshold)
    Write-Output ("INFO  artifacts: before={0} after={1} diff={2} scene_after={3}" -f $outcome.artifacts.before, $outcome.artifacts.after, $outcome.artifacts.diff, $outcome.artifacts.scene_after)

    $before = Invoke-Studio -Method 'GET' -Path '/files/before.png'
    $after = Invoke-Studio -Method 'GET' -Path '/files/after.png'
    $diff = Invoke-Studio -Method 'GET' -Path '/files/diff.png'
    Check 'before/after/diff PNGs are served after live apply' ($before.Status -eq 200 -and $after.Status -eq 200 -and $diff.Status -eq 200 -and $before.Bytes.Length -gt 1000 -and $after.Bytes.Length -gt 1000 -and $diff.Bytes.Length -gt 1000)
    if ($EngineRoot -ne '') {
      $scenePath = Join-Path $EngineRoot 'out/studio/scene_after.json'
      $sceneAfter = Get-Content $scenePath -Raw -Encoding UTF8 | ConvertFrom-Json
      Check 'scene_after.json committed at revision +1' ([int]$sceneAfter.revision -eq ($rev0 + 1))
      if ($opLabels -contains 'rename') {
        $renameOps = @($ops | Where-Object { $_.op -eq 'rename' })
        $okRename = $true
        foreach ($op in $renameOps) {
          if ($sceneAfter.entities.($op.id).name -ne $op.name) { $okRename = $false }
        }
        Check 'rename op(s) landed in scene_after.json' $okRename
      }
    }

    # ---- undo
    $undoRes = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
    $save3 = Save-Json 'live-undo.json' $undoRes.Text
    $u = $undoRes.Json
    Check 'POST /api/undo -> 200 and revision restored' ($undoRes.Status -eq 200 -and [int]$u.revision -eq $rev0 -and [int]$u.outcome.revision_before -eq ($rev0 + 1) -and [int]$u.outcome.revision_after -eq $rev0 -and $u.can_undo -eq $false)
    if ($undoRes.Status -eq 200 -and $EngineRoot -ne '') {
      $sceneRestored = Get-Content (Join-Path $EngineRoot 'out/studio/scene_after.json') -Raw -Encoding UTF8 | ConvertFrom-Json
      Check 'undo restored scene_after.json to revision 0 / original content' ([int]$sceneRestored.revision -eq $rev0 -and $sceneRestored.entities.hero_cube.name -eq 'Hero Cube' -and [int]$sceneRestored.entities.sun.light.intensity -eq 10000)
      if ($u.outcome.image_diff -ne $null) {
        Write-Output ("INFO  undo image_diff (reverted visual delta): changed_pixels={0}/{1} ({2}%), mean_abs_error={3}" -f $u.outcome.image_diff.changed_pixels, $u.outcome.image_diff.total_pixels, [math]::Round($u.outcome.image_diff.changed_ratio * 100, 3), [math]::Round($u.outcome.image_diff.mean_abs_error, 4))
      }
      Write-Output ("INFO  undo: revision {0} -> {1}, undo_ms={2}, render_ms={3}" -f $u.outcome.revision_before, $u.outcome.revision_after, $u.outcome.undo_ms, $u.outcome.render_ms)
    }
  }
  Write-Output ("INFO  saved evidence: {0} | {1} | {2}" -f $save1, $save2, $save3)
}

Write-Output ("RESULT LIVE pass={0} fail={1}" -f $script:pass, $script:fail)
if ($script:fail -gt 0) { exit 1 }
exit 0
