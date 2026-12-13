"""명령줄 시작점. 인자가 없으면 관리 창을 엶."""
from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

from .tools import TOOLS
from .util import FROZEN, WIN, HsmError


def _help() -> str:
    def line(t: dict) -> str:
        need = " ".join("<이름>" if r == "id" else f"{r}=…" for r in t["inputSchema"]["required"])
        return f"hsm {t['name']} {need}\n    {t['description']}"

    items = ", ".join(list(TOOLS["update"]["inputSchema"]["properties"])[1:])
    return f"""hsm
    관리 창을 엶(관리자가 꺼져 있으면 켬)
hsm autostart on | off
    로그인할 때 자동 시작을 켬 | 끔
hsm manager start | stop
    관리자를 켬 | 관리자와 모든 사이트를 끔
hsm mcp
    Claude Code·Codex 가 연결하는 MCP 서버

사이트 명령(결과는 JSON)
{chr(10).join(map(line, TOOLS.values()))}

항목은 이름=값으로 씀. 예: hsm add blog kind=static dir=. port=8080 lan=true
객체는 JSON 으로 씀.   예: hsm update blog 'tls={{"cert":"/경로/cert.pem","key":"/경로/key.pem"}}'
바꿀 수 있는 항목: {items}"""


def _parse(args: list[str], props: dict) -> dict:
    """이름=값 → dict. 숫자·true·null·객체는 JSON 으로 읽고 나머지는 글자로 둠"""
    out = {}
    for i, a in enumerate(args):
        k, eq, v = a.partition("=")
        if i == 0 and not eq:
            out["id"] = a
            continue
        if not eq or k not in props:
            raise HsmError(f"알 수 없는 항목: {a}")
        if props[k]["type"] == "string":
            out[k] = os.path.abspath(v) if k == "dir" else v
        else:
            try:
                out[k] = json.loads(v)
            except ValueError:
                out[k] = v
    return out


def _site_command(name: str, args: list[str]) -> int:
    from .client import call
    schema = TOOLS[name]["inputSchema"]
    parsed = _parse(args, schema["properties"])
    if missing := [r for r in schema["required"] if r not in parsed]:
        raise HsmError(f"필요한 항목: {', '.join(missing)}")
    r = call(name, parsed)
    print(r["text"] if name == "logs" else json.dumps(r, ensure_ascii=False, indent=2))
    if name == "php_extension" and "job" in r:
        return _follow_job()
    return 1 if r.get("state") == "error" else 0


def _follow_job() -> int:
    """확장 설치가 끝날 때까지 기다리며 나온 글을 보여 줌"""
    import time
    from .client import post
    while (job := post("php_job"))["running"]:
        time.sleep(1)
    print(job["log"])
    return 0 if job["ok"] else 1


def _run(args: list[str]) -> int:
    if args and args[0] in TOOLS:
        return _site_command(args[0], args[1:])
    match args:
        case [] | ["--tray"]:
            if FROZEN:
                name = "Hossam Site Manager.exe" if WIN else "Hossam Site Manager"
                subprocess.Popen([str(Path(sys.executable).with_name(name)), *args])
            else:
                from .gui import main as gui
                return gui()
        case ["run"]:
            from .server import serve
            serve()
        case ["mcp"]:
            from .mcp import serve
            serve()
        case ["manager", "start"]:
            from .client import start_up
            start_up()
            print("관리자가 켜져 있음")
        case ["manager", "stop"]:
            from .client import shut_down
            shut_down()
            print("관리자와 모든 사이트를 끔")
        case ["autostart", "on" | "off" as value]:
            from .autostart import set_enabled
            set_enabled(value == "on")
            print("로그인할 때 자동으로 시작함" if value == "on" else "자동 시작을 끔. 관리자는 지금 켜져 있음")
        case ["help" | "-h" | "--help"]:
            print(_help())
        case _:
            raise HsmError(f"알 수 없는 명령: {' '.join(args)}\n\n{_help()}")
    return 0


def main() -> int:
    # 창용 실행 파일에는 표준 출력이 없음(None). Windows 콘솔은 기본이 UTF-8 이 아님
    for stream in (sys.stdin, sys.stdout, sys.stderr):
        if stream:
            stream.reconfigure(encoding="utf-8")
    try:
        return _run(sys.argv[1:])
    except (HsmError, OSError) as e:
        print(e, file=sys.stderr)
        return 1
