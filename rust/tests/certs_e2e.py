"""인증서 도구를 명령줄과 MCP 로 불러 확인함. 맥 전용, Caddy 를 내려받으므로 인터넷이 필요함.

    python3 rust/tests/certs_e2e.py rust/target/release/mallang-site-manager

임시 데이터 폴더·HOME 과 포트 4691·4692·8447 을 씀. Homebrew 의 Apache 가 있으면 임시 설정 파일로 가상 호스트도 확인함(Apache 를 켜지 않음). 신뢰 등록은 운영체제의 암호 창이 떠서 하지 않음.
치운 시험 파일(hsm-e2e-*)은 휴지통에 남음.
"""
import json
import os
import shutil
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HSM = str(Path(sys.argv[1]).resolve())
ROOT = Path(tempfile.mkdtemp(prefix="hsm-certs-")).resolve()
DATA = ROOT / "data"
ENV = {k: v for k, v in os.environ.items() if k not in ("CLAUDE_CONFIG_DIR", "CODEX_HOME")}
ENV |= {"HOME": str(ROOT / "home"), "HSM_DATA_DIR": str(DATA), "HSM_NO_TRAY": "1"}
for d in ("home", "data", "web", "web2"):
    (ROOT / d).mkdir()
for d in ("web", "web2"):
    (ROOT / d / "index.html").write_text("hello")
BREW = Path("/opt/homebrew/opt/httpd")
HTTPD = BREW / "bin/httpd"
(DATA / "config.json").write_text(json.dumps({"port": 4691, "httpd": str(HTTPD), "httpdConf": str(ROOT / "httpd.conf")}))
if HTTPD.exists():
    modules = "".join(f"LoadModule {m}_module {BREW}/lib/httpd/modules/mod_{m}.so\n" for m in ("mpm_prefork", "unixd", "authz_core", "dir", "socache_shmcb", "ssl"))
    (ROOT / "httpd.conf").write_text(f'ServerRoot "{ROOT}"\nListen 127.0.0.1:8446\nServerName localhost\nPidFile {ROOT}/httpd.pid\nErrorLog {ROOT}/error.log\nDocumentRoot "{ROOT}/web"\n{modules}')
OUT: list[str] = []  # 키의 내용이 나오지 않는지 마지막에 봄
CERTS = ROOT / "certs"


def run(*args):
    r = subprocess.run([HSM, *args], env=ENV, capture_output=True, text=True, timeout=150)
    OUT.append(r.stdout + r.stderr)
    return r


def hsm(*args):
    r = run(*args)
    assert r.returncode == 0, r.stdout + r.stderr
    return json.loads(r.stdout)


def fails(why, *args):
    r = run(*args)
    assert r.returncode != 0 and why in r.stderr, (args, r.stdout, r.stderr)


def mcp(*calls):
    asks = [{"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": {"name": n, "arguments": a}} for i, (n, a) in enumerate(calls)]
    text = subprocess.run([HSM, "mcp"], env=ENV, input="".join(json.dumps(a) + "\n" for a in asks), capture_output=True, text=True, timeout=150).stdout
    OUT.append(text)
    return {r["id"]: r["result"] for r in map(json.loads, text.splitlines())}


def site(name):
    return next(s for s in hsm("list")["sites"] if s["id"] == name)


def served(name, ca):
    """지금 사이트가 내보내는 인증서의 일련번호. ca 로 검증되지 않으면 오류"""
    import socket
    ctx = ssl.create_default_context(cafile=ca)
    with ctx.wrap_socket(socket.create_connection(("127.0.0.1", site(name)["port"]), 5), server_hostname="localhost") as s:
        return s.getpeercert()["serialNumber"]


def mcp_does_not_wait():
    """신뢰 등록이 답을 기다리는 동안 MCP 의 다른 도구가 먼저 답하는지, 늦게 답하는 가짜 관리자로 봄"""
    class Fake(BaseHTTPRequestHandler):
        def do_POST(self):
            self.rfile.read(int(self.headers["Content-Length"]))
            if self.path == "/ca_trust":
                time.sleep(3)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(json.dumps({"path": self.path}).encode())

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 4692), Fake)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    fake = ROOT / "fake"
    fake.mkdir()
    (fake / "config.json").write_text('{"port": 4692}')
    ask = [{"id": i, "method": "tools/call", "params": {"name": n, "arguments": a}} for i, (n, a) in enumerate([("ca_trust", {"ca": "x", "on": True}), ("certs", {}), ("list", {})])]
    out = subprocess.run([HSM, "mcp"], env=ENV | {"HSM_DATA_DIR": str(fake)}, input="".join(json.dumps(a) + "\n" for a in ask), capture_output=True, text=True, timeout=30).stdout
    server.shutdown()
    assert [json.loads(line)["id"] for line in out.splitlines()] == [1, 2, 0], out


