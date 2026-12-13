"""hsm 명령과 AI 도구(MCP)가 함께 쓰는 사이트 명령 목록."""
from __future__ import annotations


def _text(description: str, **more) -> dict:
    return {"type": "string", "description": description, **more}


def _int(description: str) -> dict:
    return {"type": "integer", "description": description}


_ID = {"id": _text("사이트 이름(영문 소문자·숫자·-, 2~32자)")}
_DIR = {"dir": _text("사이트 폴더의 절대 경로")}
_SETTINGS = {
    "port": _int("접속 포트 1024~65535. add 에서 빼면 빈 포트를 고름"),
    "lan": {"type": "boolean", "description": "true 면 같은 네트워크의 다른 기기도 접속함. 기본 false(이 컴퓨터만)"},
    "root": _text("static·php 전용. dir 안의 공개 폴더(상대 경로). 기본은 public 이 있으면 public, 없으면 dir 자체"),
    "entry": _text("flask 는 모듈:속성(기본 wsgi:app), express 는 js 파일(기본 server.js). express 앱은 환경 변수 HOST, PORT 로 열어야 함"),
    "dataDir": {"type": ["string", "null"], "description": "앱이 파일을 저장할 dir 안의 폴더. 환경 변수 DATA_DIR 로 넘김. null 이면 지움"},
    "vars": {"type": "object", "additionalProperties": {"type": ["string", "null"]},
             "description": "앱에 넘길 환경 변수. 준 이름만 바뀌고 null 은 그 이름을 지움. 비밀 값은 넣지 않음"},
    "reload": {"type": "boolean", "description": "flask·express 전용. true 면 코드 파일을 저장할 때마다 앱을 다시 시작함. 기본 false"},
    "maxBodyMB": _int("요청 본문 크기 제한(MB). 기본 5"),
    "maxConcurrent": _int("flask·express·php 전용. 동시 요청 제한. 기본 50"),
    "tls": {"type": ["object", "null"], "properties": {"cert": {"type": "string"}, "key": {"type": "string"}}, "required": ["cert", "key"],
            "description": "HTTPS 인증서와 키 파일(PEM)의 절대 경로. null 이면 끔"},
    "ca": {"type": ["object", "null"], "properties": {"cert": {"type": "string"}, "port": {"type": "integer"}}, "required": ["cert", "port"],
           "description": "휴대폰에 설치할 공개 CA 인증서의 절대 경로와 내려받기 포트. null 이면 끔"},
}


def _tool(name: str, description: str, props: dict, required: tuple = ("id",), read_only: bool = False) -> dict:
    return {
        "name": name, "description": description,
        "inputSchema": {"type": "object", "properties": props, "required": list(required), "additionalProperties": False},
        "annotations": {"readOnlyHint": read_only, "destructiveHint": name in ("remove", "vhost_remove"), "openWorldHint": False},
    }


