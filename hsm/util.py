"""여러 곳에서 함께 쓰는 경로, 파일, 명령 실행 함수."""
from __future__ import annotations

import getpass
import json
import os
import re
import socket
import subprocess
import sys
import threading
import time
from datetime import datetime, timezone
from pathlib import Path

WIN = sys.platform == "win32"
FROZEN = getattr(sys, "frozen", False)
HOME = Path.home()
ASSETS = Path(__file__).resolve().parent / "assets"


class HsmError(Exception):
    """사용자에게 그대로 보여 줄 오류."""


def _default_data_dir() -> Path:
    if WIN:
        return Path(os.environ.get("APPDATA", HOME / "AppData" / "Roaming")) / "hossam-site-manager"
    return HOME / "Library" / "Application Support" / "hossam-site-manager"


DATA = Path(os.environ.get("HSM_DATA_DIR") or _default_data_dir())


def read_json(path: Path, fallback):
    return json.loads(path.read_text("utf-8")) if path.exists() else fallback


def write_private(path: Path, text: str) -> None:
    """임시 파일에 쓴 뒤 이름을 바꿔, 쓰다 죽어도 반쯤 쓴 파일이 남지 않게 함. 현재 사용자만 읽음"""
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + ".tmp")
    with os.fdopen(os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w", encoding="utf-8") as f:
        f.write(text)
    os.replace(tmp, path)


def write_json(path: Path, value) -> None:
    write_private(path, json.dumps(value, ensure_ascii=False, indent=2) + "\n")


def config() -> dict:
    """config.json 은 없어도 됨. port: 관리자 포트, python·node: 실행 파일의 절대 경로"""
    return {"port": 4480, **read_json(DATA / "config.json", {})}


def ensure_data_dir() -> None:
    """데이터 폴더를 현재 사용자만 읽게 함"""
    DATA.mkdir(parents=True, exist_ok=True)
    if not WIN:
        DATA.chmod(0o700)
        return
    # Windows 는 모드 비트가 없어 상속을 끊고 사용자와 SYSTEM(S-1-5-18)만 남김
    run(["icacls", str(DATA), "/inheritance:r", "/grant:r", f"{windows_user()}:(OI)(CI)F", "*S-1-5-18:(OI)(CI)F"])


def windows_user() -> str:
    domain = os.environ.get("USERDOMAIN")
    return f"{domain}\\{getpass.getuser()}" if domain else getpass.getuser()


def child_env(extra: dict[str, str] | None = None) -> dict[str, str]:
    env = {**os.environ, **(extra or {})}
    # 맥의 Python 이 남기는 값. 다른 가상 환경의 Python 이 이것을 보면 엉뚱한 환경을 씀
    env.pop("__PYVENV_LAUNCHER__", None)
    return env


NO_WINDOW = {"creationflags": 0x08000000} if WIN else {}  # CREATE_NO_WINDOW


def run(cmd: list[str], *, cwd: str | None = None, env: dict[str, str] | None = None,
        timeout: float = 30, input: str | None = None) -> tuple[int, str]:
    """(종료 코드, 표준 출력과 오류를 합친 글)"""
    stdin = {"stdin": subprocess.DEVNULL} if input is None else {"input": input.encode()}
    try:
        p = subprocess.run(cmd, cwd=cwd, env=child_env(env), timeout=timeout, stdout=subprocess.PIPE,
                           stderr=subprocess.STDOUT, **stdin, **NO_WINDOW)
    except OSError as e:
        return 127, str(e)
    except subprocess.TimeoutExpired:
        return 124, f"{int(timeout)}초 안에 끝나지 않음: {cmd[0]}"
    return p.returncode, p.stdout.decode("utf-8", "replace")


def powershell(script: str) -> tuple[int, str]:
    return run(["powershell.exe", "-NoProfile", "-Command", f"[Console]::OutputEncoding = [Text.Encoding]::UTF8; {script}"])


_log_lock = threading.Lock()


def append_log(path: Path, text: str) -> None:
    """5MB 를 넘으면 <path>.1 로 넘기고 새로 씀(옛것 하나만 남김)"""
    ts = datetime.now(timezone.utc).isoformat(timespec="milliseconds")
    lines = "".join(f"{ts} {line}\n" for line in text.splitlines() if line.strip())
    with _log_lock:
        path.parent.mkdir(parents=True, exist_ok=True)
        if path.exists() and path.stat().st_size > 5 * 1024 * 1024:
            os.replace(path, path.with_name(path.name + ".1"))
        with os.fdopen(os.open(path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600), "a", encoding="utf-8") as f:
            f.write(lines)


def is_port_free(port: int) -> bool:
    # 0.0.0.0 으로 열어도 127.0.0.1 만 쓰는 다른 프로그램과 겹치지 않아 두 주소를 모두 봄
    for host in ("127.0.0.1", "0.0.0.0"):
        with socket.socket() as s:
            s.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE if WIN else socket.SO_REUSEADDR, 1)
            try:
                s.bind((host, port))
                s.listen(1)
            except OSError:
                return False
    return True


_lan: tuple[float, str | None] = (0, None)


def lan_host() -> str | None:
    """휴대폰이 닿을 이 컴퓨터의 주소. 화면이 2초마다 물으므로 10초 동안 기억함"""
    global _lan
    if _lan[0] and time.monotonic() - _lan[0] < 10:
        return _lan[1]
    found = None
    if not WIN:
        # VPN 이 켜져 있으면 기본 경로가 VPN 주소라서 실제 네트워크 장치(en*)를 먼저 봄
        for block in re.split(r"\n(?=\S)", run(["/sbin/ifconfig"])[1]):
            m = re.search(r"\sinet (\d+\.\d+\.\d+\.\d+)", block)
            if re.match(r"en\d+:", block) and m and not m[1].startswith("169.254."):
                found = m[1]
                break
    if not found:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            try:
                s.connect(("192.0.2.1", 9))  # UDP 라 실제로 보내는 것은 없고 나갈 주소만 정해짐
                found = s.getsockname()[0]
            except OSError:
                pass
    _lan = (time.monotonic(), found)
    return found
