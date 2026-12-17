#requires -Version 5.1
<#
  live.ps1 - real-provider (DeepSeek) verification for nx-studio-server v2.

  PRECONDITION: the server must already be running in live mode, i.e. started
  with a non-empty DEEPSEEK_API_KEY in its environment (the key is only read at
  startup). This script never reads, prints or stores the key; it only talks
  HTTP to the local server.

  P2-1: project state persists by default, and this script expects a FRESH
  server at rev0/gen0 with empty checkpoints/usage. Start the server with
  --fresh and an isolated state file, e.g.
      .\target\debug\nx-studio-server.exe --port 4181 --fresh --state-file out/studio/verify/live-state.json
  (It still works with --no-persist.) The state file is auto-saved by the server
  after the prompt/mutations below; the script itself only reads/writes HTTP.

  Flow (fresh live server expected):
      GET  /api/state                 current deepseek/deepseek-flash, rev 0 / gen 0
      GET  /api/models                DeepSeek flash + v4-pro ready, mock ready, local interface_only
      GET  /api/models?probe=1        optional provider /models merge (deepseek-flash / deepseek-v4-pro)
      POST /api/prompt (flash)        real tool loop; guards expected_revision + expected_generation
      POST /api/apply                 real transaction + render + nx_image_diff (rev1 / gen1)
      POST /api/undo / POST /api/redo rev0/gen2 -> rev1/gen3
      POST /api/checkpoint            cp-1 at rev1/gen3 (label live-checkpoint)
      POST /api/model                 switch to deepseek/deepseek-v4-pro (ready)
      POST /api/prompt (v4-pro)       real tool loop with the switched model
      POST /api/apply                 rev2 / gen4
      POST /api/restore cp-1          rev3 / gen5: content == cp-1 snapshot, undoable, redo cleared
      POST /api/undo / POST /api/redo rev2/gen6 -> rev3/gen7
      POST /api/undo x3               rev2/gen8 -> rev1/gen9 -> rev0/gen10
      POST /api/model mock            current mock; POST /api/prompt -> mock batch (no apply, state unchanged)
      POST /api/model deepseek/deepseek-flash   switch back
      GET  /api/usage                 3 requests, attempts summed, real token counts
      GET  /api/state + /api/scene    final rev0/gen10, checkpoints 1, original scene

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

$flashPrompt = 'Make the scene feel warm: warm the sunlight, warm the ground, and rename the hero cube to "Ember Cube".'
$v4Prompt = 'Make the scene feel cool: set the sun light to a cool blue and rename the hero cube to "Frost Cube".'
$mockPrompt = 'Offline mock prompt for usage accounting.'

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

function Get-Json {
  param([string]$Path)
  $res = Invoke-Studio -Method 'GET' -Path $Path
  if ($res.Status -ne 200) { throw ("GET {0} failed: HTTP {1} {2}" -f $Path, $res.Status, $res.Text) }
  return $res.Json
}

function Get-State { return Get-Json '/api/state' }

function Scene-ContentKey {
  param($Scene)
  # Content-only comparison (ignores the scene document revision).
  $parts = @(
    ($Scene.entities | ConvertTo-Json -Depth 12 -Compress),
    ($Scene.materials | ConvertTo-Json -Depth 12 -Compress),
    ($Scene.settings | ConvertTo-Json -Depth 12 -Compress)
  )
  return ($parts -join '|')
}

function Find-LogEvent {
  param($State, [string]$Event)
  return ,@($State.log | Where-Object { $_.event -eq $Event })
}

Write-Output ("== nx-studio-server LIVE v2 verification @ {0}" -f $Base)

