<#
.SYNOPSIS
  One-command launcher for NX Studio (real engine backend: nx-studio-server).

.DESCRIPTION
  Builds (debug, incremental) and starts `nx-studio-server`, waits for its port,
  and opens http://127.0.0.1:<Port>/ in the default browser.

  If DEEPSEEK_API_KEY is not already in the environment, the script reads
  refs.DEEPSEEK_API_KEY from the local DeepSeek Harness credentials file
  (%DSH_HOME%\.credentials.yaml or %USERPROFILE%\.dsh\.credentials.yaml) and
  passes it ONLY to the server process environment. The key is never printed,
  logged or written by this script. Pass -NoKey to force offline mock mode.

  The server binds 127.0.0.1 only and has no authentication: do not expose it.

.PARAMETER Port
  Port for nx-studio-server (default 4180; 4173 may be used by unrelated services).

.PARAMETER NoBuild
  Skip `cargo build` (use the existing target\debug\nx-studio-server.exe).

.PARAMETER NoBrowser
  Do not open a browser.

.PARAMETER NoKey
  Do not read the DSH DeepSeek key; run with the offline mock planner.

.PARAMETER Stop
  Stop the server started by this script (reads out\studio\start-studio.pid).

.PARAMETER Scene
  Start from a specific scene JSON (e.g. demos\scenes\neon-studio.json). Implies
  -Fresh (the persisted project state is ignored for this launch).

.PARAMETER Fresh
  Ignore any persisted project state (out\studio\project_state.json) and start
  from the default scene (or -Scene).

.PARAMETER NoPersist
  Disable auto-save of project state (scene, checkpoints, audit log, usage).

.PARAMETER Foreground
  Run the server in the current console (Ctrl+C stops it) instead of background.

.EXAMPLE
  cd engine
  .\start-studio.ps1

.EXAMPLE
  .\start-studio.ps1 -NoKey -Port 4180
  .\start-studio.ps1 -Stop

.EXAMPLE
  .\start-studio.ps1 -Scene demos\scenes\neon-studio.json   # open a demo scene fresh
