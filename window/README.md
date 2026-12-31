# 말랑말랑 Site Manager 관리 창(C++ Qt)

관리 창을 Python + PySide6 에서 C++ Qt Widgets 로 옮긴 것이다. 열 때만 뜨고 닫으면 프로세스가 끝난다. 사이트 관리, 명령, MCP, 트레이는 늘 떠 있는 `hsm`(Rust, `rust/`)이 맡는다.

- 화면은 `hsm/gui.py`, `gui_apache.py`, `gui_mcp.py`, `theme.py` 를 1:1 로 옮겼다. 스타일시트는 `theme.py` 의 글자 그대로이고 맥의 제목 글꼴만 더했다(`src/qss.inc`)
- `hsm` 과 주고받는 일은 모두 `src/backend.cpp` 의 `Backend` 에 있다. 규격은 `PORTING.md` 「창이 hsm 에 요구할 규격」, 창이 더 정한 것은 `NEEDS.md`
- Python 코드(`hsm/`)는 기준 구현으로 그대로 둔다
- 「불편한 점 보내기」는 Python 판에 없는 기능이며 `src/feedback.cpp`(로그인과 등록), `src/credential.cpp`(보관), `src/gui_feedback.cpp`(화면)에 있다. `hsm` 을 거치지 않고 창이 GitHub 에 직접 연결한다. 동작 규격은 hossam-repo-sync 저장소의 `docs/feedback-spec.md` 다

## Qt 설치

PySide6 6.12.1 과 같은 Qt 6.12.1 을 쓴다. 화면이 같게 나오게 하려는 것이다. 사용자 영역(`~/Qt`)에 `aqtinstall` 로 설치하며 sudo 는 쓰지 않는다.

### 맥

```sh
python3 -m venv ~/Qt/.aqt-venv
~/Qt/.aqt-venv/bin/pip install aqtinstall          # 확인한 판: aqtinstall 3.3.0
~/Qt/.aqt-venv/bin/aqt install-qt mac desktop 6.12.1 clang_64 -O ~/Qt
# 설치 위치: ~/Qt/6.12.1/macos (약 1.7GB, x86_64·arm64 겸용)
```

CMake 는 3.21 이상이 필요하다(Homebrew `cmake`). 확인한 환경은 macOS 27.2, Apple clang 21, CMake 4.4 다.

### Windows

```powershell
py -m venv $HOME\Qt\.aqt-venv
& $HOME\Qt\.aqt-venv\Scripts\pip install aqtinstall
& $HOME\Qt\.aqt-venv\Scripts\aqt install-qt windows desktop 6.12.1 win64_msvc2022_64 -O $HOME\Qt
# 설치 위치: $HOME\Qt\6.12.1\msvc2022_64
```

Visual Studio 2022 의 C++ 빌드 도구가 필요하다. 이 판의 aqtinstall 이 Qt 6.12 의 Windows 저장소를 찾지 못하면 `python window/tools/fetch_qt_windows.py 6.12.1 C:\Qt` 로 받는다(CI 도 이렇게 받음).

### CI

위 명령을 그대로 쓰거나 `jurplel/install-qt-action`(version `6.12.1`, 모듈 없음)을 쓴다. 쓰는 모듈은 `qtbase` 의 Widgets·Network 뿐이다(자동 시험을 만들 때만 Test 도 씀).

## 빌드

```sh
cmake -S window -B build/window -DCMAKE_PREFIX_PATH=$HOME/Qt/6.12.1/macos -DCMAKE_BUILD_TYPE=Release
cmake --build build/window -j8
# 맥: build/window/mallang-site-manager-window.app, Windows: build/window/Release/mallang-site-manager-window.exe
```

- 버전은 `hsm/__init__.py` 의 `__version__` 을 읽는다. 창은 실행 중에는 `list` 답의 `version` 을 보인다
- 확인 창의 「예·아니요」 번역(`qtbase_ko.qm`)과 아이콘은 실행 파일 안에 넣는다
- `-DHSM_GRAB=ON` 이면 화면 대조 도구 `hsm-window-grab` 과 실제 연결 확인 도구 `hsm-window-live` 도 만든다

## 실행

| 인자 | 하는 일 |
|---|---|
| 없음 | 창을 연다. 이미 떠 있으면 그 창을 앞으로 가져오고 끝낸다 |
| `--tray` | 창 없이 `hsm manager start` 만 하고 끝낸다(옛 트레이 자동 시작 등록용) |
| `--check-update` | 창을 열고 바로 업데이트를 직접 확인한다. 이미 떠 있으면 그 창이 확인한다 |

