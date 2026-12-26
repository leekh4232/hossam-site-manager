"""관리자 프로세스. 창·명령·AI 가 이 API(127.0.0.1)로 사이트를 다룸."""
from __future__ import annotations

import hmac
import json
import secrets
import signal
import sys
import threading
import traceback
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from socketserver import TCPServer

from . import manager
from .util import DATA, FROZEN, WIN, HsmError, config, ensure_data_dir, write_private

TOKEN = DATA / "token"


def serve() -> None:
    if WIN and FROZEN:
        # 실행 파일로 묶으면 DLL 검색 폴더가 바뀌어 있고 자식이 물려받음. Caddy·Python·Node 를 위해 되돌림
        import ctypes
        ctypes.windll.kernel32.SetDllDirectoryW(None)
    ensure_data_dir()
    if not TOKEN.exists():
        write_private(TOKEN, secrets.token_hex(32))
    token = f"Bearer {TOKEN.read_text()}".encode()
    done = threading.Event()

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        timeout = 30

        def log_message(self, *_args) -> None:
            pass

        def reply(self, status: int, value) -> None:
            body = json.dumps(value, ensure_ascii=False).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(body)
            self.close_connection = True

        def do_POST(self) -> None:
            # 토큰은 현재 사용자만 읽는 파일에 있어, 웹 페이지나 다른 사용자는 부르지 못함
            if not hmac.compare_digest(self.headers.get("Authorization", "").encode(), token):
                return self.reply(401, {"error": "접속 확인이 필요함"})
            size = int(self.headers.get("Content-Length") or 0)
            if size > 1_000_000:
                return self.reply(413, {"error": "요청이 너무 큼"})
            try:
                args = json.loads(self.rfile.read(size) or b"{}")
                if not isinstance(args, dict):
                    raise HsmError("요청은 JSON 객체여야 함")
                if self.path == "/shutdown":
                    self.reply(200, {})
                    return done.set()
                self.reply(200, manager.call(self.path[1:], args))
            except (HsmError, ValueError) as e:
                self.reply(400, {"error": str(e)})
            except Exception as e:
                traceback.print_exc()
                self.reply(500, {"error": f"관리자 오류: {e}"})

    class Server(ThreadingHTTPServer):
        daemon_threads = True
        allow_reuse_address = not WIN  # Windows 에서는 남이 쓰는 포트까지 열리는 뜻이라 끔

        def server_bind(self) -> None:
            # HTTPServer 의 것은 컴퓨터 이름을 DNS 로 찾느라 수십 초 걸릴 수 있음. 그 이름은 쓰지 않음
            TCPServer.server_bind(self)

    # 포트를 먼저 잡아, 관리자가 둘 떠서 같은 사이트를 건드리는 일을 막음
    server = Server(("127.0.0.1", config()["port"]), Handler)
    for s in (signal.SIGTERM, signal.SIGINT):
        signal.signal(s, lambda *_: done.set())
    threading.Thread(target=server.serve_forever, daemon=True).start()
    threading.Thread(target=manager.start, daemon=True).start()
    while not done.wait(1 if WIN else None):  # Windows 는 끝없이 기다리면 신호를 받지 못함
        pass
    # 사이트를 모두 끈 뒤에 포트를 놓음. 먼저 놓으면 「모두 끔」으로 본 쪽이 아직 도는 사이트를 보게 됨
    manager.stop()
    server.shutdown()
    server.server_close()
    sys.stdout.flush()
