@echo off
rem Gets the files of others that this EngineHook uses, from their makers' own pages, and puts them beside enginehook.exe.
rem   1. What EngineHook itself needs, if it is not there yet:
rem        Microsoft Direct3D 12 runtime 1.621.0 and DirectStorage 1.4.0 (nuget.org), AMD FidelityFX 2.4.0 (github.com/GPUOpen-LibrariesAndSDKs)
rem   2. NVIDIA Streamline 2.14.16 (github.com/NVIDIA-RTX/Streamline): DLSS, Ray Reconstruction, frame generation, Reflex. In "streamline"
rem   3. Your choice, a tool for 3x and 4x on RTX 20, 30 and 40 cards. In "streamline\mfg" or "streamline\helper"
rem        XeMFG: MFG Unlocker 1.8.2 (github.com/dashdogy/MFG-Unlocker) with Intel XeSS 3.0.2 (github.com/intel/xess)
rem        SM86:  DLSSG for SM86 0.4.3-bugfix2 (github.com/sdli1995/dlssg_for_sm86)
rem With their downloads you accept the licences of their makers; the texts come along.
rem Every download is checked before anything is copied. Nothing else on the PC is changed. Doing it twice does no harm.
rem Without questions: GET-FILES.cmd [n, x or s]   (n = no tool, x = XeMFG, s = SM86)
setlocal DisableDelayedExpansion
title Files for EngineHook
set "SLURL=https://github.com/NVIDIA-RTX/Streamline/releases/download/v2.14.16/streamline-sdk-v2.14.16.zip"
set "SLSHA=32041e51db0cab709a271b72a352281b690c2abbd669a827809401a5dd23956b"
set "MUURL=https://github.com/dashdogy/MFG-Unlocker/releases/download/v1.8.2/MFGUnlocker-v1.8.2.zip"
set "MUSHA=b8cd74e4aed75478e0a93e81e66c26fcb3e4ee22ea4533e3d95df4b2f16c1a35"
set "XEURL=https://github.com/intel/xess/releases/download/v3.0.2/XeSS_SDK_3.0.2.zip"
set "XESHA=88b8a373f30e33f3558a77a93e634f11b8132fc3047ea1a8edeead32b8471990"
set "SMURL=https://github.com/sdli1995/dlssg_for_sm86/releases/download/0.4.3-bugfix2/dlssg-release-0.4.3-bugfix2-x64.zip"
set "SMSHA=032735c063d372d52961ca4583d449fa2f800be74d5d6373da3ee9b574bc0860"
set "INISHA=3624b70a2e507ca1dff5c6777a01413e74cce22d7da838c24b61c3c28e653aca"
set "D3URL=https://www.nuget.org/api/v2/package/Microsoft.Direct3D.D3D12/1.621.0"
set "D3SHA=560fb6b1904812529fb505a71840674ec1f34bbe48fba47729170370cdaf0141"
set "DSURL=https://www.nuget.org/api/v2/package/Microsoft.Direct3D.DirectStorage/1.4.0"
set "DSSHA=0838e7f71b14acfbd1ac7ecc5e943f6c95e4f4e679e8a67f8ff6e7c102414321"
set "FFURL=https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/v2.4.0/Kits/FidelityFX"
set "FLSHA=e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb"
set "FUSHA=aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace"
set "FTSHA=32357259b965d6a8001e9e508ba60eda6034027c5923a7d226ffbaff813c2bfb"
set "SYS=%SystemRoot%\System32"
set "PS=%SYS%\WindowsPowerShell\v1.0\powershell.exe"
set "SELF=%~f0"
set "TMPD="
for %%i in ("%~dp0.") do set "BASE=%%~fi"
set "TO=%BASE%\streamline"
if not exist "%BASE%\enginehook.exe" goto nobase
"%PS%" -NoProfile -Command "if (Get-Process enginehook -ErrorAction SilentlyContinue) { exit 1 }"
if errorlevel 1 goto running

