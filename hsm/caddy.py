"""바깥 요청을 받는 웹 서버 Caddy 의 내려받기, 설정, 제어."""
from __future__ import annotations

import hashlib
import http.client
import json
import platform
import re
import shutil
import socket
import tempfile
import time
from pathlib import Path

from .proc import RUN_DIR, Spec
from .sites import is_static, site_root
from .tls import read_ca
from .util import DATA, WIN, HsmError, config, run, write_json

VERSION = "2.11.9"
EXE = DATA / "bin" / f"caddy-{VERSION}{'.exe' if WIN else ''}"
CA_PATH = "/ca.crt"


def _socket_path() -> str:
    # 유닉스 소켓 경로는 104바이트를 넘지 못함
    path = str(RUN_DIR / "caddy.sock")
    return path if len(path.encode()) < 100 else f"/tmp/hsm-{hashlib.sha256(path.encode()).hexdigest()[:12]}.sock"


def _admin_listen() -> str:
    # Windows 의 Python 은 유닉스 소켓을 지원하지 않아 127.0.0.1 을 씀
    return f"tcp/127.0.0.1:{config()['port'] + 1}" if WIN else f"unix/{_socket_path()}|0600"


class _UnixConnection(http.client.HTTPConnection):
    def connect(self) -> None:
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.settimeout(self.timeout)
        self.sock.connect(_socket_path())


def _admin(method: str, path: str, body: dict | None = None, timeout: float = 15) -> tuple[int, str]:
    data = None if body is None else json.dumps(body)
    for last in (False, True):
        c = http.client.HTTPConnection("127.0.0.1", config()["port"] + 1, timeout=timeout) if WIN else _UnixConnection("localhost", timeout=timeout)
        try:
            c.request(method, path, data, {"Content-Type": "application/json"} if data else {})
            r = c.getresponse()
            return r.status, r.read().decode("utf-8", "replace")
        except (ConnectionResetError, http.client.RemoteDisconnected):
            # 설정이 바뀐 직후 첫 요청이 끊길 수 있어 한 번만 다시 보냄. 같은 설정을 다시 보내도 안전함
            if last:
                raise
        finally:
            c.close()
    raise AssertionError


def ensure() -> None:
    """공식 릴리스를 받아 SHA-512 를 확인함. 이미 있으면 받지 않음"""
    if EXE.exists():
        return
    arch = "arm64" if platform.machine().lower() in ("arm64", "aarch64") else "amd64"
    archive = f"caddy_{VERSION}_{'windows' if WIN else 'mac'}_{arch}.{'zip' if WIN else 'tar.gz'}"
    EXE.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=EXE.parent) as tmp:
        for name in (archive, f"caddy_{VERSION}_checksums.txt"):
            # curl 은 맥과 Windows 10 이상에 들어 있고 운영체제의 인증서를 씀
            code, out = run(["curl", "-fsSL", "-o", str(Path(tmp, name)), f"https://github.com/caddyserver/caddy/releases/download/v{VERSION}/{name}"], timeout=300)
            if code:
                raise HsmError(f"Caddy 내려받기 실패: {out.strip()}")
        sums = dict(reversed(line.split()) for line in Path(tmp, name).read_text().splitlines() if line.strip())
        if sums.get(archive) != hashlib.sha512(Path(tmp, archive).read_bytes()).hexdigest():
            raise HsmError(f"Caddy 체크섬이 맞지 않음: {archive}")
        binary = "caddy.exe" if WIN else "caddy"
        code, out = run(["tar", "-xf", str(Path(tmp, archive)), "-C", tmp, binary], timeout=60)
        if code:
            raise HsmError(f"Caddy 압축 풀기 실패: {out.strip()}")
        Path(tmp, binary).chmod(0o755)
        shutil.move(str(Path(tmp, binary)), EXE)


def spec() -> Spec:
    RUN_DIR.mkdir(parents=True, exist_ok=True)
    if not WIN:
        Path(_socket_path()).unlink(missing_ok=True)  # 소켓 파일이 남아 있으면 Caddy 가 열지 못함
    boot = RUN_DIR / "caddy.json"
    write_json(boot, {"admin": {"listen": _admin_listen()}})
    return Spec([str(EXE), "run", "--config", str(boot)], str(RUN_DIR))


