# Windows 전체 묶음: Hossam Site Manager 폴더에 창·hsm.exe·필요한 Qt 만 넣고 zip 을 만듦
# window/tools/package_windows.ps1 -Qt <Qt 폴더> -Window <빌드한 Hossam Site Manager.exe> -Hsm <hsm.exe> [-Out dist]
# - 묶음 안 위치는 PORTING.md 「묶음 안 위치」: hsm.exe(콘솔용), hsm-background.exe(자동 시작용), Hossam Site Manager.exe, hsm\assets\
# - zip 이름과 안의 경로(Hossam Site Manager/Hossam Site Manager.exe)는 0.5.0 의 자동 업데이트(hsm/update.py)가 확인하므로 바꾸지 않음
# - windeployqt 뒤 쓰지 않는 것을 뺌. 창은 windows 플랫폼과 Fusion 스타일, Qt 에 들어 있는 PNG 읽기만 씀
#   styles(windows11·modernwindows 스타일), imageformats, iconengines, networkinformation, generic, Qt6Svg
#   tls 는 「불편한 점 보내기」가 GitHub 에 HTTPS 로 연결할 때 쓰므로 Windows 에 든 보안 기능을 쓰는 schannel 하나만 남김
# - MSVC 실행 라이브러리(vcruntime·msvcp)는 폴더 안에 둠. 개발자 셸(VCToolsRedistDir)에서 실행해야 함
param(
    [Parameter(Mandatory)] [string]$Qt,
    [Parameter(Mandatory)] [string]$Window,
    [Parameter(Mandatory)] [string]$Hsm,
    [string]$Out = "dist"
)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$name = "Hossam Site Manager"
$dir = Join-Path $Out $name

if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item $Window (Join-Path $dir "$name.exe")
Copy-Item $Hsm (Join-Path $dir "hsm.exe")
# 자동 시작 작업이 부르는 창 없는 실행 파일. cargo 가 hsm.exe 와 같은 폴더에 만듦
Copy-Item (Join-Path (Split-Path $Hsm) "hsm-background.exe") $dir

& "$Qt\bin\windeployqt.exe" --release --no-translations --no-system-d3d-compiler --no-opengl-sw --no-compiler-runtime (Join-Path $dir "$name.exe")
if ($LASTEXITCODE) { throw "windeployqt 실패" }
foreach ($p in "styles", "imageformats", "iconengines", "networkinformation", "generic", "translations") {
    $f = Join-Path $dir $p
    if (Test-Path $f) { Remove-Item $f -Recurse -Force }
}
Get-ChildItem (Join-Path $dir "tls") -File | Where-Object Name -ne "qschannelbackend.dll" | Remove-Item -Force
if (-not (Test-Path (Join-Path $dir "tls\qschannelbackend.dll"))) { throw "TLS 플러그인(qschannelbackend.dll)이 없음" }
foreach ($f in "Qt6Svg.dll", "opengl32sw.dll", "D3Dcompiler_47.dll", "dxcompiler.dll", "dxil.dll") {
    $p = Join-Path $dir $f
    if (Test-Path $p) { Remove-Item $p -Force }
}

$crt = Get-ChildItem "$env:VCToolsRedistDir\x64" -Directory -Filter "Microsoft.VC*.CRT" | Select-Object -First 1
if (-not $crt) { throw "MSVC 실행 라이브러리를 찾지 못함(개발자 셸에서 실행)" }
foreach ($f in "vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll") {
    Copy-Item (Join-Path $crt.FullName $f) $dir
}

New-Item -ItemType Directory -Force (Join-Path $dir "hsm") | Out-Null
Copy-Item "$root\hsm\assets" (Join-Path $dir "hsm\assets") -Recurse
Get-ChildItem (Join-Path $dir "hsm\assets") -Recurse -Directory -Filter "__pycache__" | Remove-Item -Recurse -Force

$zip = "hossam-site-manager-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip }
# 0.5.0 과 같은 방법(python -m zipfile)으로 묶어 zip 안의 맨 위 폴더 이름을 같게 함
python -m zipfile -c $zip $dir
if ($LASTEXITCODE) { throw "zip 실패" }
python -c "import sys, zipfile; n = zipfile.ZipFile(sys.argv[1]).namelist(); sys.exit(0 if 'Hossam Site Manager/Hossam Site Manager.exe' in n and 'Hossam Site Manager/hsm.exe' in n and 'Hossam Site Manager/hsm-background.exe' in n else 1)" $zip
if ($LASTEXITCODE) { throw "zip 안에 실행 파일이 없음" }
Get-ChildItem $dir -Recurse -File | Measure-Object Length -Sum | ForEach-Object { "묶음 크기: {0:N1} MB" -f ($_.Sum / 1MB) }
Get-Item $zip | ForEach-Object { "zip 크기: {0:N1} MB" -f ($_.Length / 1MB) }
