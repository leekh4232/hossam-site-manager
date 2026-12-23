# 창이 hsm 에 바라는 것

C++ 창(`window/`)이 `hsm`(Rust)과 맞물리려면 필요한 것을 적는다. 기본 규격은 가지 `leekh/hsm-rust-core` 의 `PORTING.md` 「창이 hsm 에 요구할 규격」이며, 창의 `Backend`(`src/backend.cpp`)는 그 규격대로 만들었다. 아래는 그 규격에 없거나 창 쪽에서 더 정한 것과, 예전 창에서 트레이에만 있던 일이다.

## 규격대로 만든 것

새 경로는 Python 관리자에 없어 아직 실제로 불러 보지 못했다. 합친 뒤 확인한다.

| 창의 함수 | 부르는 것 | 창이 기대하는 답 |
|---|---|---|
| `autostartEnabled` | `autostart_state` | `{enabled}` |
| `setAutostart` | `hsm autostart on\|off` 실행 | 종료 코드 0, 실패하면 표준 오류의 글을 보임 |
| `openVscode`, `openApp`, `fixWithClaude` | `open_vscode {dir}`, `open_app {app, dir}`(`app` 은 `claude`, `chatgpt`), `open_claude {dir, id}` | `{}` 또는 400. `list` 답의 `apps: {claude, chatgpt}` 가 거짓이면 그 단추를 막음 |
| `detect` | `detect {path}` | 사이트 추가 창에 채울 값 `{id, dir, kind, entry?, root?}` |
| `hostCheck`, `hostAdd` | `host_check {name}`, `host_add {name}` | `{opens}`, `{}`. `host_add` 는 190초까지 기다림 |
| `phpSchema` | `php_schema` | `{settings: [{name, label, default, pattern}], flag}`. 실패하면 창에 든 예전 표(`hsm/php.py` 의 `SETTINGS`)를 씀 |
| `mcpTargets`, `mcpRegister` | `mcp_targets`, `mcp_register {keys}` | `{command, targets}`, `{errors}` |
| `updateCheck` | `update_check {manual}` | `{release, target}` |
| `updateDownload`, `updateJob`, `updateCancel` | `update_download {version}`, 1초마다 `update_job`, 취소하면 `update_cancel` | `update_job`: `{running, percent, ok, error, path}` |
| `updateInstall` | `update_install {path, pid}` | `{}` 로 답한 뒤 창은 곧바로 끝냄 |
| `updateSkip`, `updateError` | `update_skip {version}`, `update_error` | `{}`, `{error}` |
| `trayShow` | 창이 뜰 때 `tray_show` | 답이 없거나 실패해도 창은 그대로 씀 |
| `startUp`, `shutDown` | `hsm manager start`, `hsm manager stop` 실행 | 종료 코드 0 |

## 창 쪽에서 더 정한 것

### 중복 실행 소켓의 말

- 창은 `open`, `quit` 말고 `check-update` 도 받는다. 받으면 창을 앞으로 가져오고, 다른 대화상자가 떠 있지 않으면 업데이트를 직접 확인한다(예전 `_check_from_tray` 와 같음)
- `--check-update` 로 띄운 창이 이미 떠 있는 창을 만나면 `check-update` 를 보내고 끝난다. 그래서 트레이 「업데이트 확인」은 창이 떠 있든 없든 `Hossam Site Manager --check-update` 를 띄우면 된다. `single.rs` 가 `check-update` 를 직접 보내도 된다

### 버전

- `PORTING.md` 대로 `list` 답의 `version` 을 보인다
- 첫 `list` 답이 오기 전에는 함께 빌드한 버전(`hsm/__init__.py`)을 보인다. 예전 창은 처음부터 버전을 보였으므로 같게 하려는 것이다

### `list` 답의 `autostart`(제안)

- 트레이에서 자동 시작을 바꾸면 창의 체크 상자가 따라가야 한다. 예전에는 창과 트레이가 한 프로세스라 저절로 맞았다
- 창은 `list` 답에 `autostart: bool` 이 있으면 그 값으로 체크 상자를 맞춘다. 없으면 창이 뜰 때와 창에서 바꾼 뒤에만 `autostart_state` 를 읽는다
- hsm 이 `list` 답에 `autostart` 를 넣어 주길 바란다

### `get` 의 `vars` 차례

- 편집 창은 환경 변수를 `get` 답에 적힌 차례대로 보인다(Qt 의 JSON 객체는 이름 순으로 늘어놓아, 창이 답의 글자에서 차례를 따로 읽음)
- Rust 쪽 JSON 이 넣은 차례를 지켜야 예전과 같다(`serde_json` 의 `preserve_order` 기능 또는 `IndexMap`)

