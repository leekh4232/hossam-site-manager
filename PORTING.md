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

### 합친 hsm 실측

- 2026-12-16, 맥(Apple Silicon), `rust/tests/measure_memory.py` 로 잼. 트레이를 켠 `hsm run`(임시 HOME·임시 데이터 폴더·포트 4690)에 사이트 3개(정적, Flask, Express)를 띄우고 20초 둔 뒤 `footprint -v`, `vmmap --summary`, `heap` 으로 잼. 값은 `hsm` 프로세스 하나(Caddy·Python·Node 자식은 뺌)
- 줄이기 전: 30MB(phys_footprint_peak 30MB). 항목별 dirty 는 Malloc Large 16.38MB, Malloc Small 7.80MB, `__DATA_DIRTY` 2.98MB, Malloc Metadata 1.52MB, `__DATA` 1.41MB, 쓰지 않은 dyld 공유 캐시 1.33MB, `__AUTH` 0.91MB, 스택 0.31MB
- 원인: Caddy 를 처음 받을 때 체크섬을 내려고 압축 파일(약 16MB)을 통째로 읽음. 해제한 뒤에도 malloc 이 그 큰 블록을 쥐고 있어 Malloc Large 16MB 가 그대로 남음. 살아 있는 할당(`heap`)은 8.3MB 뿐이었음
- 고친 것: 체크섬을 64KB 씩 나눠 읽음(`caddy::ensure`). 같은 까닭으로 `logs` 도 로그 파일을 통째로 읽지 않고 끝에서 64KB 씩 필요한 줄만 읽음(`manager::tail`)
- 줄인 뒤: Caddy 를 처음 받는 실행(가장 나쁜 경우) 14MB(최고 15MB), Caddy 를 이미 받은 실행 14.0MB(최고 14.2MB). Malloc Large 0, Malloc Small 7.97MB, 스레드 13개
- 남은 몫의 대부분은 AppKit(메뉴 막대 항목)임. 트레이 시제품만 띄웠을 때도 약 14MB 였음(위 「트레이 시제품 실측」). 사이트·Caddy·앱 관리 코드의 몫은 1MB 안팎
- 끝낼 때 SIGTERM 을 보내 종료 코드 0, 사이트·Caddy 가 남지 않는 것도 함께 확인함(측정 3회 모두)
- 실행 파일 크기: 1,550,800 바이트(release, LTO, strip). `ring` 판은 1,649,936 바이트
- 트레이 없이(`HSM_NO_TRAY=1`) 사이트 3개를 띄운 값은 줄이기 전에 20MB 였음(그때도 Caddy 를 처음 받은 실행). 줄인 뒤에는 다시 재지 않음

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
cargo build --release                                   # rust/target/release/mallang-site-manager
cargo test --release                                    # 단위 시험
cargo check --release --target x86_64-pc-windows-msvc   # 맥에서 Windows 코드 컴파일 확인
```

- 실행 시험은 언제나 `HOME`·`HSM_DATA_DIR` 를 임시 폴더로 주고, 임시 `config.json` 에 실제와 다른 `port` 를 적음(기존 `tests/test_e2e.py` 가 `HSM_DATA_DIR` 와 포트 4590 으로 격리하는 방식과 같음)
- 트레이 없이 띄우려면 `HSM_NO_TRAY=1`(시험용)
- 격리해 실행할 때는 `env -u CLAUDE_CONFIG_DIR -u CODEX_HOME` 으로 두 변수를 지움. 남아 있으면 MCP 등록이 임시 HOME 이 아니라 그 경로(Orca 프로필 등)에 씀(묶음 B 의 첫 시험에서 실제로 등록했다가 지운 일이 있었음)
- `HOME` 을 바꾸고 cargo 를 부르면 `RUSTUP_HOME`·`CARGO_HOME` 을 실제 경로로 줌
- 자동 시작을 임시 HOME 으로 시험하면 launchd 가 띄운 관리자는 실제 HOME 을 써서 `autostart_state` 가 false 로 나옴(Python 판과 같은 한계)

```sh
python3 rust/tests/run_e2e.py rust/target/release/mallang-site-manager          # tests/test_e2e.py 를 Rust 실행 파일로(포트 4690, MCP 포함)
python3 rust/tests/measure_memory.py rust/target/release/mallang-site-manager <남길 폴더> <이름>   # 트레이 + 사이트 3개의 상주 메모리
```

## 구조

### 프로세스

- `hsm`(Rust): 관리자 + 명령 + MCP + 트레이. 늘 떠 있는 유일한 프로세스. `hsm run` 하나가 HTTP 서버, 사이트 관리, 트레이를 함께 돌림
- `Hossam Site Manager`(C++ Qt Widgets): 관리 창. 열 때만 뜨고 닫으면 끝남. 트레이를 두지 않음
- 맥은 주 스레드가 AppKit 실행 고리(트레이)를 돌리고, HTTP 서버와 관리자는 다른 스레드에서 돎
- 끝내기: `POST /shutdown`, 트레이 「모두 끄고 종료」(`autostart::pause_and_exit`)가 `server::request_shutdown()` 을 부르면 기다리던 스레드가 `manager::stop()` 뒤 프로세스를 끝냄

### 묶음 안 위치

| 파일 | 맥(`mallang-site-manager.app/Contents/`) | Windows(`mallang-site-manager\`) |
|---|---|---|
| 관리자·명령·MCP | `MacOS/mallang-site-manager` | `mallang-site-manager.exe`(콘솔용) |
| 자동 시작용 | 없음 | `mallang-site-manager-background.exe`(창 없음. 관리자를 콘솔 창 없이 띄우고 기다림) |
| 관리 창 | `MacOS/mallang-site-manager-window` | `mallang-site-manager-window.exe` |
| 사이트용 자산 | `Resources/hsm/assets/` | `hsm\assets\` |

- 등록된 AI 연결이 관리자 실행 파일의 경로를 가리키므로 이 위치는 바꾸지 않음
- 0.12.5 까지의 묶음 이름과 위치는 `rust/hsm/src/legacy.rs` 가 이어 씀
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
| `rsa`(`pkcs1v15` 만), `p256`·`p384`(`ecdsa` 만), `ed25519-dalek`, `sha1`(기본 기능 모두 끔) | 인증서 서명 확인(RSA PKCS#1 v1.5 SHA-1·256·384·512, ECDSA P-256·P-384, Ed25519), Ed25519 개인 키에서 공개 키 계산(키 짝 확인). `issue.rs` 의 P-256 키 만들기와 CA 서명(RSA 는 `getrandom` 기능을 켜 서명할 때 난수를 섞음) | 순수 Rust 라 C 빌드가 없어 맥에서 Windows 용 `cargo check` 가 됨. 처음 고른 `ring` 은 C 코드를 빌드해 맥에서 Windows 용 확인이 `assert.h` 없음으로 멈췄음. 바꾼 뒤 실행 파일이 약 99KB 작아졌고 상주 메모리는 같음(쉴 때 돌지 않음). X.509·PEM 해석은 `tls.rs` 가 직접 함 |
| `regex-lite` | 묶음 C: httpd.conf·php.ini 를 Python 과 같은 정규식으로 고침 | 유니코드 표 없는 작은 판. `\w`·`\s`·`\d` 가 ASCII 만 봄 |
| `libc`(유닉스) | 프로세스 묶음 끝내기(`killpg`), 살아 있는지(`kill 0`), 신호 처리(`signal`, `pipe`) | 함수 선언만 있음 |
| `objc2`, `objc2-foundation`, `objc2-app-kit`(맥) | 트레이, 데스크톱 앱 설치 확인(`NSWorkspace`), 휴지통(`NSFileManager`) | 필요한 클래스만 기능으로 켬. 기본 기능은 꺼서 다른 프레임워크를 끌어오지 않음 |
| `windows-sys`(Windows) | 트레이, 이후 Windows API | 함수 선언만 있는 얇은 바인딩 |
| `windows`(Windows, 기본 기능 끔), `windows-core` | 데스크톱 앱 설치 확인(`Launcher.QueryUriSupportAsync`), 휴지통(`IFileOperation`) | 일반 앱과 스토어(MSIX) 앱을 함께 살피는 WinRT API. `windows-sys` 에는 WinRT 가 없음. 휴지통은 영구 삭제를 막을 COM 알림이 필요해 `windows-core` 의 `implement` 를 씀 |

### 쓰지 않는 것

- HTTP 서버: `server.rs` 가 `std::net::TcpListener` 로 직접 받음. 요청은 로컬의 작은 POST 뿐이라 연결마다 스레드 하나로 충분함
- HTTP 클라이언트: 관리자 호출(`client`), 앱 준비 확인(`/healthz`), Caddy 관리 API 는 로컬 평문 HTTP 라 std 로 직접 씀. Caddy 관리 API 의 유닉스 소켓도 `std::os::unix::net::UnixStream`
- HTTPS 내려받기(Caddy, 업데이트): Python 판의 Caddy 처럼 운영체제의 `curl` 을 부름(맥과 Windows 10 이상에 있음, 운영체제 인증서 사용). TLS 크레이트를 넣지 않아 크기와 메모리가 늘지 않음. 진행률은 받는 파일 크기로, 취소는 curl 을 끝내서 함
- zip 확인·풀기: 맥은 `ditto`·`unzip -l`, Windows 는 `tar`(bsdtar 가 zip 을 읽음)
- 시간: 로그 시각은 `util::utc_now_iso()` 가 직접 계산함(chrono 를 쓰지 않음)

### 더할 때

- 묶음마다 `rust/hsm/Cargo.toml` 의 자기 칸(`# ---- 묶음 A` 등)에만 적어 합칠 때 줄이 겹치지 않게 함
- 이 표에 한 줄을 더하고 release 크기와 `peak memory footprint` 변화를 적음
- C 코드를 빌드하는 크레이트는 넣지 않음. 맥에서 Windows 용 `cargo check` 가 멈춤

