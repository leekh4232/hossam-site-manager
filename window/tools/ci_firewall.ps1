# 0.12.5 에서 허용한 방화벽 규칙이 새 앱에서도 이어져 다른 기기에서 접속되는지 봄. GitHub Actions 의 Windows 에서만 돎
# 이 컴퓨터의 주소로 접속하면 방화벽을 거치지 않으므로, 가상 네트워크로 이어진 컨테이너에서 접속함
param([Parameter(Mandatory = $true)][string]$OldApp, [Parameter(Mandatory = $true)][string]$NewApp)
$ErrorActionPreference = "Stop"
if ($env:GITHUB_ACTIONS -ne "true") { throw "방화벽 설정을 바꾸므로 GitHub Actions 에서만 돌림" }
$old = Join-Path $OldApp "hsm.exe"
$new = Join-Path $NewApp "mallang-site-manager.exe"
$T = "$env:RUNNER_TEMP\firewall"
$sitePort = 48102
$labPort = 48111

function Invoke-App([string]$exe, [string]$arguments) {
    Write-Host "실행: $(Split-Path $exe -Leaf) $arguments"
    $p = New-Object Diagnostics.ProcessStartInfo $exe, $arguments
    $p.UseShellExecute = $false
    $run = [Diagnostics.Process]::Start($p)
    if (-not $run.WaitForExit(90000)) { $run.Kill(); throw "90초 안에 끝나지 않음" }
    if ($run.ExitCode) { throw "실패($($run.ExitCode))" }
}

function Test-Outside([int]$port) { "$(& docker exec probe curl.exe -s --max-time 5 "http://${gateway}:$port/")" -eq "outside" }

# 막힌 것과 아직 뜨지 않은 것을 가리려고 이 컴퓨터에서 먼저 열리길 기다림
function Show-Outside([int]$port, [string]$what) {
    $end = (Get-Date).AddSeconds(60)
    while ("$(& curl.exe -s --max-time 5 "http://127.0.0.1:$port/")" -ne "outside") {
        if ((Get-Date) -gt $end) { throw "이 컴퓨터에서도 열리지 않음: $what" }
        Start-Sleep -Milliseconds 300
    }
    $open = Test-Outside $port
    $at = Get-NetTCPConnection -State Listen -LocalPort $port | Select-Object -First 1 | ForEach-Object { (Get-Process -Id $_.OwningProcess).Path }
    Write-Host "$(if ($open) { '열림' } else { '막힘' }): $what [$at]"
    $open
}

function Add-Rule([string]$program) {
    [void](New-NetFirewallRule -DisplayName "mallang-ci" -Direction Inbound -Program $program -Action Allow -Profile Any)
}

function Test-Lab([string]$folder, [string]$what) {
    $caddy = Start-Process "$folder\caddy.exe" "respond --listen :$labPort outside" -PassThru -WindowStyle Hidden
    try { [void](Show-Outside $labPort $what) } finally {
        Stop-Process -Id $caddy.Id -Force
        $caddy.WaitForExit()
    }
}

$build = [Environment]::OSVersion.Version.Build
$image = "mcr.microsoft.com/windows/nanoserver:$(if ($build -ge 26100) { 'ltsc2025' } else { 'ltsc2022' })"
# Docker 서비스가 꺼진 채로 시작하는 실행이 있음
$end = (Get-Date).AddMinutes(3)
while ($true) {
    Start-Service docker -ErrorAction SilentlyContinue
    & cmd /c "docker version >nul 2>nul"
    if (-not $LASTEXITCODE) { break }
    if ((Get-Date) -gt $end) { throw "3분 안에 Docker 가 준비되지 않음(서비스: $((Get-Service docker).Status))" }
    Start-Sleep -Seconds 3
}
& docker pull -q $image
& docker run -d --name probe $image cmd /c "ping -t 127.0.0.1 >nul"
if ($LASTEXITCODE) { throw "컨테이너를 띄우지 못함" }
$gateway = "$(& docker network inspect nat --format '{{(index .IPAM.Config 0).Gateway}}')".Trim()
Set-NetFirewallProfile -All -Enabled True -DefaultInboundAction Block
Write-Host "컨테이너에서 본 이 컴퓨터: $gateway"

$env:APPDATA = "$T\Roaming"; $env:HSM_NO_TRAY = "1"
$env:CLAUDE_CONFIG_DIR = "$T\claude"; $env:CODEX_HOME = "$T\codex"
$data = "$env:APPDATA\hossam-site-manager"
foreach ($d in $data, "$T\www", "$T\claude", "$T\codex") { [void][IO.Directory]::CreateDirectory($d) }
[IO.File]::WriteAllText("$data\config.json", (@{ port = 48100; httpd = "$T/none/httpd.exe"; httpdConf = "$T/none/httpd.conf" } | ConvertTo-Json))
[IO.File]::WriteAllText("$T\www\index.html", "outside")

Invoke-App $old "manager start"
Invoke-App $old "add web kind=static `"dir=$T\www`" port=$sitePort lan=true"
if (Show-Outside $sitePort "규칙이 없는 0.12.5") { throw "규칙이 없어도 열려 방화벽을 확인할 수 없음" }
$caddy = (Get-Item "$data\bin\caddy-*.exe").FullName
Add-Rule $caddy
if (-not (Show-Outside $sitePort "규칙을 만든 0.12.5")) { throw "규칙이 있어도 막혀 방화벽을 확인할 수 없음" }
Invoke-App $new "manager start"
if (-not (Show-Outside $sitePort "이어받은 새 앱")) { throw "새 앱에서 다른 기기의 접속이 끊김" }
Invoke-App $new "manager stop"
Invoke-App $old "manager start"
if (-not (Show-Outside $sitePort "0.12.5 로 되돌림")) { throw "되돌린 뒤 다른 기기의 접속이 끊김" }
Invoke-App $old "manager stop"

# 폴더를 옮기고 정션을 남기는 방법과 견줌. 결과를 적기만 함
$from = "$T\lab\before"; $to = "$T\lab\after"
[void][IO.Directory]::CreateDirectory($from)
Copy-Item $caddy "$from\caddy.exe"
Add-Rule "$from\caddy.exe"
Test-Lab $from "비교: 규칙의 경로에서 실행"
Move-Item $from $to
[void](New-Item -ItemType Junction -Path $from -Target $to)
Test-Lab $to "비교: 폴더를 옮기고 옛 자리에 정션, 새 경로로 실행"
Test-Lab $from "비교: 폴더를 옮기고 옛 자리에 정션, 정션으로 실행"
Get-NetFirewallRule -DisplayName "mallang-ci" | Disable-NetFirewallRule
Get-NetFirewallRule -DisplayName "mallang-ci" | Enable-NetFirewallRule
Test-Lab $to "비교: 위와 같고 규칙을 다시 읽힘, 새 경로로 실행"
[IO.Directory]::Delete($from)
Move-Item $to $from
[void](New-Item -ItemType Junction -Path $to -Target $from)
Test-Lab $to "비교: 폴더는 옛 자리, 새 자리에 정션, 정션으로 실행"
& docker rm -f probe
Write-Host "방화벽 확인 통과"
