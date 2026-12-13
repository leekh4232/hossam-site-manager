"""사이트 설정의 항목과 검사. 사이트 하나는 dict 이고 sites.json 에 그대로 저장함.

id, kind(static·flask·express·php), dir, port, stopped
lan          True 면 같은 네트워크의 다른 기기도 접속함(0.0.0.0)
root         static·php: dir 안의 공개 폴더
entry        flask 는 모듈:속성, express 는 dir 안의 js 파일
dataDir      앱이 파일을 저장할 dir 안의 폴더. DATA_DIR 로 넘김
vars         앱에 넘길 환경 변수
reload       True 면 코드 파일이 바뀔 때 앱을 다시 시작함(flask·express)
maxBodyMB, maxConcurrent
auth         {user, hash}
tls          {cert, key}
ca           {cert, port}
innerPort    앱이나 Apache 가 실제로 듣는 포트. 관리자가 정함
"""
from __future__ import annotations

import os
import re
from pathlib import Path

from .tls import check_tls, read_ca
from .util import HsmError

# 창·명령·AI 가 바꿀 수 있는 항목
EDITABLE = ("dir", "port", "lan", "maxBodyMB", "root", "entry", "dataDir", "vars", "reload", "maxConcurrent", "auth", "tls", "ca")
# 관리자가 앱에 넘기는 이름이라 vars 로 덮을 수 없음
_RESERVED = re.compile(r"PORT|HOST|APP_ENV|SITE_ID|SITE_UNIT|SECRETS_DIR|DATA_DIR|NODE_ENV|HSM_.*", re.I)


def is_static(s: dict) -> bool:
    return s["kind"] == "static"


def has_app(s: dict) -> bool:
    """관리자가 직접 띄우는 프로그램이 있음. PHP 는 사용자의 Apache 가 엶"""
    return s["kind"] in ("flask", "express")


def site_root(s: dict) -> str:
    return os.path.normpath(os.path.join(s["dir"], s.get("root") or "."))


def outer_ports(s: dict) -> list[int]:
    return [s["port"], *([s["ca"]["port"]] if s.get("ca") else [])]


def ports_of(s: dict) -> list[int]:
    return outer_ports(s) + ([s["innerPort"]] if s.get("innerPort") else [])


def _is_int(v, low: int, high: int = 10**9) -> bool:
    return type(v) is int and low <= v <= high


def _inside(rel) -> bool:
    return isinstance(rel, str) and not os.path.isabs(rel) and not os.path.splitdrive(rel)[0] and ".." not in re.split(r"[\\/]", rel)


def _abs(path) -> bool:
    return isinstance(path, str) and os.path.isabs(path)


def check_site(s: dict) -> None:
    def must(ok, message: str) -> None:
        if not ok:
            raise HsmError(message)

    must(isinstance(s.get("id"), str) and re.fullmatch(r"[a-z0-9][a-z0-9-]{1,31}", s["id"]), "이름은 영문 소문자·숫자·- 로 2~32자")
    must(s.get("kind") in ("static", "flask", "express", "php"), "종류는 static, flask, express, php 중 하나")
    must(_abs(s.get("dir")) and Path(s["dir"]).is_dir(), f"사이트 폴더가 없음(절대 경로로 적음): {s.get('dir')}")
    must(_is_int(s.get("port"), 1024, 65535), "포트는 1024~65535")
    must(type(s.get("lan")) is bool, "lan 은 true 또는 false")
    must(_is_int(s.get("maxBodyMB"), 1), "요청 크기 제한은 1 이상의 정수(MB)")
    if not has_app(s):
        must(_inside(s.get("root")), "공개 폴더는 사이트 폴더 안의 상대 경로")
        must(Path(site_root(s)).is_dir(), f"공개 폴더가 없음: {site_root(s)}")
    if has_app(s):
        entry = s.get("entry")
        if s["kind"] == "flask":
            must(isinstance(entry, str) and re.fullmatch(r"[A-Za-z_][\w.]*:[A-Za-z_]\w*", entry), "진입점은 모듈:속성 형식, 예: wsgi:app")
        else:
            must(_inside(entry) and re.fullmatch(r"\w[\w./-]*\.(m?js|cjs)", entry), "진입점은 사이트 폴더 안의 js 파일, 예: server.js")
            must(Path(s["dir"], entry).is_file(), f"진입점 파일이 없음: {Path(s['dir'], entry)}")
        must(type(s.get("reload", False)) is bool, "reload 는 true 또는 false")
        must("dataDir" not in s or _inside(s["dataDir"]), "데이터 폴더는 사이트 폴더 안의 상대 경로")
    if not is_static(s):
        must(_is_int(s.get("maxConcurrent"), 1), "동시 요청 제한은 1 이상의 정수")
        for k, v in s.get("vars", {}).items():
            must(re.fullmatch(r"[A-Za-z_]\w*", k, re.A) and not _RESERVED.fullmatch(k), f"환경 변수로 쓸 수 없는 이름: {k}")
            must(isinstance(v, str) and not re.search(r"[\0\r\n]", v), f"환경 변수 값은 줄바꿈 없는 글자: {k}")
    tls, ca = s.get("tls"), s.get("ca")
    must(tls or not ca, "CA 공유는 HTTPS 를 켠 사이트에만 씀")
    if tls:
        must(isinstance(tls, dict) and _abs(tls.get("cert")) and _abs(tls.get("key")), "인증서와 키는 절대 경로")
        check_tls(tls["cert"], tls["key"])
    if ca:
        must(isinstance(ca, dict) and _is_int(ca.get("port"), 1024, 65535) and ca["port"] != s["port"], "CA 공유 포트는 사이트 포트와 다른 1024~65535")
        must(_abs(ca.get("cert")), "CA 인증서는 절대 경로")
        read_ca(ca["cert"], tls["cert"], tls["key"])
