# Hossam Site Manager

내 컴퓨터에서 정적(HTML)·Flask·Express 사이트를 띄우고 관리하는 개인용 프로그램입니다. 창을 닫으면 앱은 트레이에 남고 사이트도 계속 열려 있습니다.

## 설치

[릴리스 페이지](https://github.com/leekh4232/hossam-site-manager/releases/latest)에서 내려받습니다.

### 맥

- `hossam-site-manager-macos-arm64.zip`을 풀어 앱을 응용 프로그램 폴더로 옮깁니다. 다른 곳에 두면 자동 업데이트가 안 될 수 있습니다.
- 처음 열 때 맥이 막으면 시스템 설정의 「개인정보 보호 및 보안」에서 「그래도 열기」를 누릅니다.
- Apple 칩(M1 이후) 맥에서만 실행됩니다.

### 윈도우

- `hossam-site-manager-windows-x64.zip`을 풀어 `Hossam Site Manager` 폴더를 원하는 곳에 두고 안에 있는 `Hossam Site Manager.exe`를 실행합니다.
- SmartScreen 창이 뜨면 「추가 정보」를 누른 뒤 「실행」을 누릅니다.
- 윈도우에서는 아직 시험하지 않았습니다.

### 따로 필요한 프로그램

- Flask 사이트: Python 3.11 이상
- Express 사이트: Node 22 이상
- 웹 서버 Caddy는 처음 실행할 때 자동으로 내려받습니다.

## 관리 창

- **사이트 추가**: 폴더와 종류를 고르면 빈 포트를 찾아 바로 엽니다.
- **재시작**: 코드를 바꾼 뒤에 누릅니다. 패키지 목록이 바뀌었으면 이때 새로 설치합니다.
- **저장하면 자동 재시작**: Flask와 Express 사이트의 설정에서 켭니다. 코드 파일을 저장하면 1~2초 뒤 사이트를 다시 시작합니다. 자세한 조건은 「앱 조건」에 있습니다.
- **로그**: 새 기록이 저절로 이어집니다. 위로 올려 읽는 동안에는 화면이 움직이지 않습니다. 찾기는 최근 기록부터 위로 찾습니다.
- **VS Code로 열기 · Claude Code로 열기**: 사이트 폴더를 VS Code로 열거나, 새 터미널 창에서 그 폴더로 들어가 `claude`를 실행합니다. 두 프로그램은 미리 설치해 두어야 합니다.
- **QR 코드**: 휴대폰으로 사이트를 여는 QR 코드를 보여 줍니다. HTTPS에 CA 인증서를 등록했으면 인증서를 내려받는 QR 코드도 함께 나옵니다. 설정에서 「다른 기기 접속」을 켜야 쓸 수 있습니다.
- **로그인할 때 자동 시작**: 컴퓨터에 로그인하면 사이트가 저절로 열리고 앱이 트레이에 뜹니다. 이때 관리 창은 열리지 않습니다.
- **모두 끄고 닫기**: 관리자와 모든 사이트를 끕니다.

## 트레이 아이콘

맥은 화면 위 메뉴 막대, 윈도우는 작업 표시줄 오른쪽에 아이콘이 있습니다. 아이콘을 마우스 오른쪽 단추로 누르면 메뉴가 열립니다. 왼쪽 단추로 누르면 맥은 같은 메뉴가, 윈도우는 관리 창이 열립니다.

- **관리 창 열기**: 닫아 둔 관리 창을 다시 엽니다.
- **사이트 이름**: 사이트마다 브라우저로 열기, 재시작, 중지, 시작, VS Code로 열기, Claude Code로 열기를 고릅니다.
- **앱 종료**: 트레이 아이콘만 없앱니다. 사이트는 계속 열려 있습니다. 문제 알림은 오지 않습니다.
- **모두 끄고 종료**: 관리자와 모든 사이트를 끄고 앱도 끝냅니다.

사이트에 문제가 생기면 아이콘에 빨간 점이 붙고 알림이 한 번 뜹니다. 관리 창을 보고 있을 때는 알림을 띄우지 않습니다. 맥에서 알림이 보이지 않으면 시스템 설정의 「알림」에서 Hossam Site Manager를 허용합니다.

## 자동 업데이트

창을 열 때마다 새 버전이 있는지 확인합니다. 「지금 업데이트」를 누르면 새 버전을 받아 프로그램을 바꾸고 다시 엽니다. 그동안 사이트가 잠시 끊깁니다. 교체에 실패하면 원래 버전으로 되돌립니다.

## AI 연결

Claude Code와 Codex가 사이트를 추가·수정·시작·중지·삭제하고 로그를 볼 수 있습니다. 비밀번호 보호는 관리 창에서만 바꿉니다.

```bash
claude mcp add --scope user hsm -- "/Applications/Hossam Site Manager.app/Contents/MacOS/hsm" mcp
```

```bash
codex mcp add hsm -- "/Applications/Hossam Site Manager.app/Contents/MacOS/hsm" mcp
```

윈도우에서는 따옴표 안의 경로를 프로그램 폴더에 있는 `hsm.exe`로 바꿉니다.

## 명령

위 경로의 `hsm`을 터미널에서 실행하면 창 없이도 관리할 수 있습니다. `hsm help`에 모든 명령과 설정 항목이 나옵니다.

## 앱 조건

- 환경 변수 `HOST`와 `PORT`로 열어야 합니다. Flask는 관리자가 waitress로 띄우므로 따로 할 일이 없습니다.
- 시작한 뒤 30초 안에 응답해야 합니다. `/healthz` 주소로 확인합니다. 이 주소가 없어도 괜찮습니다.
- 파일을 저장할 폴더는 `DATA_DIR`, 비밀 파일을 둘 폴더는 `SECRETS_DIR`로 받습니다.
- Express는 사이트 폴더에서 `npm ci`를 실행하므로 그 폴더의 `node_modules`가 새로 설치됩니다.
- 자동 재시작은 `.py`, `.js`, `.mjs`, `.cjs`, `.ts`, HTML과 템플릿 파일, `requirements.txt`, `package.json`, `.env`만 봅니다. 앱이 이런 파일을 스스로 만든다면 `DATA_DIR` 폴더에 저장해야 거듭 다시 시작하지 않습니다.

## 데이터 폴더

맥은 `~/Library/Application Support/hossam-site-manager`, 윈도우는 `%APPDATA%\hossam-site-manager`입니다.

- `sites.json`: 사이트 설정입니다. 비밀번호는 해시로만 저장합니다.
- `secrets/<이름>`: 앱의 비밀 파일입니다. 사이트를 삭제해도 남습니다.
- `config.json`: 없어도 됩니다. `{"port": 4480, "python": "<절대 경로>", "node": "<절대 경로>"}`로 관리자 포트와 실행 파일을 바꿉니다.

## 개발

```bash
python3 -m venv .venv && .venv/bin/pip install -e ".[dev]"
```

```bash
.venv/bin/hsm
```

```bash
.venv/bin/python -m pytest
```

실행 파일은 `.venv/bin/pyinstaller --noconfirm hsm.spec`으로 만듭니다. 새 버전을 내려면 `hsm/__init__.py`의 버전을 올려 커밋하고 같은 번호의 태그(`v0.2.0`)를 push합니다. GitHub가 맥용과 윈도우용을 만들어 릴리스에 붙입니다.