#>
[CmdletBinding()]
param(
  [int]$Port = 4180,
  [switch]$NoBuild,
  [switch]$NoBrowser,
  [switch]$NoKey,
  [switch]$Stop,
  [string]$Scene = '',
  [switch]$Fresh,
  [switch]$NoPersist,
  [switch]$Foreground
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$OutDir = Join-Path $Root 'out\studio'
$PidFile = Join-Path $OutDir 'start-studio.pid'
$StdOut = Join-Path $OutDir 'start-studio.out.log'
$StdErr = Join-Path $OutDir 'start-studio.err.log'
$Exe = Join-Path $Root 'target\debug\nx-studio-server.exe'

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

if ($Stop) {
  if (Test-Path $PidFile) {
    $saved = (Get-Content $PidFile -ErrorAction SilentlyContinue | Select-Object -First 1)
    if ($saved -match '^\d+$') {
      $proc = Get-Process -Id ([int]$saved) -ErrorAction SilentlyContinue
      if ($proc -and $proc.ProcessName -like 'nx-studio-server*') {
        Stop-Process -Id $proc.Id -Force
        Write-Host "Stopped nx-studio-server (PID $($proc.Id))."
      } else {
        Write-Host "PID $saved is not a running nx-studio-server; nothing to stop."
      }
    }
    Remove-Item $PidFile -Force -ErrorAction SilentlyContinue
  } else {
    Write-Host 'No out\studio\start-studio.pid found; nothing to stop.'
  }
  exit 0
}

function Test-LocalPort {
  param([int]$TestPort)
  $client = $null
  try {
    $client = New-Object System.Net.Sockets.TcpClient
    $async = $client.BeginConnect('127.0.0.1', $TestPort, $null, $null)
    if ($async.AsyncWaitHandle.WaitOne(300)) {
      $client.EndConnect($async)
      return $true
    }
    return $false
  } catch {
    return $false
  } finally {
    if ($client) { $client.Close() }
  }
}

$Url = "http://127.0.0.1:$Port/"

# If something is already listening, do not launch a second server on the port.
if (Test-LocalPort -TestPort $Port) {
  Write-Host "Port $Port already has a listener; assuming Studio is already running."
  Write-Host "Open: $Url"
  if (-not $NoBrowser) { Start-Process $Url }
  exit 0
}

if (-not $NoBuild) {
  Write-Host 'Building nx-studio-server (debug, incremental)...'
  Push-Location $Root
  try {
    & cargo build -p nx_studio_server --bin nx-studio-server
  } finally {
    Pop-Location
  }
  if ($LASTEXITCODE -ne 0) {
    Write-Host "cargo build failed (exit $LASTEXITCODE)." -ForegroundColor Red
    exit 1
  }
}
if (-not (Test-Path $Exe)) {
  Write-Host "nx-studio-server.exe not found at $Exe. Run without -NoBuild first." -ForegroundColor Red
  exit 1
}

# Resolve the provider without ever printing or persisting the key.
$providerLabel = 'mock (offline planner)'
if ([string]::IsNullOrWhiteSpace($env:DEEPSEEK_API_KEY)) {
  if (-not $NoKey) {
    $candidates = @()
    if ($env:DSH_HOME) { $candidates += (Join-Path $env:DSH_HOME '.credentials.yaml') }
    if ($env:USERPROFILE) { $candidates += (Join-Path $env:USERPROFILE '.dsh\.credentials.yaml') }
    foreach ($candidatePath in ($candidates | Select-Object -Unique)) {
      if (-not (Test-Path $candidatePath)) { continue }
      $raw = Get-Content $candidatePath -Raw -ErrorAction SilentlyContinue
      if (-not $raw) { continue }
      $match = [regex]::Match($raw, '(?m)^[ \t]*DEEPSEEK_API_KEY:[ \t]*(.+?)[ \t]*\r?$')
      if ($match.Success) {
        $candidateKey = $match.Groups[1].Value.Trim().Trim('"', "'")
        if ($candidateKey.Length -gt 8) {
          $env:DEEPSEEK_API_KEY = $candidateKey
          $providerLabel = 'DeepSeek (key loaded from DSH credentials; not displayed)'
          break
        }
      }
      $raw = $null
    }
  }
} else {
  $providerLabel = 'DeepSeek (DEEPSEEK_API_KEY from environment; not displayed)'
}

$serverArguments = @('--port', "$Port")
if ($Fresh -or $Scene) { $serverArguments += '--fresh' }
if ($Scene) { $serverArguments += @('--scene', $Scene) }
if ($NoPersist) { $serverArguments += '--no-persist' }
$persistenceNote = if ($NoPersist) { 'disabled (-NoPersist)' } elseif ($Fresh -or $Scene) { 'fresh start' } else { 'auto-resume if a saved project exists' }

if ($Foreground) {
  Write-Host "Starting NX Studio in the foreground at $Url"
  Write-Host "Provider: $providerLabel"
  Write-Host "Project state: $persistenceNote"
  if (-not $NoBrowser) {
    Start-Job -ScriptBlock {
      param($TargetUrl, $TargetPort)
      for ($i = 0; $i -lt 120; $i++) {
        try {
          $c = New-Object System.Net.Sockets.TcpClient
          $c.Connect('127.0.0.1', $TargetPort)
          $c.Close()
          Start-Process $TargetUrl
          break
        } catch {
          Start-Sleep -Milliseconds 500
        }
      }
    } -ArgumentList $Url, $Port | Out-Null
  }
  Push-Location $Root
  try {
    & $Exe @serverArguments
  } finally {
    Pop-Location
  }
  exit $LASTEXITCODE
}

Write-Host "Starting NX Studio at $Url"
Write-Host "Provider: $providerLabel"
Write-Host "Project state: $persistenceNote"
$proc = Start-Process -FilePath $Exe -ArgumentList $serverArguments -WorkingDirectory $Root `
  -PassThru -WindowStyle Hidden -RedirectStandardOutput $StdOut -RedirectStandardError $StdErr
Set-Content -Path $PidFile -Value $proc.Id -Encoding ascii

$ready = $false
for ($i = 0; $i -lt 180; $i++) {
  Start-Sleep -Milliseconds 500
  if (Test-LocalPort -TestPort $Port) { $ready = $true; break }
  if ($proc.HasExited) { break }
}

if (-not $ready) {
  if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
  Remove-Item $PidFile -Force -ErrorAction SilentlyContinue
  Write-Host 'nx-studio-server did not start listening. Last stderr lines:' -ForegroundColor Red
  if (Test-Path $StdErr) { Get-Content $StdErr -Tail 20 }
  Write-Host "See $StdOut and $StdErr"
  exit 1
}

Write-Host "NX Studio is running (PID $($proc.Id))."
Write-Host "Open:  $Url"
Write-Host "Stop:  .\start-studio.ps1 -Stop    (or: Stop-Process -Id $($proc.Id))"
Write-Host "Logs:  $StdOut / $StdErr"
if (-not $NoBrowser) {
  Start-Sleep -Milliseconds 400
  Start-Process $Url
}
