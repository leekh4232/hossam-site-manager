# Hossam Site Manager

내 컴퓨터에서 정적(HTML)·Flask·Express·Hono·PHP 사이트를 띄우고 관리하는 개인용 프로그램입니다. 직접 설치한 Apache의 설정과 가상 호스트, PHP 확장도 화면에서 다룹니다. 창을 닫으면 앱은 트레이에 남고 사이트도 계속 열려 있습니다.

## 0.6.0에서 달라진 것

컴퓨터 부담을 줄이려고 프로그램의 짜임을 바꿨습니다. Python과 PySide6로 만들던 앱을 두 프로그램으로 나눴습니다.

- **`hsm`**: Rust로 만든 프로그램입니다. 사이트 관리, 명령, MCP, 트레이 아이콘을 맡고 늘 떠 있는 것은 이 프로그램 하나입니다.
- **관리 창**: C++ Qt Widgets로 만들었습니다. 열 때만 뜨고 닫으면 끝납니다.

기능과 화면은 0.5.0과 같습니다. 두 판의 화면을 화소 단위로 비교해 맞췄습니다. 데이터 폴더와 설정 형식도 그대로라 0.5.0에서 쓰던 사이트 목록과 설정을 그대로 이어 씁니다.

| 항목 | 0.5.0 | 0.6.0 |
| --- | --- | --- |
| 창을 닫고 트레이만 있을 때 메모리 | 약 91MB(트레이 화면 프로세스 56MB + 관리자 35MB) | 15MB(프로세스 하나) |
| 창을 열었을 때 창 프로세스 메모리 | 82MB(최대 86MB) | 53MB(최대 56MB) |
| 앱 크기(풀었을 때) | 83MB | 26MB |
| 내려받는 파일(맥 zip) | 34.1MB | 11.2MB |

메모리는 Apple 칩 맥에서 macOS가 알려 주는 사용량(`footprint`의 phys_footprint, 최대치는 `peak memory footprint`)으로 쟀습니다. 사이트가 띄운 Caddy, Python, Node 프로세스는 넣지 않았습니다. 트레이만 있을 때 값은 0.5.0은 사이트 없이, 0.6.0은 정적 사이트 3개를 띄운 채로 재서 0.6.0에 불리한 조건입니다.

## AI로 쓰기

Claude Code나 Codex에 말로 부탁하면 AI가 이 앱으로 사이트와 Apache, PHP 설정을 대신 다룹니다. 예를 들어 이렇게 부탁합니다.

- 「이 폴더를 Flask 사이트로 등록하고 열어 줘」
- 「shop.localhost 가상 호스트를 만들고 PHP 업로드 한도를 200MB로 올려 줘」
- 「chat이 왜 멈췄는지 로그를 봐 줘」

### 소통 방식

