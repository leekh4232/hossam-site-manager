# Windows 판 인계

> 지난 기록임(2026-12-16). Windows 판은 0.6.1부터 맥과 함께 배포하고 있음. 지금의 규칙은 `CLAUDE.md` 의 「빌드 규칙」과 「시험」, 빌드와 묶기 방법은 `window/README.md`, 구조는 `PORTING.md` 를 봄

0.6.0은 맥 판만 배포했습니다. Windows 판은 아직 한 번도 빌드되지 않았습니다. 이 문서를 따라 Windows 컴퓨터에서 이어서 진행하면 됩니다.

## 지금 된 것

### 맥에서 확인한 것

- 관리 창(C++ Qt, `window/`)과 `hsm`(Rust, `rust/`)을 앱 하나로 묶어 0.6.0으로 배포했습니다.
- 맥 CI가 빌드, 시험(pytest, cargo test), 묶기, 아티팩트까지 통과합니다.
- 화면 17개를 Python 판과 화소 단위로 견줘 모두 같습니다. QR 무늬도 segno와 칸 하나까지 같습니다.
- 창이 `hsm`의 HTTP 경로에 모두 붙고, 창을 닫으면 창 프로세스가 끝나며 `hsm`과 트레이는 남습니다.
- 데이터 호환, 0.5.0에서의 업데이트, 새 판의 업데이트 설치, 옛 자동 시작 등록 정리, 알림, e2e 11개를 묶은 앱으로 확인했습니다.

### Windows용으로 준비해 둔 것

- 창 코드에는 Windows 갈래가 들어 있습니다(`/utf-8`, `NOMINMAX`, `CREATE_NO_WINDOW`, `AllowSetForegroundWindow`).
- 묶기 스크립트 `window/tools/package_windows.ps1`이 있습니다. `windeployqt` 뒤 쓰지 않는 플러그인과 DLL을 빼고, MSVC 실행 라이브러리 세 개를 폴더에 넣습니다.
- CI(`.github/workflows/build.yml`)에 Windows 빌드 단계가 있습니다.

## 안 된 것

### CI가 Qt 받기에서 멈춤

CI를 두 번 돌렸고 두 번 모두 Qt를 받는 단계에서 멈췄습니다. 그래서 창, `hsm`, 묶기 단계는 Windows에서 한 번도 돌지 않았습니다.

- 1회: `jurplel/install-qt-action`(aqtinstall 3.3.0)이 `ERROR : Failed to locate XML data for Qt version '6.12.1'`로 멈췄습니다. Qt 6.12부터 Windows 저장소가 `qt6_6121/qt6_6121_msvc2022_64/`처럼 갈래별 폴더로 나뉘었는데, aqtinstall은 예전 위치를 찾습니다.
  - 조치: Qt 저장소에서 바로 받는 `window/tools/fetch_qt_windows.py`를 만들어 Windows에서는 이것을 씁니다.
- 2회: 그 스크립트가 한글을 출력하다 `UnicodeEncodeError: 'charmap' codec can't encode characters`로 멈췄습니다. Windows 콘솔 인코딩이 cp1252이기 때문입니다.
  - 조치: 그 단계에 `PYTHONUTF8: "1"`을 넣었습니다. 고친 뒤에는 아직 돌려 보지 않았습니다.

### 태그 빌드에서 Rust 시험 2개 실패

`v0.6.0` 태그 빌드(run 49698751495)에서는 Windows가 Qt 받기 전 시험 단계까지 갔습니다. Python 시험은 47개 통과, 25개 건너뜀이었고 Rust 시험은 38개 통과, 2개 실패였습니다. 맥 릴리스는 그대로 나갔습니다.

- `rust/hsm/src/cli.rs` 169번째 줄 `cli::tests::parses_like_python`: 시험이 `dir`를 `/a/c`로 기대하는데 Windows에서는 `D:\a\c`가 나옵니다. 경로를 절대 경로로 바꾸는 부분이 운영체제마다 달라서 생기는 차이로 보입니다.
- `rust/hsm/src/sites.rs` 393번째 줄 `sites::tests::checks_in_python_order`: 「포트는 1024~65535」를 기대하는데 「사이트 폴더가 없음(절대 경로로 적음): /」가 먼저 나옵니다. Windows에서는 `/`가 절대 경로가 아니라서 검사 차례가 달라진 것으로 보입니다.
- 두 시험 모두 시험 안의 경로가 맥 기준이라 생긴 것으로 보입니다. 프로그램 동작인지 시험의 문제인지는 Windows에서 확인해야 합니다.

## 이어서 할 차례

1. Qt 받기: CI를 수동으로 실행하거나(「맥만 빌드함」은 끔), Windows 컴퓨터에서 `python window/tools/fetch_qt_windows.py 6.12.1 C:\Qt`를 실행합니다.
2. 창 빌드: MSVC 개발자 셸에서 `cmake -S window -B build/window -DCMAKE_PREFIX_PATH=C:\Qt\6.12.1\msvc2022_64` 다음 `cmake --build build/window --config Release`를 실행합니다.
3. `hsm` 빌드: `cargo build --release --manifest-path rust/Cargo.toml`을 실행합니다.
4. 묶기: `window/tools/package_windows.ps1`을 실행합니다. 명령은 `window/README.md` 「전체 묶기」에 있습니다.
5. 확인: `PORTING.md` 「Windows에서 확인할 것」과 「배포 전 확인」에 적힌 항목을 Windows에서 같은 방법으로 확인합니다.

## 자세한 문서

- `window/WINDOWS.md`: 창 쪽에서 볼 것(빌드, 묶기에서 뺀 파일, 실제 화면 확인), CI 두 오류의 자세한 내용
- `window/README.md`: 창 빌드, 화면 대조, 묶기 명령
- `PORTING.md`: 「설치(Windows)」, 「빌드와 확인」, 「Windows에서 확인할 것」, 「배포 전 확인」

## 릴리스에 Windows 판 붙이기

- `.github/workflows/build.yml` 맨 위의 `RELEASE_WINDOWS`를 `"true"`로 바꾸면 태그 빌드가 Windows zip도 릴리스에 붙입니다.
- `"false"`이면 Windows zip은 아티팩트로만 올라가고, Windows 빌드가 실패해도 맥 릴리스는 나갑니다.
- `"true"`로 바꾼 뒤에는 Windows 빌드가 실패하면 릴리스도 멈춥니다.
- 0.5.0 Windows 판은 Windows zip이 없는 릴리스를 만나면 오류 창 없이 「이 릴리스에는 이 컴퓨터에 맞는 파일이 없습니다.」라는 업데이트 창을 띄웁니다. Windows 판을 낼 때 새 버전 번호로 태그를 달면 자동 업데이트가 이어집니다.

## 지킬 것

- 시험 횟수는 `CLAUDE.md` 의 「시험」을 따릅니다.
- 시험은 임시 사용자 폴더, 임시 데이터 폴더(`HSM_DATA_DIR`), 다른 포트로 격리해서 합니다. 실제 데이터 폴더와 자동 시작 등록, hosts 파일은 건드리지 않습니다.

## 다 끝난 뒤

- Windows 확인이 끝나면 Python 코드(`hsm/`)와 `PORTING.md`를 지웁니다. 둘 다 Rust로 옮기는 동안 기준으로 남겨 둔 것입니다.
- 지우기 전에 `hsm/assets`의 자산과, 시험이 Python 코드를 쓰는 곳(`tests/`, `window/tools/grab_python.py`)을 어떻게 할지 먼저 정합니다.
