"""Claude Code·Codex 가 표준 입출력으로 부르는 MCP 서버. 한 줄에 JSON-RPC 메시지 하나."""
from __future__ import annotations

import json
import sys

from . import __version__
from .client import call
from .tools import TOOLS
from .util import HsmError


def _use(name: str, args: dict) -> str:
    if name not in TOOLS:
        raise HsmError(f"없는 도구: {name}")
    if unknown := args.keys() - TOOLS[name]["inputSchema"]["properties"].keys():
        raise HsmError(f"받지 않는 항목: {', '.join(sorted(unknown))}")
    r = call(name, args)
    return r["text"] or "(로그 없음)" if name == "logs" else json.dumps(r, ensure_ascii=False, indent=2)


def _answer(method: str, params: dict) -> dict | None:
    if method == "initialize":
        return {"protocolVersion": params.get("protocolVersion", "2025-06-18"), "capabilities": {"tools": {}},
                "serverInfo": {"name": "hossam-site-manager", "version": __version__},
                "instructions": "이 컴퓨터에서 정적·Flask·Express·PHP 사이트를 띄우고, 사용자가 설치한 Apache 의 설정과 가상 호스트, PHP 확장을 관리함. 먼저 list 로 상태를 보고, error 면 logs 로 까닭을 확인함"}
    if method == "ping":
        return {}
    if method == "tools/list":
        return {"tools": list(TOOLS.values())}
    if method == "tools/call":
        try:
            return {"content": [{"type": "text", "text": _use(params.get("name", ""), params.get("arguments") or {})}]}
        except (HsmError, OSError) as e:
            return {"isError": True, "content": [{"type": "text", "text": str(e)}]}
    return None


def serve() -> None:
    for line in sys.stdin:
        out: dict = {"jsonrpc": "2.0", "id": None}
        try:
            m = json.loads(line)
        except ValueError:
            out["error"] = {"code": -32700, "message": "JSON 이 아님"}
        else:
            if "id" not in m:
                continue  # 답하지 않는 알림
            out["id"] = m["id"]
            result = _answer(m.get("method", ""), m.get("params") or {})
            if result is None:
                out["error"] = {"code": -32601, "message": f"없는 메서드: {m.get('method')}"}
            else:
                out["result"] = result
        print(json.dumps(out, ensure_ascii=False), flush=True)