# ---------------------------------------------------------------- state + models
$stateRes = Invoke-Studio -Method 'GET' -Path '/api/state'
$s0 = $stateRes.Json
$save = Save-Json 'live-state-before.json' $stateRes.Text
$rev = 0; $gen = 0; $logCount = @($s0.log).Count
Check 'GET /api/state -> 200' ($stateRes.Status -eq 200)
Check 'default live model is deepseek/deepseek-flash at rev0/gen0' ($s0.model.id -eq 'deepseek/deepseek-flash' -and $s0.model.provider -eq 'deepseek' -and $s0.model.mode -eq 'live' -and [int]$s0.revision -eq 0 -and [int]$s0.generation -eq 0 -and $s0.can_undo -eq $false -and $s0.can_redo -eq $false)
Write-Output ("INFO  state: model={0} provider={1} model_name={2} revision={3} generation={4}" -f $s0.model.id, $s0.model.provider, $s0.model.model, $s0.revision, $s0.generation)

$modelsRes = Invoke-Studio -Method 'GET' -Path '/api/models'
$models = $modelsRes.Json
$save = Save-Json 'live-models.json' $modelsRes.Text
$entries = @($models.models)
$mFlash = @($entries | Where-Object { $_.id -eq 'deepseek/deepseek-flash' })[0]
$mV4 = @($entries | Where-Object { $_.id -eq 'deepseek/deepseek-v4-pro' })[0]
$mMock = @($entries | Where-Object { $_.id -eq 'mock' })[0]
$mLocal = @($entries | Where-Object { $_.id -eq 'local/qwen2.5-0.5b-instruct' })[0]
Check 'GET /api/models -> 200: current deepseek/deepseek-flash ready' ($modelsRes.Status -eq 200 -and $models.current.id -eq 'deepseek/deepseek-flash' -and $models.current.provider -eq 'deepseek' -and $models.current.status -eq 'ready')
Check 'DeepSeek flash + v4-pro are ready with env key; mock ready; local interface_only' ($mFlash.status -eq 'ready' -and $mFlash.reason -eq $null -and $mV4.status -eq 'ready' -and $mV4.model -eq 'deepseek-v4-pro' -and $mMock.status -eq 'ready' -and $mLocal.status -eq 'interface_only' -and $mLocal.reason.Length -gt 10)
Check 'models list includes 5 builtin entries' ($entries.Count -ge 5)

# optional provider /models probe (6s timeout): merge + discovery summary
$probeRes = Invoke-Studio -Method 'GET' -Path '/api/models?probe=1'
$probe = $probeRes.Json
$save = Save-Json 'live-models-probe.json' $probeRes.Text
$discovered = @()
if ($probe.probe.ok -eq $true) { $discovered = @($probe.probe.discovered) }
Check 'GET /api/models?probe=1 -> provider /models succeeded (real network call)' ($probeRes.Status -eq 200 -and $probe.probe.ok -eq $true)
Check 'provider /models discovered deepseek-flash (and merged list still has current/models)' ($discovered -contains 'deepseek/deepseek-flash' -and @($probe.models).Count -ge 5 -and $probe.current.id -eq 'deepseek/deepseek-flash') ("discovered=[" + ($discovered -join ', ') + "]")
Write-Output ("INFO  probe discovered: [{0}]" -f ($discovered -join ', '))

