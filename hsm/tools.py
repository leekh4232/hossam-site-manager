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
    "root": _text("static 전용. dir 안의 공개 폴더(상대 경로). 기본은 public 이 있으면 public, 없으면 dir 자체"),
    "entry": _text("flask 는 모듈:속성(기본 wsgi:app), express 는 js 파일(기본 server.js). express 앱은 환경 변수 HOST, PORT 로 열어야 함"),
    "dataDir": {"type": ["string", "null"], "description": "앱이 파일을 저장할 dir 안의 폴더. 환경 변수 DATA_DIR 로 넘김. null 이면 지움"},
    "vars": {"type": "object", "additionalProperties": {"type": ["string", "null"]},
             "description": "앱에 넘길 환경 변수. 준 이름만 바뀌고 null 은 그 이름을 지움. 비밀 값은 넣지 않음"},
    "reload": {"type": "boolean", "description": "flask·express 전용. true 면 코드 파일을 저장할 때마다 앱을 다시 시작함. 기본 false"},
    "maxBodyMB": _int("요청 본문 크기 제한(MB). 기본 5"),
    "maxConcurrent": _int("flask·express 전용. 동시 요청 제한. 기본 50"),
    "tls": {"type": ["object", "null"], "properties": {"cert": {"type": "string"}, "key": {"type": "string"}}, "required": ["cert", "key"],
            "description": "HTTPS 인증서와 키 파일(PEM)의 절대 경로. null 이면 끔"},
    "ca": {"type": ["object", "null"], "properties": {"cert": {"type": "string"}, "port": {"type": "integer"}}, "required": ["cert", "port"],
           "description": "휴대폰에 설치할 공개 CA 인증서의 절대 경로와 내려받기 포트. null 이면 끔"},
}


def _tool(name: str, description: str, props: dict, required: tuple = ("id",), read_only: bool = False) -> dict:
    return {
        "name": name, "description": description,
        "inputSchema": {"type": "object", "properties": props, "required": list(required), "additionalProperties": False},
        "annotations": {"readOnlyHint": read_only, "destructiveHint": name == "remove", "openWorldHint": False},
    }


TOOLS = {t["name"]: t for t in (
    _tool("list", "등록된 사이트와 상태(stopped, installing, starting, running, error), 주소, 문제 까닭을 봄", {}, (), True),
    _tool("add", "사이트를 등록하고 켬. 사이트 폴더의 파일은 바꾸지 않음(express 는 그 폴더에 npm 설치를 함)",
          {**_ID, "kind": _text("사이트 종류", enum=["static", "flask", "express"]), **_DIR, **_SETTINGS}, ("id", "kind", "dir")),
    _tool("update", "사이트 설정을 바꿈. 준 항목만 바뀜. 비밀번호 보호는 관리 창에서만 바꿈", {**_ID, **_DIR, **_SETTINGS}),
    _tool("start", "사이트를 켬", _ID),
    _tool("stop", "사이트를 끔. 다시 켤 때까지 꺼져 있음", _ID),
    _tool("restart", "사이트를 다시 시작함. 앱 코드나 패키지 목록(requirements.txt, package.json), 인증서 파일을 바꾼 뒤에 씀", _ID),
    _tool("logs", "사이트 로그의 마지막 줄들을 봄",
          {**_ID, "kind": _text("app: 앱 출력과 시작 기록, access: 접속 기록", enum=["app", "access"]), "lines": _int("줄 수. 기본 200, 최대 2000")}, read_only=True),
    _tool("remove", "등록을 지우고 사이트를 끔. 로그와 설치한 Python 가상 환경도 지움. 사이트 폴더는 그대로 둠", _ID),
)}
