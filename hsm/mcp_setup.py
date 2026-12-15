"""이 컴퓨터의 Claude Code·Codex 를 찾아 hsm 의 MCP 서버(hsm mcp)를 사용자 범위에 등록함.

설정 파일은 직접 고치지 않고 각 클라이언트의 명령(claude mcp add, codex mcp add)으로 등록함.
창 앱은 셸의 PATH 를 물려받지 않으므로(특히 맥) 로그인 셸의 PATH 와 흔한 설치 위치를 함께 살핌.
"""
from __future__ import annotations

import json
import os
import re
import shutil
import sys
from dataclasses import dataclass
from pathlib import Path

from .util import FROZEN, HOME, WIN, run

NAME = "hsm"
LABELS = {"claude": "Claude Code", "codex": "Codex"}
_MARK = "__HSM_PATH__"


@dataclass
class Target:
    key: str  # claude | codex
    exe: Path | None  # 없으면 설치되어 있지 않음
    current: list[str] | None = None  # 이미 등록된 명령(명령 + 인자). 없으면 None
    error: str = ""  # 등록 상태를 읽지 못한 까닭

    @property
    def label(self) -> str:
        return LABELS[self.key]


def server_command() -> list[str] | None:
    """등록할 명령. 소스로 실행 중이면 None(설치본이 아니라 등록하지 않음)"""
    if not FROZEN:
        return None
    return [str(Path(sys.executable).with_name("hsm.exe" if WIN else "hsm")), "mcp"]


def _login_shell_path() -> list[str]:
    """claude·codex 의 위치를 .zshrc 등에서 PATH 에 넣는 경우가 많아 대화형 로그인 셸에서 PATH 를 읽음"""
    if WIN:
        return []
    shell = os.environ.get("SHELL") or "/bin/zsh"
    code, out = run([shell, "-ilc", f'printf "{_MARK}%s{_MARK}" "$PATH"'], timeout=8)
    m = re.search(f"{_MARK}(.*?){_MARK}", out, re.S)
    return m[1].split(os.pathsep) if m else []


def _common_dirs() -> list[Path]:
    if WIN:
        env = os.environ
        dirs = [Path(env["APPDATA"]) / "npm"] if "APPDATA" in env else []
        if "LOCALAPPDATA" in env:
            local = Path(env["LOCALAPPDATA"])
            dirs += [local / "Microsoft" / "WinGet" / "Links", local / "Programs" / "claude", local / "pnpm"]
        return [*dirs, HOME / ".local" / "bin", HOME / ".bun" / "bin", HOME / "scoop" / "shims"]
    dirs = [HOME / ".local" / "bin", HOME / ".claude" / "local", Path("/opt/homebrew/bin"), Path("/usr/local/bin"),
            HOME / ".npm-global" / "bin", HOME / ".bun" / "bin", HOME / ".volta" / "bin", HOME / "Library" / "pnpm"]
    return dirs + sorted((HOME / ".nvm" / "versions" / "node").glob("*/bin"), reverse=True)


def search_path(login: list[str] | None = None) -> list[str]:
    """찾을 폴더. 지금 PATH, 로그인 셸 PATH, 흔한 설치 위치 순서이며 겹치면 앞의 것만 남김"""
    found = [*os.environ.get("PATH", "").split(os.pathsep), *(_login_shell_path() if login is None else login),
             *map(str, _common_dirs())]
    return [d for d in dict.fromkeys(found) if d]


def find(key: str, path: list[str]) -> Path | None:
    exe = shutil.which(key, path=os.pathsep.join(path))
    return Path(exe) if exe else None


def tool_env(path: list[str]) -> dict[str, str]:
    """npm 으로 설치한 클라이언트는 node 를 PATH 에서 찾으므로 넓힌 PATH 를 넘김"""
    return {"PATH": os.pathsep.join(path), "NO_COLOR": "1"}


def _claude_config() -> Path:
    base = os.environ.get("CLAUDE_CONFIG_DIR")
    return Path(base) / ".claude.json" if base else HOME / ".claude.json"


def registered(t: Target, path: list[str]) -> list[str] | None:
    """사용자 범위에 이미 등록된 hsm 의 명령. 읽기만 함"""
    if t.key == "claude":
        # claude mcp get 은 서버를 띄워 확인하느라 느려서 설정 파일을 읽음
        try:
            data = json.loads(_claude_config().read_text("utf-8"))
        except FileNotFoundError:
            return None
        s = (data.get("mcpServers") or {}).get(NAME)
        return [s.get("command") or s.get("url") or "", *s.get("args", [])] if s else None
    code, out = run([str(t.exe), "mcp", "get", NAME, "--json"], env=tool_env(path))
    if code:
        if "No MCP server" in out:
            return None
        raise RuntimeError(first_line(out))
    s = json.loads(out[out.index("{"):])["transport"]
    return [s.get("command") or s.get("url") or "", *(s.get("args") or [])]


def detect(login: list[str] | None = None) -> tuple[list[Target], list[str]]:
    path = search_path(login)
    targets = []
    for key in LABELS:
        t = Target(key, find(key, path))
        if t.exe:
            try:
                t.current = registered(t, path)
            except Exception as e:
                t.error = str(e) or type(e).__name__
        targets.append(t)
    return targets, path


def add_commands(t: Target, command: list[str], replace: bool) -> list[list[str]]:
    """등록에 쓸 명령들. 경로에 빈칸이 있어도 깨지지 않게 셸을 거치지 않는 인자 배열로 넘김"""
    exe = str(t.exe)
    if t.key == "claude":
        drop = [[exe, "mcp", "remove", "--scope", "user", NAME]] if replace else []
        return [*drop, [exe, "mcp", "add", "--scope", "user", NAME, "--", *command]]
    # codex mcp add 는 같은 이름이 있으면 바꿔 씀
    return [[exe, "mcp", "add", NAME, "--", *command]]


def first_line(text: str) -> str:
    return next((line.strip() for line in text.splitlines() if line.strip()), "알 수 없는 오류")


def register(t: Target, command: list[str], path: list[str]) -> str:
    """성공하면 빈 글, 실패하면 오류 원문 한 줄"""
    for cmd in add_commands(t, command, replace=t.current is not None):
        code, out = run(cmd, env=tool_env(path))
        if code:
            return first_line(out)
    return ""
