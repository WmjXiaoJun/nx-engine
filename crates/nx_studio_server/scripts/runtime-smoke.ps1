#requires -Version 5.1
<#
  runtime-smoke.ps1 - real-GPU verification for the Studio runtime-preview backend (P2-1 runtime, task-17).

  Self-contained: starts/stops its own isolated nx-studio-server instances (default port 4187, picked free
  if busy), with its own state files / out dirs / logs in out/studio/verify/runtime/. It does NOT touch the
  default out/studio/project_state.json and does NOT need a running server or an API key.

      cd engine
      powershell -NoProfile -ExecutionPolicy Bypass -File crates\nx_studio_server\scripts\runtime-smoke.ps1 -Port 4187
      # RESULT pass=NN fail=0   (tee the output to out/studio/verify/runtime-smoke.log for evidence)

  What it verifies on the REAL server/GPU:
    Part 1  orbit-showcase (demos/scenes/orbit-showcase.json, 640x360, fps 8, 2 s -> 16 frames)
      * GET /api/runtime: 15-field frozen descriptor, available=true, dirty=true, frames=[], 16 frames expected;
        /api/state.runtime mirrors it; links.runtime; no runtime.preview yet
      * POST /api/runtime/preview (empty body): 200, rendered=true/dirty=false, frames = 16 URLs
        /files/preview/frame-000.png..frame-015.png; preview_ms/rendered_at/rendered_revision/generation set;
        scene revision/generation/undo/checkpoints/usage unchanged; audit log +1 `runtime.preview`
      * all 16 frames GET 200 image/png 640x360 with 16 DISTINCT sha256 hashes; frame-000/008/015 named check
      * frame whitelist: frame-016/frame-999/frame-abc/frame-0000/../before.png/empty -> 404 JSON; POST -> 405
      * apply `set_transform hero_cube` (expected_revision/generation 0) -> rev1/gen1; GET runtime:
        dirty=true, rendered=false, frames=[], old metadata kept (rendered_revision/generation 0), frame-000 404,
        preview dir cleared; old frames not served
      * POST preview again -> 200, rendered=true, 16 frames, rendered_revision/generation 1; frame-000 hash
        differs from the first preview (scene changed); all 16 distinct again
      * checkpoint cp-1 keeps the preview valid (no scene change); undo -> dirty/frames=[]; redo -> dirty;
        restore cp-1 -> dirty; old frames 404 and preview dir cleared on every scene change
      * restart (same state file, no --fresh): resumed scene, generation 0, preview NOT restored:
        available=true, dirty=true, frames=[], rendered/rendered_at/preview_ms null, frame-000 404
    Part 2  minimal_scene (no runtime/motion)
      * GET /api/runtime: available=false, reason="scene has no runtime or motion", frames=[], dirty=false,
        rendered=false, defaults fps 8 / duration 2 / loop true / frame_count 16
      * POST /api/runtime/preview "" and "{}" -> 422 E_NO_RUNTIME (state/log unchanged); bad bodies -> 400;
        frames -> 404; method guards -> 405 + Allow
    Evidence JSON: out/studio/verify/runtime-preview-orbit-1.json, runtime-preview-orbit-2.json,
      runtime-after-apply.json, runtime-after-restart.json, runtime-minimal.json, runtime-frames.json,
      runtime-smoke-result.json; server logs in out/studio/verify/runtime/.
#>
param(
  [int]$Port = 4187,
  [string]$EngineRoot = '',
  [string]$ServerExe = ''
)

$ErrorActionPreference = 'Stop'
$script:pass = 0
$script:fail = 0
$script:serverProc = $null

if ($EngineRoot -eq '') {
  $EngineRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..')).Path
} else {
  $EngineRoot = (Resolve-Path $EngineRoot).Path
}
if ($ServerExe -eq '') { $ServerExe = Join-Path $EngineRoot 'target\debug\nx-studio-server.exe' }
$verifyDir = Join-Path $EngineRoot 'out/studio/verify'
$runDir = Join-Path $verifyDir 'runtime'
$orbitScene = Join-Path $EngineRoot 'demos/scenes/orbit-showcase.json'
$minimalScene = Join-Path $EngineRoot 'examples/nx/minimal_scene.json'

function Check {
  param([string]$Name, [bool]$Condition, [string]$Detail = '')
  if ($Condition) { $script:pass++; Write-Output ("PASS  {0}" -f $Name) }
  else { $script:fail++; Write-Output ("FAIL  {0}  {1}" -f $Name, $Detail) }
}