## 모듈 대응

`rust/hsm/src/main.rs` 에 모든 모듈의 `mod` 줄을 미리 적어 둠. 모듈을 채울 때 이 파일은 고치지 않음.

| Python | Rust | 상태 | 묶음 |
|---|---|---|---|
| `__init__.py`(`__version__`) | `main.rs` 의 `VERSION`(`Cargo.toml` 의 version) | 됨 | - |
| `__main__.py`, `cli.py` | `main.rs`, `cli.rs` | 됨 | B |
| `util.py` | `util.rs` | 됨(`ensure_data_dir`, `is_port_free`, `lan_host`, `which`, 로컬 HTTP 요청 `http_request` 더함) | A |
| `sites.py` | `sites.rs` | 됨(`check_site` 는 Python 과 같은 순서·문구. `Site::to_map`·`from_map`, `normpath` 더함) | A |
| `server.py` | `server.rs` | 됨(SIGTERM·SIGINT 는 `request_shutdown`). `SetDllDirectoryW` 는 PyInstaller 묶음 때문이라 옮기지 않음 | A |
| `manager.py` | `manager.rs` | 됨 | A |
| `proc.py` | `proc.rs` | 됨 | A |
| `runtime.py` | `runtime.rs` | 됨 | A |
| `caddy.py` | `caddy.rs` | 됨 | A |
| 없음 | `issue.rs`(CA·인증서 만들기), `certs.rs`(목록·저장·신뢰 등록) | 0.9.0 뒤에 더함. 외부 `openssl` 과 새 크레이트를 쓰지 않음 | - |
| `tls.py` | `tls.rs` | 됨(Python 의 `cryptography` 대신 DER 직접 해석 + RustCrypto) | A |
| `watch.py` | `watch.rs` | 됨 | A |
| `client.py` | `client.rs` | 됨 | B |
| `tools.py` | `tools.rs` | 됨 | B |
| `mcp.py` | `mcp.rs` | 됨 | B |
| `mcp_setup.py` | `mcp_setup.rs` | 됨 | B |
| `autostart.py` | `autostart.rs` | 됨(옛 트레이 등록 지우기 포함) | B |
| `single.py` | `single.rs` | 됨 | B |
| `update.py` | `update.rs` | 됨 | B |
| `editor.py` | `editor.rs` | 됨 | B |
| `gui.py` 의 트레이 | `tray/mod.rs`, `tray/menu.rs`, `tray/mac.rs`, `tray/windows.rs` | 됨(아래 「트레이」. 화면 세션 확인 포함) | B |
| `apache.py` | `apache.rs` | 됨 | C |
| `httpdconf.py` | `httpdconf.rs` | 됨 | C |
| `php.py` | `php.rs` | 됨 | C |
| `detect.py` | `detect.rs` | 됨 | C |
| `gui.py`(창), `gui_apache.py`, `gui_mcp.py`, `theme.py` | `window/`(C++) | 다른 워커 | - |

### 명령 연결 방식

