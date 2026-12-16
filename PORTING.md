# HSM Rust 전환 작업 문서

Python + PySide6 판을 「Rust 상주 프로세스 `hsm` + Qt 관리 창(C++)」으로 옮기는 동안만 쓰는 문서임. 전환이 끝나면 지움.

- 기준 구현은 `hsm/*.py`이며 고치지 않음. 동작이 애매하면 Python 코드가 정답임
- Rust 코드는 `rust/`(cargo 작업 공간), 관리 창은 `window/`(다른 워커 몫)
- 바꾸지 않는 것: 데이터 폴더와 설정 파일 형식, 명령·MCP 의 이름·인자·출력, 실행 파일 이름과 묶음 안 위치

## 목표와 수치

### 조건

- 상주 메모리를 가장 줄임
- 기능을 하나도 줄이지 않음
- 지금 화면을 그대로 옮김
- 창을 열었을 때 메모리가 지금보다 커지지 않음

### 수치

- 지금: 묶음 83MB, 상주 약 45MB(관리자 13~17MB + 트레이용 Qt 프로세스 31MB), 창을 열면 약 70MB
- 목표: 상주 20MB 이하, 창을 열면 70MB 이하, 묶음 약 30MB
- 메모리는 `/usr/bin/time -l` 의 `peak memory footprint` 로 잼(RSS 는 공유 라이브러리가 들어가 3배쯤 크게 나옴)

### 트레이 시제품 실측

- 2026-12-16, 맥(Apple Silicon), `rust/target/release/hsm run` 을 임시 HOME·임시 데이터 폴더·포트 4597 로 3~5초 띄우고 `POST /shutdown` 으로 끔
- `peak memory footprint`: 14,156,616 ~ 14,992,296 바이트(약 13.5~14.3MiB), 5회. `vmmap --summary` 의 Physical footprint 도 13.5M
- 같은 실행의 RSS(`maximum resident set size`)는 약 74MB. 공유 라이브러리(AppKit 등) 몫이라 기준으로 쓰지 않음
- 실행 파일 크기: 489,872 바이트(release, LTO, strip)
- 메모리의 거의 전부가 AppKit(메뉴 막대 항목)임. 창 도구 없이 AppKit 만 띄운 참고 실측 13MB 와 같은 수준이라 Rust 쪽 몫은 1MB 안팎임
- 아이콘이 메뉴 막대에 올라간 것은 손쉬운 사용 API 로 확인함(`status menu`, 툴팁 `Hossam Site Manager`, 36×24). 화면 캡처는 이 실행 환경에 화면 기록 권한이 없어 검게 나와 쓰지 못함
- 사이트·Caddy·앱 관리가 채워지면 스레드와 자료가 늘어남. 묶음 A 가 끝날 때 같은 방법으로 다시 잼

### 묶음 A 실측

- 2026-12-16, 맥(Apple Silicon), `rust/tests/manager_e2e.py` 로 `hsm run` 을 임시 HOME·임시 데이터 폴더·포트 4690, `HSM_NO_TRAY=1` 로 띄움. 값은 `hsm` 프로세스 하나(Caddy·Python·Node 자식은 뺌)
- 사이트 없음(Caddy 가 뜬 뒤): `footprint -p` 19MB, RSS 24,848KB
- 사이트 3개가 뜬 상태(정적 HTTPS+CA, Flask, Express): `footprint -p` 20MB(phys_footprint_peak 20MB), RSS 26,064KB
- 시험 전체를 거친 첫 관리자의 `/usr/bin/time -l` `peak memory footprint`: 21,184,992 바이트. 같은 줄의 `maximum resident set size`(90MB)는 자식 프로세스까지 들어간 값이라 기준으로 쓰지 않음
- 트레이를 켜면 AppKit 몫(시제품 실측 약 13MB)이 더해짐. 트레이를 켠 상태는 묶음 B 를 합친 뒤 잼
- 실행 파일 크기: 1,152,976 바이트(release, LTO, strip. 시제품 489,872 에서 ring·관리자 코드만큼 늘어남)

## 도구

### 버전

- rustup 1.29.3, Rust stable 1.100.1(2026-11-25), cargo 1.100.1
- 에디션 2024, resolver 3
- 맥 대상: `aarch64-apple-darwin`(이 컴퓨터), Windows 대상: `x86_64-pc-windows-msvc`

### 설치(맥)

사용자 영역(`~/.rustup`, `~/.cargo`)에만 설치하고 셸 설정 파일은 고치지 않음.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o /tmp/rustup-init.sh
sh /tmp/rustup-init.sh -y --default-toolchain stable --profile minimal --no-modify-path
export PATH="$HOME/.cargo/bin:$PATH"
rustup target add x86_64-pc-windows-msvc   # 맥에서 Windows 코드를 cargo check 로만 확인할 때
```

### 설치(Windows)

- <https://rustup.rs> 의 `rustup-init.exe` 를 받아 기본값(stable, `x86_64-pc-windows-msvc`)으로 설치
- 링크에 Visual Studio Build Tools 의 「C++ 를 사용한 데스크톱 개발」이 필요함

### CI

GitHub Actions 의 `macos-latest`·`windows-latest` 에는 rustup 이 이미 있음. 단계만 더하면 됨.

```yaml
- run: rustup toolchain install stable --profile minimal
- run: cargo test --release
  working-directory: rust
