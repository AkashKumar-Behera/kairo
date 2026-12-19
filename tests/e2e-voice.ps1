# End-to-end: a recorded clip -> Whisper -> instant path / brain, with every UI event printed.
#   powershell -File tests/e2e-voice.ps1 -Clip open_notepad -Mode fast -Seconds 25
param([string]$Clip = 'open_notepad', [ValidateSet('fast','standard')][string]$Mode = 'fast', [int]$Seconds = 25)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$wav = Join-Path $root "tests\fixtures\$Clip.wav"
if (-not (Test-Path $wav)) { & (Join-Path $PSScriptRoot 'make-fixtures.ps1') | Out-Null }
$exe = Join-Path $root 'target\debug\kairo.exe'
if (-not (Test-Path $exe)) { throw "build first: cargo build -p kairo-app" }
$log = Join-Path $env:TEMP "kairo-e2e-$Clip-$Mode.log"
$env:KAIRO_TRACE = '1'; $env:KAIRO_AUTOSTART = '1'; $env:KAIRO_MIC = "file:$wav"; $env:KAIRO_MODE = $Mode
$p = Start-Process -FilePath $exe -PassThru -RedirectStandardError $log -WindowStyle Minimized
Start-Sleep -Seconds $Seconds
if (-not $p.CloseMainWindow() -or -not $p.WaitForExit(8000)) { Stop-Process -Id $p.Id -Force }
Start-Sleep -Milliseconds 500
Get-Content $log | Where-Object { $_.StartsWith('[kairo]') }
