@echo off
rem Takes back the larger shader heap for enginehook.exe in NVIDIA's driver. Windows asks for administrator rights.
setlocal DisableDelayedExpansion
set "HIER=%~dp0"
if not exist "%HIER%enginehook.exe" (echo This file belongs beside enginehook.exe.& pause & exit /b 1)
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "$h=$env:HIER; try{$p=Start-Process -FilePath (Join-Path $h 'enginehook.exe') -ArgumentList 'shader-heap','remove' -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ErrorAction Stop}catch{Write-Host 'Nothing changed: no administrator rights.'; exit 1}; if($p.ExitCode -ne 0){Write-Host 'Nothing changed: the driver refused it.'; exit 1}; $d=Join-Path $h 'data'; if(Test-Path -LiteralPath $d){Set-Content -LiteralPath (Join-Path $d 'shader-heap-declined.txt') -Value 'Taken back. Delete this file, and the next start asks again.'}; Write-Host 'Taken back.'"
pause
