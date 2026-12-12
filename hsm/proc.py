"""프로그램을 띄우고, 죽으면 다시 띄우고, 자식까지 종료함."""
from __future__ import annotations

import json
import os
import signal
import subprocess
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable

from .util import DATA, NO_WINDOW, WIN, child_env, powershell, run, write_json

# 5분 안에 5번 죽으면 다시 띄우지 않음. 다시 띄우는 간격은 1초부터 두 배씩 최대 60초
CRASH_WINDOW = 300
CRASH_LIMIT = 5
RUN_DIR = DATA / "run"


@dataclass
class Spec:
    command: list[str]
    cwd: str
    env: dict[str, str] = field(default_factory=dict)
    match: str = ""  # 남은 프로세스를 정리할 때 명령줄에 이 글자가 있어야 같은 프로세스로 봄


def is_alive(pid: int) -> bool:
    if WIN:
        return f'"{pid}"' in run(["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"])[1]
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def _wait(left: Callable[[], bool], seconds: float) -> bool:
    end = time.monotonic() + seconds
    while left():
        if time.monotonic() >= end:
            return False
        time.sleep(0.1)
    return True


def kill_tree(pid: int, grace: float) -> None:
    """grace 초 동안 기다린 뒤 자식까지 강제로 끔. Windows 는 부르기 전에 종료를 요청해 둠"""
    if WIN:
        if not _wait(lambda: is_alive(pid), grace):
            run(["taskkill", "/PID", str(pid), "/T", "/F"], timeout=5)
        return

    def send(sig: int) -> bool:
        # 새 세션으로 띄워 프로세스 그룹 번호가 pid 와 같음
        # 좀비만 남은 그룹에는 macOS 가 EPERM 을 줌. 포트를 잡고 있지 않아 끝난 것으로 봄
        try:
            os.killpg(pid, sig)
            return True
        except (ProcessLookupError, PermissionError):
            return False

    send(signal.SIGTERM)
    if not _wait(lambda: send(0), grace):
        send(signal.SIGKILL)
        _wait(lambda: send(0), 2)


class Proc:
    def __init__(self, name: str, log: Callable[[str], None], forever: bool = False):
        self.name, self.log = name, log
        self.forever = forever  # 거듭 죽어도 계속 다시 띄움(모든 사이트가 기대는 Caddy)
        self.wanted = False
        self.state = "stopped"  # stopped, running, backoff, crashed
        self.pid: int | None = None
        self._child: subprocess.Popen | None = None
        self._lock = threading.Lock()
        self._wake = threading.Event()
        self._thread: threading.Thread | None = None

    def start(self, spec: Spec, on_start: Callable[[int], None]) -> None:
        self.wanted = True
        self._wake = threading.Event()
        self._thread = threading.Thread(target=self._loop, args=(spec, on_start, self._wake), daemon=True)
        self._thread.start()

    def _loop(self, spec: Spec, on_start: Callable[[int], None], wake: threading.Event) -> None:
        crashes: list[float] = []
        pid_file = RUN_DIR / f"{self.name}.pid"
        while True:
            with self._lock:
                if not self.wanted:
                    return
                try:
                    child = subprocess.Popen(
                        spec.command, cwd=spec.cwd, env=child_env(spec.env), start_new_session=not WIN, **NO_WINDOW,
                        # Windows 는 표준 입력을 닫는 것으로 종료를 알림
                        stdin=subprocess.PIPE if WIN else subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
                except OSError as e:
                    child, why = None, f"실행 실패: {e}"
                else:
                    self._child, self.pid, self.state = child, child.pid, "running"
                    write_json(pid_file, {"pid": child.pid, "match": spec.match or Path(spec.command[0]).name})
            if child:
                threading.Thread(target=self._read, args=(child,), daemon=True).start()
                threading.Thread(target=on_start, args=(child.pid,), daemon=True).start()
                why = f"종료됨(code={child.wait()})"
                pid_file.unlink(missing_ok=True)
            with self._lock:
                self._child = self.pid = None
                if not self.wanted:
                    self.state = "stopped"
                    return
                now = time.monotonic()
                crashes = [t for t in crashes if now - t < CRASH_WINDOW] + [now]
                if not self.forever and len(crashes) >= CRASH_LIMIT:
                    self.wanted, self.state = False, "crashed"
                    self.log(f"[hsm] {why}. 5분 안에 {CRASH_LIMIT}번 종료돼 다시 띄우지 않음")
                    return
                self.state = "backoff"
            delay = min(2 ** (len(crashes) - 1), 60)
            self.log(f"[hsm] {why}. {delay}초 뒤 다시 띄움")
            wake.wait(delay)

    def _read(self, child: subprocess.Popen) -> None:
        for line in child.stdout:
            self.log(line.decode("utf-8", "replace"))
        child.stdout.close()

    def stop(self, request: Callable[[], object] | None = None) -> None:
        """request: Caddy 처럼 따로 종료를 요청할 수 있는 프로그램에 씀"""
        with self._lock:
            self.wanted = False
            child = self._child
        self._wake.set()
        if child:
            if request:
                try:
                    request()
                except OSError:
                    pass
            if child.stdin:
                child.stdin.close()
            kill_tree(child.pid, 10)
        if self._thread:
            self._thread.join(3)
        self.state = "stopped"


def cleanup_orphans() -> None:
    """관리자가 갑자기 죽어 남은 프로세스를 정리함. 명령줄까지 맞춰 번호가 재사용된 다른 프로그램은 끄지 않음"""
    RUN_DIR.mkdir(parents=True, exist_ok=True)
    for path in RUN_DIR.glob("*.pid"):
        try:
            saved = json.loads(path.read_text("utf-8"))
            pid, match = int(saved["pid"]), str(saved["match"])
        except (ValueError, KeyError):
            pid, match = 0, ""
        if pid and match and is_alive(pid):
            line = (powershell(f'(Get-CimInstance Win32_Process -Filter "ProcessId={pid}").CommandLine') if WIN
                    else run(["ps", "-o", "command=", "-p", str(pid)]))[1]
            if match in line:
                kill_tree(pid, 0 if WIN else 5)
        path.unlink(missing_ok=True)