# ---------------------------------------------------------------- prompt #1 (deepseek-flash)
$tPrompt1 = Get-Date
$p1Res = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body (@{ text = $flashPrompt } | ConvertTo-Json -Compress)
$save = Save-Json 'live-prompt-flash.json' $p1Res.Text
$p1 = $p1Res.Json
$elapsed = [math]::Round(((Get-Date) - $tPrompt1).TotalMilliseconds, 0)
Check 'flash prompt -> 200 with apply tool_call + DeepSeek model' ($p1Res.Status -eq 200 -and $p1.tool_call.name -eq 'apply' -and $p1.model.provider -eq 'deepseek' -and $p1.model.id -eq 'deepseek/deepseek-flash')
if ($p1Res.Status -ne 200) { Write-Output ("FAIL  flash prompt body: " + $p1Res.Text) }
$flashBatch = $p1.tool_call.arguments.batch
$flashOps = @($flashBatch.ops)
$flashLabels = @($flashOps | ForEach-Object { $_.op })
Check 'flash batch guards expected_revision 0 + expected_generation 0, dry_run false, ops >= 1' ([int]$flashBatch.expected_revision -eq 0 -and [int]$flashBatch.expected_generation -eq 0 -and $flashBatch.dry_run -eq $false -and $flashOps.Count -ge 1)
Check 'flash preview generation 0 -> 1 and revision 0 -> 1' ([int]$p1.preview.revision_before -eq 0 -and [int]$p1.preview.revision_after -eq 1 -and [int]$p1.preview.generation_before -eq 0 -and [int]$p1.preview.generation_after -eq 1)
Write-Output ("INFO  flash: model={0} attempts={1} provider_ms={2} plan_ms={3} http_ms={4}" -f $p1.model.model, $p1.attempts, $p1.timing.provider_ms, $p1.timing.plan_ms, $elapsed)
Write-Output ("INFO  flash ops=[{0}] usage_in={1} usage_out={2} reasoning={3}" -f ($flashLabels -join ', '), $p1.usage.input_tokens, $p1.usage.output_tokens, $p1.usage.reasoning_tokens)
$s1 = Get-State
Check 'flash prompt leaves revision/generation/log unchanged (only usage increments)' ([int]$s1.revision -eq 0 -and [int]$s1.generation -eq 0 -and @($s1.log).Count -eq $logCount -and [int]$s1.usage.requests -eq 1 -and [int]$s1.usage.attempts -eq [int]$p1.attempts)

# apply flash batch
$tApply = Get-Date
$a1Res = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body (@{ batch = $flashBatch; prompt = $flashPrompt } | ConvertTo-Json -Depth 12 -Compress)
$save = Save-Json 'live-apply-flash.json' $a1Res.Text
$a1 = $a1Res.Json
$elapsed = [math]::Round(((Get-Date) - $tApply).TotalMilliseconds, 0)
Check 'flash apply -> 200: rev 0->1, gen 0->1, applied_ops, outcome' ($a1Res.Status -eq 200 -and [int]$a1.revision -eq 1 -and [int]$a1.generation -eq 1 -and $a1.outcome.kind -eq 'apply' -and [int]$a1.outcome.generation_before -eq 0 -and [int]$a1.outcome.generation_after -eq 1 -and [int]$a1.outcome.applied_ops -eq $flashOps.Count)
if ($a1Res.Status -eq 200) {
  Write-Output ("INFO  flash apply: rev {0}->{1} gen {2}->{3} apply_ms={4} render_ms={5} changed=[{6}] image_diff={7}/{8} ({9}%)" -f $a1.outcome.revision_before, $a1.outcome.revision_after, $a1.outcome.generation_before, $a1.outcome.generation_after, $a1.outcome.apply_ms, $a1.outcome.render_ms, (@($a1.outcome.diff.changed_entities) -join ','), $a1.outcome.image_diff.changed_pixels, $a1.outcome.image_diff.total_pixels, [math]::Round($a1.outcome.image_diff.changed_ratio * 100, 3))
  Write-Output ("INFO  flash image_diff: mean_abs_error={0} max_abs_error={1} threshold={2}" -f [math]::Round($a1.outcome.image_diff.mean_abs_error, 4), $a1.outcome.image_diff.max_abs_error, $a1.outcome.image_diff.threshold)
  $warmSceneRes = Invoke-Studio -Method 'GET' -Path '/api/scene'
  $warmScene = $warmSceneRes.Json.scene
  $save = Save-Json 'live-scene-after-flash.json' $warmSceneRes.Text
  Check 'flash apply changed entities/materials and produced a visual delta' ((@($a1.outcome.diff.changed_entities).Count + @($a1.outcome.diff.changed_materials).Count) -ge 1 -and [int]$a1.outcome.image_diff.changed_pixels -gt 0 -and [int]$a1.outcome.image_diff.total_pixels -eq 230400)
  $heroName = $warmScene.entities.hero_cube.name
  $lightColor = $warmScene.entities.sun.light.color
  Write-Output ("INFO  warm scene: hero={0} sun_color=[{1}] sun_intensity={2} ground_base=[{3}]" -f $heroName, ($lightColor -join ', '), $warmScene.entities.sun.light.intensity, ($warmScene.materials.ground.base_color -join ', '))
  $rev = 1; $gen = 1; $logCount += 1
}