set "TOOL=%~1"
if /i "%TOOL%"=="n" goto toolchosen
if /i "%TOOL%"=="x" goto toolchosen
if /i "%TOOL%"=="s" goto toolchosen
if not "%TOOL%"=="" goto usage
echo NVIDIA's own files give 2x on an RTX 40 card, and up to 4x on an RTX 50 card.
echo A tool that is not made by NVIDIA makes 3x and 4x possible on older cards. Intel XeSS then makes the extra frames.
echo.
echo   N  No tool, only NVIDIA's own   (RTX 50, or if 2x is enough on RTX 40)
echo   X  XeMFG                        (RTX 40)                 84 MB more
echo   S  SM86                         (RTX 20, 30 or 40)      139 MB more
"%SYS%\choice.exe" /c NXS /m "Which one"
if errorlevel 3 (set "TOOL=s") else if errorlevel 2 (set "TOOL=x") else set "TOOL=n"
:toolchosen
set "TMPD=%TEMP%\enginehook-get-%RANDOM%%RANDOM%"
mkdir "%TMPD%" || (set "TMPD=" & goto fail)
echo.
if exist "%BASE%\D3D12\D3D12Core.dll" goto haved3d
call :get d3 "Microsoft Direct3D 12 runtime" "%D3URL%" %D3SHA% || goto fail
"%SYS%\tar.exe" -xf "%TMPD%\d3.zip" -C "%TMPD%\d3" build/native/bin/x64/D3D12Core.dll build/native/bin/x64/d3d12SDKLayers.dll LICENSE.txt || goto fail
if not exist "%BASE%\D3D12" mkdir "%BASE%\D3D12" || goto fail
if not exist "%BASE%\licenses\D3D12" mkdir "%BASE%\licenses\D3D12" || goto fail
copy /y "%TMPD%\d3\LICENSE.txt" "%BASE%\licenses\D3D12\LICENSE.txt" >nul || goto fail
copy /y "%TMPD%\d3\build\native\bin\x64\d3d12SDKLayers.dll" "%BASE%\D3D12\d3d12SDKLayers.dll" >nul || goto fail
copy /y "%TMPD%\d3\build\native\bin\x64\D3D12Core.dll" "%BASE%\D3D12\D3D12Core.dll" >nul || goto fail
:haved3d
if exist "%BASE%\dstorage.dll" if exist "%BASE%\dstoragecore.dll" goto haveds
call :get ds "Microsoft DirectStorage" "%DSURL%" %DSSHA% || goto fail
"%SYS%\tar.exe" -xf "%TMPD%\ds.zip" -C "%TMPD%\ds" native/bin/x64/dstorage.dll native/bin/x64/dstoragecore.dll LICENSE.txt NOTICES.txt || goto fail
if not exist "%BASE%\licenses\DirectStorage" mkdir "%BASE%\licenses\DirectStorage" || goto fail
for %%f in (LICENSE.txt NOTICES.txt) do copy /y "%TMPD%\ds\%%f" "%BASE%\licenses\DirectStorage\%%f" >nul || goto fail
for %%f in (dstoragecore.dll dstorage.dll) do copy /y "%TMPD%\ds\native\bin\x64\%%f" "%BASE%\%%f" >nul || goto fail
:haveds
if exist "%BASE%\amd_fidelityfx_loader_dx12.dll" if exist "%BASE%\amd_fidelityfx_upscaler_dx12.dll" goto haveffx
call :get fl "AMD FidelityFX, 1 of 3" "%FFURL%/signedbin/amd_fidelityfx_loader_dx12.dll" %FLSHA% || goto fail
call :get fu "AMD FidelityFX, 2 of 3 (55 MB)" "%FFURL%/signedbin/amd_fidelityfx_upscaler_dx12.dll" %FUSHA% || goto fail
call :get ft "AMD FidelityFX, 3 of 3" "%FFURL%/docs/license.md" %FTSHA% || goto fail
if not exist "%BASE%\licenses\FidelityFX" mkdir "%BASE%\licenses\FidelityFX" || goto fail
copy /y "%TMPD%\ft.zip" "%BASE%\licenses\FidelityFX\license.md" >nul || goto fail
copy /y "%TMPD%\fu.zip" "%BASE%\amd_fidelityfx_upscaler_dx12.dll" >nul || goto fail
copy /y "%TMPD%\fl.zip" "%BASE%\amd_fidelityfx_loader_dx12.dll" >nul || goto fail
:haveffx
set "SLHAVE=1"
for %%f in (nvngx_dlss.dll nvngx_dlssd.dll nvngx_dlssg.dll sl.common.dll sl.dlss.dll sl.dlss_g.dll sl.interposer.dll sl.pcl.dll sl.reflex.dll) do if not exist "%TO%\%%f" set "SLHAVE="
if defined SLHAVE goto havesl
call :get sl "NVIDIA Streamline (263 MB)" "%SLURL%" %SLSHA% || goto fail
"%SYS%\tar.exe" -xf "%TMPD%\sl.zip" -C "%TMPD%\sl" bin/x64 license.txt || goto fail
:havesl
if /i "%TOOL%"=="x" goto getx
if /i "%TOOL%"=="s" goto gets
goto copy