TOOLS = {t["name"]: t for t in (
    _tool("list", "등록된 사이트와 상태(stopped, installing, starting, running, error), 주소, 문제 까닭을 봄. apache 에는 Apache 의 가상 호스트가 나옴", {}, (), True),
    _tool("add", "사이트를 등록하고 켬. 사이트 폴더의 파일은 바꾸지 않음(express 는 그 폴더에 npm 설치를 함)",
          {**_ID, "kind": _text("사이트 종류", enum=["static", "flask", "express", "php"]), **_DIR, **_SETTINGS}, ("id", "kind", "dir")),
    _tool("update", "사이트 설정을 바꿈. 준 항목만 바뀜. 비밀번호 보호는 관리 창에서만 바꿈", {**_ID, **_DIR, **_SETTINGS}),
    _tool("start", "사이트를 켬", _ID),
    _tool("stop", "사이트를 끔. 다시 켤 때까지 꺼져 있음", _ID),
    _tool("restart", "사이트를 다시 시작함. 앱 코드나 패키지 목록(requirements.txt, package.json), 인증서 파일을 바꾼 뒤에 씀", _ID),
    _tool("logs", "사이트 로그의 마지막 줄들을 봄",
          {**_ID, "kind": _text("app: 앱 출력과 시작 기록, access: 접속 기록", enum=["app", "access"]), "lines": _int("줄 수. 기본 200, 최대 2000")}, read_only=True),
    _tool("remove", "등록을 지우고 사이트를 끔. 로그와 설치한 Python 가상 환경도 지움. 사이트 폴더는 그대로 둠", _ID),
    _tool("apache", "사용자가 설치한 Apache 의 상태, 설정, 모듈, 가상 호스트와 연결된 PHP 의 설정, 확장을 봄", {}, (), True),
    _tool("apache_control", "Apache 를 켜고 끔. restart 는 접속을 끊지 않고 설정을 다시 읽음", {"action": _text("할 일", enum=["start", "stop", "restart"])}, ("action",)),
    _tool("apache_settings", "Apache 의 기본 설정(httpd.conf)을 바꿈. 준 항목만 바뀌고, 검사에 걸리면 되돌림", {
        "listen": {"type": "array", "items": {"type": "string"}, "description": '여는 포트 목록. 예: ["80", "127.0.0.1:8080"]'},
        "serverName": _text("서버 이름. 예: localhost:80"), "serverAdmin": _text("관리자 메일"), "documentRoot": _text("기본 문서 폴더의 절대 경로"),
        "directoryIndex": _text("폴더를 열 때 찾는 첫 페이지. 예: index.php index.html"),
        "htaccess": {"type": "boolean", "description": "기본 문서 폴더에서 .htaccess 를 씀"}, "indexes": {"type": "boolean", "description": "첫 페이지가 없으면 파일 목록을 보임"}}, ()),
    _tool("apache_module", "Apache 모듈을 켜고 끔", {"name": _text("모듈 이름. 예: rewrite_module"), "on": {"type": "boolean", "description": "true 면 켬"}}, ("name", "on")),
    _tool("vhost", "Apache 가상 호스트를 만들거나 바꿈. id 를 주면 그 가상 호스트를 바꿈(apache 의 vhosts 에 있음). 안 준 항목은 기본값이 됨", {
        "id": _text("바꿀 가상 호스트. 빼면 새로 만듦"), "name": _text("도메인. 예: shop.localhost"), "root": _text("문서 폴더의 절대 경로"), "port": _int("포트. 기본 80"),
        "aliases": {"type": "array", "items": {"type": "string"}, "description": "함께 열 다른 도메인"},
        "htaccess": {"type": "boolean", "description": ".htaccess 를 씀. 기본 true"}, "indexes": {"type": "boolean", "description": "파일 목록을 보임. 기본 false"},
        "cert": _text("HTTPS 인증서(PEM)의 절대 경로"), "key": _text("HTTPS 키(PEM)의 절대 경로")}, ("name", "root")),
    _tool("vhost_remove", "Apache 가상 호스트를 지움. 문서 폴더는 그대로 둠", {"id": _text("apache 의 vhosts 에 있는 id")}),
    _tool("php_settings", "Apache 에 연결된 PHP 의 설정을 바꿈. 준 항목만 바뀜", {k: _text(v) for k, v in {
        "memory_limit": "메모리 한도. 예: 256M", "upload_max_filesize": "올릴 파일 하나의 크기 한도", "post_max_size": "한 번에 보내는 양의 한도",
        "max_execution_time": "실행 시간 한도(초)", "max_file_uploads": "한 번에 올릴 파일 수", "max_input_vars": "입력 항목 수 한도",
        "session.gc_maxlifetime": "세션 유지 시간(초)", "date.timezone": "시간대. 예: Asia/Seoul", "display_errors": "화면에 오류 보이기(On·Off)", "log_errors": "오류를 로그에 남기기(On·Off)"}.items()}, ()),
    _tool("php_connect", "Apache 에 PHP 를 연결하거나 다른 버전으로 바꿈", {"module": _text("apache 의 php.modules 에 있는 파일")}, ("module",)),
    _tool("php_extension", "PHP 확장을 설치(install, PECL)하거나 켜고(enable) 끄고(disable) 지움(uninstall). 설치는 몇 분 걸릴 수 있고 php_job 으로 진행을 봄",
          {"name": _text("확장 이름. 예: redis, xdebug, imagick"), "action": _text("할 일", enum=["install", "enable", "disable", "uninstall"])}, ("name", "action")),
    _tool("php_job", "확장 설치의 진행과 결과를 봄", {}, (), True),
)}