function Invoke-Studio {
  param([string]$Method, [string]$Path, [string]$Body = $null, [int]$TimeoutMs = 300000)
  $uri = "{0}{1}" -f $Base, $Path
  $request = [System.Net.HttpWebRequest]::Create($uri)
  $request.Method = $Method
  $request.Timeout = $TimeoutMs
  $request.ReadWriteTimeout = $TimeoutMs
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
  $headers = @{}
  foreach ($key in $response.Headers.AllKeys) { $headers[$key.ToLowerInvariant()] = $response.Headers[$key] }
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
  return [pscustomobject]@{ Status = $status; Headers = $headers; Bytes = $bytes; Text = $text; Json = $json }
}

function Get-Json {
  param([string]$Path)
  $res = Invoke-Studio -Method 'GET' -Path $Path
  if ($res.Status -ne 200) { throw ("GET {0} failed: HTTP {1} {2}" -f $Path, $res.Status, $res.Text) }
  return $res.Json
}

function Get-State { return Get-Json '/api/state' }

function Get-Hash {
  param([byte[]]$Bytes)
  $sha = [System.Security.Cryptography.SHA256]::Create()
  try { return [System.BitConverter]::ToString($sha.ComputeHash($Bytes)) } finally { $sha.Dispose() }
}

function Get-PngDims {
  param([byte[]]$Bytes)
  if ($null -eq $Bytes -or $Bytes.Length -lt 24) { return $null }
  $w = ([int]$Bytes[16] * 16777216) + ([int]$Bytes[17] * 65536) + ([int]$Bytes[18] * 256) + [int]$Bytes[19]
  $h = ([int]$Bytes[20] * 16777216) + ([int]$Bytes[21] * 65536) + ([int]$Bytes[22] * 256) + [int]$Bytes[23]
  return @{ Width = $w; Height = $h }
}

function Save-Json {
  param([string]$Name, [string]$Text)
  $path = Join-Path $verifyDir $Name
  [System.IO.File]::WriteAllText($path, $Text, (New-Object System.Text.UTF8Encoding($false)))
  return $path
}

function Wait-ForBanner {
  param([string]$LogPath, $Process, [int]$TimeoutSec = 60)
  $deadline = (Get-Date).AddSeconds($TimeoutSec)
  while ((Get-Date) -lt $deadline) {
    if ((Test-Path $LogPath) -and ((Get-Content $LogPath -Raw -Encoding UTF8) -like '*Stop     Ctrl+C*')) { return $true }
    if ($Process.HasExited) { return $false }
    Start-Sleep -Milliseconds 250
  }
  return $false
}

function Start-IsoServer {
  param([string]$Tag, [string]$ScenePath, [string]$OutSubdir, [switch]$Resume)
  $statePath = Join-Path $runDir ($Tag + '-state.json')
  $outPath = Join-Path $runDir $OutSubdir
  $outLog = Join-Path $runDir ($Tag + '.out.log')
  $errLog = Join-Path $runDir ($Tag + '.err.log')
  Remove-Item -Force $outLog,$errLog -ErrorAction SilentlyContinue
  $argList = @('--port', "$Port", '--scene', $ScenePath, '--out-dir', $outPath, '--state-file', $statePath)
  if (-not $Resume) { $argList += '--fresh' }
  $proc = Start-Process -FilePath $ServerExe -ArgumentList $argList -WorkingDirectory $EngineRoot -PassThru -RedirectStandardOutput $outLog -RedirectStandardError $errLog -WindowStyle Hidden
  $script:serverProc = $proc
  $ready = Wait-ForBanner -LogPath $outLog -Process $proc -TimeoutSec 60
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
  $script:serverProc = $null
  for ($i = 0; $i -lt 60; $i++) {
    if (-not (Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue)) { break }
    Start-Sleep -Milliseconds 120
  }
}

# Pick a free port (prefer -Port, then the next 20).
$found = $false
for ($i = 0; $i -lt 20; $i++) {
  $candidate = $Port + $i
  if (-not (Get-NetTCPConnection -LocalPort $candidate -State Listen -ErrorAction SilentlyContinue)) { $Port = $candidate; $found = $true; break }
}
$Base = "http://127.0.0.1:$Port"

if (Test-Path $runDir) { Remove-Item -Recurse -Force $runDir }
New-Item -ItemType Directory -Force -Path $runDir | Out-Null
foreach ($name in @('runtime-preview-orbit-1.json','runtime-preview-orbit-2.json','runtime-after-apply.json','runtime-after-restart.json','runtime-minimal.json','runtime-frames.json','runtime-smoke-result.json','runtime-preview-failed-note.txt','runtime-after-failed-preview.json','runtime-after-failed-preview-state.json')) {
  Remove-Item -Force (Join-Path $verifyDir $name) -ErrorAction SilentlyContinue
}

Write-Output ("== nx-studio-server RUNTIME smoke @ {0} (scene orbit-showcase)" -f $Base)
Write-Output ("INFO  port={0} run_dir={1}" -f $Port, $runDir)