| 환경 변수 | 뜻 |
|---|---|
| `HSM_DATA_DIR` | 데이터 폴더. 없으면 맥 `~/Library/Application Support/mallang-site-manager`, Windows `%APPDATA%\mallang-site-manager`(0.12.5 이전부터 쓰던 컴퓨터는 `%APPDATA%\hossam-site-manager` 그대로) |
| `HSM_EXE` | 부를 `hsm`. 없으면 창 실행 파일과 같은 폴더의 `mallang-site-manager`(`mallang-site-manager.exe`). 개발 중에는 `window/dev/hsm_shim.py` |

## 개발 중 확인

이 컴퓨터의 실제 데이터 폴더, `~/Library/LaunchAgents`, hosts 파일, 실제로 쓰는 포트를 건드리지 않도록 임시 HOME 과 임시 데이터 폴더를 쓴다.

```sh
mkdir -p /tmp/hsm-dev/home /tmp/hsm-dev/data
echo '{"port": 4597, "httpd": "/nonexistent/httpd"}' > /tmp/hsm-dev/data/config.json   # 실제 Apache 를 읽지 않게 함
export HOME=/tmp/hsm-dev/home HSM_DATA_DIR=/tmp/hsm-dev/data HSM_EXE=$PWD/window/dev/hsm_shim.py
"build/window/mallang-site-manager.app/Contents/MacOS/mallang-site-manager-window"
window/dev/hsm_shim.py manager stop   # 끝나면 관리자를 끔
```

- `hsm_shim.py` 는 인자를 `python -m hsm` 에 넘긴다. Python 관리자가 떠서 기존 HTTP 경로에 답한다
- 창이 새로 부르는 경로(`autostart_state`, `open_vscode`, `mcp_targets`, `update_check` 등)는 Python 관리자에 없어 「없는 명령」으로 실패하는 것이 맞다. Rust `hsm` 과 합친 뒤 확인한다

### 화면 대조

같은 데이터(`tools/canned.json`)로 Python 창과 C++ 창의 화면을 그림 파일로 떠서 화소 단위로 비교한다. 관리자는 부르지 않는다.

```sh
export HOME=/tmp/hsm-dev/home HSM_DATA_DIR=/tmp/hsm-dev/grab QT_QPA_PLATFORM=offscreen   # 실제 화면으로 볼 때는 QT_QPA_PLATFORM 을 뺌
python3 window/tools/grab_python.py /tmp/shots/py dark          # QR 코드에 segno 가 필요함
build/window/hsm-window-grab window/tools/canned.json /tmp/shots/cpp dark   # 넷째 인자(share 등)로 한 화면만 뜰 수 있음
python3 window/tools/compare.py /tmp/shots/py /tmp/shots/cpp /tmp/shots/diff   # Pillow 가 필요함
```

### 새 경로 확인

`hsm-window-routes` 는 창의 Backend 로 묶은 `hsm` 의 새 HTTP 경로(autostart_state, tray_show, detect, host_check, php_schema, mcp_targets, update_check·job·cancel·error, list 의 autostart)를 불러 「통과·실패」를 찍는다. 컴퓨터를 바꾸는 경로는 부르지 않는다.

```sh
HSM_EXE="<묶음>/Contents/MacOS/mallang-site-manager" HSM_DATA_DIR=<격리 데이터> build/window/hsm-window-routes <사이트 폴더>
```

### 실제 연결 확인

`hsm-window-live` 는 창을 격리한 관리자에 붙여 관리자 켜기, 사이트 추가·설정·로그·공유·지우기, Apache 창, 관리자 끄기를 차례로 해 보고 각 단계를 「통과·실패」로 찍는다.

```sh
QT_QPA_PLATFORM=offscreen build/window/hsm-window-live <사이트 폴더> <그림 폴더>
```

### 자동 시험

둘 다 화면 없이(offscreen) 돌고 데이터 폴더는 임시 폴더를 쓴다. CI 에서는 `v*` 태그 빌드와 「시험도 돌림」을 켠 수동 실행에서 맥과 Windows 모두 돈다.

- `hsm-window-tests`: 「불편한 점 보내기」의 로그인, 토큰 갱신, 오류별 처리, 중복 방지, 창을 가짜 서버로 봄. 실제 GitHub 과 자격 증명 저장소에는 닿지 않음
- `hsm-window-ui-tests`: 업데이트, 목록, 사이트 설정, 가상 호스트, Apache 창을 정해 둔 답만 주는 가짜 관리자에 붙여 봄

```sh
cmake -S window -B build/window -DCMAKE_PREFIX_PATH=$HOME/Qt/6.12.1/macos -DHSM_TESTS=ON
cmake --build build/window -j8
ctest --test-dir build/window --output-on-failure
```

## 전체 묶기

창과 `hsm`(Rust)을 한 묶음에 넣고 릴리스용 zip 을 만든다. CI(`.github/workflows/build.yml`)도 같은 스크립트를 쓴다.

