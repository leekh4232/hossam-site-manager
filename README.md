# 말랑말랑 Site Manager

내 컴퓨터에서 정적(HTML)·Flask·Express·Hono·PHP 사이트를 띄우고 관리하는 개인용 프로그램입니다. 직접 설치한 Apache의 설정과 가상 호스트, PHP 확장도 화면에서 다룹니다. 창을 닫으면 앱은 트레이에 남고 사이트도 계속 열려 있습니다.

그림을 보며 따라 하는 사용법은 https://hossam.kr/apps/mallang-site-manager/manual.html 에 있습니다.

## 0.6.0에서 달라진 것

컴퓨터 부담을 줄이려고 프로그램의 짜임을 바꿨습니다. Python과 PySide6로 만들던 앱을 두 프로그램으로 나눴습니다.

- **`mallang-site-manager`**: Rust로 만든 프로그램입니다. 사이트 관리, 명령, MCP, 트레이 아이콘을 맡고 늘 떠 있는 것은 이 프로그램 하나입니다.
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

Claude Code나 Codex에 말로 부탁하면 AI가 이 앱으로 사이트와 Apache, PHP 설정을 대신 다룹니다. HTTPS 인증서도 만들기부터 치우기까지 모두 맡길 수 있습니다. 예를 들어 이렇게 부탁합니다.

- 「이 폴더를 Flask 사이트로 등록하고 열어 줘」
- 「shop.localhost 가상 호스트를 만들고 PHP 업로드 한도를 200MB로 올려 줘」
- 「chat이 왜 멈췄는지 로그를 봐 줘」
- 「CA를 만들고 localhost와 이 컴퓨터 IP가 든 인증서를 발급해 blog 사이트에 적용해 줘」

### 소통 방식

