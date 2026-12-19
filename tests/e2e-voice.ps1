# End-to-end: a recorded clip -> Whisper -> instant path / brain, with every UI event printed.
#   powershell -File tests/e2e-voice.ps1 -Clip open_notepad -Mode fast -Seconds 25
#   powershell -File tests/e2e-voice.ps1 -Clip none -Mode standard -Script '25:!slash_list;40:/usage' -NoLive
# -Script types commands at given seconds (no microphone). -NoLive keeps agy's live call (real microphone) off.
param([string]$Clip = 'open_notepad', [ValidateSet('fast','standard')][string]$Mode = 'fast', [int]$Seconds = 25, [string]$Script = '', [switch]$NoLive)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if ($Clip -eq 'none') { $Clip = 'silence' }
$wav = Join-Path $root "tests\fixtures\$Clip.wav"
if (-not (Test-Path $wav)) { & (Join-Path $PSScriptRoot 'make-fixtures.ps1') | Out-Null }
$exe = Join-Path $root 'target\debug\kairo.exe'
if (-not (Test-Path $exe)) { throw "build first: cargo build -p kairo-app" }
# debug builds load the UI from the Vite dev server: start it if it is not running, so the window is not blank
$vite = $null
if (-not (Test-NetConnection -ComputerName 127.0.0.1 -Port 1420 -InformationLevel Quiet -WarningAction SilentlyContinue)) {
  $vite = Start-Process -FilePath 'npm.cmd' -ArgumentList 'run','dev' -WorkingDirectory $root -PassThru -WindowStyle Hidden
  Start-Sleep -Seconds 3
}
$log = Join-Path $env:TEMP "kairo-e2e-$Clip-$Mode.log"
$env:KAIRO_TRACE = '1'; $env:KAIRO_AUTOSTART = '1'; $env:KAIRO_MIC = "file:$wav"; $env:KAIRO_MODE = $Mode
$env:KAIRO_SCRIPT = $Script; if ($NoLive) { $env:KAIRO_NO_LIVE = '1' } else { Remove-Item Env:KAIRO_NO_LIVE -ErrorAction SilentlyContinue }
$p = Start-Process -FilePath $exe -PassThru -RedirectStandardError $log -WindowStyle Minimized
Start-Sleep -Seconds $Seconds
if (-not $p.CloseMainWindow() -or -not $p.WaitForExit(8000)) { Stop-Process -Id $p.Id -Force }
Start-Sleep -Milliseconds 500
if ($vite) { taskkill /PID $vite.Id /T /F | Out-Null }
Get-Content $log | Where-Object { $_.StartsWith('[kairo]') }