# undo / redo
$uRes = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
$save = Save-Json 'live-undo.json' $uRes.Text
$u = $uRes.Json
Check 'undo -> rev 0 / gen 2, can_redo true, image_diff visual delta present' ($uRes.Status -eq 200 -and [int]$u.revision -eq 0 -and [int]$u.generation -eq 2 -and [int]$u.outcome.generation_after -eq 2 -and $u.can_redo -eq $true -and $u.can_undo -eq $false -and $u.outcome.image_diff.changed_pixels -gt 0)
$rev = 0; $gen = 2; $logCount += 1
$redoRes = Invoke-Studio -Method 'POST' -Path '/api/redo' -Body '{}'
$save = Save-Json 'live-redo.json' $redoRes.Text
$r = $redoRes.Json
Check 'redo -> rev 1 / gen 3, content == flash-applied warm scene, redo cleared' ($redoRes.Status -eq 200 -and [int]$r.revision -eq 1 -and [int]$r.generation -eq 3 -and [int]$r.outcome.generation_after -eq 3 -and $r.can_redo -eq $false -and $r.can_undo -eq $true -and $r.outcome.image_diff.changed_pixels -gt 0)
$rev = 1; $gen = 3; $logCount += 1
$afterRedo = Get-Json '/api/scene'
Check 'redo content equals the warm flash scene (entities/materials/settings)' ((Scene-ContentKey $afterRedo.scene) -eq (Scene-ContentKey $warmScene))

# ---------------------------------------------------------------- checkpoint cp-1 at rev1/gen3
$cpRes = Invoke-Studio -Method 'POST' -Path '/api/checkpoint' -Body '{"label":"live-checkpoint"}'
$save = Save-Json 'live-checkpoint.json' $cpRes.Text
$cp = $cpRes.Json
Check 'POST /api/checkpoint -> 201 cp-1 (live-checkpoint) at rev1/gen3, rev/gen unchanged' ($cpRes.Status -eq 201 -and $cp.checkpoint.id -eq 'cp-1' -and $cp.checkpoint.label -eq 'live-checkpoint' -and [int]$cp.checkpoint.revision -eq 1 -and [int]$cp.checkpoint.generation -eq 3 -and [int]$cp.revision -eq 1 -and [int]$cp.generation -eq 3 -and @($cp.state.checkpoints).Count -eq 1)
$logCount += 1
$cpScene = Get-Json '/api/scene'
$cpContentKey = Scene-ContentKey $cpScene.scene
$cpHero = $cpScene.scene.entities.hero_cube.name
$cpSunColor = $cpScene.scene.entities.sun.light.color
Write-Output ("INFO  cp-1 snapshot: hero={0} sun_color=[{1}]" -f $cpHero, ($cpSunColor -join ', '))

# ---------------------------------------------------------------- switch to deepseek/deepseek-v4-pro
$swRes = Invoke-Studio -Method 'POST' -Path '/api/model' -Body '{"id":"deepseek/deepseek-v4-pro"}'
$save = Save-Json 'live-model-switch.json' $swRes.Text
$sw = $swRes.Json
Check 'POST /api/model deepseek/deepseek-v4-pro -> 200 current v4-pro ready' ($swRes.Status -eq 200 -and $sw.current.id -eq 'deepseek/deepseek-v4-pro' -and $sw.current.provider -eq 'deepseek' -and $sw.current.model -eq 'deepseek-v4-pro' -and $sw.current.status -eq 'ready')
$swState = Get-State
Check 'model switch does not change scene/revision/generation/checkpoints; log gains model.switch' ([int]$swState.revision -eq 1 -and [int]$swState.generation -eq 3 -and @($swState.checkpoints).Count -eq 1 -and $swState.model.id -eq 'deepseek/deepseek-v4-pro' -and @($swState.log).Count -eq ($logCount + 1) -and $swState.log[-1].event -eq 'model.switch' -and $swState.log[-1].provider -eq 'deepseek')
$logCount += 1

