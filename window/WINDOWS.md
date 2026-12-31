# Windows 판 인계

> 지난 기록임(2026-12-16). Windows 판은 0.6.1부터 맥과 함께 배포하고 있음. 지금의 규칙은 `CLAUDE.md` 의 「빌드 규칙」과 「시험」, 빌드와 묶기 방법은 `window/README.md`, 구조는 `PORTING.md` 를 봄

맥 판은 CI에서 빌드와 묶기까지 통과했고, Windows 판은 CI의 Qt 받기 단계에서 멈춰 아직 빌드하지 못했다. 이 문서는 Windows 컴퓨터에서 이어서 확인할 것을 적는다.

## 지금 상태(2026-12-16)

### CI 시도 2회, 둘 다 Qt 받기에서 멈춤

- 1회(run 49693683631): `jurplel/install-qt-action@v4`(aqtinstall 3.3.0)가 `ERROR : Failed to locate XML data for Qt version '6.12.1'` 로 멈춤
  - Qt 6.12 의 Windows 저장소는 `windows_x86/desktop/qt6_6121/qt6_6121_msvc2022_64/` 처럼 갈래마다 폴더가 나뉨. aqtinstall 3.3.0(지금 최신)은 `qt6_6121/qt6_6121/Updates.xml` 을 찾음
  - 맥(`clang_64`)은 같은 도구로 받아짐
- 2회(run 49694551857): 저장소에서 바로 받는 `window/tools/fetch_qt_windows.py` 로 바꿈. 26번째 줄 `print("받음:", ...)` 에서 `UnicodeEncodeError: 'charmap' codec can't encode characters in position 0-1` 로 멈춤(Windows 콘솔 인코딩 cp1252)
  - 그 단계에 `PYTHONUTF8: "1"` 을 넣어 고쳐 두었으나 다시 돌려 보지 않음
- 그래서 창 빌드(`cmake`), `hsm`(Rust) 빌드, `windeployqt` 묶기는 Windows 에서 한 번도 돌지 않음

### 확인할 것

1. CI를 수동 실행(`gh workflow run build.yml --ref <가지>`)해 Qt 받기가 지나가는지 봄
2. 창 빌드: MSVC 에서 처음 컴파일함. `/utf-8`, `NOMINMAX`, `CREATE_NO_WINDOW`, `AllowSetForegroundWindow` 분기가 있음(`src/backend.cpp`, `src/single.cpp`)
3. `hsm` 빌드: Rust 쪽 Windows 코드도 CI에서 처음 컴파일함. 오류가 나면 `rust/` 담당에게 넘김
4. 묶기(`window/tools/package_windows.ps1`): `windeployqt` 뒤 남는 파일 목록과 크기를 보고, 창이 뜨는지 실제로 켜 봄
   - 뺀 것: styles, imageformats, iconengines, tls, networkinformation, generic, translations, Qt6Svg.dll, opengl32sw.dll, D3Dcompiler_47.dll
   - 넣은 것: MSVC 실행 라이브러리 vcruntime140·vcruntime140_1·msvcp140(개발자 셸의 `VCToolsRedistDir` 에서 복사)
   - 스타일 플러그인을 빼도 Fusion 은 QtWidgets 안에 있어 괜찮을 것으로 보지만 확인하지 않음
5. 실제 화면 확인: 중복 실행 막기, 창을 닫으면 끝나기, 트레이 「앱 종료」의 `quit` 메시지

## 릴리스에 Windows 판 붙이기

- `.github/workflows/build.yml` 맨 위 `RELEASE_WINDOWS` 를 `"true"` 로 바꿈
- `"false"` 이면 태그 빌드에서 Windows zip 은 아티팩트로만 올라가고 맥 릴리스만 나감
- `"true"` 이면 Windows zip 도 릴리스에 붙음
- 어느 쪽이든 맥이나 Windows 의 빌드와 시험이 하나라도 실패하면 릴리스하지 않음

## Windows zip 없는 릴리스를 만난 0.5.0 Windows 판

`hsm/update.py` 와 `hsm/gui.py` 를 읽고 정리함. 실제로 돌려 보지는 않음.

- 오류 창은 뜨지 않음. `parse_release` 가 이 운영체제용 첨부 파일이 없으면 `url` 을 빈 글자로 두고 릴리스를 그대로 돌려줌
- 버전이 더 새로우면 창을 열 때(`_news` → `check_update(False)`)마다 「새 버전 X.Y.Z 이 나왔습니다」 업데이트 창이 뜸
  - 안내 글: 「이 릴리스에는 이 컴퓨터에 맞는 파일이 없습니다.」
  - 단추: 「이 버전 건너뛰기」, 「나중에」, 「릴리스 페이지 열기」(「지금 업데이트」 대신)
- 「이 버전 건너뛰기」를 누르면 자동 확인에서는 그 버전을 더 알리지 않음. 「업데이트 확인」을 직접 누르면 다시 보임
- 트레이에만 떠 있을 때는 알리지 않고 창을 열 때까지 미룸
