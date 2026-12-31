# 윈도우 전환 점검과 되돌리기

0.12.5를 실제로 쓰고 있는 윈도우 컴퓨터에서 0.12.6으로 옮기기 전에 보는 문서임. 「점검 순서」는 실제 앱을 그대로 둔 채 하고, 「실제 전환」은 사용자가 전환을 승인한 뒤에만 함

## 결론

실사용 컴퓨터에서 전환 전체를 안전하게 떼어 시험할 수는 없음. 예약 작업과 Apache는 컴퓨터에 하나뿐이라 임시 폴더로 나뉘지 않기 때문임. 그래서 시험을 세 곳으로 나눔

| 확인할 것 | 하는 곳 |
| --- | --- |
| 예약 작업 교체, Apache 경로와 재시작, 앱 폴더 이름 변경 | GitHub Actions의 가상 컴퓨터(`rust/hsm/tests/legacy.rs`) |
| 자료 이전, 정적 사이트, CA 파일 경로, MCP 등록, 0.12.5로 되돌리기 | 실사용 컴퓨터의 임시 폴더(`windows-migration-check.ps1`) |
| 창과 트레이, 자동 시작 단추, 업데이트 단추, Class Manager 연결 | 실제 전환 때 사람이 확인 |

점검 스크립트는 CI의 윈도우에서 끝까지 통과했음(실행 52966737598, 커밋 `8122ca2`). 그 컴퓨터에는 아래 둘이 없었으므로 실사용 컴퓨터에서 처음 확인됨

- 돌고 있는 실제 앱: 앞뒤 상태가 모두 비어 있거나 그대로인 경우만 확인
- `claude`와 `codex` 명령: MCP 등록 이전은 건너뜀

## 임시 폴더로 나뉘지 않는 것

`APPDATA`, `LOCALAPPDATA`, `USERPROFILE`, `TEMP`를 임시 폴더로 바꾸어도 아래는 실제 것을 그대로 씀

| 대상 | 실제 것을 건드리는 경우 | 점검에서 막는 방법 |
| --- | --- | --- |
| 예약 작업 `\hossam-site-manager\manager`, `\mallang-site-manager\manager` | 자료 폴더에 `run\task.xml`이 있을 때의 이전, `autostart on`과 `off`, 창의 자동 시작 단추 | 실제 자료를 복사하지 않고 새로 만듦. `autostart`를 부르지 않음 |
| `HKCU\...\Run`의 `hossam-site-manager` 값 | 관리자가 뜰 때마다 지움 | 값이 있으면 시작하지 않음 |
| 관리자 포트(기본 4480) | 프로세스 이름이 아니라 `config.json`의 포트와 토큰으로 관리자를 찾아 끔. 토큰이 다르면 거절됨 | 포트를 47110으로 적음(47111은 Caddy, 47112는 사이트) |
| Apache 프로세스, 서비스, `httpd.conf` | 설정에 경로가 없으면 `C:\Apache24`와 `C:\xampp`를 찾아 읽고 고침 | 없는 경로를 `httpd`와 `httpdConf`에 적음 |
| 앱 폴더 이름 | 창이 뜰 때, 실행 파일이 든 폴더만 바꿈 | 따로 푼 폴더를 쓰고 창을 띄우지 않음 |
| Codex의 홈 폴더 | `USERPROFILE`을 보지 않을 수 있음(확인하지 못함) | `CODEX_HOME`과 `CLAUDE_CONFIG_DIR`를 임시 폴더로 줌 |
| 인증서 신뢰 저장소, hosts, 자격 증명 관리자 | CA 신뢰 등록, 호스트 이름 등록, 「불편한 점 보내기」 로그인 | 부르지 않음 |
| 환경 변수가 빠진 실행 | 새 앱을 더블클릭하거나 새 셸에서 켜면 실제 자료를 바로 옮김 | 스크립트가 부를 때마다 환경을 직접 넣음 |

창의 중복 실행 잠금은 `TEMP`, 파이프 이름은 자료 폴더 경로를 따르므로 나뉨. 뮤텍스는 쓰지 않음

### 시험용 환경 변수

- `HSM_DATA_DIR`: 자료, 토큰, 예약 작업 이름까지 나뉨. 대신 옛 자료의 이전이 꺼져 전환 시험에는 쓸 수 없음
- `HSM_NO_TRAY=1`: 트레이 생략
- 예약 작업 이름까지 나누며 이전을 시험하는 변수: 없음. 넣으려면 제품 코드 변경 필요. CI의 가상 컴퓨터가 실제 이름으로 확인하므로 넣지 않음

## 점검 순서

실제 앱과 Class Manager는 켜 둔 채로 함. 수업이나 접속이 없는 시간에 하고, 점검하는 동안 실제 앱의 창에서 아무것도 바꾸지 않음