- **MCP**: AI 프로그램이 다른 프로그램의 기능을 불러 쓰는 연결 규격입니다. 한 번 연결해 두면 Claude Code와 Codex가 `mallang-site-manager mcp`로 이 앱의 도구 26개를 부르고 결과를 받습니다. 관리 창의 「MCP 등록」 버튼으로 연결합니다. 자세한 내용은 [AI 연결](#ai-연결)에 있습니다.
- **명령줄**: AI가 터미널에서 `mallang-site-manager` 명령을 실행해도 같은 일을 할 수 있습니다. 실행 방법은 [명령](#명령)에 있습니다.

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

### Homebrew로 설치

맥에서 권장하는 방법임. [Homebrew](https://brew.sh/)가 없으면 터미널에서 아래 명령으로 먼저 설치하고, 끝에 나오는 「Next steps」의 명령까지 실행함

```sh
/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
```

이어서 앱을 설치함. 서명이 없는 앱이라 처음 열기 전에 둘째 명령을 한 번 실행함. 이 명령은 macOS의 확인 절차를 건너뛰므로 이 방법으로 받은 앱에만 써야 함

```sh
brew install --cask leekh4232/tap/mallang-site-manager
xattr -dr com.apple.quarantine /Applications/mallang-site-manager.app
```

직접 받은 앱이 「응용 프로그램」 폴더에 있으면 설치가 멈춤. 앱을 끝내고 휴지통으로 옮긴 뒤 다시 설치함. 설정은 남음

### Scoop으로 설치

윈도우에서 권장하는 방법임. [Scoop](https://scoop.sh/)이 없으면 PowerShell을 관리자 권한이 아닌 보통 창으로 열어 먼저 설치함. 첫 줄은 내 계정에서 설치 스크립트를 실행할 수 있게 하는 설정이며, 물으면 `Y`를 입력함

```powershell
Set-ExecutionPolicy -ExecutionPolicy RemoteSigned -Scope CurrentUser
Invoke-RestMethod -Uri https://get.scoop.sh | Invoke-Expression
```

이어서 앱 목록을 추가하고 앱을 설치함. 목록을 받을 때 Git이 필요하며, 이미 있으면 첫 줄은 건너뜀. 설치한 앱은 시작 메뉴의 「Scoop Apps」에서 엶

```powershell
scoop install git
scoop bucket add hossam https://github.com/leekh4232/scoop-bucket
scoop install hossam/mallang-site-manager
```

직접 받은 앱을 쓰고 있었다면 앱을 끝내고 Scoop으로 설치한 뒤 이전 파일을 지움. 설정은 그대로 이어짐. 자동 시작과 AI(MCP) 등록은 새 앱에서 다시 함

### 업데이트와 삭제

- 맥 업데이트: 앱 안의 자동 업데이트
- 맥 삭제: `brew uninstall --cask mallang-site-manager`
- 윈도우에서 앱 끝내기: 창을 닫아도 트레이에 남으므로 트레이 아이콘을 오른쪽 클릭해 「모두 끄고 종료」 선택. 켜져 있으면 Scoop의 업데이트와 삭제가 멈춤
- 윈도우 업데이트: 앱을 완전히 끝낸 뒤 `scoop update`, `scoop update mallang-site-manager` 실행. Scoop으로 설치한 앱은 앱 안에서 새 버전만 알리고 자동으로 바꾸지 않음
- 윈도우 삭제: `scoop uninstall mallang-site-manager`

지우기 전에 자동 시작과 AI(MCP) 등록을 끄고 앱을 끝냄. 설정은 지워지지 않음

### 맥에서 직접 내려받기

[릴리스 페이지](https://github.com/leekh4232/mallang-site-manager/releases/latest)에서 내려받습니다.

- `mallang-site-manager-macos-arm64.zip`을 풀어 앱을 응용 프로그램 폴더로 옮깁니다. 다른 곳에 두면 자동 업데이트가 안 될 수 있습니다.
- 처음 열 때 맥이 막으면 시스템 설정의 「개인정보 보호 및 보안」에서 「그래도 열기」를 누릅니다.
- Apple 칩(M1 이후) 맥에서만 실행됩니다.

### 윈도우에서 직접 내려받기

- 0.6.1부터 윈도우용도 맥과 같은 Rust·Qt 판으로 나옵니다.
- `mallang-site-manager-windows-x64.zip`을 풀어 `mallang-site-manager` 폴더를 원하는 곳에 두고 안에 있는 `mallang-site-manager-window.exe`를 실행합니다.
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
- **인증서**: CA와 사이트 인증서를 만들어 브라우저 보안 경고를 없앱니다. [HTTPS 인증서](#https-인증서)를 봅니다.
- **로그인할 때 자동 시작**: 컴퓨터에 로그인하면 사이트가 저절로 열리고 앱이 트레이에 뜹니다. 이때 관리 창은 열리지 않습니다.
- **모두 끄고 닫기**: 관리자와 모든 사이트를 끕니다. 「로그인할 때 자동 시작」을 켜 두었으면 다음 로그인 때 다시 열립니다.
- **MCP 등록**: 이 컴퓨터의 Claude Code와 Codex에 이 앱의 MCP 서버를 등록합니다. [AI 연결](#ai-연결)을 봅니다.
- **불편한 점 보내기**: 제목과 내용을 적어 보내면 이 저장소에 공개 이슈로 등록됩니다. 처음 보낼 때 브라우저에서 GitHub에 로그인합니다. 적은 글 말고는 앱 버전과 운영체제만 함께 보내며 사이트 이름, 경로, 도메인은 붙이지 않습니다. 로그인 정보는 macOS 키체인이나 Windows 자격 증명 관리자에만 보관합니다.

## HTTPS 인증서

도메인 없이 IP로 여는 사이트도 브라우저 보안 경고 없이 HTTPS로 엽니다. 관리 창 위쪽의 「인증서」를 누르고 차례로 합니다.

1. **CA 만들기**: 인증서에 서명할 뿌리 인증서를 한 번 만듭니다. 이미 있으면 「이미 있는 CA 가져오기」로 인증서와 키 파일을 고릅니다. 암호 없는 PEM 형식의 RSA(2048비트 이상), P-256, P-384 키를 받습니다. 가져온 파일은 복사하거나 고치지 않고 위치만 기억합니다.
2. **인증서 발급**: 이름, 저장 폴더, 접속할 이름과 IP를 정합니다. `localhost`, `127.0.0.1`, 이 컴퓨터의 지금 IP가 미리 채워집니다. 「지금 공유기 대역 모두 넣기」를 켜면 IP가 바뀌어도 같은 인증서를 씁니다. 유효 기간은 825일까지입니다. macOS가 더 긴 인증서를 거부합니다.
3. **이 컴퓨터가 CA를 신뢰하게 등록**: 「신뢰 등록」을 누르고 운영체제가 묻는 암호나 확인에 답합니다. 현재 사용자에게만 등록합니다(맥은 로그인 키체인, 윈도우는 현재 사용자의 신뢰할 수 있는 루트 인증 기관). 끝나면 브라우저를 완전히 껐다가 다시 엽니다. 「신뢰 해제」로 되돌립니다.
4. **사이트에 적용**: 사이트와 인증서를 고르고 「적용」을 누릅니다. 사이트의 「설정」에서 발급한 인증서를 고르거나 파일을 직접 골라도 됩니다. 「다른 기기 접속도 켜기」는 갤럭시 탭에서 열 사이트만 켭니다.
5. **휴대폰·태블릿에 CA 설치**: 「QR 코드」의 첫 번째 코드로 CA 인증서를 받아 기기 설정에서 「CA 인증서」로 설치하고, 두 번째 코드로 사이트를 엽니다.

사이트를 여는 기기마다 CA를 신뢰하도록 등록해야 경고가 뜨지 않습니다. 컴퓨터 두 대에서 같은 CA를 쓰려면 CA 인증서(`.crt`)와 키(`.key`) 파일을 다른 컴퓨터로 복사하고, 그 컴퓨터의 앱에서 가져온 뒤 3번을 합니다.

- 사이트 목록에 인증서 만료일이 나옵니다. 만료까지 30일이 남지 않았거나, 다른 기기 접속을 켠 사이트의 인증서에 지금 IP가 없으면 알립니다.
- 키 파일은 본인만 읽는 권한으로 만듭니다. QR 코드로 내려받는 것은 공개 CA 인증서뿐입니다. CA 키를 가진 사람은 이 CA를 신뢰하는 기기에서 아무 사이트로나 위장할 수 있으므로 다른 사람에게 넘기지 않습니다.
- 관리 창은 같은 이름의 파일이 있으면 덮어쓰지 않습니다. 「목록에서 빼기」는 파일을 지우지 않습니다.

### AI와 명령으로 인증서 다루기

이 앱은 개인이 개발하고 시험할 때 쓰는 서버를 전제로 합니다. 실제 서비스 운영에는 쓰지 않습니다. 그래서 AI(MCP)와 명령줄에 인증서 작업을 모두 열어 두었고, 관리 창에서 다시 확인하거나 따로 허용하는 단계가 없습니다. 0.12.0부터 있습니다.

| 도구 | 하는 일 | 항목(*는 필수) |
| --- | --- | --- |
| `certs` | CA와 인증서의 경로, 만료일, 신뢰 상태 보기 | 없음 |
| `ca_create` | CA 만들기 | `name`*, `dir`* |
| `ca_add` | 이미 있는 CA 가져오기 | `cert`*, `key`* |
| `cert_issue` | 인증서 발급, 다시 발급, 바로 적용 | `ca`*, `name`*, `dir`*, `hosts`*, `days`, `replace`, `site`, `lan` |
| `cert_apply` | 사이트에 적용. `cert`가 `null`이면 HTTPS 끄기 | `id`*, `cert`*, `lan` |
| `share` | 다른 기기에서 여는 주소와 CA를 내려받는 주소(QR 코드 내용) 보기 | `id`* |
| `ca_trust` | 이 컴퓨터의 신뢰 등록(`on=true`)과 해제(`on=false`) | `ca`*, `on`* |
| `cert_forget` | 목록에서 빼기. `trash=true`면 파일도 휴지통으로 옮기기 | `cert`*, `trash`, `force` |

```bash
mallang-site-manager ca_create name=my-ca dir=/Users/me/certs
mallang-site-manager cert_issue ca=/Users/me/certs/my-ca.crt name=local dir=/Users/me/certs 'hosts=["localhost","127.0.0.1","192.168.0.1~254"]' site=blog
mallang-site-manager ca_trust ca=/Users/me/certs/my-ca.crt on=true
mallang-site-manager cert_forget cert=/Users/me/certs/local.crt trash=true
```

윈도우 PowerShell 5에서는 JSON의 큰따옴표 앞에 `\`를 붙입니다. 예: `'hosts=[\"localhost\"]'`

- **다시 발급**: 같은 이름과 폴더에 `replace=true`를 주면 옛 파일을 휴지통으로 옮기고 새로 만듭니다. 그 인증서를 쓰던 사이트와 가상 호스트도 새 인증서로 바뀝니다. 주지 않으면 기존 파일을 그대로 두고 멈춥니다.
- **치우기**: 사이트나 가상 호스트가 쓰는 인증서, 그 인증서를 서명한 CA는 쓰는 곳을 알려 주고 멈춥니다. `force=true`를 함께 주면 그곳의 HTTPS를 끄고 치웁니다. 가져온 CA를 치우면 원본 파일이 휴지통으로 갑니다. 목록에 있는 파일만 치웁니다.
- **신뢰 등록과 해제**: 운영체제가 띄우는 암호나 확인 창에는 사용자가 직접 답해야 합니다. 최대 180초 기다리며, 그동안 AI는 다른 도구를 쓸 수 있습니다. 신뢰하는 CA를 치우려면 신뢰를 먼저 풉니다. `force=true`로 치우면 신뢰 등록이 남습니다.
- **다른 기기 접속**: `lan`을 줄 때만 바뀝니다.
- **키**: 응답과 로그에는 키 파일의 경로만 나오고 내용은 나오지 않습니다.

## Apache와 PHP

설정 파일을 직접 편집하지 않아도 됩니다. 가상 호스트는 관리 창의 사이트 목록에 함께 나오고, 나머지는 「Apache · PHP 설정」을 누르면 열립니다.

- **가상 호스트**: 관리 창의 「가상 호스트 추가」로 만들고 목록의 「설정」에서 바꾸거나 지웁니다. 도메인마다 문서 폴더, 포트, HTTPS, `.htaccess` 사용을 정합니다. 직접 만들어 둔 가상 호스트도 목록에 나오고, 화면에서 바꾼 항목만 고칩니다. 「함께 열 다른 도메인」까지 살펴 이 컴퓨터가 모르는 도메인이 있으면 맥은 hosts 파일에 더할지 묻고, 윈도우는 hosts 파일에 직접 더할 줄을 알려 줍니다. `이름.localhost`는 바로 열립니다.
- **서버 설정**: 여는 포트, 서버 이름, 기본 문서 폴더, 첫 페이지 파일을 바꿉니다.
- **모듈**: 체크로 켜고 끕니다.
- **PHP 설정**: 메모리, 올릴 파일 크기, 시간대 등을 바꿉니다. 원래 `php.ini`는 그대로 두고 추가 설정 폴더의 `zz-hsm.ini`에 적습니다. 이 폴더를 함께 쓰는 터미널의 `php`에도 적용됩니다. 윈도우에는 추가 설정 폴더가 없어 `php.ini`를 고칩니다.
- **PHP 확장**: 이름을 적으면 PECL로 설치하고 켭니다. 몇 분 걸릴 수 있습니다. 확장에 따라 라이브러리를 먼저 설치해야 합니다(예: imagick은 `brew install imagemagick`). 윈도우에서는 설치는 안 되고 켜고 끄기만 됩니다.

저장할 때마다 원래 파일을 보관하고 Apache의 문법 검사를 거칩니다. 검사에 걸리거나 Apache가 꺼지면 원래대로 되돌립니다. 보관한 파일은 데이터 폴더의 `apache/backup`에 최근 20번까지 있고, 원래 위치는 함께 둔 `원래 자리.txt`에 적혀 있습니다.

가상 호스트나 PHP 사이트를 처음 추가하면 `httpd.conf` 끝에 데이터 폴더의 설정을 읽는 `IncludeOptional` 한 줄이 들어갑니다.

Apache는 Homebrew 위치에서 찾습니다. 다른 곳에 설치했으면 `config.json`의 `httpd`와 `httpdConf`에 실행 파일과 설정 파일의 절대 경로를 적습니다. 맥에 들어 있는 Apache(`/usr/sbin/httpd`)는 관리자 권한이 필요해 다루지 않습니다.

윈도우에서 서비스로 등록하지 않은 Apache(압축만 푼 것)는 앱이 직접 켭니다. 이 Apache는 PC를 다시 켜면 자동으로 켜지지 않으므로 「Apache · PHP 설정」에서 「시작」을 누릅니다. 0.12.2부터 있습니다. 서비스로 등록한 Apache는 관리자 권한이 있어야 켜고 끌 수 있어, 앱이 권한이 없다고 알리면 윈도우의 「서비스」 앱에서 다룹니다. 설정을 바꾸고 적용하는 일은 보통 권한으로도 됩니다.

## 도움말 메뉴

「도움말」 메뉴의 「사용법」을 누르면 [사용법 페이지](https://hossam.kr/apps/mallang-site-manager/manual.html)가 기본 브라우저에서 열립니다. 0.11.0부터 있습니다.

- **맥**: 관리 창을 앞에 두었을 때 화면 맨 위 메뉴 막대
- **윈도우**: 관리 창 위쪽 메뉴 막대

## 트레이 아이콘

맥은 화면 위 메뉴 막대, 윈도우는 작업 표시줄 오른쪽에 아이콘이 있습니다. 아이콘을 마우스 오른쪽 단추로 누르면 메뉴가 열립니다. 왼쪽 단추로 누르면 맥은 같은 메뉴가, 윈도우는 관리 창이 열립니다.

- **관리 창 열기**: 닫아 둔 관리 창을 다시 엽니다.
- **사이트 이름**: 사이트마다 브라우저로 열기, 재시작, 중지, 시작, VS Code로 열기, Claude Desktop으로 열기, ChatGPT로 열기를 고릅니다. 설치되어 있지 않은 데스크톱 앱은 흐리게 나옵니다.
- **앱 종료**: 트레이 아이콘만 없앱니다. 사이트는 계속 열려 있습니다. 문제 알림은 오지 않습니다.
- **모두 끄고 종료**: 관리자와 모든 사이트를 끄고 앱도 끝냅니다. 「로그인할 때 자동 시작」을 켜 두었으면 다음 로그인 때 다시 열립니다.

사이트에 문제가 생기면 아이콘에 빨간 점이 붙고 알림이 한 번 뜹니다. 사이트를 돌리는 관리자가 꺼졌을 때도 알리며, 알림이나 관리 창의 「다시 켜기」를 누르면 다시 켭니다. 관리 창을 보고 있을 때는 알림을 띄우지 않습니다. 맥에서 알림이 보이지 않으면 시스템 설정의 「알림」에서 말랑말랑 Site Manager를 허용합니다.

## 자동 업데이트

창을 열 때마다 새 버전이 있는지 확인합니다. 「지금 업데이트」를 누르면 새 버전을 받아 프로그램을 바꾸고 다시 엽니다. 그동안 사이트가 잠시 끊깁니다. 교체에 실패하면 원래 버전으로 되돌리고 사이트를 다시 엽니다. 이 앱의 MCP에 연결된 Claude Code와 Codex는 연결이 끊기므로 업데이트한 뒤 다시 엽니다.

## AI 연결

관리 창 아래쪽의 「MCP 등록」을 누르고 등록할 프로그램을 골라 「등록」을 누릅니다. 사이트의 비밀번호 보호는 AI가 바꿀 수 없고 관리 창에서만 바꿉니다. HTTPS 인증서 작업은 [AI가 모두 할 수 있습니다](#ai와-명령으로-인증서-다루기).

- 이 컴퓨터에 설치된 Claude Code와 Codex를 찾아 체크 상자로 보여 줍니다. 설치되어 있지 않은 프로그램은 흐리게 나오며, 설치한 뒤 창을 다시 열면 고를 수 있습니다.
- 각 프로그램의 명령(`claude mcp add --scope user`, `codex mcp add`)으로 사용자 범위에 `mallang-site-manager`라는 이름으로 등록합니다. 설정 파일의 다른 항목은 건드리지 않습니다.
- 등록하는 명령은 지금 실행 중인 앱 안의 `mallang-site-manager` 실행 파일과 `mcp`입니다. 앱을 다른 폴더로 옮겼으면 다시 등록합니다.
- 같은 이름이 이미 있으면 상태를 보여 줍니다. 같은 명령이면 「이미 등록됨」으로 넘어가고, 다른 명령이면 바꿀지 먼저 묻습니다.
- 결과는 프로그램마다 성공과 실패, 오류 한 줄로 나옵니다.
- 소스로 실행 중일 때는 등록하지 않습니다. 설치한 앱에서 등록합니다.

등록한 뒤에는 이미 열려 있는 Claude Code와 Codex를 새로 시작해야 `mallang-site-manager` 도구가 보입니다. Claude Code는 새 세션에서 `/mcp`로, Codex는 `codex mcp list`로 등록을 확인합니다. Codex 데스크톱 앱과 VS Code 확장도 같은 설정(`~/.codex/config.toml`)을 읽으므로 다시 시작합니다.

터미널에서 직접 등록하려면 쓰는 AI 프로그램에 맞는 명령을 한 번 실행합니다.

Claude Code:

```bash
claude mcp add --scope user mallang-site-manager -- "/Applications/mallang-site-manager.app/Contents/MacOS/mallang-site-manager" mcp
```

Codex:

```bash
codex mcp add mallang-site-manager -- "/Applications/mallang-site-manager.app/Contents/MacOS/mallang-site-manager" mcp
```

윈도우에서는 따옴표 안의 경로를 프로그램 폴더에 있는 `mallang-site-manager.exe`로 바꿉니다.

## 명령

위 경로의 `mallang-site-manager`를 터미널에서 실행하면 창 없이도 관리할 수 있습니다. `mallang-site-manager help`에 모든 명령과 설정 항목이 나옵니다.

## 앱 조건

- 환경 변수 `HOST`와 `PORT`로 열어야 합니다. Flask는 관리자가 waitress로 띄우므로 따로 할 일이 없습니다.
- 시작한 뒤 30초 안에 응답해야 합니다. `/healthz` 주소로 확인합니다. 이 주소가 없어도 괜찮습니다.
- 파일을 저장할 폴더는 `DATA_DIR`, 비밀 파일을 둘 폴더는 `SECRETS_DIR`로 받습니다.
- Express와 Hono는 사이트 폴더에서 `npm ci`(`package-lock.json`이 없으면 `npm install`)를 실행하므로 그 폴더의 `node_modules`가 새로 설치됩니다.
- 정적 사이트와 PHP 사이트, 앱에서 추가한 가상 호스트는 `.env`, `.git`처럼 점으로 시작하는 파일과 폴더를 열어 주지 않습니다. `/.well-known`은 엽니다. Flask·Express·Hono 사이트에서는 `.env`로 시작하는 이름, `.git`, `.DS_Store`만 막습니다. 다른 이름으로 직접 건 심볼릭 링크는 막지 못합니다.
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
}, (info) => console.log(`Hono 서버 시작: ${info.address}:${info.port}`))
```

TypeScript 프로젝트는 두 방법으로 실행합니다.

- **빌드한 `.js` 고르기(권장)**: 사이트 폴더에서 `npm run build`를 실행하고 진입점에 `dist/index.js`를 적습니다. 진입점을 비우면 이 파일을 씁니다. 앱이 빌드를 대신 하지 않으므로 코드를 바꾸면 다시 빌드한 뒤 재시작합니다.
- **`.ts` 바로 고르기**: Node 22.18 이상(23 버전은 23.6 이상)이 타입만 지우고 실행합니다. 다른 파일은 `./app.ts`처럼 실제 확장자로 import해야 합니다. `enum`처럼 변환이 필요한 문법, `tsconfig.json`의 `paths`, `.tsx`는 쓸 수 없습니다. Hono 공식 템플릿은 `./app.js`로 import하므로 빌드해서 씁니다.

**되돌리기 주의**: Hono 사이트를 등록한 뒤 0.8.0 이하 버전으로 되돌리면 옛 버전이 설정 파일을 읽지 못해 모든 사이트가 뜨지 않습니다. 되돌리기 전에 Hono 사이트를 먼저 삭제합니다. 이미 되돌렸다면 0.9.0 이상을 다시 설치하면 설정이 그대로 돌아옵니다.

## 데이터 폴더

맥은 `~/Library/Application Support/mallang-site-manager`, 윈도우는 `%APPDATA%\mallang-site-manager`입니다. 0.12.5 이전부터 쓰던 윈도우는 `%APPDATA%\hossam-site-manager`를 그대로 씁니다.

- `sites.json`: 사이트 설정입니다. 비밀번호는 해시로만 저장합니다.
- `sites.json.bak`: 마지막으로 잘 저장한 사이트 설정의 사본입니다. `sites.json`이 깨지거나 없어지면 이 사본에서 되살리고 창에 알립니다. 깨진 원본은 `sites.json.broken-<시각>`으로 남깁니다.
- `certs.json`: 만들거나 가져온 CA와 발급한 인증서의 파일 경로입니다. 키 내용은 들어 있지 않으며, 이 파일이 없어도 사이트는 그대로 열립니다. 사이트 설정처럼 `certs.json.bak`에 사본을 두고, 깨지면 되살립니다.
- `secrets/<이름>`: 앱의 비밀 파일입니다. 사이트를 삭제해도 남습니다.
- `feedback-draft.json`: 「불편한 점 보내기」에서 쓰던 글입니다. 등록하면 지웁니다.
- `config.json`: 없어도 됩니다. `{"port": 4480, "python": "<절대 경로>", "node": "<절대 경로>"}`로 관리자 포트와 실행 파일을 바꿉니다. 한 컴퓨터를 여러 사용자가 함께 쓰면 사용자마다 `port`를 2 이상 차이 나게 적습니다. 윈도우 경로의 `\`는 `\\`나 `/`로 적습니다. 잘못 적어 읽지 못하면 기본값으로 켜고 틀린 줄을 창에 알립니다.

## 개발

`rust/`에는 관리자, 명령, MCP, 트레이를 맡는 Rust 프로그램 `mallang-site-manager`가 있고, `window/`에는 C++ Qt Widgets로 만든 관리 창이 있습니다. 둘을 따로 빌드한 뒤 앱 하나로 묶습니다. 아래는 맥 기준입니다.

Rust stable, CMake 3.21 이상, Qt 6.12.1이 필요합니다. Qt 설치 방법은 `window/README.md`에 있습니다.

```bash
cargo build --release --manifest-path rust/Cargo.toml
cmake -S window -B build/window -DCMAKE_BUILD_TYPE=Release -DCMAKE_OSX_ARCHITECTURES=arm64 -DCMAKE_PREFIX_PATH=$HOME/Qt/6.12.1/macos
cmake --build build/window
window/tools/package_mac.sh $HOME/Qt/6.12.1/macos build/window/mallang-site-manager-window.app rust/target/release/mallang-site-manager
```

마지막 명령이 `dist` 폴더에 앱을 묶고, 명령을 실행한 폴더에 릴리스용 zip을 만듭니다.

```bash
cargo test --release --manifest-path rust/Cargo.toml
```

인증서 도구는 `python3 rust/tests/certs_e2e.py rust/target/release/mallang-site-manager`로 확인합니다(맥). 임시 폴더에서 돌며, 치운 시험 파일은 휴지통에 남습니다.

관리 창의 자동 시험을 돌리는 방법은 `window/README.md`의 「자동 시험」에 있습니다.

버전은 `hsm/__init__.py`의 `__version__` 한 곳에서 정하고 관리 창이 이 값을 읽습니다. `rust/hsm/Cargo.toml`의 `version`도 같은 번호로 맞춥니다. 태그 빌드가 두 값이 태그와 같은지 확인합니다.

새 버전을 내려면 두 파일의 버전을 올려 메시지에 `build`가 든 커밋을 만들고 같은 번호의 태그(`v0.6.0`)를 붙여 push합니다. GitHub가 같은 묶기 스크립트로 맥용과 윈도우용을 만들어 릴리스에 붙입니다. 윈도우용을 빼려면 `.github/workflows/build.yml` 맨 위의 `RELEASE_WINDOWS`를 `"false"`로 바꿉니다.

GitHub Actions는 push한 커밋 메시지에 `build`가 있을 때만 맥·윈도우를 빌드합니다. 대소문자를 가리지 않는 부분 일치라 `build.yml`, `rebuild`처럼 `build`가 든 낱말도 빌드를 부릅니다. 그 커밋에 `v*` 태그도 붙여 push하면 시험을 돌리고 릴리스까지 하며, `build`가 없는 커밋은 태그가 있어도 빌드하지 않습니다. 릴리스 때는 브랜치와 태그를 `git push --atomic origin main v0.6.1`처럼 한 번에 push해야 빌드가 한 번만 돕니다. 자세한 규칙은 `CLAUDE.md`에 있습니다.

태그 없이 빌드만 확인하려면 GitHub Actions 화면에서 build를 수동으로 실행해도 됩니다. 수동 실행은 커밋 메시지와 상관없이 빌드합니다. 「시험도 돌림」을 켜면 Python, Rust, 관리 창 시험을 함께 돌리고, 「맥만 빌드함」을 켜면 윈도우 빌드를 뺍니다.

## 라이선스

무료로 배포하는 오픈소스 프로그램입니다. 소스 코드에는 [GNU AGPL-3.0](LICENSE) 라이선스를 적용합니다.

앱에는 Qt(LGPL-3.0), QR Code generator(MIT)와 MIT·Apache-2.0·BSD·Zlib 계열의 Rust 라이브러리가 함께 들어 있으며 각각의 라이선스를 따릅니다.