$checks = New-Object System.Collections.ArrayList
$frameHashes1 = @{}
$frameHashes2 = @{}
$previewHTTPms1 = 0
$previewHTTPms2 = 0
$orbitRestartDescriptor = $null
$minimalDescriptor = $null

try {
  Check 'runtime-smoke: found a free isolated port' $found
  # ====================================================================== Part 1: orbit-showcase
  $proc = Start-IsoServer -Tag 'orbit' -ScenePath $orbitScene -OutSubdir 'orbit-out'
  $d0 = Get-Json '/api/runtime'
  Save-Json 'runtime-orbit-initial.json' ($d0 | ConvertTo-Json -Depth 8) | Out-Null
  $keys = (@($d0.PSObject.Properties.Name | Sort-Object) -join ',')
  Check 'orbit: GET /api/runtime has the frozen 15 fields' ($keys -eq 'available,dirty,duration_s,fps,frame_count,frames,loop,preview_ms,reason,rendered,rendered_at,rendered_generation,rendered_revision,scene_generation,scene_revision')
  Check 'orbit: initial descriptor available=true, reason=null, dirty=true, rendered=false, frames=[]' ($d0.available -eq $true -and $d0.reason -eq $null -and $d0.dirty -eq $true -and $d0.rendered -eq $false -and @($d0.frames).Count -eq 0 -and $d0.rendered_revision -eq $null -and $d0.rendered_generation -eq $null -and $d0.rendered_at -eq $null -and $d0.preview_ms -eq $null)
  Check 'orbit: fps=8, duration_s=2, loop=true, frame_count=16, scene rev0/gen0' ($d0.fps -eq 8 -and $d0.duration_s -eq 2 -and $d0.loop -eq $true -and [int]$d0.frame_count -eq 16 -and [int]$d0.scene_revision -eq 0 -and [int]$d0.scene_generation -eq 0)
  $s0 = Get-State
  Check 'orbit: /api/state.runtime embeds the same descriptor + links.runtime=/api/runtime' ((($s0.runtime | ConvertTo-Json -Depth 8 -Compress) -eq ($d0 | ConvertTo-Json -Depth 8 -Compress)) -and $s0.links.runtime -eq '/api/runtime')
  Check 'orbit: rev0/gen0, undo empty, 0 checkpoints, usage 0; no runtime.preview log yet' ([int]$s0.revision -eq 0 -and [int]$s0.generation -eq 0 -and $s0.can_undo -eq $false -and $s0.undo_depth -eq 0 -and @($s0.checkpoints).Count -eq 0 -and [int]$s0.usage.requests -eq 0 -and @($s0.log | Where-Object { $_.event -eq 'runtime.preview' }).Count -eq 0)

  # ---- preview #1
  $t0 = Get-Date
  $res1 = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '{}'
  $previewHTTPms1 = [math]::Round(((Get-Date) - $t0).TotalMilliseconds, 0)
  $p1 = $res1.Json
  Check 'orbit: POST preview #1 -> 200' ($res1.Status -eq 200) ("status=" + $res1.Status + " body=" + $res1.Text.Substring(0, [Math]::Min(300, $res1.Text.Length)))
  if ($res1.Status -ne 200) { throw ("preview #1 failed: " + $res1.Text) }
  Save-Json 'runtime-preview-orbit-1.json' $res1.Text | Out-Null
  Write-Output ("INFO  preview #1 http_ms={0} preview_ms={1}" -f $previewHTTPms1, $p1.preview_ms)
  Check 'preview #1: rendered=true, dirty=false, available=true, 16 frame URLs' ($p1.rendered -eq $true -and $p1.dirty -eq $false -and $p1.available -eq $true -and [int]$p1.frame_count -eq 16 -and @($p1.frames).Count -eq 16 -and $p1.frames[0] -eq '/files/preview/frame-000.png' -and $p1.frames[15] -eq '/files/preview/frame-015.png')
  Check 'preview #1: scene_revision=0, scene_generation=0, rendered_revision=0, rendered_generation=0' ([int]$p1.scene_revision -eq 0 -and [int]$p1.scene_generation -eq 0 -and [int]$p1.rendered_revision -eq 0 -and [int]$p1.rendered_generation -eq 0)
  Check 'preview #1: rendered_at (ISO) + preview_ms (>0, matches HTTP)"' ($p1.rendered_at -is [string] -and $p1.rendered_at -like '*T*Z' -and $p1.preview_ms -gt 0 -and $p1.preview_ms -le ($previewHTTPms1 + 50))
  $s1 = Get-State
  Check 'preview #1: scene/revision/generation/undo/undo_depth/checkpoints/usage unchanged' ([int]$s1.revision -eq 0 -and [int]$s1.generation -eq 0 -and $s1.can_undo -eq $false -and $s1.can_redo -eq $false -and [int]$s1.undo_depth -eq 0 -and @($s1.checkpoints).Count -eq 0 -and [int]$s1.usage.requests -eq 0 -and [int]$s1.metrics.applies -eq 0 -and [int]$s1.metrics.undos -eq 0)
  Check 'preview #1: audit log +1 = runtime.preview (info, render_ms, revision/generation)' (@($s1.log).Count -eq (@($s0.log).Count + 1) -and $s1.log[-1].event -eq 'runtime.preview' -and $s1.log[-1].level -eq 'info' -and $s1.log[-1].render_ms -gt 0 -and [int]$s1.log[-1].revision -eq 0 -and [int]$s1.log[-1].generation -eq 0)
  Check 'preview #1: state.runtime now rendered=true, dirty=false, frames=16' ($s1.runtime.rendered -eq $true -and $s1.runtime.dirty -eq $false -and @($s1.runtime.frames).Count -eq 16)
  $d1 = Get-Json '/api/runtime'
  Check 'preview #1: GET /api/runtime returns the same rendered descriptor' ((($d1 | ConvertTo-Json -Depth 8 -Compress) -eq ($p1 | ConvertTo-Json -Depth 8 -Compress)))

  # ---- frames: all 16 GET 200, 640x360, 16 distinct hashes
  $allOk = $true
  $dimsOk = $true
  $hashSet = New-Object System.Collections.Generic.HashSet[string]
  $frameBytes = @()
  for ($i = 0; $i -lt 16; $i++) {
    $fpath = '/files/preview/frame-{0:D3}.png' -f $i
    $fr = Invoke-Studio -Method 'GET' -Path $fpath
    if ($fr.Status -ne 200 -or $fr.Headers['content-type'] -ne 'image/png' -or $fr.Bytes.Length -lt 1000) { $allOk = $false; Write-Output ("INFO  bad frame {0}: status={1} bytes={2}" -f $fpath, $fr.Status, $fr.Bytes.Length); continue }
    $dims = Get-PngDims $fr.Bytes
    if ($dims.Width -ne 640 -or $dims.Height -ne 360) { $dimsOk = $false }
    $h = Get-Hash $fr.Bytes
    $frameHashes1[$i] = $h
    [void]$hashSet.Add($h)
    $frameBytes += $fr.Bytes.Length
  }
  Check 'frames: all 16 GET /files/preview/frame-NNN.png -> 200 image/png (>1000 bytes)' ($allOk -and $hashSet.Count -eq 16)
  Check 'frames: every frame is 640x360' $dimsOk
  Check 'frames: 16 distinct sha256 hashes (all frames differ)' ($hashSet.Count -eq 16)
  $f0 = Invoke-Studio -Method 'GET' -Path '/files/preview/frame-000.png'
  $f8 = Invoke-Studio -Method 'GET' -Path '/files/preview/frame-008.png'
  $f15 = Invoke-Studio -Method 'GET' -Path '/files/preview/frame-015.png'
  Check 'frames: frame-000/008/015 -> 200 image/png 640x360 and pairwise different' ($f0.Status -eq 200 -and $f8.Status -eq 200 -and $f15.Status -eq 200 -and $f0.Headers['x-studio-media-key'] -eq 'preview-000' -and $f8.Headers['x-studio-media-key'] -eq 'preview-008' -and (Get-Hash $f0.Bytes) -ne (Get-Hash $f8.Bytes) -and (Get-Hash $f8.Bytes) -ne (Get-Hash $f15.Bytes) -and (Get-PngDims $f0.Bytes).Width -eq 640)
  $pdir = Join-Path $runDir 'orbit-out/preview'
  $pdirFiles = @(Get-ChildItem $pdir -File -ErrorAction SilentlyContinue)
  Check 'preview dir: exactly 16 frame files written' ($pdirFiles.Count -eq 16)
  Save-Json 'runtime-frames.json' (@{ frame_count = 16; distinct_hashes = $hashSet.Count; first = $frameHashes1[0]; frame_008 = $frameHashes1[8]; last = $frameHashes1[15]; width = 640; height = 360; total_bytes = ($frameBytes | Measure-Object -Sum).Sum; preview_ms = $p1.preview_ms; http_ms = $previewHTTPms1 } | ConvertTo-Json -Depth 6) | Out-Null

  # ---- frame whitelist / method guards
  # HttpWebRequest normalizes literal `..` before sending; raw traversal is covered by Rust unit tests.
  foreach ($path in @('/files/preview/frame-016.png', '/files/preview/frame-999.png', '/files/preview/frame-abc.png', '/files/preview/frame-0000.png', '/files/preview/frame-000.png/extra', '/files/preview/')) {
    $bad = Invoke-Studio -Method 'GET' -Path $path
    Check ("frames: GET {0} -> 404 JSON" -f $path) ($bad.Status -eq 404 -and $bad.Json.code -eq 'E_NOT_FOUND')
  }
  $postFrame = Invoke-Studio -Method 'POST' -Path '/files/preview/frame-000.png' -Body '{}'
  Check 'frames: POST /files/preview/frame-000.png -> 405 + Allow GET (GET-only)' ($postFrame.Status -eq 405 -and $postFrame.Json.code -eq 'E_METHOD_NOT_ALLOWED' -and $postFrame.Headers['allow'] -eq 'GET')

  # ---- apply: set_transform hero_cube -> preview invalid
  $applyBody = '{"ops":[{"op":"set_transform","id":"hero_cube","translation":[1.2,0.9,0.3]}],"expected_revision":0,"expected_generation":0,"prompt":"runtime smoke move"}'
  $applyRes = Invoke-Studio -Method 'POST' -Path '/api/apply' -Body $applyBody
  $ap = $applyRes.Json
  Check 'apply set_transform -> 200 rev1/gen1' ($applyRes.Status -eq 200 -and [int]$ap.revision -eq 1 -and [int]$ap.generation -eq 1 -and $ap.outcome.kind -eq 'apply') ("status=" + $applyRes.Status)
  if ($applyRes.Status -ne 200) { throw ("apply failed: " + $applyRes.Text.Substring(0, [Math]::Min(400, $applyRes.Text.Length))) }
  $d2 = Get-Json '/api/runtime'
  Save-Json 'runtime-after-apply.json' ($d2 | ConvertTo-Json -Depth 8) | Out-Null
  Check 'apply: GET /api/runtime -> available=true, dirty=true, rendered=false, frames=[]' ($d2.available -eq $true -and $d2.dirty -eq $true -and $d2.rendered -eq $false -and @($d2.frames).Count -eq 0 -and [int]$d2.scene_revision -eq 1 -and [int]$d2.scene_generation -eq 1)
  Check 'apply: last-render metadata kept for diagnostics (rendered_revision/generation=0, rendered_at+preview_ms non-null)' ([int]$d2.rendered_revision -eq 0 -and [int]$d2.rendered_generation -eq 0 -and $d2.rendered_at -ne $null -and $d2.preview_ms -ne $null -and $d2.preview_ms -eq $p1.preview_ms)
  $stale = Invoke-Studio -Method 'GET' -Path '/files/preview/frame-000.png'
  Check 'apply: old frame-000 is no longer served (404) and preview dir was cleared (0 files)' ($stale.Status -eq 404 -and $stale.Json.code -eq 'E_NOT_FOUND' -and @(Get-ChildItem $pdir -File -ErrorAction SilentlyContinue).Count -eq 0)
  $s2 = Get-State
  Check 'apply: rev1/gen1, undo_depth 1, can_undo true, checkpoints 0, usage 0 (apply only)' ([int]$s2.revision -eq 1 -and [int]$s2.generation -eq 1 -and [int]$s2.undo_depth -eq 1 -and $s2.can_undo -eq $true -and $s2.can_redo -eq $false -and @($s2.checkpoints).Count -eq 0 -and [int]$s2.usage.requests -eq 0 -and $s2.runtime.dirty -eq $true)

  # ---- preview #2 (after the change) -> valid for rev1/gen1
  $t0 = Get-Date
  $res2 = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '{}'
  $previewHTTPms2 = [math]::Round(((Get-Date) - $t0).TotalMilliseconds, 0)
  $p2 = $res2.Json
  Check 'orbit: POST preview #2 (after apply) -> 200' ($res2.Status -eq 200) ("status=" + $res2.Status)
  if ($res2.Status -ne 200) { throw ("preview #2 failed: " + $res2.Text.Substring(0, [Math]::Min(400, $res2.Text.Length))) }
  Save-Json 'runtime-preview-orbit-2.json' $res2.Text | Out-Null
  Write-Output ("INFO  preview #2 http_ms={0} preview_ms={1}" -f $previewHTTPms2, $p2.preview_ms)
  Check 'preview #2: rendered=true, dirty=false, 16 frames, rendered_revision/generation=1, scene rev1/gen1' ($p2.rendered -eq $true -and $p2.dirty -eq $false -and @($p2.frames).Count -eq 16 -and [int]$p2.rendered_revision -eq 1 -and [int]$p2.rendered_generation -eq 1 -and [int]$p2.scene_revision -eq 1 -and [int]$p2.scene_generation -eq 1 -and $p2.preview_ms -gt 0)
  Check 'preview #2: preview_ms measured on HTTP too; rendered_at present' ($previewHTTPms2 -gt 0 -and $p2.rendered_at -ne $null)
  $s3 = Get-State
  Check 'preview #2: scene rev1/gen1, undo_depth 1, can_undo true; log +1 runtime.preview; usage 0' ([int]$s3.revision -eq 1 -and [int]$s3.generation -eq 1 -and [int]$s3.undo_depth -eq 1 -and $s3.can_undo -eq $true -and @($s3.checkpoints).Count -eq 0 -and [int]$s3.usage.requests -eq 0 -and @($s3.log).Count -eq (@($s2.log).Count + 1) -and $s3.log[-1].event -eq 'runtime.preview' -and [int]$s3.log[-1].revision -eq 1 -and [int]$s3.log[-1].generation -eq 1)
  $allOk2 = $true
  $hashSet2 = New-Object System.Collections.Generic.HashSet[string]
  for ($i = 0; $i -lt 16; $i++) {
    $fr = Invoke-Studio -Method 'GET' -Path ('/files/preview/frame-{0:D3}.png' -f $i)
    if ($fr.Status -ne 200 -or (Get-PngDims $fr.Bytes).Width -ne 640) { $allOk2 = $false; continue }
    $h = Get-Hash $fr.Bytes
    $frameHashes2[$i] = $h
    [void]$hashSet2.Add($h)
  }
  Check 'preview #2: all 16 frames 200 640x360 with 16 distinct hashes' ($allOk2 -and $hashSet2.Count -eq 16)
  Check 'preview #2: frame-000 and frame-008 hashes differ from preview #1 (new scene rendered)' ($frameHashes2[0] -ne $frameHashes1[0] -and $frameHashes2[8] -ne $frameHashes1[8])

  # ---- checkpoint: no scene change -> preview stays valid
  $cpRes = Invoke-Studio -Method 'POST' -Path '/api/checkpoint' -Body '{"label":"runtime-cp"}'
  Check 'checkpoint cp-1 -> 201; preview stays valid (rendered=true, frames=16, dirty=false)' ($cpRes.Status -eq 201 -and $cpRes.Json.checkpoint.id -eq 'cp-1' -and $cpRes.Json.runtime.rendered -eq $true -and $cpRes.Json.runtime.dirty -eq $false -and @($cpRes.Json.runtime.frames).Count -eq 16 -and [int]$cpRes.Json.revision -eq 1 -and [int]$cpRes.Json.generation -eq 1)
  $cpFrame = Invoke-Studio -Method 'GET' -Path '/files/preview/frame-008.png'
  Check 'checkpoint: frame-008 still served 200 after checkpoint' ($cpFrame.Status -eq 200)

  # ---- undo -> rev0/gen2: invalid
  $undoRes = Invoke-Studio -Method 'POST' -Path '/api/undo' -Body '{}'
  $dUndo = Get-Json '/api/runtime'
  Check 'undo -> rev0/gen2; runtime dirty=true, rendered=false, frames=[], old metadata kept' ($undoRes.Status -eq 200 -and [int]$undoRes.Json.revision -eq 0 -and [int]$undoRes.Json.generation -eq 2 -and $dUndo.available -eq $true -and $dUndo.dirty -eq $true -and $dUndo.rendered -eq $false -and @($dUndo.frames).Count -eq 0 -and [int]$dUndo.scene_revision -eq 0 -and [int]$dUndo.scene_generation -eq 2 -and [int]$dUndo.rendered_revision -eq 1 -and [int]$dUndo.rendered_generation -eq 1)
  Check 'undo: old frame-000 404 and preview dir cleared' ((Invoke-Studio -Method 'GET' -Path '/files/preview/frame-000.png').Status -eq 404 -and @(Get-ChildItem $pdir -File -ErrorAction SilentlyContinue).Count -eq 0)

  # ---- redo -> rev1/gen3: invalid
  $redoRes = Invoke-Studio -Method 'POST' -Path '/api/redo' -Body '{}'
  $dRedo = Get-Json '/api/runtime'
  Check 'redo -> rev1/gen3; runtime dirty=true, rendered=false, frames=[], scene rev1/gen3' ($redoRes.Status -eq 200 -and [int]$redoRes.Json.revision -eq 1 -and [int]$redoRes.Json.generation -eq 3 -and $dRedo.dirty -eq $true -and $dRedo.rendered -eq $false -and @($dRedo.frames).Count -eq 0 -and [int]$dRedo.scene_revision -eq 1 -and [int]$dRedo.scene_generation -eq 3)

  # ---- restore cp-1 -> rev2/gen4 (content = rev1 scene): invalid
  $restoreRes = Invoke-Studio -Method 'POST' -Path '/api/restore' -Body '{"id":"cp-1"}'
  $dRestore = Get-Json '/api/runtime'
  Check 'restore cp-1 -> rev2/gen4; runtime dirty=true, rendered=false, frames=[], scene rev2/gen4' ($restoreRes.Status -eq 200 -and [int]$restoreRes.Json.revision -eq 2 -and [int]$restoreRes.Json.generation -eq 4 -and $dRestore.dirty -eq $true -and $dRestore.rendered -eq $false -and @($dRestore.frames).Count -eq 0 -and [int]$dRestore.scene_revision -eq 2 -and [int]$dRestore.scene_generation -eq 4)
  Check 'restore: frame-000 404; old metadata still from preview #2 (rev1/gen1)' ((Invoke-Studio -Method 'GET' -Path '/files/preview/frame-000.png').Status -eq 404 -and [int]$dRestore.rendered_revision -eq 1 -and [int]$dRestore.rendered_generation -eq 1)
  $sEndOrbit = Get-State
  Check 'orbit end: rev2, generation 4, cp-1 kept, usage 0, log has runtime.preview x2 + checkpoint/undo/redo/restore' ([int]$sEndOrbit.revision -eq 2 -and [int]$sEndOrbit.generation -eq 4 -and @($sEndOrbit.checkpoints).Count -eq 1 -and [int]$sEndOrbit.usage.requests -eq 0 -and @($sEndOrbit.log | Where-Object { $_.event -eq 'runtime.preview' }).Count -eq 2 -and @($sEndOrbit.log | Where-Object { $_.event -eq 'restore' }).Count -eq 1)
  Stop-IsoServer $proc

  # ---- restart (same state file, no --fresh): preview NOT persisted
  $proc = Start-IsoServer -Tag 'orbit' -ScenePath $orbitScene -OutSubdir 'orbit-out' -Resume
  $dResume = Get-Json '/api/runtime'
  $orbitRestartDescriptor = $dResume
  Save-Json 'runtime-after-restart.json' ($dResume | ConvertTo-Json -Depth 8) | Out-Null
  Check 'restart: resumed scene is rev2, generation 0, checkpoints cp-1, runtime available=true, dirty=true, rendered=false, frames=[]' ([int]$dResume.scene_revision -eq 2 -and [int]$dResume.scene_generation -eq 0 -and $dResume.available -eq $true -and $dResume.dirty -eq $true -and $dResume.rendered -eq $false -and @($dResume.frames).Count -eq 0)
  Check 'restart: preview metadata NOT restored (rendered_revision/generation/rendered_at/preview_ms all null)' ($dResume.rendered_revision -eq $null -and $dResume.rendered_generation -eq $null -and $dResume.rendered_at -eq $null -and $dResume.preview_ms -eq $null)
  $sr = Get-State
  Check 'restart: persistence resumed (resumed_on_start=true), log restored incl. old runtime.preview entries; usage 0' ($sr.persistence.resumed_on_start -eq $true -and @($sr.checkpoints).Count -eq 1 -and @($sr.log | Where-Object { $_.event -eq 'runtime.preview' }).Count -eq 2 -and [int]$sr.usage.requests -eq 0 -and $sr.runtime.dirty -eq $true)
  $restartFrame = Invoke-Studio -Method 'GET' -Path '/files/preview/frame-000.png'
  Check 'restart: stale frame-000 -> 404 and preview dir cleared at startup' ($restartFrame.Status -eq 404 -and @(Get-ChildItem $pdir -File -ErrorAction SilentlyContinue).Count -eq 0)
  Stop-IsoServer $proc

  # ====================================================================== Part 2: minimal scene (unavailable)
  Write-Output '--- runtime: minimal scene (available=false, 422)'
  $proc = Start-IsoServer -Tag 'minimal' -ScenePath $minimalScene -OutSubdir 'minimal-out'
  $dm = Get-Json '/api/runtime'
  $minimalDescriptor = $dm
  Save-Json 'runtime-minimal.json' ($dm | ConvertTo-Json -Depth 8) | Out-Null
  Check 'minimal: available=false, reason="scene has no runtime or motion", frames=[], dirty=false, rendered=false' ($dm.available -eq $false -and $dm.reason -eq 'scene has no runtime or motion' -and @($dm.frames).Count -eq 0 -and $dm.dirty -eq $false -and $dm.rendered -eq $false -and $dm.rendered_revision -eq $null -and $dm.rendered_at -eq $null -and $dm.preview_ms -eq $null)
  Check 'minimal: defaults fps=8, duration_s=2, loop=true, frame_count=16, scene rev0/gen0' ($dm.fps -eq 8 -and $dm.duration_s -eq 2 -and $dm.loop -eq $true -and [int]$dm.frame_count -eq 16 -and [int]$dm.scene_revision -eq 0 -and [int]$dm.scene_generation -eq 0)
  $sm0 = Get-State
  $pm1 = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body ''
  Check 'minimal: POST /api/runtime/preview (empty body) -> 422 E_NO_RUNTIME + reason' ($pm1.Status -eq 422 -and $pm1.Json.code -eq 'E_NO_RUNTIME' -and $pm1.Json.reason -eq 'scene has no runtime or motion') ("status=" + $pm1.Status)
  $pm2 = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '{}'
  Check 'minimal: POST /api/runtime/preview {} -> 422 E_NO_RUNTIME' ($pm2.Status -eq 422 -and $pm2.Json.code -eq 'E_NO_RUNTIME')
  $pmBad = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '{"fps":8}'
  Check 'minimal: POST preview with a non-empty object -> 400 E_BAD_REQUEST' ($pmBad.Status -eq 400 -and $pmBad.Json.code -eq 'E_BAD_REQUEST')
  $pmBad2 = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '[]'
  Check 'minimal: POST preview with an array body -> 400 E_BAD_REQUEST' ($pmBad2.Status -eq 400 -and $pmBad2.Json.code -eq 'E_BAD_REQUEST')
  $pmJson = Invoke-Studio -Method 'POST' -Path '/api/runtime/preview' -Body '{not-json'
  Check 'minimal: POST preview with malformed JSON -> 400 E_BAD_JSON' ($pmJson.Status -eq 400 -and $pmJson.Json.code -eq 'E_BAD_JSON')
  $sm1 = Get-State
  Check 'minimal: 422/bad-body attempts leave scene/rev/gen/undo/log/cp/usage unchanged; state.runtime available=false' ([int]$sm1.revision -eq 0 -and [int]$sm1.generation -eq 0 -and $sm1.can_undo -eq $false -and [int]$sm1.undo_depth -eq 0 -and @($sm1.checkpoints).Count -eq 0 -and [int]$sm1.usage.requests -eq 0 -and @($sm1.log).Count -eq (@($sm0.log).Count) -and $sm1.runtime.available -eq $false -and @($sm1.log | Where-Object { $_.event -like 'runtime.*' }).Count -eq 0)
  $mf = Invoke-Studio -Method 'GET' -Path '/files/preview/frame-000.png'
  Check 'minimal: GET /files/preview/frame-000.png -> 404 E_NOT_FOUND' ($mf.Status -eq 404 -and $mf.Json.code -eq 'E_NOT_FOUND')
  $mPost = Invoke-Studio -Method 'POST' -Path '/files/preview/frame-000.png' -Body '{}'
  Check 'minimal: POST frame -> 405 + Allow GET' ($mPost.Status -eq 405 -and $mPost.Headers['allow'] -eq 'GET')
  $mGetPreview = Invoke-Studio -Method 'GET' -Path '/api/runtime/preview'
  Check 'minimal: GET /api/runtime/preview -> 405 + Allow POST' ($mGetPreview.Status -eq 405 -and $mGetPreview.Json.code -eq 'E_METHOD_NOT_ALLOWED' -and $mGetPreview.Headers['allow'] -eq 'POST')
  $mPostRuntime = Invoke-Studio -Method 'POST' -Path '/api/runtime' -Body '{}'
  Check 'minimal: POST /api/runtime -> 405 + Allow GET; GET /api/runtime is 200' ($mPostRuntime.Status -eq 405 -and $mPostRuntime.Headers['allow'] -eq 'GET' -and (Invoke-Studio -Method 'GET' -Path '/api/runtime').Status -eq 200)
  $dmDiag = Get-Json '/api/diagnostics'
  Check 'minimal: diagnostics errors were counted (>=1); runtime summary available=false' ($dmDiag.errors.total -ge 1 -and $dmDiag.runtime.available -eq $false -and $dmDiag.runtime.dirty -eq $false)
  Stop-IsoServer $proc
} catch {
  Check 'runtime-smoke completed without exceptions' $false ("exception: " + $_.Exception.Message)
} finally {
  if ($null -ne $script:serverProc) { Stop-IsoServer $script:serverProc }
}

# ConvertTo-Json needs string dictionary keys: emit the per-frame hashes as plain arrays.
$fh1 = @()
for ($i = 0; $i -lt 16; $i++) { $fh1 += [string]$frameHashes1[$i] }
$fh2 = @()
for ($i = 0; $i -lt 16; $i++) { $fh2 += [string]$frameHashes2[$i] }
$summary = @{
  port = $Port
  tests = $script:pass + $script:fail
  passed = $script:pass
  failed = $script:fail
  preview_http_ms_1 = $previewHTTPms1
  preview_http_ms_2 = $previewHTTPms2
  frame_hashes_preview_1 = $fh1
  frame_hashes_preview_2 = $fh2
  after_restart = $orbitRestartDescriptor
  minimal = $minimalDescriptor
}
Save-Json 'runtime-smoke-result.json' ($summary | ConvertTo-Json -Depth 8) | Out-Null
Write-Output ("RESULT pass={0} fail={1}" -f $script:pass, $script:fail)
if ($script:fail -gt 0) { exit 1 }
exit 0