- `manager::call(name, args)` 가 사이트 명령을 먼저 보고, 나머지는 `apache`, `php`, `detect`, `editor`, `autostart`, `update`, `mcp_setup` 의 `call` 에 차례로 물음
- 각 모듈의 `call` 은 맡은 이름이면 `Some(결과)`, 아니면 `None`. 이미 연결해 두어 `manager.rs` 를 여러 묶음이 함께 고치지 않음
- 잠금: 사이트를 바꾸는 명령은 `manager.rs` 의 사이트 잠금(`list`·`get`·`logs`·`share` 는 잠그지 않음). Apache·PHP 를 바꾸는 명령은 `apache::lock()` 이 막고, 사이트 목록을 Apache 에 넘기는 `apply_sites` 도 같은 잠금을 씀. 그래서 manager 는 Apache·PHP 명령에 사이트 잠금을 쥐지 않음(쥐면 `host_add` 가 비밀번호를 기다리는 최대 190초 동안 사이트 명령이 막힘). 잡는 차례는 늘 사이트 잠금 → Apache 잠금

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
| `hsm <도구> 이름=값…` | `cli._site_command` | `cli.rs` + `tools.rs` | 아래 26개. 값은 JSON 으로 읽고 안 되면 글자. `dir` 은 절대 경로로 바꿈. `logs` 는 글만, 나머지는 들여쓰기 2칸 JSON. `state` 가 `error` 면 종료 코드 1 |
| `hsm php_extension … action=install` | `_follow_job` | `cli.rs` | `php_job` 을 1초마다 물어 끝나면 로그 출력 |

### 도구(`tools.py`, 명령과 MCP 가 함께 씀)

이름, 설명, `inputSchema`, `annotations` 를 글자까지 같게 옮김(`tools.rs`). 인증서 도구 8개(`certs` 부터)는 Rust 판에만 있음. MCP 의 `tools/list` 가 그대로 내보냄.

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
| `certs` | - | 예 | `certs.rs` |
| `ca_create` | `name`, `dir` | | `certs.rs` |
| `ca_add` | `cert`, `key` | | `certs.rs` |
| `cert_issue` | `ca`, `name`, `dir`, `hosts` | | `certs.rs` |
| `cert_apply` | `id`, `cert` | | `manager.rs` |
| `share` | `id` | 예 | `manager.rs` |
| `ca_trust` | `ca`, `on` | | `certs.rs`(destructive) |
| `cert_forget` | `cert` | | `certs.rs`(destructive) |

- 사이트를 켜는 명령(`add`, `update`, `start`, `restart`)은 부르는 쪽(`client.call`)이 45초까지 `installing`·`starting` 이 끝나길 기다림
- MCP(`mcp.py`): `initialize`(protocolVersion 은 받은 값, 없으면 `2025-06-18`), `ping`, `tools/list`, `tools/call`. 알림(`id` 없음)에는 답하지 않음. 모르는 항목은 「받지 않는 항목」 오류, `logs` 가 비면 「(로그 없음)」. 요청은 온 차례대로 처리하되, 사용자를 기다리는 `ca_trust` 만 따로 돌려 다른 도구를 막지 않음

### 관리자 HTTP 규격(`server.py`, `client.py`, `manager.py`)

- 주소: `http://127.0.0.1:<port>/<명령>`. `port` 는 `<데이터 폴더>/config.json` 의 `port`, 없으면 4480
- 방식: `POST` 만. 본문은 JSON 객체(비면 `{}`), 1,000,000 바이트까지
- 인증: `Authorization: Bearer <데이터 폴더/token 의 내용>`. 토큰은 관리자가 처음 뜰 때 64자 16진수로 만들고 현재 사용자만 읽음(0600). 파일이 깨졌으면 새로 만들고, 떠 있는 동안 파일이 달라졌으면 401 로 답하면서 되돌려 두므로 부르는 쪽이 한 번 더 부름
- 답: 언제나 JSON, `Connection: close`
  - 200: 결과
  - 400: `{"error": "사용자에게 보일 글"}`
  - 401: `{"error": "접속 확인이 필요함"}`
  - 413: `{"error": "요청이 너무 큼"}`
  - 500: `{"error": "관리자 오류: …"}`
- 연결을 못 하면(거절·시간 초과) 관리자가 꺼진 것으로 봄. 답이 JSON 이 아니면 「포트 N 를 다른 프로그램이 쓰고 있음」
- 부르는 쪽 시간 제한: 연결 5초, 답 120초(`ca_trust` 는 240초, 아래 `host_add` 는 190초 이상)
- 지금 있는 경로: 도구 26개와 같은 이름, 그리고 `get`(편집 화면용, `vars` 값까지), `shutdown`(`{}` 로 답하고 끝남)

### 트레이(`gui.py` 의 `Window._fill_menu`, `_badge`, `_alert`, `_lost`)