# ---------------------------------------------------------------- prompt #2 (deepseek/deepseek-v4-pro)
$tPrompt2 = Get-Date
$p2Res = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body (@{ text = $v4Prompt } | ConvertTo-Json -Compress)
$save = Save-Json 'live-prompt-v4.json' $p2Res.Text
$p2 = $p2Res.Json
$elapsed = [math]::Round(((Get-Date) - $tPrompt2).TotalMilliseconds, 0)
Check 'v4-pro prompt -> 200 with apply tool_call using the switched model' ($p2Res.Status -eq 200 -and $p2.tool_call.name -eq 'apply' -and $p2.model.provider -eq 'deepseek' -and $p2.model.id -eq 'deepseek/deepseek-v4-pro')
if ($p2Res.Status -ne 200) { Write-Output ("FAIL  v4 prompt body: " + $p2Res.Text) }
if ($p2Res.Status -eq 200) {
  $v4Batch = $p2.tool_call.arguments.batch
  $v4Ops = @($v4Batch.ops)
  $v4Labels = @($v4Ops | ForEach-Object { $_.op })
  Check 'v4 batch guards expected_revision 1 + expected_generation 3, ops >= 1' ([int]$v4Batch.expected_revision -eq 1 -and [int]$v4Batch.expected_generation -eq 3 -and $v4Batch.dry_run -eq $false -and $v4Ops.Count -ge 1)
  Write-Output ("INFO  v4-pro: model={0} attempts={1} provider_ms={2} plan_ms={3} http_ms={4}" -f $p2.model.model, $p2.attempts, $p2.timing.provider_ms, $p2.timing.plan_ms, $elapsed)
  Write-Output ("INFO  v4 ops=[{0}] usage_in={1} usage_out={2} reasoning={3}" -f ($v4Labels -join ', '), $p2.usage.input_tokens, $p2.usage.output_tokens, $p2.usage.reasoning_tokens)
  $tApply2 = Get-Date
  $a2Res = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body (@{ batch = $v4Batch; prompt = $v4Prompt } | ConvertTo-Json -Depth 12 -Compress)
  $save = Save-Json 'live-apply-v4.json' $a2Res.Text
  $a2 = $a2Res.Json
  Check 'v4 apply -> 200: rev 1->2, gen 3->4, outcome + image_diff' ($a2Res.Status -eq 200 -and [int]$a2.revision -eq 2 -and [int]$a2.generation -eq 4 -and $a2.outcome.kind -eq 'apply' -and [int]$a2.outcome.generation_before -eq 3 -and [int]$a2.outcome.generation_after -eq 4 -and [int]$a2.outcome.image_diff.total_pixels -eq 230400)
  if ($a2Res.Status -eq 200) {
    Write-Output ("INFO  v4 apply: rev {0}->{1} gen {2}->{3} apply_ms={4} render_ms={5} changed=[{6}] image_diff={7}/{8} ({9}%)" -f $a2.outcome.revision_before, $a2.outcome.revision_after, $a2.outcome.generation_before, $a2.outcome.generation_after, $a2.outcome.apply_ms, $a2.outcome.render_ms, (@($a2.outcome.diff.changed_entities) -join ','), $a2.outcome.image_diff.changed_pixels, $a2.outcome.image_diff.total_pixels, [math]::Round($a2.outcome.image_diff.changed_ratio * 100, 3))
    $coolSceneRes = Invoke-Studio -Method 'GET' -Path '/api/scene'
    $coolScene = $coolSceneRes.Json.scene
    $save = Save-Json 'live-scene-after-v4.json' $coolSceneRes.Text
    $coolHero = $coolScene.entities.hero_cube.name
    $coolSunColor = $coolScene.entities.sun.light.color
    Write-Output ("INFO  cool scene: hero={0} sun_color=[{1}] sun_intensity={2}" -f $coolHero, ($coolSunColor -join ', '), $coolScene.entities.sun.light.intensity)
    $rev = 2; $gen = 4; $logCount += 1
  }
}

