# Installs the built Kairo (per user, no admin) and puts a Kairo icon on the desktop.
$setup = Join-Path $PSScriptRoot '..\target\release\bundle\nsis\Kairo_0.1.0_x64-setup.exe'
$p = Start-Process -FilePath $setup -ArgumentList '/S' -Wait -PassThru
Write-Host "installer exit code: $($p.ExitCode)"
$exe = Join-Path $env:LOCALAPPDATA 'Kairo\kairo.exe'
if (-not (Test-Path $exe)) { Write-Host "kairo.exe not found at $exe"; exit 1 }
$desktop = [Environment]::GetFolderPath('Desktop')
$s = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $desktop 'Kairo.lnk'))
$s.TargetPath = $exe
$s.WorkingDirectory = Split-Path $exe
$s.IconLocation = "$exe,0"
$s.Save()
Write-Host "desktop icon: $(Join-Path $desktop 'Kairo.lnk')"