def main():
    hsm("add", "web", "kind=static", f"dir={ROOT}/web")
    hsm("add", "web2", "kind=static", f"dir={ROOT}/web2")
    end = time.time() + 60
    while site("web")["state"] != "running":
        assert time.time() < end, site("web")
        time.sleep(0.3)

    # 만들기, 가져오기, 목록
    ca = hsm("ca_create", "name=hsm-e2e-ca", f"dir={CERTS}")["cert"]
    fails("이미 있어", "ca_create", "name=hsm-e2e-ca", f"dir={CERTS}")
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "hsm-e2e-own.key", "-out", "hsm-e2e-own.crt", "-days", "90", "-subj", "/CN=own",
                    "-addext", "keyUsage=critical,keyCertSign"], cwd=ROOT, check=True, capture_output=True)
    own = str(ROOT / "hsm-e2e-own.crt")
    hsm("ca_add", f"cert={own}", f"key={ROOT}/hsm-e2e-own.key")
    assert [c["cert"] for c in hsm("certs")["cas"]] == [ca, own]
    assert (CERTS / "hsm-e2e-ca.key").stat().st_mode & 0o777 == 0o600

    # 발급과 바로 적용. 다른 기기 접속은 그대로
    issue = ("cert_issue", f"ca={ca}", "name=hsm-e2e-web", f"dir={CERTS}", 'hosts=["localhost","127.0.0.1"]')
    fails("그런 사이트가 없음", *issue, "site=nope")
    assert not (CERTS / "hsm-e2e-web.crt").exists()
    made = hsm(*issue, "site=web")
    cert = made["cert"]
    assert made["site"]["tls"]["cert"] == cert and made["site"]["lan"] is False
    first = served("web", ca)
    fails("다른 기기 접속", "share", "web")

    # 다시 발급. 인자가 없으면 그대로 두고, 바꾸면 쓰던 사이트가 곧바로 새 인증서를 내보냄
    fails("이미 있어", *issue)
    assert served("web", ca) == first
    again = hsm(*issue, "replace=true")
    assert len(again["trashed"]) == 2 and served("web", ca) != first
    assert len(hsm("certs")["certs"]) == 1
    fails("다른 CA", "cert_issue", f"ca={ca}", "name=hsm-e2e-ca", f"dir={CERTS}", 'hosts=["localhost"]', "replace=true")
    # 다른 CA 로 다시 발급하면 CA 내려받기도 그 CA 로 바뀜
    hsm("cert_issue", f"ca={own}", *issue[2:], "replace=true")
    assert site("web")["ca"]["cert"] == own and served("web", own)
    hsm(*issue, "replace=true")

    # 적용, 다른 기기 접속, QR 주소, 풀기
    assert hsm("cert_apply", "web2", f"cert={cert}", "lan=true")["lan"] is True
    assert hsm("cert_apply", "web2", f"cert={cert}")["lan"] is True
    assert hsm("share", "web2")["ca"]["url"].endswith(".crt")
    off = hsm("cert_apply", "web2", "cert=null", "lan=false")
    assert not off.get("tls") and not off.get("ca") and off["lan"] is False

    # 치우기. 쓰는 곳을 알리고 멈춤
    fails("사이트 web", "cert_forget", f"cert={cert}", "trash=true")
    fails("사이트 web", "cert_forget", f"cert={ca}", "trash=true")
    fails("true 또는 false", "cert_forget", f"cert={cert}", "trash=yes")
    fails("목록에 없는", "cert_forget", f"cert={ROOT}/web/index.html", "trash=true")
    assert Path(cert).exists() and Path(ca).exists() and site("web")["tls"]["cert"] == cert
    used = ["사이트 web"]
    if HTTPD.exists():
        hsm("vhost", "name=a.localhost", f"root={ROOT}/web", "port=8447", f"cert={cert}", f"key={made['key']}")
        hsm("vhost", "name=b.localhost", f"root={ROOT}/web2", "port=8447", f"cert={cert}", f"key={made['key']}", "indexes=true")
        used += ["가상 호스트 a.localhost:8447", "가상 호스트 b.localhost:8447"]
        fails("가상 호스트 a.localhost:8447", "cert_forget", f"cert={cert}", "trash=true")
    gone = hsm("cert_forget", f"cert={ca}", "trash=true", "force=true")
    if HTTPD.exists():
        hosts = hsm("list")["apache"]["vhosts"]
        assert [(v["name"], v["cert"], v["port"], v["indexes"]) for v in hosts] == [("a.localhost", None, 8447, False), ("b.localhost", None, 8447, True)], hosts
    assert gone["httpsOff"] == used and len(gone["trashed"]) == 2 and not Path(ca).exists()
    assert not site("web").get("tls") and urllib.request.urlopen(site("web")["url"], timeout=5).read() == b"hello"
    # 목록에서만 빼면 파일은 남음
    assert hsm("cert_forget", f"cert={own}")["trashed"] == [] and Path(own).exists()

    # MCP. 잘못된 신뢰 등록 요청은 창을 띄우기 전에 오류로 끝남
    r = mcp(("certs", {}), ("ca_trust", {"ca": cert}), ("ca_trust", {"ca": "/no.crt", "on": True}), ("cert_forget", {"cert": cert, "trash": True}), ("certs", {}))
    assert [bool(r[i].get("isError")) for i in range(5)] == [False, True, True, False, False], r
    left = json.loads(r[4]["content"][0]["text"])
    assert left["cas"] == left["certs"] == [] and not Path(cert).exists()

    logs = "".join(p.read_text(errors="replace") for p in (DATA / "logs").rglob("*") if p.is_file())
    assert "PRIVATE KEY" not in "".join(OUT) + logs + (DATA / "certs.json").read_text()
    mcp_does_not_wait()
    print("모두 통과")


try:
    main()
finally:
    run("manager", "stop")
    shutil.rmtree(ROOT, ignore_errors=True)