- run: cargo build --release
  working-directory: rust
```

### 빌드와 확인

```sh
cd rust
cargo build --release                                   # rust/target/release/hsm
cargo test --release                                    # 단위 시험
cargo check --release --target x86_64-pc-windows-msvc   # 맥에서 Windows 코드 컴파일 확인
```

- 실행 시험은 언제나 `HOME`·`HSM_DATA_DIR` 를 임시 폴더로 주고, 임시 `config.json` 에 실제와 다른 `port` 를 적음(기존 `tests/test_e2e.py` 가 `HSM_DATA_DIR` 와 포트 4590 으로 격리하는 방식과 같음)
- 트레이 없이 띄우려면 `HSM_NO_TRAY=1`(시험용)

## 구조

### 프로세스

- `hsm`(Rust): 관리자 + 명령 + MCP + 트레이. 늘 떠 있는 유일한 프로세스. `hsm run` 하나가 HTTP 서버, 사이트 관리, 트레이를 함께 돌림
- `Hossam Site Manager`(C++ Qt Widgets): 관리 창. 열 때만 뜨고 닫으면 끝남. 트레이를 두지 않음
- 맥은 주 스레드가 AppKit 실행 고리(트레이)를 돌리고, HTTP 서버와 관리자는 다른 스레드에서 돎
- 끝내기: `POST /shutdown`, 트레이 「모두 끄고 종료」가 `server::request_shutdown()` 을 부르면 기다리던 스레드가 `manager::stop()` 뒤 프로세스를 끝냄

### 묶음 안 위치

| 파일 | 맥(`Hossam Site Manager.app/Contents/`) | Windows(`Hossam Site Manager\`) |
|---|---|---|
| 관리자·명령·MCP | `MacOS/hsm` | `hsm.exe`(콘솔용) |
| 관리 창 | `MacOS/Hossam Site Manager` | `Hossam Site Manager.exe` |
| 사이트용 자산 | `Resources/hsm/assets/` | `hsm\assets\` |

- `hsm mcp` 로 등록된 AI 연결이 `MacOS/hsm` 경로를 가리키므로 이 위치는 바꾸지 않음
- 자산 폴더는 `util::assets()` 가 찾음. 묶음 안에 없으면(개발 중) 저장소의 `hsm/assets`
- 트레이 아이콘(`icon.png`, `icon.ico`)은 실행 파일에 넣음(`include_bytes!`)

### 자산

- `hsm_launcher.py`: Flask 사이트를 띄우는 런처. 관리자가 `<사이트 가상 환경>/python hsm_launcher.py` 로 실행하고 `HSM_ENTRY`(모듈:속성)를 waitress 로 띄움. 사이트 쪽 Python 이 실행하는 파일이라 그대로 자산으로 둠
- `hsm_stop.cjs`: Windows 에서 Express 앱에 `--require` 로 넣는 멈춤 처리. 사이트 쪽 Node 가 실행하므로 그대로 둠
- 두 파일 이름은 바꾸지 않음. 남은 프로세스 정리(`proc.cleanup_orphans`)가 명령줄의 `hsm_launcher.py` 로 찾음
- `icon.icns`·`icon.ico`·`icon.png` 는 묶음 아이콘과 트레이용

## 의존 크레이트

기준은 상주 메모리와 크기. 비동기 런타임, HTTP 서버·클라이언트 크레이트, TLS 크레이트를 쓰지 않음.

| 크레이트 | 쓰는 곳 | 고른 까닭 |
|---|---|---|
| `serde`, `serde_json`(`preserve_order`) | JSON 전체 | 사실상 표준. `preserve_order` 로 sites.json 의 항목 순서를 지킴 |
| `sha2`(기본 기능 끔) | 자동 시작·중복 실행 이름, Caddy 체크섬(SHA-512), 업데이트 해시 | 작고 순수 Rust |
| `getrandom` | 관리자 토큰 | OS 난수만 부르는 작은 크레이트 |
| `ring` | 인증서 서명 확인(RSA, ECDSA P-256·P-384, Ed25519), 개인 키에서 공개 키 계산(키 짝 확인) | 검증된 암호 구현 하나로 둘 다 됨. X.509·PEM 해석은 `tls.rs` 가 직접 함(필요한 항목만) |
| `libc`(맥) | 프로세스 묶음 끝내기(`killpg`), 살아 있는지(`kill 0`), 신호 처리(`signal`, `pipe`) | 함수 선언만 있음 |
| `objc2`, `objc2-foundation`, `objc2-app-kit`(맥) | 트레이 | 필요한 클래스만 기능으로 켬. 기본 기능은 꺼서 다른 프레임워크를 끌어오지 않음 |
| `windows-sys`(Windows) | 트레이, 이후 Windows API | 함수 선언만 있는 얇은 바인딩 |

### 쓰지 않는 것

- HTTP 서버: `server.rs` 가 `std::net::TcpListener` 로 직접 받음. 요청은 로컬의 작은 POST 뿐이라 연결마다 스레드 하나로 충분함
- HTTP 클라이언트: 관리자 호출(`client`), 앱 준비 확인(`/healthz`), Caddy 관리 API 는 로컬 평문 HTTP 라 std 로 직접 씀. Caddy 관리 API 의 유닉스 소켓도 `std::os::unix::net::UnixStream`
- HTTPS 내려받기(Caddy, 업데이트, GitHub API): Python 판의 Caddy 처럼 운영체제의 `curl` 을 부름(맥과 Windows 10 이상에 있음, 운영체제 인증서 사용). TLS 크레이트를 넣지 않아 크기와 메모리가 늘지 않음. 진행률은 받는 파일 크기로, 취소는 curl 을 끝내서 함
- zip 확인·풀기: 맥은 `ditto`·`unzip -l`, Windows 는 `tar`(bsdtar 가 zip 을 읽음)
- 시간: 로그 시각은 `util::utc_now_iso()` 가 직접 계산함(chrono 를 쓰지 않음)

### 더할 때

- 묶음마다 `rust/hsm/Cargo.toml` 의 자기 칸(`# ---- 묶음 A` 등)에만 적어 합칠 때 줄이 겹치지 않게 함
- 이 표에 한 줄을 더하고 release 크기와 `peak memory footprint` 변화를 적음
- 인증서 검사(`tls.rs`)는 `ring` 하나로 정함. DER 해석은 직접 해서 `x509-parser`·`rustls-webpki` 를 넣지 않음
- `ring` 은 C 코드를 빌드하므로 맥에서 `cargo check --target x86_64-pc-windows-msvc` 가 `assert.h` 를 찾지 못해 멈춤. Windows 확인은 Windows 컴퓨터나 CI(windows-latest)에서 함