def wait_ready() -> None:
    end = time.monotonic() + 15
    while True:
        try:
            if _admin("GET", "/config/", timeout=2)[0] == 200:
                return
        except OSError:
            pass
        if time.monotonic() > end:
            raise HsmError("Caddy 가 15초 안에 뜨지 않음")
        time.sleep(0.1)


def request_stop() -> None:
    _admin("POST", "/stop", timeout=2)


def hash_password(plain: str) -> str:
    """비밀번호는 명령줄이 아니라 표준 입력으로 넘겨 프로세스 목록에 남지 않게 함"""
    out = run([str(EXE), "hash-password", "--algorithm", "bcrypt", "--bcrypt-cost", "12"], input=plain)[1]
    m = re.search(r"\$2[aby]\$\S+", out)
    if not m:
        raise HsmError("비밀번호 해시를 만들지 못함")
    return m[0]


def access_log(site_id: str) -> Path:
    return DATA / "logs" / site_id / "access.log"


def _tag(s: dict) -> str:
    # 인증서 내용이 바뀌면 꼬리표도 달라져 Caddy 가 새 파일을 읽음
    return f"{s['id']}_{hashlib.sha256(Path(s['tls']['cert']).read_bytes()).hexdigest()[:12]}"


def build(sites: list[dict]) -> dict:
    servers, logs, certs = {}, {}, []
    for s in sites:
        host = "0.0.0.0" if s["lan"] else "127.0.0.1"
        log = f"site_{s['id']}"
        logs[log] = {"writer": {"output": "file", "filename": str(access_log(s["id"])), "roll_size_mb": 5, "roll_keep": 2},
                     "encoder": {"format": "json"}, "include": [f"http.log.access.{log}"]}
        handle = []
        if s.get("auth"):  # 맨 앞에 두어 인증 없는 요청은 본문을 읽기 전에 401 로 끝냄
            handle.append({"handler": "authentication", "providers": {"http_basic": {
                "accounts": [{"username": s["auth"]["user"], "password": s["auth"]["hash"]}],
                "hash": {"algorithm": "bcrypt"}, "hash_cache": {}, "realm": "restricted"}}})
        handle.append({"handler": "request_body", "max_size": s["maxBodyMB"] * 1024 * 1024})
        if is_static(s):
            handle.append({"handler": "file_server", "root": site_root(s), "hide": [".git", ".env*", ".DS_Store"]})
        else:
            handle.append({"handler": "reverse_proxy", "upstreams": [{"dial": f"127.0.0.1:{s['innerPort']}", "max_requests": s["maxConcurrent"]}]})
        server = {
            "listen": [f"{host}:{s['port']}"],
            # 자동 발급은 쓰지 않음. 켜면 Caddy 가 자체 인증서를 sudo 로 설치하려 함
            "automatic_https": {"disable": True},
            "routes": [{"handle": handle}],
            "logs": {"default_logger_name": log},
        }
        servers[s["id"]] = server
        if not s.get("tls"):
            continue
        tag = _tag(s)
        certs.append({"certificate": s["tls"]["cert"], "key": s["tls"]["key"], "tags": [tag]})
        server["tls_connection_policies"] = [{"certificate_selection": {"any_tag": [tag]}}]
        if s.get("ca"):
            pem = read_ca(s["ca"]["cert"], s["tls"]["cert"], s["tls"]["key"])[0]
            servers[f"{s['id']}_ca"] = {
                "listen": [f"{host}:{s['ca']['port']}"],
                "automatic_https": {"disable": True},
                "routes": [
                    {"match": [{"path": [CA_PATH]}], "handle": [{"handler": "static_response", "status_code": 200, "body": pem,
                        "headers": {"Content-Type": ["application/x-x509-ca-cert"], "Cache-Control": ["no-store"]}}]},
                    {"handle": [{"handler": "static_response", "status_code": 404}]},
                ],
            }
    return {
        "admin": {"listen": _admin_listen()},
        "logging": {"logs": {"default": {"writer": {"output": "stderr"}, "level": "WARN", "exclude": ["http.log.access"]}, **logs}},
        "apps": {"http": {"servers": servers}, **({"tls": {"certificates": {"load_files": certs}}} if certs else {})},
    }


def apply(sites: list[dict]) -> None:
    """실패하면 Caddy 가 이전 설정을 그대로 씀"""
    status, body = _admin("POST", "/load", build(sites))
    if status != 200:
        raise HsmError(f"웹 서버 설정을 적용하지 못함: {body.strip()[:500]}")