:getx
call :get mu "MFG Unlocker (7 MB)" "%MUURL%" %MUSHA% || goto fail
"%SYS%\tar.exe" -xf "%TMPD%\mu.zip" -C "%TMPD%\mu" MFGUnlocker.dll || goto fail
call :get xe "Intel XeSS (77 MB)" "%XEURL%" %XESHA% || goto fail
"%SYS%\tar.exe" -xf "%TMPD%\xe.zip" -C "%TMPD%\xe" bin/libxess_fg.dll bin/libxell.dll LICENSE.txt third-party-programs.txt || goto fail
goto copy

:gets
call :get sm "DLSSG for SM86 (139 MB)" "%SMURL%" %SMSHA% || goto fail
"%SYS%\tar.exe" -xf "%TMPD%\sm.zip" -C "%TMPD%\sm" || goto fail
if not exist "%TMPD%\sm\dlssg_sm86\backend\sm86_backend.dll" goto fail
rem Its settings: the text after the marker at the end of this file, checked too.
"%PS%" -NoProfile -Command "$t = [IO.File]::ReadAllText($env:SELF); $m = '::INI' + '-BASE64::'; $b = [Convert]::FromBase64String($t.Substring($t.LastIndexOf($m) + $m.Length)); $f = $env:TMPD + '\sm\dlssg_sm86.ini'; [IO.File]::WriteAllBytes($f, $b); if ((Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash -ne $env:INISHA) { Write-Host 'The stored settings are damaged.'; exit 1 }" || goto fail

:copy
echo Copying...
if not exist "%TO%" mkdir "%TO%" || goto fail
if defined SLHAVE goto copytool
for %%f in (nis.license.txt nvngx_dlss.dll nvngx_dlss.license.txt nvngx_dlssd.dll nvngx_dlssg.dll reflex.license.txt sl.common.dll sl.dlss.dll sl.dlss_g.dll sl.interposer.dll sl.pcl.dll sl.reflex.dll) do copy /y "%TMPD%\sl\bin\x64\%%f" "%TO%\%%f" >nul || goto fail
copy /y "%TMPD%\sl\license.txt" "%TO%\license.txt" >nul || goto fail
:copytool
if /i "%TOOL%"=="x" goto copyx
if /i "%TOOL%"=="s" goto copys
goto done