### 1. 묶음 받기

실사용 설치 폴더가 아닌 새 폴더에 둠. **푼 폴더의 실행 파일을 탐색기에서 열지 않음.** 새 앱이 실제 자료를 옮김

```powershell
$at = "$env:USERPROFILE\Downloads\mallang-check"
gh run download 52966737598 -R leekh4232/hossam-site-manager -n hsm-Windows -D "$at\zip"
gh release download v0.12.5 -R leekh4232/hossam-site-manager -p hossam-site-manager-windows-x64.zip -D "$at\zip-old"
Expand-Archive "$at\zip\mallang-site-manager-windows-x64.zip" "$at\new"
Expand-Archive "$at\zip-old\hossam-site-manager-windows-x64.zip" "$at\old"
```

`zip` 폴더의 `hossam-site-manager-windows-x64.zip`은 0.12.5가 아니라 새 앱임. `-OldApp`에는 `zip-old`에서 푼 것만 줌

### 2. 스크립트 실행

저장소의 이 가지를 받은 폴더에서 한 번만 실행함. 관리자 권한은 쓰지 않음

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File docs\windows-migration-check.ps1 `
  -OldApp "$at\old\Hossam Site Manager" -NewApp "$at\new\mallang-site-manager" `
  -HealthUrl "<Class Manager 사이트의 healthz 주소>"