# ---------------------------------------------------------------- restore cp-1 -> rev3/gen5 (content == cp-1 snapshot)
$tRestore = Get-Date
$rsRes = Invoke-Studio -Method 'POST' -Path '/api/restore' -Body '{"id":"cp-1"}'
$save = Save-Json 'live-restore.json' $rsRes.Text
$rs = $rsRes.Json
$elapsed = [math]::Round(((Get-Date) - $tRestore).TotalMilliseconds, 0)
Check 'restore cp-1 -> 200: rev 2->3 (advances), gen 4->5, undoable, redo cleared' ($rsRes.Status -eq 200 -and $rs.outcome.kind -eq 'restore' -and [int]$rs.outcome.revision_before -eq 2 -and [int]$rs.outcome.revision_after -eq 3 -and [int]$rs.revision -eq 3 -and [int]$rs.generation -eq 5 -and $rs.can_undo -eq $true -and $rs.can_redo -eq $false -and [int]$rs.undo_depth -eq 3)
if ($rsRes.Status -eq 200) {
  Check 'restore outcome: checkpoint cp-1 / live-checkpoint, revision advanced (not cp revision), image_diff present' ($rs.outcome.checkpoint.id -eq 'cp-1' -and [int]$rs.outcome.checkpoint.revision -eq 1 -and $rs.outcome.checkpoint_label -eq 'live-checkpoint' -and [int]$rs.outcome.revision_after -eq 3 -and [int]$rs.outcome.generation_after -eq 5 -and [int]$rs.outcome.image_diff.total_pixels -eq 230400)
  Write-Output ("INFO  restore: rev {0}->{1} gen {2}->{3} restore_ms={4} render_ms={5} image_diff={6}/{7} ({8}%)" -f $rs.outcome.revision_before, $rs.outcome.revision_after, $rs.outcome.generation_before, $rs.outcome.generation_after, $rs.outcome.restore_ms, $rs.outcome.render_ms, $rs.outcome.image_diff.changed_pixels, $rs.outcome.image_diff.total_pixels, [math]::Round($rs.outcome.image_diff.changed_ratio * 100, 3))
  $restoredSceneRes = Invoke-Studio -Method 'GET' -Path '/api/scene'
  $restoredScene = $restoredSceneRes.Json
  $save = Save-Json 'live-scene-after-restore.json' $restoredSceneRes.Text
  Check 'restored scene content equals the cp-1 snapshot (hero/color/materials/settings)' ((Scene-ContentKey $restoredScene.scene) -eq $cpContentKey) ("hero=" + $restoredScene.scene.entities.hero_cube.name + " expected=" + $cpHero)
}
$rev = 3; $gen = 5; $logCount += 1

# ---------------------------------------------------------------- undo/redo after restore
$u2Res = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
$save = Save-Json 'live-undo-after-restore.json' $u2Res.Text
$u2 = $u2Res.Json
Check 'undo after restore -> rev 2 / gen 6, content == v4-applied cool scene, redo available' ($u2Res.Status -eq 200 -and [int]$u2.revision -eq 2 -and [int]$u2.generation -eq 6 -and [int]$u2.outcome.revision_after -eq 2 -and $u2.can_redo -eq $true -and (Scene-ContentKey (Get-Json '/api/scene').scene) -eq (Scene-ContentKey $coolScene))
$rev = 2; $gen = 6; $logCount += 1
$r2Res = Invoke-Studio -Method 'POST' -Path '/api/redo' -Body '{}'
$save = Save-Json 'live-redo-after-restore.json' $r2Res.Text
$r2 = $r2Res.Json
Check 'redo after undo -> rev 3 / gen 7, content == cp-1 snapshot, redo cleared' ($r2Res.Status -eq 200 -and [int]$r2.revision -eq 3 -and [int]$r2.generation -eq 7 -and [int]$r2.outcome.revision_after -eq 3 -and $r2.can_redo -eq $false -and (Scene-ContentKey (Get-Json '/api/scene').scene) -eq $cpContentKey)
$rev = 3; $gen = 7; $logCount += 1