## 모듈 대응

`rust/hsm/src/main.rs` 에 모든 모듈의 `mod` 줄을 미리 적어 둠. 모듈을 채울 때 이 파일은 고치지 않음.

| Python | Rust | 상태 | 묶음 |
|---|---|---|---|
| `__init__.py`(`__version__`) | `main.rs` 의 `VERSION`(`Cargo.toml` 의 version) | 됨 | - |
| `__main__.py`, `cli.py` | `main.rs`, `cli.rs` | `run`·`help` 만 | B |
| `util.py` | `util.rs` | 됨(`ensure_data_dir`, `is_port_free`, `lan_host`, `which`, 로컬 HTTP 요청 `http_request` 더함) | A |
| `sites.py` | `sites.rs` | 됨(`check_site` 는 Python 과 같은 순서·문구. `Site::to_map`·`from_map`, `normpath` 더함) | A |
| `server.py` | `server.rs` | 됨(신호 처리, 옛 트레이 등록 지우기, 화면 세션 확인 포함). `SetDllDirectoryW` 는 PyInstaller 묶음 때문이라 옮기지 않음 | A |
| `manager.py` | `manager.rs` | 됨. Apache 는 묶음 C 를 합칠 때까지 대역(`apache_link`) | A |
| `proc.py` | `proc.rs` | 됨 | A |
| `runtime.py` | `runtime.rs` | 됨 | A |
| `caddy.py` | `caddy.rs` | 됨 | A |
| `tls.py` | `tls.rs` | 됨(Python 의 `cryptography` 대신 DER 직접 해석 + `ring`) | A |
| `watch.py` | `watch.rs` | 됨 | A |
| `client.py` | `client.rs` | 관리 창 띄우기만 | B |
| `tools.py` | `tools.rs` | 빈 뼈대 | B |
| `mcp.py` | `mcp.rs` | 빈 뼈대 | B |
| `mcp_setup.py` | `mcp_setup.rs` | 빈 뼈대 | B |
| `autostart.py` | `autostart.rs` | 빈 뼈대 | B |
| `single.py` | `single.rs` | 빈 뼈대 | B |
| `update.py` | `update.rs` | 빈 뼈대 | B |
| `editor.py` | `editor.rs` | 빈 뼈대 | B |
| `gui.py` 의 트레이 | `tray/mod.rs`, `tray/menu.rs`, `tray/mac.rs`, `tray/windows.rs` | 시제품(아래 「트레이」) | B |
| `apache.py` | `apache.rs` | 빈 뼈대 | C |
| `httpdconf.py` | `httpdconf.rs` | 빈 뼈대 | C |
| `php.py` | `php.rs` | 빈 뼈대 | C |
| `detect.py` | `detect.rs` | 빈 뼈대 | C |
| `gui.py`(창), `gui_apache.py`, `gui_mcp.py`, `theme.py` | `window/`(C++) | 다른 워커 | - |

### 명령 연결 방식

- `manager::call(name, args)` 가 사이트 명령을 먼저 보고, 나머지는 `apache`, `php`, `detect`, `editor`, `autostart`, `update`, `mcp_setup` 의 `call` 에 차례로 물음
- 각 모듈의 `call` 은 맡은 이름이면 `Some(결과)`, 아니면 `None`. 이미 연결해 두어 `manager.rs` 를 여러 묶음이 함께 고치지 않음
- 읽기만 하는 명령과 바꾸는 명령의 잠금(Python 의 `_READ_ONLY`, `_lock`)은 각 모듈이 맡음. 사이트 명령의 잠금은 `manager.rs`

## 기능 대조표

### 명령(`cli.py`)

