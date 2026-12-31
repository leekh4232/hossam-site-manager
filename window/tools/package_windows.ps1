# Windows 전체 묶음: mallang-site-manager 폴더에 창·관리자·필요한 Qt 만 넣고 zip 을 만듦
# window/tools/package_windows.ps1 -Qt <Qt 폴더> -Window <빌드한 창 exe> -Hsm <빌드한 mallang-site-manager.exe> [-Out dist]
# - 묶음 안 위치는 PORTING.md 「묶음 안 위치」: mallang-site-manager.exe(콘솔용), mallang-site-manager-background.exe(자동 시작용), mallang-site-manager-window.exe, hsm\assets\
# - 0.12.5 까지의 자동 업데이트는 hossam-site-manager-windows-x64.zip 안의 Hossam Site Manager/Hossam Site Manager.exe 를 찾으므로
#   같은 앱을 그 이름으로도 묶음. 옛 이름의 실행 파일은 옛 업데이트, MCP 등록, 자동 시작이 부르는 사본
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
$name = "mallang-site-manager"
$dir = Join-Path $Out $name

if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item $Window (Join-Path $dir "$name-window.exe")
Copy-Item $Hsm $dir
# 자동 시작 작업이 부르는 창 없는 실행 파일. cargo 가 관리자와 같은 폴더에 만듦
Copy-Item (Join-Path (Split-Path $Hsm) "$name-background.exe") $dir

& "$Qt\bin\windeployqt.exe" --release --no-translations --no-system-d3d-compiler --no-opengl-sw --no-compiler-runtime (Join-Path $dir "$name-window.exe")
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

# 맨 위 폴더 하나로 묶고, 있어야 할 파일을 확인함
function Pack($folder, $zip, $need) {
    if (Test-Path $zip) { Remove-Item $zip }
    python -m zipfile -c $zip $folder
    if ($LASTEXITCODE) { throw "zip 실패: $zip" }
    $top = Split-Path $folder -Leaf
    python -c "import sys, zipfile; n = zipfile.ZipFile(sys.argv[1]).namelist(); sys.exit(any(f not in n for f in sys.argv[2:]))" $zip ($need | ForEach-Object { "$top/$_" })
    if ($LASTEXITCODE) { throw "zip 안에 실행 파일이 없음: $zip" }
    Get-ChildItem $folder -Recurse -File | Measure-Object Length -Sum | ForEach-Object { "묶음 크기: {0:N1} MB" -f ($_.Sum / 1MB) }
    Get-Item $zip | ForEach-Object { "zip 크기: {0:N1} MB" -f ($_.Length / 1MB) }
}
Pack $dir "$name-windows-x64.zip" "$name.exe", "$name-window.exe", "$name-background.exe"

$old = Join-Path $Out "Hossam Site Manager"
if (Test-Path $old) { Remove-Item $old -Recurse -Force }
Copy-Item $dir $old -Recurse
Copy-Item (Join-Path $dir "$name-window.exe") (Join-Path $old "Hossam Site Manager.exe")
Copy-Item (Join-Path $dir "$name.exe") (Join-Path $old "hsm.exe")
Copy-Item (Join-Path $dir "$name-background.exe") (Join-Path $old "hsm-background.exe")
Pack $old "hossam-site-manager-windows-x64.zip" "Hossam Site Manager.exe", "hsm.exe", "hsm-background.exe"
Remove-Item $old -Recurse -Force
