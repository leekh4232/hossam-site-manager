# 실제 앱이 돌고 있는 윈도우에서 자료와 MCP 등록을 이어받는 것만 떼어 확인함. 순서와 까닭은 windows-migration.md
# powershell -NoProfile -ExecutionPolicy Bypass -File docs\windows-migration-check.ps1 -OldApp <0.12.5 폴더> -NewApp <새 앱 폴더> -HealthUrl <Class Manager 의 healthz 주소>
# - 앱은 Invoke-Isolated 로만 부름. 임시 폴더를 가리키는 환경 변수를 자식마다 직접 넣으므로, 이 창의 환경에 기대지 않음
# - 실제 앱의 상태를 단계마다 견주어 하나라도 다르면 멈춤. 임시 폴더의 앱만 끄고 지움
# - 창, 자동 시작, Apache, CA 신뢰 등록은 부르지 않음. 임시 폴더로 나뉘지 않음
param(
    [Parameter(Mandatory = $true)][string]$OldApp,
    [Parameter(Mandatory = $true)][string]$NewApp,
    [string]$HealthUrl = "",
    [string]$ApacheConf = "C:\Apache24\conf",
    [int]$Port = 47110,
    [int]$IdleSeconds = 70,
    [int]$LimitSeconds = 480
)
$ErrorActionPreference = "Stop"
$OldApp = (Resolve-Path -LiteralPath $OldApp).ProviderPath.TrimEnd("\")
$NewApp = (Resolve-Path -LiteralPath $NewApp).ProviderPath.TrimEnd("\")
$oldExe = Join-Path $OldApp "hsm.exe"
$newExe = Join-Path $NewApp "mallang-site-manager.exe"
$realData = Join-Path $env:APPDATA "hossam-site-manager"
$realNew = Join-Path $env:APPDATA "mallang-site-manager"
$T = Join-Path $env:TEMP "mallang-check-$PID"
$site = $Port + 2
$isolated = @{
    APPDATA = "$T\Roaming"; LOCALAPPDATA = "$T\Local"; USERPROFILE = "$T\home"; TEMP = "$T\tmp"; TMP = "$T\tmp"
    # codex 는 USERPROFILE 이 아니라 윈도우에 물어 홈 폴더를 찾을 수 있어 자리를 직접 줌
    CLAUDE_CONFIG_DIR = "$T\claude"; CODEX_HOME = "$T\codex"; DISABLE_AUTOUPDATER = "1"; HSM_NO_TRAY = "1"
}
$data = "$T\Roaming\hossam-site-manager"

$deadline = (Get-Date).AddSeconds($LimitSeconds)

function Assert-Time { if ((Get-Date) -gt $deadline) { throw "$LimitSeconds 초 안에 끝나지 않아 멈춤. 멈춘 자리는 바로 윗줄" } }

# 할 일을 하기 전에 적어, 멈추면 마지막 줄이 멈춘 자리가 되게 함
function Write-Step([string]$what) {
    Assert-Time
    Write-Host "[$(Get-Date -Format HH:mm:ss)] $what"
}

function Get-TextHash([string]$text) {
    $sha = [Security.Cryptography.SHA256]::Create()
    ([BitConverter]::ToString($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($text)))).Replace("-", "").Substring(0, 16)
}

function Get-FileLines([string]$folder) {
    if (-not (Test-Path -LiteralPath $folder)) { return "$folder 없음" }
    "$folder $((Get-Item -LiteralPath $folder -Force).Attributes)"
    # 로그와 가상 환경(__pycache__)은 가만히 두어도 바뀌므로 뺌
    Get-ChildItem -LiteralPath $folder -Recurse -Force -File -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName.Substring($folder.Length) -notmatch '^\\(logs|envs)\\|\.(log|lock)$' } | Sort-Object FullName | ForEach-Object {
            Assert-Time
            $hash = try { (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.Substring(0, 16) } catch { "읽지 못함" }
            "$($_.FullName) $hash"
        }
}

function Get-MatchLines([string[]]$files, [string]$pattern) {
    foreach ($f in Get-Item $files -Force -ErrorAction SilentlyContinue) {
        $text = [IO.File]::ReadAllText($f.FullName)
        foreach ($m in [regex]::Matches($text, $pattern)) { "$($f.FullName) $(Get-TextHash $m.Value)" }
    }
}

# 실제 앱의 상태. 파일의 내용은 적지 않고 해시만 견줌
function Get-RealState {
    Write-Step "상태: 프로세스 목록"
    $all = @(Get-CimInstance Win32_Process -OperationTimeoutSec 60)
    # 열고 닫히는 AI 대화(hsm mcp)와 이 점검이 띄운 것은 뺌
    $main = @($all | Where-Object {
            $_.Name -match '^(hsm|hsm-background|caddy|httpd|Hossam Site Manager|mallang-site-manager.*)\.exe$' -and
            "$($_.CommandLine)" -notmatch '\bmcp"?\s*$' -and "$($_.ExecutablePath) $($_.CommandLine)" -notlike "*mallang-check-$PID*" -and
            "$($_.ExecutablePath)" -notlike "$NewApp*" -and "$($_.ExecutablePath)" -notlike "$OldApp*"
        })
    # 관리자가 띄운 사이트(Python, Node). 잠깐 뜨는 명령은 뺌
    # 빈 배열의 .ProcessId 는 $null 이고 @($null) 은 한 개짜리라, 번호는 ForEach-Object 로 뽑아야 반복이 끝남
    $mainIds = @($main | ForEach-Object { $_.ProcessId })
    $sites = @(); $seen = $mainIds; $parents = $mainIds
    while ($parents.Count) {
        Assert-Time
        $next = @($all | Where-Object { $parents -contains $_.ParentProcessId -and $seen -notcontains $_.ProcessId })
        $parents = @($next | ForEach-Object { $_.ProcessId })
        $sites += $next; $seen += $parents
    }
    $sites = @($sites | Where-Object { $_.CreationDate -lt (Get-Date).AddSeconds(-60) })
    $line = { "$($_.ProcessId) $($_.CreationDate.ToString('s')) $($_.Name)" }
    $ids = $mainIds + @($sites | ForEach-Object { $_.ProcessId })
    $probes = [ordered]@{
        "예약 작업" = { Get-ScheduledTask -ErrorAction SilentlyContinue | Where-Object { $_.TaskPath -match 'site-manager' } |
                ForEach-Object { "$($_.TaskPath)$($_.TaskName) $($_.State) $(Get-TextHash (Export-ScheduledTask -TaskName $_.TaskName -TaskPath $_.TaskPath))" } }
        "프로세스" = { $main | Sort-Object ProcessId | ForEach-Object $line }
        "사이트 프로세스" = { $sites | Sort-Object ProcessId | ForEach-Object $line }
        "여는 포트" = { Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue | Where-Object { $ids -contains $_.OwningProcess } |
                ForEach-Object { "$($_.LocalAddress):$($_.LocalPort) $($_.OwningProcess)" } | Sort-Object }
        "Apache 서비스" = { Get-CimInstance Win32_Service -OperationTimeoutSec 60 | Where-Object { $_.PathName -match 'httpd' } | ForEach-Object { "$($_.Name) $($_.State) $($_.ProcessId)" } }
        "Apache 설정" = { Get-FileLines $ApacheConf }
        "자료 폴더" = { Get-FileLines $realData }
        "새 이름의 자료 폴더" = { "$(Test-Path -LiteralPath $realNew)" }
        "로그인 때 켜기(레지스트리)" = { (Get-Item "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue).Property | Where-Object { $_ -match 'site-manager' } }
        "Claude 의 MCP 등록" = { Get-MatchLines "$env:USERPROFILE\.claude.json", "$env:APPDATA\orca\claude-profiles\*\home\.claude.json" '"(hsm|mallang-site-manager)"\s*:\s*\{[^{}]*(\{[^{}]*\}[^{}]*)?\}' }
        "Codex 의 MCP 등록" = { Get-MatchLines "$env:USERPROFILE\.codex\config.toml", "$env:APPDATA\orca\codex-accounts\*\home\config.toml" '(?m)^\[mcp_servers\.(hsm|mallang-site-manager)\][^\[]*(\[[^\]\r\n]*"[^\[]*)?' }
        "Class Manager 응답" = { if ($HealthUrl) { & curl.exe -ks -o NUL -w "%{http_code}" --max-time 15 $HealthUrl } else { "주소를 주지 않음" } }
    }
    $state = [ordered]@{}
    foreach ($name in $probes.Keys) {
        Write-Step "상태: $name"
        $state[$name] = @(& $probes[$name])
    }
    $state
}

function Assert-RealSame([string]$when) {
    $now = Get-RealState
    $bad = @()
    foreach ($k in $baseline.Keys) {
        # 사이트 프로세스는 처음 있던 것이 그대로 남아 있는지만 봄
        $diff = @(Compare-Object @($baseline[$k] | Where-Object { $_ }) @($now[$k] | Where-Object { $_ }) | Where-Object { $k -ne "사이트 프로세스" -or $_.SideIndicator -eq "<=" })
        if ($diff) { $bad += $k; $diff | ForEach-Object { Write-Host "  다름 [$k] $($_.SideIndicator) $($_.InputObject)" } }
    }
    if ($bad) { throw "실제 앱의 상태가 달라져 멈춤($when): $($bad -join ', ')" }
    Write-Host "같음: 실제 앱의 상태($when)"
}

function Invoke-Isolated([string]$exe, [string[]]$arguments, [bool]$must = $true) {
    $p = New-Object Diagnostics.ProcessStartInfo
    $p.FileName = $exe
    $p.Arguments = ($arguments | ForEach-Object { '"' + $_ + '"' }) -join " "
    $p.WorkingDirectory = $T
    $p.UseShellExecute = $false; $p.CreateNoWindow = $true
    $p.RedirectStandardOutput = $true; $p.RedirectStandardError = $true
    $p.StandardOutputEncoding = [Text.Encoding]::UTF8; $p.StandardErrorEncoding = [Text.Encoding]::UTF8
    foreach ($k in "HSM_DATA_DIR", "HSM_EXE") { $p.EnvironmentVariables.Remove($k) }
    foreach ($k in $isolated.Keys) { $p.EnvironmentVariables[$k] = $isolated[$k] }
    if ($p.EnvironmentVariables["APPDATA"] -notlike "$T\*") { throw "임시 폴더가 아님" }
    Write-Host "[$(Get-Date -Format HH:mm:ss)] 실행: $(Split-Path $exe -Leaf) $arguments"
    $run = [Diagnostics.Process]::Start($p)
    $out = $run.StandardOutput.ReadToEndAsync(); $err = $run.StandardError.ReadToEndAsync()
    if (-not $run.WaitForExit(90000)) { $run.Kill(); throw "앱이 90초 안에 끝나지 않음: $arguments" }
    [void][Threading.Tasks.Task]::WaitAll(@($out, $err), 5000)
    $text = "$(if ($out.IsCompleted) { $out.Result })$(if ($err.IsCompleted) { $err.Result })".Trim()
    Write-Host "  종료 코드 $($run.ExitCode)"
    if ($must -and $run.ExitCode -ne 0) { throw "실패: $text" }
    $text
}

function Wait-Until([string]$what, [scriptblock]$check) {
    Write-Step "기다림: $what"
    $end = (Get-Date).AddSeconds(120)
    while (-not (& $check)) {
        if ((Get-Date) -gt $end) { throw "120초 안에 되지 않음: $what" }
        Start-Sleep -Milliseconds 300
    }
    Write-Host "통과: $what"
}


# 실패한 까닭을 임시 폴더를 지우기 전에 보여 줌. 토큰, 비밀번호, 긴 무작위 글은 가림
function Show-Logs {
    $token = if (Test-Path -LiteralPath "$data\token") { [IO.File]::ReadAllText("$data\token").Trim() }
    foreach ($f in "$data\notice.txt", "$data\logs\manager.log", "$data\logs\caddy.log", "$T\claude\.claude.json", "$T\codex\config.toml") {
        if (-not (Test-Path -LiteralPath $f)) { Write-Host "--- 없음: $f"; continue }
        Write-Host "--- $f"
        # 앱이 쓰고 있는 파일도 읽힘
        foreach ($line in Get-Content -LiteralPath $f -Tail 60 -Encoding UTF8) {
            if ($token) { $line = $line.Replace($token, "(가림)") }
            $line = $line -replace '(?i)((?:token|secret|password|passwd|api_?key|authorization|bearer)["'']?\s*[:=]?\s*["'']?)[^\s"'',]+', '$1(가림)'
            Write-Host ("  " + ($line -replace '[A-Za-z0-9_\-]{32,}', '(가림)'))
        }
    }
}
function Test-Site { "$(& curl.exe -s --max-time 5 "http://localhost:$site/")" -eq "check-site" }
function Write-Text([string]$path, [string]$text) {
    [void][IO.Directory]::CreateDirectory((Split-Path $path))
    [IO.File]::WriteAllText($path, $text)
}

foreach ($f in $oldExe, $newExe, (Join-Path $NewApp "mallang-site-manager-window.exe")) { if (-not (Test-Path -LiteralPath $f)) { throw "파일이 없음: $f" } }
# 아래에서 두 폴더의 프로세스를 실제 앱으로 세지 않으므로, 실제 설치 폴더를 주면 안 됨
if (Get-CimInstance Win32_Process | Where-Object { "$($_.ExecutablePath)" -like "$OldApp\*" -or "$($_.ExecutablePath)" -like "$NewApp\*" }) { throw "-OldApp 이나 -NewApp 에서 뜬 프로그램이 있음. zip 을 따로 푼 폴더를 줌" }
# 관리자는 뜰 때마다 이 값을 지우며, 레지스트리는 임시 폴더로 나뉘지 않음
if ((Get-Item "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue).Property -contains "hossam-site-manager") { throw "Run 레지스트리에 hossam-site-manager 값이 있어 지워질 수 있음" }
if (Test-Path -LiteralPath $realNew) { throw "새 이름의 자료 폴더가 이미 있음: $realNew" }
foreach ($n in $Port, ($Port + 1), $site) {
    if (Get-NetTCPConnection -State Listen -LocalPort $n -ErrorAction SilentlyContinue) { throw "포트 $n 을 이미 쓰고 있음. -Port 로 다른 번호를 줌" }
}

$baseline = Get-RealState
foreach ($k in $baseline.Keys) { Write-Host "기준 [$k] $(@($baseline[$k] | Where-Object { $_ }).Count)줄" }
if ($HealthUrl -and $baseline["Class Manager 응답"][0] -ne "200") { throw "Class Manager 가 200 으로 답하지 않음: $($baseline['Class Manager 응답'])" }
$passed = $false
try {
    Write-Step "$IdleSeconds 초 동안 가만히 둠"
    Start-Sleep -Seconds $IdleSeconds
    Assert-RealSame "아무것도 하지 않고 $IdleSeconds 초 뒤"

    # 임시 폴더의 자료. 실제 자료 폴더를 복사하지 않음(run\task.xml 이 있으면 실제 예약 작업을 바꿈)
    foreach ($d in $isolated.Values) { if ($d -like "$T\*") { [void][IO.Directory]::CreateDirectory($d) } }
    Write-Text "$data\config.json" (@{ port = $Port; httpd = "$T/none/httpd.exe"; httpdConf = "$T/none/httpd.conf" } | ConvertTo-Json)
    Write-Text "$data\secrets\check\key.txt" "keep"
    Write-Text "$T\www\index.html" "check-site"
    $caddy = Get-Item "$realData\bin\caddy-*.exe" -ErrorAction SilentlyContinue
    if ($caddy) { [void][IO.Directory]::CreateDirectory("$data\bin"); Copy-Item $caddy "$data\bin" }
    Write-Text "$T\claude\.claude.json" (@{ mcpServers = @{ hsm = @{ type = "stdio"; command = "C:\Hossam Site Manager\hsm.exe"; args = @("mcp"); env = @{ A = "1" } } } } | ConvertTo-Json -Depth 6)
    Write-Text "$T\codex\config.toml" "[mcp_servers.hsm]`ncommand = 'C:\Hossam Site Manager\hsm.exe'`nargs = [`"mcp`"]`n"

    # 자료를 옮기지 않는 0.12.5 로 분리가 되는지 먼저 봄
    [void](Invoke-Isolated $oldExe @("manager", "start"))
    if (-not (Test-Path -LiteralPath "$data\token")) { throw "0.12.5 가 임시 폴더를 쓰지 않음" }
    Assert-RealSame "0.12.5 를 임시 폴더로 켠 뒤"
    [void](Invoke-Isolated $oldExe @("add", "check", "kind=static", "dir=$T\www", "port=$site"))
    [void](Invoke-Isolated $oldExe @("ca_create", "name=ca", "dir=$data\certs"))
    Wait-Until "0.12.5 의 사이트" { Test-Site }

    # 돌고 있는 0.12.5 에서 이어받음
    $began = Get-Date
    [void](Invoke-Isolated $newExe @("manager", "start"))
    Wait-Until "새 앱의 사이트" { Test-Site }
    Write-Host ("사이트가 다시 열릴 때까지 {0:N1}초" -f ((Get-Date) - $began).TotalSeconds)
    Assert-RealSame "새 앱이 자료를 이어받은 뒤"
    # 방화벽 규칙이 Caddy 의 경로에 걸려 있어 자료 폴더는 옛 자리에 그대로 있어야 함
    if (Test-Path -LiteralPath "$T\Roaming\mallang-site-manager") { throw "자료 폴더가 새로 생김" }
    if ([IO.File]::ReadAllText("$data\secrets\check\key.txt") -ne "keep") { throw "비밀 파일이 다름" }
    $web = Get-NetTCPConnection -State Listen -LocalPort $site | Select-Object -First 1 | ForEach-Object { (Get-Process -Id $_.OwningProcess).Path }
    if ("$web" -notlike "*\hossam-site-manager\bin\caddy-*.exe") { throw "Caddy 의 경로가 달라짐: $web" }
    # 한 번 해 보고 실패하면 이 파일에 횟수를 적고, 까닭은 manager.log 에 남김
    Wait-Until "MCP 등록을 옮김" {
        $mark = "$data\run\move-mcp"
        if ((Test-Path -LiteralPath $mark) -and (Get-Item -LiteralPath $mark).Length) { throw "MCP 등록을 옮기지 못함. 까닭은 아래 manager.log" }
        -not (Test-Path -LiteralPath $mark)
    }
    foreach ($c in @("claude", "$T\claude\.claude.json"), @("codex", "$T\codex\config.toml")) {
        if (-not (Get-Command $c[0] -ErrorAction SilentlyContinue)) { Write-Host "건너뜀: $($c[0]) 가 없음"; continue }
        $text = [IO.File]::ReadAllText($c[1])
        if ($text -notmatch "mallang-site-manager" -or $text -match '"hsm"|mcp_servers\.hsm') { throw "$($c[0]) 의 MCP 등록이 옮겨지지 않음" }
        Write-Host "통과: $($c[0]) 의 MCP 등록"
    }
    Assert-RealSame "MCP 등록을 옮긴 뒤"

    # 되돌리기
    [void](Invoke-Isolated $newExe @("manager", "stop"))
    [void](Invoke-Isolated $oldExe @("manager", "start"))
    Wait-Until "0.12.5 로 되돌린 사이트" { Test-Site }
    $passed = $true
} finally {
    if (Test-Path -LiteralPath $T) {
        if (-not $passed) { Write-Host "멈춘 까닭: $($Error[0])"; Show-Logs }
        # 임시 폴더의 관리자만 꺼짐. 토큰이 달라 실제 관리자는 이 요청을 받지 않음
        # config.json 이 없으면 포트가 기본값이 되어 실제 관리자를 부르므로 부르지 않음
        if (Test-Path -LiteralPath "$data\config.json") { Write-Host (Invoke-Isolated $oldExe @("manager", "stop") $false) }
        Start-Sleep -Seconds 2
        Remove-Item -LiteralPath $T -Recurse -Force -ErrorAction SilentlyContinue
        if (Test-Path -LiteralPath $T) { Write-Host "지우지 못한 임시 폴더: $T" }
    }
}
Assert-RealSame "정리한 뒤"
if ($passed) { Write-Host "모두 통과" }