| 명령 | Python | Rust | 비고 |
|---|---|---|---|
| `hsm`(인자 없음) | `cli._run` → 창 실행 파일 실행 | `cli.rs` → `client::open_window` | 관리자가 꺼져 있으면 먼저 켬 |
| `hsm --tray` | 창을 트레이로만 띄움 | `cli.rs` | 트레이는 이제 관리자에 있음. 관리자만 켬(`manager start` 와 같음) |
| `hsm run` | `server.serve` | `server::serve` | 트레이 포함. `HSM_NO_TRAY=1` 이면 트레이 없음 |
| `hsm mcp` | `mcp.serve` | `mcp.rs` | 표준 입출력 JSON-RPC, 한 줄에 메시지 하나 |
| `hsm manager start` | `client.start_up` | `client.rs` | 20초 안에 뜨지 않으면 오류 |
| `hsm manager stop` | `client.shut_down` | `client.rs` | 자동 시작을 잠시 멈추고 `/shutdown`, 25초 기다림 |
| `hsm autostart on\|off` | `autostart.set_enabled` | `autostart.rs` | 출력 글은 Python 과 같게 |
| `hsm help`·`-h`·`--help` | `cli._help` | `cli.rs` | 도움말 글은 Python 과 같게(`tools` 에서 만듦) |
| `hsm <도구> 이름=값…` | `cli._site_command` | `cli.rs` + `tools.rs` | 아래 18개. 값은 JSON 으로 읽고 안 되면 글자. `dir` 은 절대 경로로 바꿈. `logs` 는 글만, 나머지는 들여쓰기 2칸 JSON. `state` 가 `error` 면 종료 코드 1 |
| `hsm php_extension … action=install` | `_follow_job` | `cli.rs` | `php_job` 을 1초마다 물어 끝나면 로그 출력 |

### 도구(`tools.py`, 명령과 MCP 가 함께 씀)

이름, 설명, `inputSchema`, `annotations` 를 글자까지 같게 옮김(`tools.rs`). MCP 의 `tools/list` 가 그대로 내보냄.

| 도구 | 필수 인자 | 읽기 전용 | 처리 |
|---|---|---|---|
| `list` | - | 예 | `manager.rs` |
| `add` | `id`, `kind`, `dir` | | `manager.rs` |
| `update` | `id` | | `manager.rs` |
| `start`, `stop`, `restart` | `id` | | `manager.rs` |
| `logs` | `id` | 예 | `manager.rs` |
| `remove` | `id` | | `manager.rs`(destructive) |
| `apache` | - | 예 | `apache.rs` |
| `apache_control` | `action` | | `apache.rs` |
| `apache_settings` | - | | `apache.rs` |
| `apache_module` | `name`, `on` | | `apache.rs` |
| `vhost` | `name`, `root` | | `apache.rs` |
| `vhost_remove` | `id` | | `apache.rs`(destructive) |
| `php_settings` | - | | `php.rs` |
| `php_connect` | `module` | | `php.rs` |
| `php_extension` | `name`, `action` | | `php.rs` |
| `php_job` | - | 예 | `php.rs` |

- 사이트를 켜는 명령(`add`, `update`, `start`, `restart`)은 부르는 쪽(`client.call`)이 45초까지 `installing`·`starting` 이 끝나길 기다림
- MCP(`mcp.py`): `initialize`(protocolVersion 은 받은 값, 없으면 `2025-06-18`), `ping`, `tools/list`, `tools/call`. 알림(`id` 없음)에는 답하지 않음. 모르는 항목은 「받지 않는 항목」 오류, `logs` 가 비면 「(로그 없음)」. instructions 글은 Python 과 같게

### 관리자 HTTP 규격(`server.py`, `client.py`, `manager.py`)

- 주소: `http://127.0.0.1:<port>/<명령>`. `port` 는 `<데이터 폴더>/config.json` 의 `port`, 없으면 4480
- 방식: `POST` 만. 본문은 JSON 객체(비면 `{}`), 1,000,000 바이트까지
- 인증: `Authorization: Bearer <데이터 폴더/token 의 내용>`. 토큰은 관리자가 처음 뜰 때 64자 16진수로 만들고 현재 사용자만 읽음(0600)
- 답: 언제나 JSON, `Connection: close`
  - 200: 결과
  - 400: `{"error": "사용자에게 보일 글"}`
  - 401: `{"error": "접속 확인이 필요함"}`
  - 413: `{"error": "요청이 너무 큼"}`
  - 500: `{"error": "관리자 오류: …"}`
- 연결을 못 하면(거절·시간 초과) 관리자가 꺼진 것으로 봄. 답이 JSON 이 아니면 「포트 N 를 다른 프로그램이 쓰고 있음」
- 부르는 쪽 시간 제한: 연결 5초, 답 120초(아래 `host_add` 는 190초 이상)
- 지금 있는 경로: 도구 18개와 같은 이름, 그리고 `get`(편집 화면용, `vars` 값까지), `share`(`{url, ca}`), `shutdown`(`{}` 로 답하고 끝남)

### 트레이(`gui.py` 의 `Window._fill_menu`, `_badge`, `_alert`, `_lost`)