| 동작 | Python | Rust | 상태 |
|---|---|---|---|
| 아이콘 | `icon.png`, 문제가 있으면 오른쪽 아래 빨간 점(#e5534b) | `tray/mac.rs` `icons()`, `tray/windows.rs` | 됨(Windows 는 아이콘 픽셀 오른쪽 아래 1/4 에 원) |
| 툴팁 | `Hossam Site Manager`, 문제 있으면 줄을 바꿔 「문제 있음: a, b」 | `menu.rs` `badge()` | 됨 |
| 상태 갱신 | 창이 보이면 2초, 아니면 5초마다 `list` | 2초마다 같은 프로세스의 `manager::call("list")` | 됨 |
| 메뉴 맨 위 | 「관리 창 열기」, 구분선 | `menu.rs` | 됨(창 실행 파일을 띄움) |
| 사이트 하위 메뉴 | 「이름 · 상태」. 중지됨: 시작 / 그 밖: 브라우저로 열기(실행 중일 때만), 재시작, 중지 / 구분선 / VS Code로 열기, Claude Desktop으로 열기, ChatGPT로 열기(두 앱은 없으면 흐리게, 「(설치되어 있지 않음)」을 붙임. Python 판은 Claude Code로 열기) / 문제 있음: Claude에게 맡기기 | `menu.rs` | 됨 |
| 가상 호스트 하위 메뉴 | 「이름(없으면 (이름 없음)) · 실행 중\|중지됨」. 브라우저로 열기 또는 Apache 시작, 문서 폴더가 있으면 위와 같은 「…로 열기」 셋 | `menu.rs` | 메뉴 됨 |
| 빈 목록 | 「등록한 사이트 없음」 또는 「관리자를 켜는 중」(누를 수 없음) | `menu.rs` | 됨 |
| 아래쪽 | 로그인할 때 자동 시작(체크), 업데이트 확인, 구분선, 앱 종료 (사이트는 계속 열림), 모두 끄고 종료 | `menu.rs` | 됨. 자동 시작 체크는 `autostart::enabled()`, 누르면 떨어진 프로세스(`hsm autostart on\|off`)에 맡김. 업데이트 확인은 창을 `--check-update` 로 띄움 |
| 모두 끄고 종료 | 「관리자와 모든 사이트를 끌까요?」 물은 뒤 `shut_down` | `menu.rs` + `tray::confirm`(맥 NSAlert, Windows MessageBoxW) | 됨. 떠 있는 관리 창에도 `quit` 을 보냄 |
| 관리자 꺼짐 알림 | 「관리자가 꺼졌습니다」 알림, 「관리자가 꺼져 있음 · 다시 켜기」 항목 | 없앰 | 트레이와 관리자가 한 프로세스라 생기지 않음 |
| 사이트 문제 알림 | 새로 문제가 생긴 사이트를 한 번 알림. 알림 센터에 남김. 누르면 창을 엶 | `tray` | 됨. 관리 창이 맨 앞이면 보내지 않음(맥 NSWorkspace, Windows 는 앞 창의 실행 파일 이름). 맥은 `UNUserNotificationCenter`(묶음 밖 빌드에서는 보내지 않고 표준 오류에 적음, 묶은 뒤 확인 필요), Windows 는 `NIF_INFO` 풍선, 누르면 창을 엶 |
| 동작 실패 알림 | 창이 안 보이면 알림으로 실패 글 | `tray` | 됨. 트레이에서 한 동작의 실패는 창이 보여도 늘 알림으로 보임(창은 트레이 동작의 실패를 모름) |
| 아이콘 왼쪽 단추 | Windows 만 창을 엶. 맥은 메뉴 | `tray/windows.rs` | 됨 |
| Dock | 창이 없으면 Dock 에서 빠짐 | `NSApplicationActivationPolicyAccessory` | 됨. 창 프로세스의 Dock 표시는 창 워커 몫 |

### 자동 시작(`autostart.py`)

- 맥: `~/Library/LaunchAgents/io.github.leekh4232.hossam-site-manager[-<sha8>].plist`, `ProgramArguments` 는 `[<hsm>, run]`, `KeepAlive`, `ThrottleInterval 5`, `ExitTimeOut 30`, 로그는 `manager.log`. 이름 뒤의 `-<sha8>` 은 `HSM_DATA_DIR` 를 줄 때만(데이터 폴더 경로의 SHA-256 앞 8자, `util::data_hash(8)`)
- Windows: 작업 스케줄러 `\hossam-site-manager\manager[-<sha8>]`, XML 은 `<데이터 폴더>\run\task.xml`(UTF-16), 로그온 + 1분 반복, `IgnoreNew`. 실행은 `hsm-background.exe <로그> [데이터 폴더]`(cmd 를 거치지 않음)
- 트레이가 관리자에 들어오므로 트레이용 등록(맥 `….tray.plist`, Windows Run 키 `hossam-site-manager[-<sha8>]`)은 새로 만들지 않음. `hsm run` 이 뜰 때와 켜거나 끌 때 옛 등록이 있으면 지움(`autostart::remove_old_tray`)
- `set_enabled` 는 관리자를 끄고 다시 켬. 트레이(관리자 안)에서 누르면 자기 자신을 끄게 되므로 `hsm autostart on|off` 를 따로 떨어진 프로세스로 띄워 맡김
- `pause` 는 이번 로그인 동안만 다시 띄우지 않게 함. 맥은 bootout, Windows 는 1분 반복을 빼고 로그온 때만 켜지는 작업으로 다시 등록함(작업을 끄면 다음 로그인에도 안 켜짐). `boot` 가 되살림
- 등록된 실행 파일이 없어졌으면(앱을 옮김) `boot` 가 지금 앱으로 다시 등록함. 등록하지 못하면 `set_enabled` 가 흔적을 지우고 관리자를 다시 켠 뒤 오류를 알림

### 중복 실행 막기(`single.py`)

- 관리자: 포트를 먼저 잡아 둘째 관리자는 뜨지 못함(`server.rs` 됨)
- 관리 창: 지금처럼 창 프로세스가 Qt(`QLockFile`·맥은 flock, `QLocalServer`)로 직접 함. 이름은 `hsm-<데이터 폴더 경로 SHA-256 앞 12자>`, 맥은 잠금·소켓을 데이터 폴더에 둠(`<이름>.lock`, `<이름>.sock`, 경로가 104바이트를 넘으면 임시 폴더)
- `single.rs` 는 같은 이름 계산(`util::data_hash(12)`)과, 떠 있는 창에 `open` 을 보내는 함수(맥 유닉스 소켓, Windows `\\.\pipe\<이름>`)만 맡음. 트레이 「관리 창 열기」가 이것을 먼저 쓰고, 창이 없으면 창 실행 파일을 띄움

### 업데이트(`update.py`)

- 저장소 `leekh4232/hossam-site-manager` 의 `releases/latest`, 첨부 이름 `hossam-site-manager-macos-arm64.zip`·`hossam-site-manager-windows-x64.zip`, 안의 `Hossam Site Manager.app/Contents/MacOS/hsm`·`Hossam Site Manager/Hossam Site Manager.exe` 확인
- 받기 확인: 크기, SHA-256(`digest`), zip 안에 실행 파일이 있는지
- 바꾸기: 보조 스크립트(맥 sh, Windows PowerShell)가 프로그램이 끝나길 기다려 옮기고, 실패하면 되돌리고 `update-error.txt` 에 적은 뒤 관리자를 다시 켬. 맥은 `hsm __swap` 으로 두 앱을 한 번에 맞바꾸고, 안 되는 디스크에서만 이름을 두 번 바꿈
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
| 목록(2초마다) | `list` | `{}` | `{version, sites: [사이트 보기], apache: null 또는 {running, vhosts, …}, autostart: bool, notice: null 또는 글}`. `autostart` 는 트레이에서 바꾼 자동 시작을 창의 체크 상자가 따라가게 함 |
| 편집 화면 열기 | `get` | `{id}` | 사이트 보기 + `vars`(값까지, sites.json 에 적힌 차례) |
| 사이트 추가·저장 | `add`·`update` | 사이트 항목 | 사이트 보기 |
| 사이트 지우기 | `remove` | `{id}` | `{removed}` |
| 시작·중지·재시작 | `start`·`stop`·`restart` | `{id}` | 사이트 보기 |
| 로그 창 | `logs` | `{id, kind, lines}` | `{id, kind, path, text}` |
| 인증서 창 | `certs` | `{}` | `{cas, certs, hosts, range, maxDays}`. 키는 경로만 있고 내용은 없음 |
| CA 만들기·가져오기 | `ca_create`·`ca_add` | `{name, dir}`·`{cert, key}` | `{cert}` 등 경로 |
| 인증서 발급 | `cert_issue` | `{ca, name, dir, hosts, days}`. `hosts` 는 `192.168.0.1~254` 도 받음. 창은 쓰지 않는 `replace`, `site`, `lan` 도 받음 | `{cert, key}` 경로, `site`(적용한 사이트 보기나 null), `trashed`(휴지통으로 옮긴 경로) |
| 목록에서 빼기 | `cert_forget` | `{cert}`. 창은 쓰지 않는 `trash`, `force` 도 받음 | `{trashed, httpsOff}` |
| 이 컴퓨터의 신뢰 등록·해제 | `ca_trust` | `{ca, on}`. 사용자가 운영체제 창에 답할 때까지 최대 180초 | `{trust: user, all, no 중 하나}` |
| 사이트에 적용 | `cert_apply` | `{id, cert, lan}`. `cert` 가 null 이면 HTTPS 를 끔. `lan` 은 줄 때만 바꿈 | 사이트 보기 |
| 공유(QR) | `share` | `{id}` | `{url, ca: null 또는 {url, sha256}}` |
| Apache 창 | `apache`, `apache_control`, `apache_settings`, `apache_module`, `vhost`, `vhost_remove` | 도구와 같음 | 도구와 같음 |
| PHP | `php_settings`, `php_connect`, `php_extension`, `php_job` | 도구와 같음 | 도구와 같음 |

사이트 보기: `id, kind, dir, port, lan, maxBodyMB, root, entry, dataDir, reload, maxConcurrent, tls, ca` 중 있는 것 + `state, message, warnings, url, lanUrl, certExpires, authUser, varNames`(Python `manager._view`).

### 관리자 켜고 끄기

| 하던 일 | 대신할 것 | 결과 |
|---|---|---|
| `client.start_up()` | `hsm manager start` 실행 | 종료 코드 0 이면 켜짐. 실패하면 표준 오류의 글을 보임 |
| `client.shut_down()` | `hsm manager stop` 실행 | 종료 코드 0 이면 꺼짐 |

### 직접 부르던 함수

| 하던 일 | 대신할 것 | 인자 | 답 |
|---|---|---|---|
| `autostart.enabled()` | **`autostart_state`** | `{}` | `{enabled: bool}` |
| 창이 뜰 때 | **`tray_show`**(`autostart::call`) | `{}` | `{tray: bool}`. 「앱 종료」로 내린 트레이 아이콘을 다시 올림. 트레이가 없는 관리자(화면 세션 밖, `HSM_NO_TRAY`)면 `false` |
| `autostart.set_enabled(on)` | `hsm autostart on\|off` 실행 | - | 종료 코드, 표준 출력의 안내 글. 관리자가 다시 뜨므로 그동안 HTTP 가 몇 초 끊김 |
| `editor.open_vscode(dir)` | **`open_vscode`** | `{dir}` | `{}` 또는 400 |
| 없음(Python 판은 터미널의 `claude` 를 엶) | **`open_app`** | `{app: "claude"\|"chatgpt", dir}` | `{}` 또는 400. 데스크톱 앱의 링크(`claude://code/new?folder=`, `codex://new?path=`)로 폴더를 넘김. 설치 여부는 `list` 답의 `apps: {claude, chatgpt}` |
| `editor.open_claude(dir, id, fix_args(s))` | **`open_claude`** | `{dir, id}` | `{}`. 고쳐 달라는 글(`fix_args`)은 hsm 이 사이트의 `message` 와 로그 위치로 만듦 |
| `detect.guess(path, taken)` | **`detect`** | `{path}` | 사이트 추가 화면에 채울 값 `{id, dir, kind, entry?, root?}`. 이미 쓰는 이름은 hsm 이 앎 |
| `mcp_setup.server_command()`, `detect()` | **`mcp_targets`** | `{}` | `{command: [..] 또는 null, targets: [{key, label, exe, current, error}]}`. 로그인 셸을 읽느라 몇 초 걸림 |
| `mcp_setup.register(t, command, path)` | **`mcp_register`** | `{keys: ["claude", "codex"]}` | `{errors: ["Claude Code: 오류 한 줄", …]}`(성공하면 빈 목록) |
| `apache.opens_here(name)` | **`host_check`** | `{name}` | `{opens: bool}` |
| `apache.add_host(name)` | **`host_add`** | `{names: [..]}` 또는 `{name}` | `{}` 또는 400. 맥이 관리자 비밀번호를 묻는 동안 기다리므로 답이 180초까지 걸림 |
| `php._FLAG`, `php.SETTINGS` | **`php_schema`** | `{}` | `{settings: [{name, label, default, pattern}], flag: "On\|Off"}`. 창이 입력 검사와 이름표에 씀 |
| `update.find_update(version, manual)` | **`update_check`** | `{manual: bool}` | `{release: null 또는 {version, notes, url, size, sha256}}` |
| `update.skip(version)` | **`update_skip`** | `{version}` | `{}` |
| 없음 | **`ping`** | `{}` | `{}`. 떠 있는지만 봄. 사이트 목록을 읽지 못해도 답함(0.12.3부터) |
| 없음 | **`notice`** | `{}` | `{text: null 또는 알릴 글}`. 읽으면 지움. `list` 의 `notice` 는 지우지 않음 |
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
- **`--check-update`**: 트레이 「업데이트 확인」이 씀. 창을 열고 바로 직접 확인(`manual: true`)을 함. 창이 이미 떠 있으면 새로 뜬 창이 떠 있는 창에 `check-update` 를 보내고 끝남(창 쪽에서 함). 그래서 hsm 은 늘 `--check-update` 로 창을 띄움
- 이미 떠 있으면 그 창에 알리고 끝냄(지금과 같음)
- 중복 실행 소켓의 말: `open`(앞으로), `quit`(닫고 끝냄), `check-update`(앞으로 가져와 업데이트 확인)

## 모듈 묶음

워커 3명이 동시에 하도록 파일이 겹치지 않게 나눔. 줄 수는 옮길 Python 줄 수(빈 줄·주석 포함).

### 묶음 A. 관리자 핵심

- 파일: `util.rs`(남은 함수), `sites.rs`, `server.rs`, `manager.rs`, `proc.rs`, `runtime.rs`, `caddy.rs`, `tls.rs`, `watch.rs`
- 분량: 약 1,380줄(manager 464, caddy 180, proc 168, util 152, runtime 131, sites 100, server 88, tls 69, watch 28)
- 핵심: 사이트 명령 10개, Caddy 내려받기·설정·관리 API, 자식 프로세스(5분 안 5번 종료면 멈춤, 남은 프로세스 정리), Flask 가상 환경·npm 설치, 코드 바뀜 감시, 신호 처리
- 끝나면 `tests/test_e2e.py` 와 같은 순서로 실제 사이트를 띄워 확인하고 상주 메모리를 다시 잼
- 상태: 끝남(2026-12-16)

### 묶음 B. 명령·연결·트레이

- 파일: `cli.rs`, `client.rs`, `tools.rs`, `mcp.rs`, `mcp_setup.rs`, `autostart.rs`, `single.rs`, `update.rs`, `editor.rs`, `tray/*`
- 분량: 약 1,260줄(update 223, gui 트레이 부분 약 200, mcp_setup 140, autostart 142, cli 125, single 120, client 109, tools 74, editor 71, mcp 55)
- 핵심: 명령·도움말·MCP 출력을 글자까지 같게, 자동 시작(트레이 등록 정리 포함), 업데이트의 HTTP 경로, 창용 새 경로(`autostart_state`, `open_vscode`, `open_app`, `open_claude`, `mcp_targets`, `mcp_register`, `update_*`), 트레이 알림과 Windows 빨간 점
- 상태: 끝남(2026-12-16, 가지 `leekh/hsm-rust-b` `da6155e`)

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
- 상태: 끝남(2026-12-16, 가지 `leekh/hsm-rust-c` `ca16273`). 같은 입력으로 Python 판과 38단계를 비교해 답과 파일(httpd.conf, hsm-vhosts.conf, hsm-sites.conf, php.d 의 ini, php.ini)이 같았음
- `site_state` 는 `Site.inner_port` 가 없으면 실행 중이 아님. `apply_sites` 는 없으면 「PHP 사이트 X 의 innerPort 가 없음」 오류
- 잠금은 위 「명령 연결 방식」. 이 모듈 안에서 manager 를 다시 부르지 않음

### 합치기

- 2026-12-16 세 가지를 `leekh/hsm-rust-core` 에 합침. 묶음 C 가 임시로 둔 `is_alive`·`is_port_free`·`check_tls` 를 지우고 묶음 A 의 것을 부름. manager 의 대역(`apache_link`)을 지우고 `crate::apache` 를 부름
- 화면 세션 확인과 옛 트레이 등록 지우기는 묶음 A(`server.rs`)와 묶음 B(`tray`, `autostart`)가 둘 다 만들어 묶음 B 의 것만 남김
- `Site.vars` 를 넣은 차례를 지키는 형(`sites::Vars`)으로 바꿈. hsm-sites.conf 의 `SetEnv` 줄과 `get` 의 `vars` 가 sites.json 의 차례를 따름
- 합친 `hsm` 으로 `tests/test_e2e.py`(MCP 포함) 11개 통과, `cargo test --release` 43개 통과·2개 무시(네트워크 시험, 비교 장치용), 맥에서 Windows 용 `cargo check` 통과

### 겹침을 막는 약속

- `main.rs` 의 `mod` 줄, `manager::call` 의 모듈 연결, `Cargo.toml` 의 묶음별 칸은 이미 있음. 고치지 않음
- 공통 형(`util::HsmError`, `util::Result`, `bail!`, `util::paths`, `util::Config`, `sites::Site` 등)을 바꿔야 하면 묶음 A 가 바꾸고 다른 묶음에 알림
- 각 묶음은 자기 파일의 `#![allow(dead_code)]` 를 다 채운 뒤 지움

## 정한 것

기준은 「옛 판에서 사용자가 보던 것과 같게」임.

### 트레이 「앱 종료 (사이트는 계속 열림)」

- 이름을 그대로 둠. 누르면 트레이 아이콘을 내리고, 떠 있는 관리 창도 닫게 함. 관리자와 사이트는 계속 돎
- 사용자가 앱을 다시 열면(관리 창 실행) 트레이 아이콘이 다시 뜸. 창이 뜰 때 부르는 HTTP 경로 `tray_show`(`{}` → `{tray: bool}`)를 새로 둠
- 떠 있는 창에 보내는 말(중복 실행 소켓)에 `open` 말고 `quit` 을 더함. 받으면 창이 닫힘
- `tray_show` 는 `autostart::call` 이 맡음. 「앱 종료」는 아이콘을 내리고 떠 있는 창에 `quit` 을 보냄. 내린 동안은 알림을 보내지 않음

### 옛 트레이 자동 시작 등록

- 창은 `--tray` 로 불리면 창 없이 `hsm manager start` 만 하고 끝냄
- `hsm run` 이 뜰 때 HSM 이 만든 옛 트레이 등록만 지움: 맥 `~/Library/LaunchAgents/io.github.leekh4232.hossam-site-manager[-<sha8>].tray.plist`, Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 의 `hossam-site-manager[-<sha8>]`(`autostart::remove_old_tray`, `cli.rs` 의 `run`)

### 시험용 트레이 끄기

- `HSM_NO_TRAY=1` 을 그대로 둠
- 화면 세션이 없으면 저절로 트레이를 띄우지 않음(`tray::run`). 맥은 `SessionGetInfo` 의 `sessionHasGraphicAccess` 가 없으면, Windows 는 세션 0 이면 화면 세션이 없는 것으로 봄

### 화면 세션 밖에서 뜬 관리자

- 맥에서 ssh 등으로 화면 세션 밖에서 관리자가 먼저 뜨면 메뉴 막대 항목을 만들 수 없고, 로그인한 뒤 자동 시작의 관리자는 포트를 잡지 못함
- 자동 시작이 켜진 경우: 화면 세션 밖 관리자가 5초마다 살펴, 자동 시작이 켜져 있고 화면(콘솔) 사용자가 같고 자동 시작이 화면 세션에 올라가 있으면(맥 `launchctl print gui/<uid>/<이름표>`) 사이트를 끄고 스스로 끝내 넘김(`server::hand_off`). 새 관리자가 트레이와 함께 사이트를 다시 켬
- Windows 는 끝내기 직전에 약 2초 뒤 작업을 실행하는 떨어진 프로세스를 띄움(`autostart::run_task_soon`). 늦어도 작업의 1분 반복이 다시 부르므로 끊기는 시간은 최대 1분
- 자동 시작이 꺼진 경우(알려진 동작): 관리자를 자동으로 다시 띄우지 않음. 돌고 있는 사이트를 사용자 모르게 끊지 않으려는 것임. 창은 `tray_show` 에서 `{tray: false}` 를 받아도 그대로 쓰고, 트레이는 관리자가 화면 세션에서 다시 뜰 때(재부팅, `hsm manager stop` 뒤 `start`) 생김
- 화면 세션 밖 실행은 이 컴퓨터에서 재현하지 못해 넘김은 확인하지 못함

### 그대로 두는 차이

- 트레이에서 한 동작의 실패는 창이 보여도 늘 알림으로 보임
- 운영체제 오류 글의 꼴: Rust 는 `No such file or directory (os error 2)`, Python 은 `[Errno 2] …`. 관리자 연결 거절, 업데이트 연결 실패(Rust 는 curl 의 오류 줄)도 같은 차이
- 업데이트를 받다가 실패·취소하면 임시 폴더를 지움(Python 은 남김)
- 업데이트 확인은 릴리스에 붙은 `latest.json` 만 읽음(Python 은 횟수 제한이 있는 GitHub API 를 부름). `hsm/update.py` 는 배포하는 앱이 쓰지 않아 고치지 않음
- 사이트 종류 `hono` 는 Rust 판에만 있음. 종류를 알리는 오류 글에도 hono 가 더 들어감

### 맥 알림

- `UNUserNotificationCenter` 로 보냄(권한 요청, 누르면 창 열기, 앞에 있을 때도 배너). 「Hossam Site Manager」 이름·아이콘으로 뜨는지, 처음 한 번 권한을 묻는지는 묶은 뒤 확인함

## Python 판과 다른 곳

- 윈도우의 Apache 와 PHP(0.12.2부터): 서비스로 등록하지 않은 Apache 는 `httpd.exe` 를 직접 띄우고, 끄기와 다시 읽기는 PID 와 실행 파일을 확인한 프로세스에 이벤트(`apPID_shutdown`, `apPID_restart`)로 알림. PHP 를 연결할 때 `PHPIniDir` 과 `extension_dir` 의 절대 경로도 적음
- 「정한 것」의 「그대로 두는 차이」와 아래
- `sites.json` 이 깨졌으면 원본을 `sites.json.broken-<시각>` 으로 남기고 `sites.json.bak`(저장할 때마다 남기는 사본)에서 되살린 뒤 알림(0.12.3부터). 권한 등으로 읽지 못하면 사이트 명령을 모두 그 까닭으로 거절함(Python 은 빈 목록으로 시작해, 사이트를 하나 더하면 망가진 파일을 덮어씀)
- 점으로 시작하는 파일과 폴더를 막는 규칙(0.12.3부터): 정적·PHP 는 `/.well-known` 말고 모두, 앱은 `.env*`·`.git`·`.DS_Store` 를 Caddy 의 `path_regexp` 로 막음(`caddy.rs` `hidden`). hsm-sites.conf 와 hsm-vhosts.conf 의 가상 호스트에는 `LocationMatch` 를 넣어 Python 판의 파일과 다름. 옛 hsm-vhosts.conf 에는 관리자가 켜질 때 한 번 넣음(`apache.rs` `hide_in_vhosts`)
- 맥의 Apache 신호(0.12.3부터): `httpd -k` 대신 PID 의 실행 파일을 확인하고 직접 보냄
- 0.12.3 뒤에 고친 것(Python 판에는 옮기지 않음)
  - 저장: 임시 파일에 먼저 쓰고, 적용이나 저장이 실패하면 이전 상태로 되돌림. Apache 의 문제는 PHP 사이트를 켤 때만 막음
  - `certs.json` 도 `.bak` 사본에서 되살림(`util.rs` `load_kept`). `config.json` 은 BOM 을 떼고 읽고, 틀린 줄을 알림
  - hsm-sites.conf 의 `<Directory>` 는 `[`·`*`·`?` 를 `[[]` 처럼 묶고 `SetEnv` 의 `\` 는 `\\` 로 적음
  - Apache·PHP 설정은 옆에 다 쓴 뒤 바꿔 넣음(맥은 rename, Windows 는 `ReplaceFileW`). 다시 읽히기 전에 늘 `httpd -t` 로 검사함
  - 윈도우 서비스로 등록한 Apache 는 `httpd -k` 대신 `sc` 로 다룸(다시 읽기는 `sc control <이름> 128`). `httpd -k restart` 는 권한이 없어도 0 으로 끝남
  - 꺼져 있는 동안 다른 프로그램이 `innerPort` 를 가져갔으면 켤 때 새로 고름
  - PHP 사이트의 `app.log` 는 30초마다 보고 5MB 를 넘으면 `app.log.1` 로 넘김
- `hsm`(인자 없음): 묶음 밖 빌드면 「관리 창 실행 파일이 없음」 오류(Python 은 소스에서 창을 띄움)
- 「앱 종료」 뒤 트레이를 다시 보이려면 관리 창을 열어야 함(Python 판은 트레이 앱을 다시 실행)
- Apache·PHP 파일을 읽고 쓰다 난 OS 오류: Python 은 500 「관리자 오류: [Errno …]」, Rust 는 400 과 Rust 의 오류 글
- 이상한 형의 인자(aliases 에 글자 하나, serverName 에 숫자 등): Python 은 TypeError(500) 또는 글자 단위 처리, Rust 는 「쓸 수 없는 값」(400)
- 정규식(`regex-lite`)의 `\w`·`\s`·`\d` 는 ASCII 만 봄. 비ASCII 모듈 이름 같은 드문 경우만 다를 수 있음
- 인증서 서명은 RSA PKCS#1 v1.5, ECDSA P-256·P-384, Ed25519 만 확인함. RSA-PSS 등 그 밖의 방식으로 서명한 CA 는 「서명되지 않음」으로 봄. RSA 키는 1024~8192비트만 받음

## 맥에서 확인하지 못한 것

- `host_add`(hosts 파일 고치기): 코드와 osascript 글만 단위 시험으로 확인함
- `php_extension` 의 install·uninstall(pecl): 명령 조립과 pearrc 글만 단위 시험으로 확인함
- HTTPS 가상 호스트(ssl_module, 인증서), `httpd -V` 로 Apache 자동 찾기, brew services 로 끄고 켜기
- 화면 세션 밖 관리자의 넘김, 묶은 앱에서의 맥 알림

## Windows에서 확인할 것

> 옮기던 때(2026-12-16)의 확인 목록임. Windows 판은 0.6.1부터 배포하고 있고, 자동 시험은 Actions 의 수동 실행에서 「시험도 돌림」을 켜면 Windows 에서도 돎

맥에서는 `cargo check --release --target x86_64-pc-windows-msvc` 로 컴파일만 확인함. 아래는 Windows 컴퓨터에서 한 줄씩 확인함. 명령은 PowerShell, 저장소의 `rust` 폴더 기준.

### 빌드

- 빌드: `cargo build --release` → `target\release\hsm.exe` 가 생김(오류 없음)
- 단위 시험: `cargo test --release` → 모두 통과. `rust/hsm/tests/` 의 시험은 빌드한 hsm 을 임시 데이터 폴더로 실제로 띄워 봄(도구는 `common/mod.rs`). `actions.rs` 는 Homebrew 의 Apache·PHP 와 Windows 서비스를 쓰므로 GitHub Actions 에서 브랜치를 빌드할 때만 돎

### 관리자와 사이트

- 격리 실행: `$env:HSM_DATA_DIR="$env:TEMP\hsm-t"; $env:HSM_NO_TRAY="1"` 뒤 `config.json` 에 `{"port": 4690, "httpd": "C:\\no\\httpd", "httpdConf": "C:\\no\\no.conf"}` 를 쓰고 `.\target\release\hsm.exe manager start` → 「관리자가 켜져 있음」, `hsm.exe list` 가 JSON 을 냄
- 데이터 폴더 권한: `icacls $env:HSM_DATA_DIR` → 상속 없이 이 사용자와 `SYSTEM` 만 F
- 포트 검사: 다른 프로그램이 0.0.0.0:24911 을 잡은 채 `hsm.exe add web kind=static dir=<폴더> port=24911` → 「포트 24911 를 다른 프로그램이 쓰고 있음」(`SO_EXCLUSIVEADDRUSE` 검사)
- Caddy: 처음 사이트를 더하면 `caddy_2.11.9_windows_amd64.zip` 을 받아 `bin\caddy-2.11.9.exe` 가 생기고, 관리 API 는 포트+1(4691) TCP
- 정적·Flask·Express·HTTPS: `tests/test_e2e.py` 의 순서대로 손으로 확인(시험 파일은 맥 전용). Express 는 `--require hsm_stop.cjs` 로 뜨고 중지할 때 남는 node.exe 가 없어야 함(`Get-Process node`)
- 끄기: `hsm.exe manager stop` → 25초 안에 끝나고 `Get-Process caddy*, python*, node*` 에 시험 폴더의 것이 없음
- Ctrl+C: `hsm.exe run` 을 콘솔에서 띄우고 Ctrl+C → 사이트를 끄고 끝남(`SetConsoleCtrlHandler`)
- 강제 종료 뒤: `Stop-Process -Force` 로 hsm 을 죽이고 다시 `manager start` → 남은 Caddy·앱을 정리하고 다시 뜸(`cleanup_orphans`, `taskkill`)

### 트레이와 자동 시작

- 트레이: `HSM_NO_TRAY` 없이 `hsm.exe run` → 알림 영역에 아이콘, 왼쪽 단추로 관리 창, 오른쪽 단추로 메뉴, 문제 있는 사이트가 있으면 빨간 점과 풍선 알림, 풍선을 누르면 창
- 「앱 종료」: 아이콘이 내려가고 관리자는 계속 돎. 관리 창을 열면(`tray_show`) 아이콘이 다시 뜸
- 「모두 끄고 종료」: 물은 뒤 관리자·사이트가 꺼지고 떠 있는 관리 창도 닫힘
- 자동 시작: 메뉴에서 켜기 → `schtasks /Query /TN "\hossam-site-manager\manager-<sha8>"` 가 보임, 끄기 → 없어짐
- 옛 트레이 등록: `reg add HKCU\Software\Microsoft\Windows\CurrentVersion\Run /v hossam-site-manager-<sha8> /d x` 뒤 `hsm.exe run` → 그 값이 지워짐
- 화면 세션 밖: 서비스·작업 스케줄러(세션 0)에서 `hsm.exe run` → 트레이 없이 뜨고, 자동 시작이 켜져 있으면 로그인 뒤 몇 초 안에 트레이가 있는 관리자로 넘어감(`run_task_soon`)

### 창·업데이트·MCP

- MCP 등록: 창의 「MCP 등록」 → `claude mcp get hsm`, `codex mcp get hsm` 에 `hsm.exe mcp` 가 보임
- 편집기: 사이트 메뉴의 VS Code로 열기, Claude Desktop으로 열기, ChatGPT로 열기(설치하지 않은 앱은 흐리게), 문제 있는 사이트의 Claude에게 맡기기(새 콘솔 창)
- 업데이트: `update_check` → `target` 이 묶음 폴더, `update_install` → PowerShell 보조 스크립트가 바꾸고 앱을 다시 엶. 실패하면 `update-error.txt`

### 배포 전 확인(맥에서 2026-12-16 에 한 방법)

맥에서는 묶은 앱으로 아래를 모두 통과함. Windows 에서도 임시 `HOME`·`HSM_DATA_DIR`, 다른 포트(관리자 4790, 사이트 24931~24936)로 같은 순서로 함.

- 데이터 호환(0.5.0 → 새 판): v0.5.0 릴리스 zip 의 `hsm.exe` 로 static(lan·root·maxBodyMB·maxConcurrent·비밀번호), flask(vars 세 개·reload·dataDir), express(vars), HTTPS(tls), 꺼 둔 static 을 만들고 `update.json` 에 건너뛴 버전을 둔 뒤 끄고, 새 `hsm.exe manager start` → `list` 의 상태·`authUser`·`varNames` 차례가 같고 `sites.json` 이 바이트까지 그대로, 각 주소가 같은 답(비밀번호 사이트는 401, 맞는 비밀번호로 200)
- 데이터 호환(새 판 → 0.5.0): 새 판으로 `update`(vars 값·maxBodyMB), `add`, `stop`, `start`, `update_skip` 을 한 뒤 끄고 0.5.0 으로 다시 켬 → 사이트마다 키 묶음이 같고(키 차례만 다름) 0.5.0 이 모두 읽어 같은 상태로 띄움. `config.json`·`token` 은 바뀌지 않음
- 0.5.0 에서 업데이트: v0.5.0 zip 을 풀어 둔 사본으로 관리자를 켜고 `hsm\update.py` 의 `download`(로컬 파일을 넘기는 opener)와 `start_install` 을 새 zip 으로 부름 → 기다린 뒤 폴더가 바뀌고 `Hossam Site Manager.exe` 가 인자 없이 다시 뜨며, 창이 새 `hsm.exe run` 을 띄우고 켜져 있던 사이트가 다시 뜸(꺼 둔 것은 꺼진 채). `.old`·작업 폴더가 남지 않음
- 새 판 설치 단계: 판 번호만 올린 묶음을 zip 으로 만들어 `update::start_install`(관리자·창 pid 둘)로 설치 → 둘이 끝난 뒤 바뀌고 다시 뜸. 받기는 GitHub 주소만 받으므로 맥에서는 임시 사본에 붙인 `#[ignore]` 시험으로 부름
- 옛 자동 시작 등록: 0.5.0 이 쓰는 작업(`\hossam-site-manager\manager-<sha8>`)과 Run 값을 둔 채 새 `hsm.exe run` → Run 값만 지워지고 `list` 의 `autostart` 가 true, 작업이 가리키는 `hsm.exe` 경로가 새 묶음에 있음. `Hossam Site Manager.exe --tray` 는 관리자만 켜고 끝남
- 알림: `HSM_NO_TRAY` 없이 켜고 flask 앱을 일부러 죽여(`restart` 뒤 5번 종료) error 로 만듦 → `hsm.exe` 가 살아 있고 `list` 가 답함. 맥은 알림이 실제로 보였는지 확인하지 못함
- 마지막: 묶은 앱 안의 `hsm.exe` 로 `tests/test_e2e.py` 와 같은 확인(맥은 `rust/tests/run_e2e.py <hsm 경로>` 로 11개 통과)
