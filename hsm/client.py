"""관리자를 부르고, 꺼져 있으면 켬."""
from __future__ import annotations

import http.client
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from .util import DATA, FROZEN, WIN, HsmError, child_env, config

_CHANGES = ("add", "update", "start", "restart")


def command(*args: str) -> list[str]:
    """이 프로그램을 다시 부르는 명령. 실행 파일로 만들면 창과 나머지(hsm)가 다른 파일임"""
    if FROZEN:
        return [str(Path(sys.executable).with_name("hsm.exe" if WIN else "hsm")), *args]
    return [sys.executable, "-m", "hsm", *args]


def post(name: str, args: dict | None = None):
    """관리자가 꺼져 있으면 ConnectionError"""
    token = DATA / "token"
    c = http.client.HTTPConnection("127.0.0.1", config()["port"], timeout=5)
    try:
        # 방화벽 설정에 따라 닫힌 포트가 거절 대신 시간 초과로 끝나기도 함. 둘 다 꺼진 것으로 봄
        try:
            c.connect()
        except TimeoutError:
            raise ConnectionError("관리자가 응답하지 않음") from None
        c.sock.settimeout(120)
        c.request("POST", f"/{name}", json.dumps(args or {}), {"Authorization": f"Bearer {token.read_text() if token.exists() else ''}"})
        r = c.getresponse()
        status, body = r.status, r.read()
    except http.client.HTTPException as e:
        raise ConnectionError(str(e)) from None
    finally:
        c.close()
    try:
        value = json.loads(body)
    except ValueError:
        raise HsmError(f"포트 {config()['port']} 를 다른 프로그램이 쓰고 있음") from None
    if status != 200:
        raise HsmError(value["error"])
    return value


def is_up() -> bool:
    try:
        post("list")
        return True
    except ConnectionError:
        return False


def _until(ok, seconds: float, message: str) -> None:
    end = time.monotonic() + seconds
    while not ok():
        if time.monotonic() > end:
            raise HsmError(message)
        time.sleep(0.2)


def start_up() -> None:
    from . import autostart
    if is_up():
        return
    if autostart.enabled():
        autostart.boot()
    else:
        logs = DATA / "logs"
        logs.mkdir(parents=True, exist_ok=True)
        # 묶은 실행 파일이 자기 자신을 새로 띄울 때 앞 프로세스의 임시 환경을 물려받지 않게 함
        env = child_env({"PYINSTALLER_RESET_ENVIRONMENT": "1"})
        detach = {"creationflags": 0x08000000 | 0x00000200} if WIN else {"start_new_session": True}
        with open(logs / "manager.log", "ab") as log:
            subprocess.Popen(command("run"), cwd=str(DATA) if FROZEN else os.getcwd(), env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log, **detach)

    def up() -> bool:
        try:
            return is_up()
        except HsmError:
            return False  # 첫 실행이라 토큰을 아직 만드는 중

    _until(up, 20, f"관리자가 뜨지 않음. {DATA / 'logs' / 'manager.log'} 를 확인")


def shut_down() -> None:
    from . import autostart
    autostart.pause()
    if is_up():
        post("shutdown")
        _until(lambda: not is_up(), 25, "관리자가 25초 안에 끝나지 않음")


def call(name: str, args: dict):
    """사이트를 켜는 명령은 뜨거나 실패할 때까지 기다려 결과를 알려 줌. 설치가 길면 45초 뒤 지금 상태를 돌려줌"""
    start_up()
    site = post(name, args)
    end = time.monotonic() + 45
    while name in _CHANGES and time.monotonic() < end:
        site = next(s for s in post("list")["sites"] if s["id"] == site["id"])
        if site["state"] not in ("installing", "starting"):
            break
        time.sleep(0.3)
    return site