# undo x3 back to rev0
for ($i = 0; $i -lt 3; $i++) {
  $uEnd = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
  if ($uEnd.Status -ne 200) {
    Check ("cleanup undo #{0} -> 200" -f ($i + 1)) $false ("status=" + $uEnd.Status + " body=" + $uEnd.Text)
  } else {
    $rev -= 1; $gen += 1; $logCount += 1
  }
}
$sEnd = Get-State
Check 'undo x3 -> rev 0 / gen 10, original scene (Hero Cube, sun 0.93/10000), can_undo false, can_redo true, cp-1 kept' ([int]$sEnd.revision -eq 0 -and [int]$sEnd.generation -eq 10 -and $sEnd.can_undo -eq $false -and $sEnd.can_redo -eq $true -and @($sEnd.checkpoints).Count -eq 1 -and $sEnd.scene_summary.light.color[1] -eq 0.93 -and [int]$sEnd.scene_summary.light.intensity -eq 10000 -and (Get-Json '/api/scene').scene.entities.hero_cube.name -eq 'Hero Cube')

# ---------------------------------------------------------------- switch to mock + mock prompt (no apply), switch back to flash
$swMockRes = Invoke-Studio -Method 'POST' -Path '/api/model' -Body '{"id":"mock"}'
$save = Save-Json 'live-model-switch-mock.json' $swMockRes.Text
Check 'POST /api/model mock -> 200 current mock ready; state model mock' ($swMockRes.Status -eq 200 -and $swMockRes.Json.current.id -eq 'mock' -and $swMockRes.Json.current.provider -eq 'mock' -and $swMockRes.Json.current.status -eq 'ready' -and (Get-State).model.provider -eq 'mock')
$logCount += 1
$pMockRes = Invoke-Studio -Method 'POST' -Path '/api/prompt' -Body (@{ text = $mockPrompt } | ConvertTo-Json -Compress)
$save = Save-Json 'live-prompt-mock.json' $pMockRes.Text
$pm = $pMockRes.Json
Check 'mock prompt -> 200: mock planner batch, expected_revision 0 + expected_generation 10, no apply' ($pMockRes.Status -eq 200 -and $pm.model.provider -eq 'mock' -and $pm.model.model -eq 'nx-studio-mock' -and [int]$pm.tool_call.arguments.batch.expected_revision -eq 0 -and [int]$pm.tool_call.arguments.batch.expected_generation -eq 10 -and $pm.tool_call.name -eq 'apply' -and @($pm.tool_call.arguments.batch.ops).Count -eq 3)
$sMock = Get-State
Check 'mock prompt leaves scene/revision/generation/log unchanged (only usage increments)' ([int]$sMock.revision -eq 0 -and [int]$sMock.generation -eq 10 -and @($sMock.log).Count -eq $logCount -and [int]$sMock.usage.requests -eq 3)
$swFlashRes = Invoke-Studio -Method 'POST' -Path '/api/model' -Body '{"id":"deepseek/deepseek-flash"}'
$save = Save-Json 'live-model-switch-flash.json' $swFlashRes.Text
Check 'POST /api/model deepseek/deepseek-flash -> 200 current flash ready (switched back)' ($swFlashRes.Status -eq 200 -and $swFlashRes.Json.current.id -eq 'deepseek/deepseek-flash' -and $swFlashRes.Json.current.status -eq 'ready' -and (Get-State).model.id -eq 'deepseek/deepseek-flash')
$logCount += 1
$sModel = Get-State
Check 'model switches never changed revision/generation/checkpoints; log gained 3 model.switch entries' ([int]$sModel.revision -eq 0 -and [int]$sModel.generation -eq 10 -and @($sModel.checkpoints).Count -eq 1 -and (Find-LogEvent $sModel 'model.switch').Count -eq 3 -and @($sModel.log).Count -eq $logCount)