:copyx
if not exist "%TO%\mfg\RTXMFG-XeSS" mkdir "%TO%\mfg\RTXMFG-XeSS" || goto fail
copy /y "%TMPD%\mu\MFGUnlocker.dll" "%TO%\mfg\MFGUnlocker.dll" >nul || goto fail
for %%f in (bin\libxess_fg.dll bin\libxell.dll LICENSE.txt third-party-programs.txt) do copy /y "%TMPD%\xe\%%f" "%TO%\mfg\RTXMFG-XeSS\" >nul || goto fail
goto done

:copys
if not exist "%TO%\helper" mkdir "%TO%\helper" || goto fail
"%SYS%\robocopy.exe" "%TMPD%\sm\dlssg_sm86" "%TO%\helper\dlssg_sm86" /E /R:1 /W:1 /NJH /NJS /NFL /NDL /NP >nul
if errorlevel 8 goto fail
for %%f in (dlssg_sm86.ini LICENSE.md THIRD_PARTY_NOTICES.txt version.dll) do copy /y "%TMPD%\sm\%%f" "%TO%\helper\%%f" >nul || goto fail

:done
rmdir /s /q "%TMPD%"
echo.
set "VC=1"
for %%f in (msvcp140.dll vcruntime140.dll vcruntime140_1.dll) do if not exist "%SYS%\%%f" if not exist "%BASE%\%%f" set "VC="
if not defined VC echo STILL MISSING: Microsoft's Visual C++ runtime. Install it: https://aka.ms/vs/17/release/vc_redist.x64.exe
echo Done. Start enginehook.exe. In the game press F10, Display: Upscaler = NVIDIA DLSS. Ray Reconstruction and Frame generation are there too.
if exist "%TO%\helper\version.dll" if exist "%TO%\mfg\MFGUnlocker.dll" echo Both tools are there now. F10, Display, Frame maker chooses the one for the next start.
if /i "%TOOL%"=="n" if exist "%TO%\helper\version.dll" echo SM86 from an earlier time is still there. To remove it, delete the folder streamline\helper.
if /i "%TOOL%"=="n" if exist "%TO%\mfg\MFGUnlocker.dll" echo XeMFG from an earlier time is still there. To remove it, delete the folder streamline\mfg.
if "%~1"=="" pause
exit /b 0

rem :get <name> <what> <address> <sha256>
:get
mkdir "%TMPD%\%~1" || exit /b 1
echo Downloading %~2...
"%SYS%\curl.exe" -L --fail --retry 3 -# -o "%TMPD%\%~1.zip" "%~3" || exit /b 1
set "GETZIP=%TMPD%\%~1.zip"
set "GETSHA=%~4"
"%PS%" -NoProfile -Command "if ((Get-FileHash -LiteralPath $env:GETZIP -Algorithm SHA256).Hash -ne $env:GETSHA) { Write-Host 'The download is not the expected file.'; exit 1 }"
exit /b %errorlevel%

:usage
echo Not understood. Double-click this file, or: GET-FILES.cmd [n, x or s]. Nothing was changed.
exit /b 4
:nobase
echo This file belongs beside enginehook.exe. That was not found in "%BASE%". Unpack the whole ZIP first. Nothing was changed.
if "%~1"=="" pause
exit /b 2
:running
echo EngineHook is running. Close the game and the launcher and run this again. Nothing was changed.
if "%~1"=="" pause
exit /b 3
:fail
echo.
echo FAILED: see the message above. Run this again.
if defined TMPD if exist "%TMPD%" rmdir /s /q "%TMPD%"
if "%~1"=="" pause
exit /b 1