### `mcp_register` 의 실패 글

- 창은 `errors` 의 각 글을 「`label`: 」로 시작하는지로 대상과 맞춘다. 그래서 글의 앞부분은 `mcp_targets` 의 `label` 과 글자까지 같아야 한다(예: `Claude Code: …`)

### 창을 닫을 때

- 창은 닫히면 뒤에서 기다리던 호출(`hsm manager start`, `host_add` 등)을 기다리지 않고 바로 끝난다. 띄운 `hsm` 명령은 그대로 돈다

## 트레이에만 있던 일(예전 `hsm/gui.py`)

예전에는 창과 트레이가 한 프로세스였다. 아래는 C++ 창으로 옮기지 않은 것이며 hsm 의 트레이 몫이다. `PORTING.md` 「트레이」 표에 대부분 있고, 표에 없는 것은 굵게 적었다.

| 예전 함수 | 하던 일 | 새 구조에서 |
|---|---|---|
| `_fill_menu` | 트레이 메뉴 전체(관리 창 열기, 사이트·가상 호스트 하위 메뉴, 자동 시작 체크, 업데이트 확인, 앱 종료, 모두 끄고 종료) | hsm 트레이 |
| `_tray_clicked` | Windows 에서 왼쪽 단추로 창을 엶 | hsm 트레이 |
| `_badge` | 문제가 있으면 아이콘에 빨간 점, 툴팁에 「문제 있음: a, b」 또는 「관리자가 꺼져 있음」 | hsm 트레이 |
| `_alert` | 새로 문제가 생긴 사이트를 한 번 알림. **창이 맨 앞에 있으면 알리지 않고 아이콘만 바꿈** | hsm 트레이. 창이 맨 앞인지 hsm 은 모르므로 늘 알릴지 정해야 함 |
| `_lost` | 관리자 꺼짐 알림, 「관리자가 꺼져 있음 · 다시 켜기」 항목 | 없앰(트레이와 관리자가 한 프로세스) |
| `opener`, `_request` 의 실패 알림 | 창이 안 보일 때 트레이 알림으로 실패 글 | 창의 실패는 창 안에 보임. 트레이 메뉴에서 한 일의 실패는 hsm 트레이가 알림 |
| `messageClicked` | 알림을 누르면 창을 엶 | hsm 트레이(창 실행 파일을 띄우거나 `open` 을 보냄) |
| `_check_from_tray` | 창을 열고 업데이트 확인 | `Hossam Site Manager --check-update`(위 「중복 실행 소켓의 말」) |
| `QApplication.quit`(앱 종료) | 트레이와 창을 닫고 사이트는 둠 | hsm 이 트레이를 내리고 창에 `quit` 을 보냄. 창은 받으면 끝남 |
| `_shut_down`(모두 끄고 종료) | 묻고 관리자와 사이트를 끈 뒤 창도 닫음 | hsm 트레이가 묻고 끔. **떠 있는 창에도 `quit` 을 보내야 예전과 같음** |
| `show_in_dock`, `_activated` | 창이 없으면 Dock 에서 빠지고, 숨긴 창을 Dock 에서 다시 엶 | 창 프로세스는 창이 떠 있는 동안만 있으므로 Dock 표시는 저절로 예전과 같음 |
| `main` 의 `--tray` | 창 없이 트레이로만 뜸 | 창은 `hsm manager start` 만 하고 끝남 |

### 창과 트레이가 함께 쓰던 상태

| 상태 | 예전 | 새 구조에서 |
|---|---|---|
| 사이트 목록(`shown`, `hosts`) | 창이 2초(숨기면 5초)마다 `list` 로 받아 메뉴에도 씀 | 창과 hsm 트레이가 따로 받음 |
| 문제 사이트(`errors`) | 아이콘·알림용 | hsm 트레이만 씀 |
| 관리자 꺼짐(`lost`, `down`) | 창의 「다시 켜기」와 트레이 메뉴가 함께 씀 | 창은 `lost` 만 둠(「다시 켜기」 단추). `down` 은 없앰 |
| 자동 시작 체크 | 창 체크 상자와 메뉴 체크가 같은 값, 바꾸는 동안 둘 다 막음 | 위 「`list` 답의 `autostart`」 |
| 준비됨(`ready`) | 메뉴의 「관리자를 켜는 중」 | 창과 트레이가 따로 판단 |