| 동작 | Python | Rust | 상태 |
|---|---|---|---|
| 아이콘 | `icon.png`, 문제가 있으면 오른쪽 아래 빨간 점(#e5534b) | `tray/mac.rs` `icons()` | 맥 됨, Windows 빨간 점 남음 |
| 툴팁 | `Hossam Site Manager`, 문제 있으면 줄을 바꿔 「문제 있음: a, b」 | `menu.rs` `badge()` | 됨 |
| 상태 갱신 | 창이 보이면 2초, 아니면 5초마다 `list` | 2초마다 같은 프로세스의 `manager::call("list")` | 됨 |
| 메뉴 맨 위 | 「관리 창 열기」, 구분선 | `menu.rs` | 됨(창 실행 파일을 띄움) |
| 사이트 하위 메뉴 | 「이름 · 상태」. 중지됨: 시작 / 그 밖: 브라우저로 열기(실행 중일 때만), 재시작, 중지 / 구분선 / VS Code로 열기, Claude Code로 열기 / 문제 있음: Claude에게 맡기기 | `menu.rs` | 메뉴 됨. 시작·재시작·중지·브라우저 됨. 편집기 열기는 `editor.rs` 몫 |
| 가상 호스트 하위 메뉴 | 「이름(없으면 (이름 없음)) · 실행 중\|중지됨」. 브라우저로 열기 또는 Apache 시작, 문서 폴더가 있으면 편집기 둘 | `menu.rs` | 메뉴 됨 |
| 빈 목록 | 「등록한 사이트 없음」 또는 「관리자를 켜는 중」(누를 수 없음) | `menu.rs` | 됨 |
| 아래쪽 | 로그인할 때 자동 시작(체크), 업데이트 확인, 구분선, 앱 종료 (사이트는 계속 열림), 모두 끄고 종료 | `menu.rs` | 메뉴 됨. 자동 시작은 `autostart.rs` 몫 |
| 모두 끄고 종료 | 「관리자와 모든 사이트를 끌까요?」 물은 뒤 `shut_down` | `menu.rs` + `tray::confirm`(맥 NSAlert, Windows MessageBoxW) | 됨 |
| 관리자 꺼짐 알림 | 「관리자가 꺼졌습니다」 알림, 「관리자가 꺼져 있음 · 다시 켜기」 항목 | 없앰 | 트레이와 관리자가 한 프로세스라 생기지 않음 |
| 사이트 문제 알림 | 새로 문제가 생긴 사이트를 한 번 알림. 알림 센터에 남김. 누르면 창을 엶 | `tray` | 남음. 맥은 `UNUserNotificationCenter`(묶음 안 실행 파일이라 번들 ID 를 씀, 확인 필요), Windows 는 `NIF_INFO` 풍선 |
| 동작 실패 알림 | 창이 안 보이면 알림으로 실패 글 | `tray` | 남음(위와 같은 길) |
| 아이콘 왼쪽 단추 | Windows 만 창을 엶. 맥은 메뉴 | `tray/windows.rs` | 됨 |
| Dock | 창이 없으면 Dock 에서 빠짐 | `NSApplicationActivationPolicyAccessory` | 됨. 창 프로세스의 Dock 표시는 창 워커 몫 |

### 자동 시작(`autostart.py`)

- 맥: `~/Library/LaunchAgents/io.github.leekh4232.hossam-site-manager[-<sha8>].plist`, `ProgramArguments` 는 `[<hsm>, run]`, `KeepAlive`, `ThrottleInterval 5`, `ExitTimeOut 30`, 로그는 `manager.log`. 이름 뒤의 `-<sha8>` 은 `HSM_DATA_DIR` 를 줄 때만(데이터 폴더 경로의 SHA-256 앞 8자, `util::data_hash(8)`)
- Windows: 작업 스케줄러 `\hossam-site-manager\manager[-<sha8>]`, XML 은 `<데이터 폴더>\run\task.xml`(UTF-16), 로그온 + 1분 반복, `IgnoreNew`
- 트레이가 관리자에 들어오므로 트레이용 등록(맥 `….tray.plist`, Windows Run 키 `hossam-site-manager[-<sha8>]`)은 새로 만들지 않음. 켜거나 끌 때 옛 등록이 있으면 지움(「정할 것」 참고)
- `set_enabled` 는 관리자를 끄고 다시 켬. 트레이(관리자 안)에서 누르면 자기 자신을 끄게 되므로 `hsm autostart on|off` 를 따로 떨어진 프로세스로 띄워 맡김
- `pause`(관리자를 끌 때 launchd 가 다시 띄우지 않게 bootout)와 `boot` 도 그대로 옮김

### 중복 실행 막기(`single.py`)

- 관리자: 포트를 먼저 잡아 둘째 관리자는 뜨지 못함(`server.rs` 됨)
- 관리 창: 지금처럼 창 프로세스가 Qt(`QLockFile`·맥은 flock, `QLocalServer`)로 직접 함. 이름은 `hsm-<데이터 폴더 경로 SHA-256 앞 12자>`, 맥은 잠금·소켓을 데이터 폴더에 둠(`<이름>.lock`, `<이름>.sock`, 경로가 104바이트를 넘으면 임시 폴더)
- `single.rs` 는 같은 이름 계산(`util::data_hash(12)`)과, 떠 있는 창에 `open` 을 보내는 함수(맥 유닉스 소켓, Windows `\\.\pipe\<이름>`)만 맡음. 트레이 「관리 창 열기」가 이것을 먼저 쓰고, 창이 없으면 창 실행 파일을 띄움

### 업데이트(`update.py`)

- 저장소 `leekh4232/hossam-site-manager` 의 `releases/latest`, 첨부 이름 `hossam-site-manager-macos-arm64.zip`·`hossam-site-manager-windows-x64.zip`, 안의 `Hossam Site Manager.app/Contents/MacOS/hsm`·`Hossam Site Manager/Hossam Site Manager.exe` 확인
- 받기 확인: 크기, SHA-256(`digest`), zip 안에 실행 파일이 있는지
- 바꾸기: 보조 스크립트(맥 sh, Windows PowerShell)가 프로그램이 끝나길 기다려 옮기고, 실패하면 되돌리고 `update-error.txt` 에 적음. 글은 Python 과 같게
- 새 구조에서는 `hsm` 이 받기·바꾸기를 맡고, 창은 아래 HTTP 경로로 부름. 보조 스크립트는 관리자와 창 둘 다 끝나길 기다림
- 「이 버전 건너뛰기」는 `update.json` 의 `skipped`

### MCP 등록(`mcp_setup.py`)

- 등록할 명령: `[<묶음 안 hsm 절대 경로>, "mcp"]`. 소스로 돌 때는 등록하지 않음(Rust 판은 묶음 안 실행 파일인지로 판단)
- 찾기: 지금 PATH, 로그인 셸 PATH(`$SHELL -ilc`, 8초), 흔한 설치 위치 순
- Claude Code 는 `~/.claude.json`(또는 `CLAUDE_CONFIG_DIR`)의 `mcpServers.hsm` 을 읽고, `claude mcp remove/add --scope user hsm -- <명령>` 으로 등록
- Codex 는 `codex mcp get hsm --json` 으로 읽고 `codex mcp add hsm -- <명령>` 으로 등록

## 창이 hsm 에 요구할 규격

창은 Python 모듈을 직접 부르던 일을 모두 아래 HTTP 경로나 `hsm` 명령으로 함. 굵은 이름은 새로 만드는 경로이며 각 모듈의 `call` 이 맡음.

### 창이 쓰는 기본값

- 데이터 폴더: `HSM_DATA_DIR` 가 있으면 그것, 없으면 맥 `~/Library/Application Support/hossam-site-manager`, Windows `%APPDATA%\hossam-site-manager`
- 포트와 토큰: 위 「관리자 HTTP 규격」. 토큰 파일이 아직 없으면(첫 실행) 관리자가 만드는 중이므로 다시 시도
- `hsm` 실행 파일: 창 실행 파일과 같은 폴더의 `hsm`(Windows `hsm.exe`). Windows 에서 띄울 때는 `CREATE_NO_WINDOW`
- 버전: `list` 답의 `version`. 창이 자기 버전을 따로 두지 않음

### 기존 HTTP 호출

| 창의 동작 | 경로 | 인자 | 답 |
|---|---|---|---|
| 목록(2초마다) | `list` | `{}` | `{version, sites: [사이트 보기], apache: null 또는 {running, vhosts, …}}` |
| 편집 화면 열기 | `get` | `{id}` | 사이트 보기 + `vars`(값까지) |
| 사이트 추가·저장 | `add`·`update` | 사이트 항목 | 사이트 보기 |
| 사이트 지우기 | `remove` | `{id}` | `{removed}` |
| 시작·중지·재시작 | `start`·`stop`·`restart` | `{id}` | 사이트 보기 |
| 로그 창 | `logs` | `{id, kind, lines}` | `{id, kind, path, text}` |
| 공유(QR) | `share` | `{id}` | `{url, ca: null 또는 {url, sha256}}` |
| Apache 창 | `apache`, `apache_control`, `apache_settings`, `apache_module`, `vhost`, `vhost_remove` | 도구와 같음 | 도구와 같음 |
| PHP | `php_settings`, `php_connect`, `php_extension`, `php_job` | 도구와 같음 | 도구와 같음 |

사이트 보기: `id, kind, dir, port, lan, maxBodyMB, root, entry, dataDir, reload, maxConcurrent, tls, ca` 중 있는 것 + `state, message, warnings, url, lanUrl, authUser, varNames`(Python `manager._view`).

### 관리자 켜고 끄기

| 하던 일 | 대신할 것 | 결과 |
|---|---|---|
| `client.start_up()` | `hsm manager start` 실행 | 종료 코드 0 이면 켜짐. 실패하면 표준 오류의 글을 보임 |
| `client.shut_down()` | `hsm manager stop` 실행 | 종료 코드 0 이면 꺼짐 |

### 직접 부르던 함수

| 하던 일 | 대신할 것 | 인자 | 답 |
|---|---|---|---|
| `autostart.enabled()` | **`autostart_state`** | `{}` | `{enabled: bool}` |
| `autostart.set_enabled(on)` | `hsm autostart on\|off` 실행 | - | 종료 코드, 표준 출력의 안내 글. 관리자가 다시 뜨므로 그동안 HTTP 가 몇 초 끊김 |
| `editor.open_vscode(dir)` | **`open_vscode`** | `{dir}` | `{}` 또는 400 |
| `editor.open_claude(dir, id)` | **`open_claude`** | `{dir, id}` | `{}` 또는 400 |
| `editor.open_claude(dir, id, fix_args(s))` | **`open_claude`** | `{dir, id, fix: true}` | `{}`. 고쳐 달라는 글(`fix_args`)은 hsm 이 사이트의 `message` 와 로그 위치로 만듦 |
| `detect.guess(path, taken)` | **`detect`** | `{path}` | 사이트 추가 화면에 채울 값 `{id, dir, kind, entry?, root?}`. 이미 쓰는 이름은 hsm 이 앎 |
| `mcp_setup.server_command()`, `detect()` | **`mcp_targets`** | `{}` | `{command: [..] 또는 null, targets: [{key, label, exe, current, error}]}`. 로그인 셸을 읽느라 몇 초 걸림 |
| `mcp_setup.register(t, command, path)` | **`mcp_register`** | `{keys: ["claude", "codex"]}` | `{errors: ["Claude Code: 오류 한 줄", …]}`(성공하면 빈 목록) |
| `apache.opens_here(name)` | **`host_check`** | `{name}` | `{opens: bool}` |
| `apache.add_host(name)` | **`host_add`** | `{name}` | `{}` 또는 400. 맥이 관리자 비밀번호를 묻는 동안 기다리므로 답이 180초까지 걸림 |
| `php._FLAG`, `php.SETTINGS` | **`php_schema`** | `{}` | `{settings: [{name, label, default, pattern}], flag: "On\|Off"}`. 창이 입력 검사와 이름표에 씀 |
| `update.find_update(version, manual)` | **`update_check`** | `{manual: bool}` | `{release: null 또는 {version, notes, url, size, sha256}}` |
| `update.skip(version)` | **`update_skip`** | `{version}` | `{}` |
| `update.take_error()` | **`update_error`** | `{}` | `{error: ""}` 또는 실패 글. 읽으면 지움 |
| `update.install_target()` | **`update_check`** 의 답에 `target`(바꿀 수 있으면 경로, 아니면 null) 추가 | - | - |
| `update.download(release, progress, cancelled)` | **`update_download`** 로 시작, **`update_job`** 으로 1초마다 진행, **`update_cancel`** 로 취소 | `{version}` | `update_job`: `{running, percent, ok: null\|bool, error, path}` |
| `client.shut_down()` + `update.start_install(target, path)` | **`update_install`** | `{path, pid: <창 pid>}` | `{}` 로 답한 뒤 관리자가 스스로 끝남. 창도 곧바로 끝냄. 보조 스크립트가 둘이 끝나길 기다려 바꾼 뒤 앱을 다시 엶 |
| `update.PAGE_URL` | 창의 상수 `https://github.com/leekh4232/hossam-site-manager/releases/latest` | - | - |
| `single.acquire(...)` | 창이 Qt 로 직접 함(위 「중복 실행 막기」) | - | - |
| `tls.get` | 없음. 창 코드의 `tls.get("cert")` 는 사이트 항목(dict)의 `get` 이며 모듈 호출이 아님 | - | - |

### 창 실행 인자

- 인자 없음: 창을 엶
- `--tray`: 옛 트레이 자동 시작 등록이 남은 컴퓨터가 부름. 창을 띄우지 않고 `hsm manager start` 만 한 뒤 끝냄
- **`--check-update`**: 트레이 「업데이트 확인」이 씀. 창을 열고 바로 직접 확인(`manual: true`)을 함
- 이미 떠 있으면 그 창에 알리고 끝냄(지금과 같음)

## 모듈 묶음

워커 3명이 동시에 하도록 파일이 겹치지 않게 나눔. 줄 수는 옮길 Python 줄 수(빈 줄·주석 포함).

### 묶음 A. 관리자 핵심

- 파일: `util.rs`(남은 함수), `sites.rs`, `server.rs`, `manager.rs`, `proc.rs`, `runtime.rs`, `caddy.rs`, `tls.rs`, `watch.rs`
- 분량: 약 1,380줄(manager 464, caddy 180, proc 168, util 152, runtime 131, sites 100, server 88, tls 69, watch 28)
- 핵심: 사이트 명령 10개, Caddy 내려받기·설정·관리 API, 자식 프로세스(5분 안 5번 종료면 멈춤, 남은 프로세스 정리), Flask 가상 환경·npm 설치, 코드 바뀜 감시, 신호 처리
- 끝나면 `tests/test_e2e.py` 와 같은 순서로 실제 사이트를 띄워 확인하고 상주 메모리를 다시 잼
- 상태: 끝남(2026-12-16). `python3 rust/tests/manager_e2e.py rust/target/release/hsm` 이 `test_e2e.py` 의 순서를 HTTP 로 따라 함(CLI 가 묶음 B 라 「켜는 명령 뒤 45초까지 기다림」만 흉내냄, `test_mcp` 는 뺌). 11단계 모두 통과
- Python 과 다른 점: `sites.json` 을 읽지 못하면 사이트 명령을 모두 그 까닭으로 거절함(Python 은 빈 목록으로 시작해, 사이트를 하나 더하면 망가진 파일을 덮어씀)
- 묶음 B 를 합치면 `manager_e2e.py` 대신 `tests/test_e2e.py` 를 Rust 실행 파일로 돌리게 바꿈

### 묶음 B. 명령·연결·트레이

- 파일: `cli.rs`, `client.rs`, `tools.rs`, `mcp.rs`, `mcp_setup.rs`, `autostart.rs`, `single.rs`, `update.rs`, `editor.rs`, `tray/*`
- 분량: 약 1,260줄(update 223, gui 트레이 부분 약 200, mcp_setup 140, autostart 142, cli 125, single 120, client 109, tools 74, editor 71, mcp 55)
- 핵심: 명령·도움말·MCP 출력을 글자까지 같게, 자동 시작(트레이 등록 정리 포함), 업데이트의 HTTP 경로, 창용 새 경로(`autostart_state`, `open_vscode`, `open_claude`, `mcp_targets`, `mcp_register`, `update_*`), 트레이 알림과 Windows 빨간 점
- `manager::call` 을 거치는 사이트 명령은 묶음 A 가 채우기 전에는 `list` 만 답함. 그동안은 `client` 를 Python 관리자(`python -m hsm run`)에 붙여 확인할 수 있음(같은 HTTP 규격)

### 묶음 C. Apache·PHP·폴더 짐작

- 파일: `apache.rs`, `httpdconf.rs`, `php.rs`, `detect.rs`
- 분량: 약 1,130줄(apache 643, php 289, httpdconf 124, detect 70)
- 핵심: Apache 도구 6개와 PHP 도구 4개, 사이트용 Apache 설정(`apply_sites`, `site_state`, `listing` 은 묶음 A 의 manager 가 부름), 창용 새 경로(`host_check`, `host_add`, `php_schema`, `detect`)
- 묶음 A 의 manager 가 부르는 함수는 `apache.rs` 에 아래 모양 그대로 둠(`pub`)
  - `fn apply_sites(sites: &[Site]) -> Result<()>`: 켜 둔 PHP 사이트(검사를 통과한 것)만 받음. 파일 오류도 `HsmError` 로 바꿔 돌려줌
  - `fn site_state(s: &Site) -> (State, Option<String>)`: Python 의 `("running", None)`·`("error", 까닭)`
  - `fn listing() -> Option<serde_json::Value>`: `{running, vhosts}`, Apache 가 없으면 None
  - `fn reload() -> Result<()>`
  - `Site`, `State` 는 `crate::sites`, `Result` 는 `crate::util`
- 합치기 전까지 묶음 A 는 `manager.rs` 안의 임시 대역(`apache_link`)을 부름. 합칠 때 대역을 지우고 `crate::apache` 로 바꿈
- 바꾸는 Apache·PHP 명령(`apache_control`, `apache_settings`, `apache_module`, `vhost`, `vhost_remove`, `php_settings`, `php_connect`, `php_extension`)은 `manager::call` 이 사이트 명령과 같은 잠금을 쥐고 `apache::call`·`php::call` 을 부름(Python 의 `_lock`). 그래서 이 모듈 안에서 manager 를 다시 부르면 안 됨

### 겹침을 막는 약속

- `main.rs` 의 `mod` 줄, `manager::call` 의 모듈 연결, `Cargo.toml` 의 묶음별 칸은 이미 있음. 고치지 않음
- 공통 형(`util::HsmError`, `util::Result`, `bail!`, `util::paths`, `util::Config`, `sites::Site` 등)을 바꿔야 하면 묶음 A 가 바꾸고 다른 묶음에 알림
- 각 묶음은 자기 파일의 `#![allow(dead_code)]` 를 다 채운 뒤 지움

## 정한 것

기준은 「옛 판에서 사용자가 보던 것과 같게」임.

### 트레이 「앱 종료 (사이트는 계속 열림)」

- 이름을 그대로 둠. 누르면 트레이 아이콘을 내리고, 떠 있는 관리 창도 닫게 함. 관리자와 사이트는 계속 돎
- 사용자가 앱을 다시 열면(관리 창 실행) 트레이 아이콘이 다시 뜸. 창이 뜰 때 부르는 HTTP 경로 `tray_show`(`{}` → `{}`)를 새로 둠
- 떠 있는 창에 보내는 말(중복 실행 소켓)에 `open` 말고 `quit` 을 더함. 받으면 창이 닫힘
- 묶음 B(트레이)와 창 워커 몫. `tray_show` 는 묶음 B 가 `tray` 에 `call` 을 두고, 합칠 때 `manager::call` 의 모듈 연결에 한 줄 더함

### 옛 트레이 자동 시작 등록

- 창은 `--tray` 로 불리면 창 없이 `hsm manager start` 만 하고 끝냄
- `hsm run` 이 뜰 때 HSM 이 만든 옛 트레이 등록만 지움: 맥 `~/Library/LaunchAgents/io.github.leekh4232.hossam-site-manager[-<sha8>].tray.plist`, Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 의 `hossam-site-manager[-<sha8>]`(묶음 A `server.rs`)

### 시험용 트레이 끄기

- `HSM_NO_TRAY=1` 을 그대로 둠
- 화면 세션이 없으면 저절로 트레이를 띄우지 않음(묶음 A `server.rs`). 맥은 `CGSessionCopyCurrentDictionary` 가 비면, Windows 는 세션 0 이면 화면 세션이 없는 것으로 봄

### 맥 알림

- `UNUserNotificationCenter` 로 보냄. 묶은 뒤에 확인함(묶음 B)