::INI-BASE64::
OyBETFNTRyBTTTg2IC0gQ29weSB2ZXJzaW9uLmRsbCwgdGhpcyBJTkksIGFuZCBkbHNzZ19zbTg2
XCBiZXNpZGUgdGhlIGdhbWUgRVhFIChvbmUgcHJveHkgRExMIG9ubHk7IHNlZSBhbHRlcm5hdGl2
ZXNcUkVBRE1FLm1kKS4KOyBSVFggMjAgKFNNNzUpIC8gUlRYIDMwIChTTTg2KSBhdXRvLWRldGVj
dGVkLiBSZXN0YXJ0IGdhbWUgYWZ0ZXIgZWRpdGluZy4gSW52YWxpZCB2YWx1ZXMgZGlzYWJsZSB0
aGF0IGZlYXR1cmUgKGNoZWNrIGxvZykuCjsg5bCGIHZlcnNpb24uZGxs44CB5pysIElOSSDkuI4g
ZGxzc2dfc204Nlwg5aSN5Yi25Yiw5ri45oiP5Li756iL5bqP5peB77yI5LuF5pS+5LiA5Liq5Luj
55CGIERMTO+8ie+8m+S/ruaUueWQjumHjeWQr+eUn+aViO+8m+Whq+mUmeWAvOS8muWBnOeUqOWv
ueW6lOWKn+iDveOAggoKW0dlbmVyYWxdCjsgMSA9IEZyYW1lIEdlbmVyYXRpb24gb24sIDAgPSBv
ZmYgLyAxID0g5byA5ZCv5bin55Sf5oiQ77yMMCA9IOWFs+mXrQpFbmFibGVkPTEKCltGcmFtZUdl
bmVyYXRpb25dCjsgRW5naW5lOiBETFNTIChOVklESUEsIGRlZmF1bHQpIHwgWGVTUyAoSW50ZWwg
WGVTUy1GRywgMlgtNFggb25seSwgbm8gZmFsbGJhY2spCkVuZ2luZT1YZVNTCjsgR2VuZXJhdGVk
IGZyYW1lcyBwZXIgcmVhbCBmcmFtZTogMT0yWCwgMj0zWCwgMz00WCAoZGVmYXVsdCksIDQ9NVgs
IDU9NlggKERMU1Mgb25seTsgWGVTUyBtYXggMykKTWF4R2VuZXJhdGVkRnJhbWVzPTMKCltETFNT
R10KOyBPbmx5IGZvciBFbmdpbmU9RExTUyAvIOS7hSBFbmdpbmU9RExTUyDnlJ/mlYgKOyAwPXN0
b2NrLCAxPWJpdC1leGFjdCBhY2NlbCAoZGVmYXVsdCksIDI9dGllciAxICsgbG9zc3kgaW1hZ2Ug
a2VybmVscywgMz1tYXggbG9zc3kgc3BlZWQKT3B0aW1pemVkPTEKOyBRdWFsaXR5IChkZWZhdWx0
LCBiaXQtZXhhY3QpIHwgUGVyZm9ybWFuY2UgKElOVDggMjo0IHNwYXJzZSArIHplcm8tY2FuZCBm
YXN0IHBhdGgsIGxvd2VyIFZSQU0pCk1vZGU9UXVhbGl0eQo7IEE9ZGVmYXVsdCwgQj1VSSByZWNv
bXBvc2l0aW9uLCBDPUZHIExpdGUgKGZhc3Rlciwgc2xpZ2h0bHkgbG93ZXIgSFVEL2VkZ2UgcXVh
bGl0eSkKUHJlc2V0PUEKCltYZVNTRkddCjsgT25seSBmb3IgRW5naW5lPVhlU1MgLyDku4UgRW5n
aW5lPVhlU1Mg55Sf5pWICjsgUXVhbGl0eSAoZGVmYXVsdCwgYml0LWV4YWN0KSB8IFBlcmZvcm1h
bmNlIChJTlQ4IDI6NCBzcGFyc2UgKyBoYWxmLXJlcyBmYXN0IHBhdGgsIGxvd2VyIFZSQU0pCk1v
ZGU9UXVhbGl0eQo7IE9wdGljYWwgZmxvdzogQ29hcnNlIHwgTWlkZGxlIChkZWZhdWx0KSB8IEZp
bmUgfCBDb2Fyc2VBdDRLIChDb2Fyc2UgPj0gNEssIGVsc2UgTWlkZGxlKQpGbG93UmVzb2x1dGlv
bj1Db2Fyc2UKOyBVSSBjb21wb3NpdGlvbjogQXV0by8wPW9mZiAoZGVmYXVsdCwgaW50ZXJwb2xh
dGUgZnVsbCBmcmFtZSksIDE9c3RyaWN0IEhVRC1sZXNzICsgVUkgY29tcG9zaXRlClVzZUh1ZGxl
c3M9QXV0bwoKW1N1cGVyUmVzb2x1dGlvbl0KOyBSVFggMzAgLyAyMCBvbmx5LiBPZmYgKGRlZmF1
bHQpIHwgQXV0by1QRVJGIChQZXJmb3JtYW5jZSB0aWVyKSB8IEF1dG8tSU5UOCAoUHJlY2lzaW9u
IHRpZXIpCjsgR2xvYmFsIHByZXNldCBvdmVycmlkZTogTS1QRVJGIC8gTC1QRVJGIChQZXJmb3Jt
YW5jZSkgfCBNLUlOVDggLyBMLUlOVDggKFByZWNpc2lvbikgfCBNLUZQMTYgLyBMLUZQMTYgKGJh
c2VsaW5lKQo7IE9wdGlvbmFsIHBlci10aWVyIGtleXM6IFRpZXJETEFBIC8gVGllclF1YWxpdHkg
LyBUaWVyQmFsYW5jZWQgLyBUaWVyUGVyZm9ybWFuY2UgLyBUaWVyVWx0cmFQZXJmb3JtYW5jZSAv
IFRpZXJVbHRyYVF1YWxpdHkKTW9kZT1PZmYKCltSYXlSZWNvbnN0cnVjdGlvbl0KOyBSVFggMzAg
LyAyMCBvbmx5IChkcml2ZXIgPj0gNTgwKS4gT2ZmIChkZWZhdWx0KSB8IFBlcmZvcm1hbmNlICgx
MDAlIGRlbnNlIHplcm8tZmxpY2tlciBmYXN0IHBhdGgpIHwgTWl4ZWQgKFByZWNpc2lvbiBoaWdo
LWZpZGVsaXR5KQpNb2RlPU9mZgoKOyAtLS0gQWR2YW5jZWQgLyBEaWFnbm9zdGljcyAocmFyZWx5
IG5lZWRlZCkgLyDku6XkuIvkuLrpnZ7luLjnlKjkuI7or4rmlq3pobkgLS0tCgpbUnVudGltZV0K
OyBCdW5kbGVkIChkZWZhdWx0LCBkbHNzZ19zbTg2XHJ1bnRpbWVcbnZuZ3hfZGxzc2cuZGxsKSB8
IEV4dGVybmFsIHwgUGlubmVkIChhZHZhbmNlZCkKTW9kZT1CdW5kbGVkCgpbTG9nZ2luZ10KOyBM
ZXZlbDogMD1vZmYsIDE9ZXJyb3JzIChkZWZhdWx0KSwgMj1pbmZvLCAzPXRyYWNlIC0+IDxEaXJl
Y3Rvcnk+XGRsc3NnX3NtODYubG9nCkxldmVsPTEKRGlyZWN0b3J5PWRsc3NnX3NtODZcbG9ncwoK
OyBNb3JlIGFkdmFuY2VkIC8gW0NvbXBhdGliaWxpdHldIC8gW0RlYnVnXSBrZXlzIChEZWJ1Z0h1
ZCwgVG9nZ2xlT2ZmaWNpYWxLZXksIE1hcmtlclNjYWxlLCBDYXB0dXJlLCBDYXB0dXJlU1IsIEZy
YW1lVGltaW5nLCBSb3V0ZXIsIGV0Yy4pOiBzZWUgZG9jc1xJTlNUQUxMLm1kCg==