```sh
cargo build --release --manifest-path rust/Cargo.toml
cmake -S window -B build/window -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_PREFIX_PATH=$HOME/Qt/6.12.1/macos
cmake --build build/window
window/tools/package_mac.sh $HOME/Qt/6.12.1/macos "build/window/mallang-site-manager-window.app" rust/target/release/mallang-site-manager
```

```powershell
# Windows: MSVC 개발자 셸에서
cmake -S window -B build/window -DCMAKE_PREFIX_PATH=C:\Qt\6.12.1\msvc2022_64
cmake --build build/window --config Release
window/tools/package_windows.ps1 -Qt C:\Qt\6.12.1\msvc2022_64 -Window "build/window/Release/mallang-site-manager-window.exe" -Hsm rust/target/release/mallang-site-manager.exe
```

- 묶음 안 위치는 `PORTING.md` 「묶음 안 위치」를 따른다(맥 `Contents/MacOS/mallang-site-manager`·`Contents/MacOS/mallang-site-manager-window`·`Contents/Resources/hsm/assets`, Windows `mallang-site-manager.exe`·`mallang-site-manager-background.exe`·`mallang-site-manager-window.exe`·`hsm\assets`)
- 릴리스 파일은 `mallang-site-manager-macos-arm64.zip`, `mallang-site-manager-windows-x64.zip` 이다. 0.12.5 까지의 자동 업데이트는 `hossam-site-manager-macos-arm64.zip`(안에 `Hossam Site Manager.app/Contents/MacOS/hsm`)과 `hossam-site-manager-windows-x64.zip`(안에 `Hossam Site Manager/Hossam Site Manager.exe`)을 찾으므로 같은 앱을 그 이름으로도 묶는다
- 번들 ID(`io.github.leekh4232.hossam-site-manager`)와 자격 증명 이름은 알림 권한과 로그인이 이어지게 바꾸지 않는다
- 맥: `macdeployqt` 뒤 쓰지 않는 플러그인(맥 스타일, gif·ico·jpeg, svg 아이콘, 네트워크 정보)과 QtSvg 를 빼고 arm64 만 남긴 뒤 임시 서명한다. 남는 것은 QtCore·QtGui·QtWidgets·QtNetwork·QtDBus(QtGui 가 링크함)와 cocoa 플랫폼 플러그인 하나
- Windows: `windeployqt` 뒤 스타일·이미지 형식·아이콘 엔진·네트워크 정보·generic 플러그인, 번역, Qt6Svg, 소프트웨어 OpenGL, D3D 컴파일러를 뺀다. MSVC 실행 라이브러리 세 개(vcruntime140, vcruntime140_1, msvcp140)를 폴더에 넣는다

- TLS 플러그인은 GitHub 에 HTTPS 로 연결하는 데 필요한 하나만 남긴다(맥 `libqsecuretransportbackend.dylib`, Windows `qschannelbackend.dll`). 둘 다 운영체제에 든 보안 기능을 쓰므로 OpenSSL 은 넣지 않는다

## 잰 값(2026-12-16, 맥 arm64)

| 항목 | 값 |
|---|---|
| 묶음 크기(창만) | macdeployqt 그대로 54MB → 플러그인을 빼고 arm64 만 남겨 24MB, zip 10.3MB |
| 전체 묶음(창 + hsm 7cb5e6e + 자산) | 26MB(26,520KB), zip 11.2MB(11,168,231바이트) |
| 묶은 앱의 hsm(트레이 포함, 정적 사이트 3개) | 창이 떠 있을 때 15MB, 창을 닫고 10초 뒤 15MB(2회 같음). Caddy 자식은 뺌 |
| 묶은 앱의 창 프로세스(같은 조건) | 실행 10초 뒤 53MB, `/usr/bin/time -l` 의 peak memory footprint 55,805,104바이트(약 56MB). 0.6.0 묶음, 관리자가 켜진 상태 |
| 창 메모리, 사이트 3개 목록 | 현재 footprint 53MB, `/usr/bin/time -l` 의 peak memory footprint 56MB |
| 같은 조건의 지금 앱(0.5.0 묶음) | 현재 footprint 82MB, peak 86MB |
| 0.5.0 상주(창을 연 적 없는 `--tray`, 사이트 없음) | 트레이 화면 프로세스 56MB(2회째, 1회째 57MB), 관리자 `hsm run` 35MB(2회 같음). Caddy 자식은 뺌 |

- 현재 footprint 는 `footprint <pid>`(활동 모니터의 「메모리」와 같은 값), 최대치는 `/usr/bin/time -l` 로 쟀다. 실행 10초 뒤에 쟀다