```

- Apache 설정이 `C:\Apache24\conf`가 아닌 경우: `-ApacheConf <폴더>` 추가
- 포트가 겹친 경우: `-Port <번호>` 추가. 이 번호부터 셋을 씀

- 걸리는 시간: CI에서 1분 40초. 실제 자료가 많으면 해시를 계산하느라 더 걸림. 8분을 넘기면 스스로 멈추고 임시 폴더를 정리함
- 10분이 지나도 새 줄이 없는 경우: `Ctrl+C`로 멈추고 마지막 줄을 보고. 마지막 줄이 멈춘 자리임

### 3. 견주는 상태

시작할 때 기준을 남기고, 70초 동안 가만히 둔 뒤, 0.12.5를 켠 뒤, 자료를 옮긴 뒤, MCP 등록을 옮긴 뒤, 정리한 뒤에 다시 봄

- 예약 작업의 상태와 내용 해시
- 실제 관리자, Caddy, Apache, 창의 프로세스 번호와 시작 시각
- 실제 관리자가 띄운 사이트 프로세스와 여는 포트
- Apache 서비스 상태와 설정 폴더의 파일별 해시
- 실제 자료 폴더의 파일 목록과 해시(로그, 잠금 파일, 가상 환경 제외)
- 새 이름의 자료 폴더가 없는 상태
- `Run` 레지스트리, Claude와 Codex의 MCP 등록 해시
- Class Manager의 응답 코드 200

### 4. 멈추는 조건

**하나라도 다르면 스크립트가 `실제 앱의 상태가 달라져 멈춤`을 내고, 임시 폴더의 앱만 끄고 지운 뒤 끝남.** 다시 실행하거나 손으로 고치지 않고 `다름` 줄을 그대로 보고함

- 「아무것도 하지 않고 70초 뒤」에 다른 경우: 새 앱과 관계없이 원래 바뀌는 값. 견줄 항목을 정한 뒤에 다시 함
- 그 뒤에 다른 경우: 분리 실패로 보고 전환 중단
- 실제 앱이 멈춘 경우: 0.12.5의 창에서 관리자를 다시 켜고, 자료가 달라졌으면 아래 「되돌리기」를 따름

### 5. 통과와 정리

마지막 줄이 `모두 통과`이고 앞줄이 `같음: 실제 앱의 상태(정리한 뒤)`이면 통과임. `건너뜀` 줄이 있으면 그 MCP 등록은 확인하지 못한 것으로 적음. 끝나면 `$at` 폴더를 지움

## 실제 전환 전 백업

앱의 창에서 「모두 끄고 종료」로 관리자를 끈 뒤에 받음. 사이트가 그동안 멈춤

**비밀 파일과 인증서 개인 키가 들어 있으므로 이 컴퓨터나 암호가 걸린 곳에만 두고, Git 저장소와 공유 폴더에는 두지 않음**

```powershell
$ErrorActionPreference = "Stop"
$b = "$env:USERPROFILE\site-manager-backup-$(Get-Date -Format yyyyMMdd-HHmm)"
New-Item -ItemType Directory $b | Out-Null
# 켜져 있으면 받지 않음
if (Get-Process hsm-background, "Hossam Site Manager" -ErrorAction SilentlyContinue) { throw "앱이 아직 켜져 있음" }
robocopy "$env:APPDATA\hossam-site-manager" "$b\data" /E /XJ /COPY:DAT /R:2 /W:1 /NFL /NDL
if ($LASTEXITCODE -ge 8) { throw "자료 복사 실패" }
robocopy "<설치 폴더>\Hossam Site Manager" "$b\app" /E /XJ /R:2 /W:1 /NFL /NDL
if ($LASTEXITCODE -ge 8) { throw "앱 복사 실패" }
robocopy "C:\Apache24\conf" "$b\apache-conf" /E /R:2 /W:1 /NFL /NDL
if ($LASTEXITCODE -ge 8) { throw "Apache 설정 복사 실패" }
Export-ScheduledTask -TaskPath "\hossam-site-manager\" -TaskName manager | Out-File "$b\task.xml" -Encoding unicode
Copy-Item "$env:USERPROFILE\.claude.json" "$b\claude.json" -ErrorAction SilentlyContinue
Copy-Item "$env:USERPROFILE\.codex\config.toml" "$b\codex.toml" -ErrorAction SilentlyContinue
```

- Apache를 다른 곳에 둔 경우: 그 `conf` 폴더와, `Include`로 읽는 바깥 파일까지 복사
- Orca 계정을 쓰는 경우: `%APPDATA%\orca\claude-profiles\*\home\.claude.json`, `%APPDATA%\orca\codex-accounts\*\home\config.toml`도 복사
- 자료 폴더 밖에 있는 사이트의 데이터베이스: 그 사이트의 방법으로 따로 백업
- 복사 확인: 원본과 `$b\data`의 파일 수가 같은지, `config.json`, `sites.json`, `certs.json`, `secrets`가 있는지 확인

## 실제 전환 뒤 확인

- 예약 작업: `\mallang-site-manager\manager` 하나만 남은 상태
- 자료 폴더: `%APPDATA%\mallang-site-manager`가 실제 폴더이고 `%APPDATA%\hossam-site-manager`가 정션인 상태
- 사이트: 목록의 수와 상태, Class Manager의 healthz 응답 200
- Apache: 가상 호스트와 PHP 사이트 응답
- 로그아웃 뒤 다시 로그인: 관리자와 사이트가 저절로 켜지는 상태
- MCP: 새 대화에서 `mallang-site-manager` 도구의 목록 응답

## 되돌리기

### 0.12.5로만 되돌리기

자료는 새 자리에 둔 채 앱만 바꿈. 옛 자리의 정션으로 0.12.5도 같은 자료를 씀. 전환 뒤에 바뀐 자료가 남으므로 이쪽을 먼저 함

1. 새 앱에서 「로그인할 때 자동 시작」을 끄고 「모두 끄고 종료」
2. 새 앱 폴더를 다른 곳으로 옮김. 옛 이름의 앱 폴더 자리에 정션이 있으면 `cmd /c rmdir "<설치 폴더>\Hossam Site Manager"`로 정션만 제거(`/s`를 붙이지 않음)
3. 백업의 `app`을 `<설치 폴더>\Hossam Site Manager`로 복사
4. 0.12.5를 켜고 「로그인할 때 자동 시작」을 켬
5. 설정에서 MCP를 다시 등록하고 `mallang-site-manager` 등록을 지움: `claude mcp remove -s user mallang-site-manager`, `codex mcp remove mallang-site-manager`
6. Class Manager의 healthz 응답 200과 예약 작업 `\hossam-site-manager\manager` 확인

### 백업으로 완전히 되돌리기

전환 뒤에 바뀐 자료를 잃음. 자료가 깨졌을 때만 함

1. 위의 1~3을 함
2. 예약 작업이 남아 있으면 지움: `schtasks /Delete /F /TN \mallang-site-manager\manager`
3. 정션인지 확인하고 정션만 제거. 폴더이면 멈춤

```powershell
$old = "$env:APPDATA\hossam-site-manager"
if ((Get-Item $old -Force).LinkType -ne "Junction") { throw "정션이 아님" }
cmd /c rmdir "$old"
Rename-Item "$env:APPDATA\mallang-site-manager" "mallang-site-manager.before-restore"
robocopy "$b\data" $old /E /COPY:DAT /R:2 /W:1 /NFL /NDL
```

4. Apache를 끄고 백업의 `apache-conf`를 원래 자리로 복사한 뒤 `httpd.exe -t`로 문법을 확인하고 켬
5. 0.12.5를 켜고 위의 4~6을 함. MCP 설정 파일은 다른 도구의 설정도 들어 있으므로 통째로 덮어쓰지 않고 이 앱의 등록만 고침
6. 며칠 문제없이 쓴 뒤에 `mallang-site-manager.before-restore`와 백업을 지움