- **MCP**: AI 프로그램이 다른 프로그램의 기능을 불러 쓰는 연결 규격입니다. 한 번 연결해 두면 Claude Code와 Codex가 `hsm mcp`로 이 앱의 도구 18개를 부르고 결과를 받습니다. 관리 창의 「MCP 등록」 버튼으로 연결합니다. 자세한 내용은 [AI 연결](#ai-연결)에 있습니다.
- **명령줄**: AI가 터미널에서 `hsm` 명령을 실행해도 같은 일을 할 수 있습니다. 실행 방법은 [명령](#명령)에 있습니다.

### AI 사용량 비교

> **실제로 측정한 값이 아니라 Claude Code가 추정한 값입니다. 작업과 모델, 대화 길이에 따라 달라집니다.**

| 작업 | AI에게 직접 시킬 때 | 이 앱을 쓰게 할 때 | 예상 감소율 |
| --- | --- | --- | --- |
| Apache 가상 호스트와 PHP 설정 바꾸기 | 설정 파일을 찾아 읽고 고친 뒤 검사 오류를 보며 다시 고침 | 현재 설정을 보고 바꿀 값만 보냄. 문법 검사와 되돌리기는 앱이 맡음 | 50~75% |
| Flask·Express·Hono 사이트 등록, 실행, 로그로 오류 확인 | 패키지 설치, 포트 찾기, 실행 명령, 로그 위치를 하나씩 챙김 | 폴더와 종류를 보내 등록하고 상태와 로그만 확인함 | 30~60% |
| 이미 등록된 사이트 하나 켜고 끄기 | 명령 한두 번으로 끝남 | 도구 한 번 부르고 결과 확인 | 거의 줄지 않음 |

감소율은 그 작업을 하며 AI가 새로 읽고 쓰는 토큰(AI가 글을 나눠 세는 단위)을 기준으로 잡았습니다. 요금이나 구독 한도가 같은 비율로 줄어든다는 뜻은 아닙니다.

AI는 도구 설명을 읽는 데도 토큰을 씁니다. 짧은 일 하나만 시킬 때는 이득이 적습니다.

## 설치

[릴리스 페이지](https://github.com/leekh4232/hossam-site-manager/releases/latest)에서 내려받습니다.

### 맥

- `hossam-site-manager-macos-arm64.zip`을 풀어 앱을 응용 프로그램 폴더로 옮깁니다. 다른 곳에 두면 자동 업데이트가 안 될 수 있습니다.
- 처음 열 때 맥이 막으면 시스템 설정의 「개인정보 보호 및 보안」에서 「그래도 열기」를 누릅니다.
- Apple 칩(M1 이후) 맥에서만 실행됩니다.

### 윈도우

- 0.6.1부터 윈도우용도 맥과 같은 Rust·Qt 판으로 나옵니다.
- `hossam-site-manager-windows-x64.zip`을 풀어 `Hossam Site Manager` 폴더를 원하는 곳에 두고 안에 있는 `Hossam Site Manager.exe`를 실행합니다.
- SmartScreen 창이 뜨면 「추가 정보」를 누른 뒤 「실행」을 누릅니다.
- 윈도우 11 x64에서 시험했습니다. 처음 실행하면 트레이 아이콘이 작업 표시줄의 숨겨진 아이콘(^) 안에 들어갑니다.

### 따로 필요한 프로그램

- Flask 사이트: Python 3.11 이상
- Express·Hono 사이트: Node 22 이상. Hono에서 `.ts` 파일을 바로 실행하려면 22.18 이상(23 버전은 23.6 이상)
- PHP 사이트와 Apache 관리: 직접 설치한 Apache와 PHP. 맥에서는 `brew install httpd php`로 설치합니다.
- 웹 서버 Caddy는 처음 실행할 때 자동으로 내려받습니다.

## 관리 창

- **사이트 추가**: 폴더와 종류를 고르면 빈 포트를 찾아 바로 엽니다. 폴더를 창에 끌어다 놓으면 이름, 종류, 진입점이 미리 채워집니다. 짐작한 값이므로 저장하기 전에 확인합니다.
- **재시작**: 코드를 바꾼 뒤에 누릅니다. 패키지 목록이 바뀌었으면 이때 새로 설치합니다.
- **저장하면 자동 재시작**: Flask, Express, Hono 사이트의 설정에서 켭니다. 코드 파일을 저장하면 1~2초 뒤 사이트를 다시 시작합니다. 자세한 조건은 「앱 조건」에 있습니다.
- **로그**: 새 기록이 저절로 이어집니다. 위로 올려 읽는 동안에는 화면이 움직이지 않습니다. 찾기는 최근 기록부터 위로 찾습니다.
- **VS Code로 열기**: 사이트 폴더를 VS Code로 엽니다. VS Code를 미리 설치해 두어야 합니다.
- **Claude Desktop으로 열기 · ChatGPT로 열기**: 데스크톱 앱이 열리고 사이트 폴더를 작업 폴더로 한 새 작업이 준비됩니다. 앱이 설치되어 있지 않으면 버튼을 누를 수 없습니다. 앱을 설치하면 몇 초 뒤 버튼이 켜집니다. Claude Desktop은 링크로 받은 폴더를 쓸지 매번 확인 창으로 묻습니다.
- **Claude에게 맡기기**: 문제 있는 사이트에만 나옵니다. 새 터미널 창에서 Claude Code가 오류 로그를 읽고 원인을 찾아 고치도록 부탁하는 말과 함께 열립니다. 고친 뒤에는 「재시작」을 누릅니다. 자동 재시작을 켠 사이트는 저절로 다시 뜹니다.
- **QR 코드**: 휴대폰으로 사이트를 여는 QR 코드를 보여 줍니다. HTTPS에 CA 인증서를 등록했으면 인증서를 내려받는 QR 코드도 함께 나옵니다. 설정에서 「다른 기기 접속」을 켜야 쓸 수 있습니다.
- **로그인할 때 자동 시작**: 컴퓨터에 로그인하면 사이트가 저절로 열리고 앱이 트레이에 뜹니다. 이때 관리 창은 열리지 않습니다.
- **모두 끄고 닫기**: 관리자와 모든 사이트를 끕니다.
- **MCP 등록**: 이 컴퓨터의 Claude Code와 Codex에 이 앱의 MCP 서버를 등록합니다. [AI 연결](#ai-연결)을 봅니다.
- **불편한 점 보내기**: 제목과 내용을 적어 보내면 이 저장소에 공개 이슈로 등록됩니다. 처음 보낼 때 브라우저에서 GitHub에 로그인합니다. 적은 글 말고는 앱 버전과 운영체제만 함께 보내며 사이트 이름, 경로, 도메인은 붙이지 않습니다. 로그인 정보는 macOS 키체인이나 Windows 자격 증명 관리자에만 보관합니다.

## Apache와 PHP

설정 파일을 직접 편집하지 않아도 됩니다. 가상 호스트는 관리 창의 사이트 목록에 함께 나오고, 나머지는 「Apache · PHP 설정」을 누르면 열립니다.

- **가상 호스트**: 관리 창의 「가상 호스트 추가」로 만들고 목록의 「설정」에서 바꾸거나 지웁니다. 도메인마다 문서 폴더, 포트, HTTPS, `.htaccess` 사용을 정합니다. 직접 만들어 둔 가상 호스트도 목록에 나오고, 화면에서 바꾼 항목만 고칩니다. 이 컴퓨터가 모르는 도메인이면 hosts 파일에 더할지 묻습니다(맥). `이름.localhost`는 바로 열립니다.
- **서버 설정**: 여는 포트, 서버 이름, 기본 문서 폴더, 첫 페이지 파일을 바꿉니다.
- **모듈**: 체크로 켜고 끕니다.
- **PHP 설정**: 메모리, 올릴 파일 크기, 시간대 등을 바꿉니다. 원래 `php.ini`는 그대로 두고 추가 설정 폴더의 `zz-hsm.ini`에 적습니다. 이 폴더를 함께 쓰는 터미널의 `php`에도 적용됩니다.
- **PHP 확장**: 이름을 적으면 PECL로 설치하고 켭니다. 몇 분 걸릴 수 있습니다. 확장에 따라 라이브러리를 먼저 설치해야 합니다(예: imagick은 `brew install imagemagick`). 윈도우에서는 설치는 안 되고 켜고 끄기만 됩니다.

저장할 때마다 원래 파일을 보관하고 Apache의 문법 검사를 거칩니다. 검사에 걸리거나 Apache가 꺼지면 원래대로 되돌립니다. 보관한 파일은 데이터 폴더의 `apache/backup`에 최근 20번까지 있습니다.

가상 호스트나 PHP 사이트를 처음 추가하면 `httpd.conf` 끝에 데이터 폴더의 설정을 읽는 `IncludeOptional` 한 줄이 들어갑니다.

Apache는 Homebrew 위치에서 찾습니다. 다른 곳에 설치했으면 `config.json`의 `httpd`와 `httpdConf`에 실행 파일과 설정 파일의 절대 경로를 적습니다. 맥에 들어 있는 Apache(`/usr/sbin/httpd`)는 관리자 권한이 필요해 다루지 않습니다.

## 트레이 아이콘

맥은 화면 위 메뉴 막대, 윈도우는 작업 표시줄 오른쪽에 아이콘이 있습니다. 아이콘을 마우스 오른쪽 단추로 누르면 메뉴가 열립니다. 왼쪽 단추로 누르면 맥은 같은 메뉴가, 윈도우는 관리 창이 열립니다.

- **관리 창 열기**: 닫아 둔 관리 창을 다시 엽니다.
- **사이트 이름**: 사이트마다 브라우저로 열기, 재시작, 중지, 시작, VS Code로 열기, Claude Desktop으로 열기, ChatGPT로 열기를 고릅니다. 설치되어 있지 않은 데스크톱 앱은 흐리게 나옵니다.
- **앱 종료**: 트레이 아이콘만 없앱니다. 사이트는 계속 열려 있습니다. 문제 알림은 오지 않습니다.
- **모두 끄고 종료**: 관리자와 모든 사이트를 끄고 앱도 끝냅니다.

사이트에 문제가 생기면 아이콘에 빨간 점이 붙고 알림이 한 번 뜹니다. 사이트를 돌리는 관리자가 꺼졌을 때도 알리며, 알림이나 관리 창의 「다시 켜기」를 누르면 다시 켭니다. 관리 창을 보고 있을 때는 알림을 띄우지 않습니다. 맥에서 알림이 보이지 않으면 시스템 설정의 「알림」에서 Hossam Site Manager를 허용합니다.

## 자동 업데이트

창을 열 때마다 새 버전이 있는지 확인합니다. 「지금 업데이트」를 누르면 새 버전을 받아 프로그램을 바꾸고 다시 엽니다. 그동안 사이트가 잠시 끊깁니다. 교체에 실패하면 원래 버전으로 되돌립니다.

## AI 연결

관리 창 아래쪽의 「MCP 등록」을 누르고 등록할 프로그램을 골라 「등록」을 누릅니다. 사이트의 비밀번호 보호는 AI가 바꿀 수 없고 관리 창에서만 바꿉니다.

- 이 컴퓨터에 설치된 Claude Code와 Codex를 찾아 체크 상자로 보여 줍니다. 설치되어 있지 않은 프로그램은 흐리게 나오며, 설치한 뒤 창을 다시 열면 고를 수 있습니다.
- 각 프로그램의 명령(`claude mcp add --scope user`, `codex mcp add`)으로 사용자 범위에 `hsm`이라는 이름으로 등록합니다. 설정 파일의 다른 항목은 건드리지 않습니다.
- 등록하는 명령은 지금 실행 중인 앱 안의 `hsm` 실행 파일과 `mcp`입니다. 앱을 다른 폴더로 옮겼으면 다시 등록합니다.
- 같은 이름이 이미 있으면 상태를 보여 줍니다. 같은 명령이면 「이미 등록됨」으로 넘어가고, 다른 명령이면 바꿀지 먼저 묻습니다.
- 결과는 프로그램마다 성공과 실패, 오류 한 줄로 나옵니다.
- 소스로 실행 중일 때는 등록하지 않습니다. 설치한 앱에서 등록합니다.

등록한 뒤에는 이미 열려 있는 Claude Code와 Codex를 새로 시작해야 `hsm` 도구가 보입니다. Claude Code는 새 세션에서 `/mcp`로, Codex는 `codex mcp list`로 등록을 확인합니다. Codex 데스크톱 앱과 VS Code 확장도 같은 설정(`~/.codex/config.toml`)을 읽으므로 다시 시작합니다.

터미널에서 직접 등록하려면 쓰는 AI 프로그램에 맞는 명령을 한 번 실행합니다.

Claude Code:

```bash
claude mcp add --scope user hsm -- "/Applications/Hossam Site Manager.app/Contents/MacOS/hsm" mcp
```

Codex:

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
- Express와 Hono는 사이트 폴더에서 `npm ci`(`package-lock.json`이 없으면 `npm install`)를 실행하므로 그 폴더의 `node_modules`가 새로 설치됩니다.
- 자동 재시작은 `.py`, `.js`, `.mjs`, `.cjs`, `.ts`, HTML과 템플릿 파일, `requirements.txt`, `package.json`, `.env`만 봅니다. 앱이 이런 파일을 스스로 만든다면 `DATA_DIR` 폴더에 저장해야 거듭 다시 시작하지 않습니다.

PHP 사이트는 직접 설치한 Apache가 이 컴퓨터 안에서만 여는 포트로 실행하고, 앞에서 Caddy가 받아 넘깁니다. 코드를 바꾸면 재시작 없이 반영됩니다. 환경 변수는 `$_SERVER`로 읽습니다.

### Hono 사이트

Node.js용 어댑터 `@hono/node-server`로 서버를 여는 파일을 진입점으로 고릅니다. Bun, Deno, Cloudflare Workers용 앱은 실행하지 않습니다. 사이트 폴더에 두 패키지가 있어야 하며, 없으면 설치할 패키지를 사이트 상태와 로그에 보여 줍니다.

```bash
npm install hono @hono/node-server
```

진입 파일에서 `HOST`와 `PORT`를 읽어 `serve()`에 넘깁니다. 아래 코드는 `.js`와 `.ts`에서 똑같이 씁니다. `import`를 쓰므로 `package.json`에 `"type": "module"`을 적습니다.

```ts
import { serve } from '@hono/node-server'
import { Hono } from 'hono'

const app = new Hono()
app.get('/', (c) => c.text('Hello Hono!'))

serve({
  fetch: app.fetch,
  hostname: process.env.HOST,
  port: Number(process.env.PORT || 3000),
})
```

TypeScript 프로젝트는 두 방법으로 실행합니다.

- **빌드한 `.js` 고르기(권장)**: 사이트 폴더에서 `npm run build`를 실행하고 진입점에 `dist/index.js`를 적습니다. 진입점을 비우면 이 파일을 씁니다. 앱이 빌드를 대신 하지 않으므로 코드를 바꾸면 다시 빌드한 뒤 재시작합니다.
- **`.ts` 바로 고르기**: Node 22.18 이상(23 버전은 23.6 이상)이 타입만 지우고 실행합니다. 다른 파일은 `./app.ts`처럼 실제 확장자로 import해야 합니다. `enum`처럼 변환이 필요한 문법, `tsconfig.json`의 `paths`, `.tsx`는 쓸 수 없습니다. Hono 공식 템플릿은 `./app.js`로 import하므로 빌드해서 씁니다.

## 데이터 폴더

맥은 `~/Library/Application Support/hossam-site-manager`, 윈도우는 `%APPDATA%\hossam-site-manager`입니다.

- `sites.json`: 사이트 설정입니다. 비밀번호는 해시로만 저장합니다.
- `secrets/<이름>`: 앱의 비밀 파일입니다. 사이트를 삭제해도 남습니다.
- `feedback-draft.json`: 「불편한 점 보내기」에서 쓰던 글입니다. 등록하면 지웁니다.
- `config.json`: 없어도 됩니다. `{"port": 4480, "python": "<절대 경로>", "node": "<절대 경로>"}`로 관리자 포트와 실행 파일을 바꿉니다.

## 개발

`rust/`에는 관리자, 명령, MCP, 트레이를 맡는 Rust 프로그램 `hsm`이 있고, `window/`에는 C++ Qt Widgets로 만든 관리 창이 있습니다. 둘을 따로 빌드한 뒤 앱 하나로 묶습니다. 아래는 맥 기준입니다.

Rust stable, CMake 3.21 이상, Qt 6.12.1이 필요합니다. Qt 설치 방법은 `window/README.md`에 있습니다.

```bash
cargo build --release --manifest-path rust/Cargo.toml
cmake -S window -B build/window -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_PREFIX_PATH=$HOME/Qt/6.12.1/macos
cmake --build build/window
window/tools/package_mac.sh $HOME/Qt/6.12.1/macos "build/window/Hossam Site Manager.app" rust/target/release/hsm
```

마지막 명령이 `dist` 폴더에 앱을 묶고, 명령을 실행한 폴더에 릴리스용 zip을 만듭니다.

```bash
cargo test --release --manifest-path rust/Cargo.toml
```

관리 창의 자동 시험을 돌리는 방법은 `window/README.md`의 「자동 시험」에 있습니다.

버전은 `hsm/__init__.py`의 `__version__` 한 곳에서 정하고 관리 창이 이 값을 읽습니다. `rust/hsm/Cargo.toml`의 `version`도 같은 번호로 맞춥니다. 태그 빌드가 두 값이 태그와 같은지 확인합니다.

새 버전을 내려면 두 파일의 버전을 올려 메시지에 `build`가 든 커밋을 만들고 같은 번호의 태그(`v0.6.0`)를 붙여 push합니다. GitHub가 같은 묶기 스크립트로 맥용과 윈도우용을 만들어 릴리스에 붙입니다. 윈도우용을 빼려면 `.github/workflows/build.yml` 맨 위의 `RELEASE_WINDOWS`를 `"false"`로 바꿉니다.

GitHub Actions는 push한 커밋 메시지에 `build`가 있을 때만 맥·윈도우를 빌드합니다. 대소문자를 가리지 않는 부분 일치라 `build.yml`, `rebuild`처럼 `build`가 든 낱말도 빌드를 부릅니다. 그 커밋에 `v*` 태그도 붙여 push하면 시험을 돌리고 릴리스까지 하며, `build`가 없는 커밋은 태그가 있어도 빌드하지 않습니다. 릴리스 때는 브랜치와 태그를 `git push --atomic origin main v0.6.1`처럼 한 번에 push해야 빌드가 한 번만 돕니다. 자세한 규칙은 `CLAUDE.md`에 있습니다.

태그 없이 빌드만 확인하려면 GitHub Actions 화면에서 build를 수동으로 실행해도 됩니다. 수동 실행은 커밋 메시지와 상관없이 빌드합니다. 「시험도 돌림」을 켜면 Python과 Rust 시험을 함께 돌리고, 「맥만 빌드함」을 켜면 윈도우 빌드를 뺍니다.

## 라이선스

무료로 배포하는 오픈소스 프로그램입니다. 소스 코드에는 [GNU AGPL-3.0](LICENSE) 라이선스를 적용합니다.

앱에는 Qt(LGPL-3.0), QR Code generator(MIT)와 MIT·Apache-2.0·BSD·Zlib 계열의 Rust 라이브러리가 함께 들어 있으며 각각의 라이선스를 따릅니다.