# ---------------------------------------------------------------- usage + final consistency
$usageRes = Invoke-Studio -Method 'GET' -Path '/api/usage'
$save = Save-Json 'live-usage.json' $usageRes.Text
$usage = $usageRes.Json
$expectedAttempts = [int]$p1.attempts
if ($p2Res.Status -eq 200) { $expectedAttempts += [int]$p2.attempts }
$expectedAttempts += [int]$pm.attempts
Check 'GET /api/usage: 3 requests, attempts = sum of the three prompts, real tokens counted' ([int]$usage.requests -eq 3 -and [int]$usage.attempts -eq $expectedAttempts -and [int]$usage.prompt_tokens -gt 0 -and [int]$usage.completion_tokens -gt 0 -and [int]$usage.cached_tokens -ge 0 -and [int]$usage.reasoning_tokens -ge 0) ("requests=" + $usage.requests + " attempts=" + $usage.attempts + " expected_attempts=" + $expectedAttempts + " prompt_tokens=" + $usage.prompt_tokens + " completion_tokens=" + $usage.completion_tokens + " reasoning_tokens=" + $usage.reasoning_tokens + " cached_tokens=" + $usage.cached_tokens)
Write-Output ("INFO  usage: requests={0} attempts={1} prompt_tokens={2} completion_tokens={3} reasoning_tokens={4} cached_tokens={5}" -f $usage.requests, $usage.attempts, $usage.prompt_tokens, $usage.completion_tokens, $usage.reasoning_tokens, $usage.cached_tokens)

$finalRes = Invoke-Studio -Method 'GET' -Path '/api/state'
$save = Save-Json 'live-final-state.json' $finalRes.Text
$final = $finalRes.Json
Check 'final state: rev0/gen10, model flash, usage matches, cp-1 kept, original scene' ([int]$final.revision -eq 0 -and [int]$final.generation -eq 10 -and $final.model.id -eq 'deepseek/deepseek-flash' -and [int]$final.usage.requests -eq [int]$usage.requests -and [int]$final.usage.attempts -eq [int]$usage.attempts -and [int]$final.usage.prompt_tokens -eq [int]$usage.prompt_tokens -and @($final.checkpoints).Count -eq 1 -and $final.scene_summary.light.color[1] -eq 0.93)
$finalScene = Invoke-Studio -Method 'GET' -Path '/api/scene'
Check 'final /api/scene: rev0/gen10, Hero Cube, history can_undo false / can_redo true, 1 checkpoint' ([int]$finalScene.Json.revision -eq 0 -and [int]$finalScene.Json.generation -eq 10 -and $finalScene.Json.scene.entities.hero_cube.name -eq 'Hero Cube' -and $finalScene.Json.history.can_undo -eq $false -and $finalScene.Json.history.can_redo -eq $true -and @($finalScene.Json.checkpoints).Count -eq 1)
$eventNames = @($final.log | ForEach-Object { $_.event })
Check 'audit log contains apply/undo/redo/checkpoint/restore/model.switch events' (($eventNames -contains 'apply') -and ($eventNames -contains 'undo') -and ($eventNames -contains 'redo') -and ($eventNames -contains 'checkpoint') -and ($eventNames -contains 'restore') -and ($eventNames -contains 'model.switch'))
if ($EngineRoot -ne '') {
  $sceneAfter = Get-Content (Join-Path $EngineRoot 'out/studio/scene_after.json') -Raw -Encoding UTF8 | ConvertFrom-Json
  Check 'scene_after.json final: rev0, Hero Cube, sun 0.93/10000, 640x360' ([int]$sceneAfter.revision -eq 0 -and $sceneAfter.entities.hero_cube.name -eq 'Hero Cube' -and $sceneAfter.entities.sun.light.color[1] -eq 0.93 -and [int]$sceneAfter.entities.sun.light.intensity -eq 10000 -and [int]$sceneAfter.settings.width -eq 640)
}

Write-Output ("RESULT LIVE v2 pass={0} fail={1}" -f $script:pass, $script:fail)
if ($script:fail -gt 0) { exit 1 }
exit 0
