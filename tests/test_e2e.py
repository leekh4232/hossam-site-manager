"""임시 데이터 폴더에서 관리자를 실제로 띄워 확인함(Caddy·Flask 를 내려받으므로 인터넷이 필요함)."""
import base64
import json
import os
import shutil
import signal
import ssl
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

import pytest

pytestmark = pytest.mark.skipif(sys.platform != "darwin", reason="맥에서만 시험함")
PORT = 4590


class Env:
    def __init__(self, root: Path):
        self.root, self.data = root, root / "data"
        self.env = {**os.environ, "HSM_DATA_DIR": str(self.data)}

    def put(self, path: str, text: str) -> None:
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text)

    def run(self, *args):
        return subprocess.run([sys.executable, "-m", "hsm", *args], env=self.env, capture_output=True, text=True, timeout=200)

    def hsm(self, *args):
        r = self.run(*args)
        assert r.returncode == 0, r.stdout + r.stderr
        try:
            return json.loads(r.stdout)
        except ValueError:
            return r.stdout

    def fails(self, *args) -> str:
        r = self.run(*args)
        assert r.returncode != 0, f"실패해야 함: {args}"
        return r.stdout + r.stderr

    def api(self, name, args, token=None):
        token = token if token is not None else (self.data / "token").read_text()
        return fetch(f"http://127.0.0.1:{PORT}/{name}", data=json.dumps(args).encode(), headers={"Authorization": f"Bearer {token}"})

    def site(self, name):
        return next(s for s in self.hsm("list")["sites"] if s["id"] == name)


def fetch(url, data=None, headers=None, context=None):
    """(상태, 본문). 연결하지 못하면 (0, 까닭)"""
    try:
        with urllib.request.urlopen(urllib.request.Request(url, data, headers or {}), timeout=10, context=context) as r:
            return r.status, r.read().decode()
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()
    except OSError as e:
        return 0, str(e)


def until(ok, seconds=20):
    end = time.monotonic() + seconds
    while not ok():
        assert time.monotonic() < end, "시간 안에 되지 않음"
        time.sleep(0.2)


@pytest.fixture(scope="module")
def e(tmp_path_factory):
    e = Env(tmp_path_factory.mktemp("hsm").resolve())
    # httpd: 사용자의 Apache 를 건드리지 않게 막음
    e.put("data/config.json", json.dumps({"port": PORT, "httpd": "/no/httpd", "httpdConf": str(e.root / "no.conf")}))
    e.put("web/public/index.html", "hello-static")
    e.put("web/public/.env", "SECRET=1")
    e.put("web/public/.git/config", "x")
    e.put("flask/requirements.txt", "flask\n")
    e.put("flask/wsgi.py", """import os
from flask import Flask, request
app = Flask(__name__)
@app.get('/')
def home(): return 'v1 ' + os.environ.get('GREETING', '-') + ' ' + os.environ['DATA_DIR']
@app.get('/ip')
def ip(): return request.remote_addr + ' ' + request.scheme
@app.get('/die')
def die(): os._exit(3)
@app.post('/up')
def up(): return str(len(request.get_data()))
""")
    e.put("express/package.json", '{"name":"t","version":"1.0.0"}')
    e.put("express/server.js", "require('http').createServer((q, r) => r.end('hello-node')).listen(process.env.PORT, process.env.HOST)")
    e.put("broken/server.js", "throw new Error('boom-marker')")
    e.put("ca.cnf", "[req]\ndistinguished_name=dn\nx509_extensions=v3\n[dn]\n[v3]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n")
    e.put("site.ext", "subjectAltName=IP:127.0.0.1\nauthorityKeyIdentifier=keyid\n")

    def openssl(line):
        subprocess.run(["openssl", *line.split()], cwd=e.root, check=True, capture_output=True)

    for ca in ("ca", "other"):
        openssl(f"req -x509 -newkey rsa:2048 -nodes -keyout {ca}.key -out {ca}.crt -days 90 -subj /CN=hsm-{ca} -config ca.cnf")
    openssl("req -newkey rsa:2048 -nodes -keyout site.key -out site.csr -subj /CN=localhost")
    openssl("x509 -req -in site.csr -CA ca.crt -CAkey ca.key -CAcreateserial -out site.crt -days 60 -extfile site.ext")
    yield e
    e.run("manager", "stop")
    shutil.rmtree(e.root, ignore_errors=True)


def test_static(e):
    s = e.hsm("add", "web", "kind=static", f"dir={e.root}/web", "port=24801")
    assert (s["state"], s["root"]) == ("running", "public")
    assert fetch(s["url"]) == (200, "hello-static")
    assert fetch(s["url"] + ".env")[0] == 404
    assert fetch(s["url"] + ".git/config")[0] == 404
    assert "200 GET /" in e.hsm("logs", "web")


def test_api_needs_token(e):
    assert e.api("list", {}, token="x")[0] == 401
    assert e.api("list", {}, token="")[0] == 401
    assert e.api("__class__", {})[0] == 400
    assert e.api("stop", {"nope": 1})[0] == 400
    assert (e.data / "token").stat().st_mode & 0o077 == 0
    assert e.data.stat().st_mode & 0o077 == 0


def test_password(e):
    url = "http://127.0.0.1:24801/"

    def basic(text):
        return fetch(url, headers={"Authorization": "Basic " + base64.b64encode(text.encode()).decode()})[0]

    assert e.api("update", {"id": "web", "auth": {"user": "me", "password": "pw-plain"}})[0] == 200
    assert (fetch(url)[0], basic("me:pw-plain"), basic("me:wrong")) == (401, 200, 401)
    assert "pw-plain" not in (e.data / "sites.json").read_text()
    assert "$2" not in json.dumps(e.hsm("list"))
    # 비밀번호를 비우면 그대로 둠
    assert e.api("update", {"id": "web", "auth": {"user": "you"}})[0] == 200
    assert basic("you:pw-plain") == 200
    assert e.api("update", {"id": "web", "auth": None})[0] == 200
    assert fetch(url)[0] == 200


def test_flask(e):
    e.hsm("add", "fl", "kind=flask", f"dir={e.root}/flask", "dataDir=data/", "maxBodyMB=1", 'vars={"GREETING":"hi"}')
    until(lambda: e.site("fl")["state"] not in ("installing", "starting"), 180)
    s = e.site("fl")
    assert s["state"] == "running", s["message"]
    assert fetch(s["url"]) == (200, f"v1 hi {e.root}/flask/data")
    assert fetch(s["url"] + "ip")[1] == "127.0.0.1 http"
    assert fetch(s["url"] + "up", data=b"x" * 2 * 1024 * 1024)[0] in (413, 0)
    assert fetch(s["url"] + "up", data=b"x" * 1000) == (200, "1000")
    assert '"hi"' not in json.dumps(s)
    fetch(s["url"] + "die")
    until(lambda: fetch(s["url"])[0] == 200)
    assert "code=3" in e.hsm("logs", "fl")
    # 코드를 바꾼 뒤 다시 시작하면 새 코드가 뜸
    wsgi = e.root / "flask/wsgi.py"
    wsgi.write_text(wsgi.read_text().replace("v1 ", "v2 "))
    assert e.hsm("restart", "fl")["state"] == "running"
    assert fetch(s["url"])[1].startswith("v2 hi")
    assert e.hsm("update", "fl", 'vars={"GREETING":null}')["state"] == "running"
    assert fetch(s["url"])[1].startswith("v2 - ")


def test_express(e):
    s = e.hsm("add", "ex", "kind=express", f"dir={e.root}/express")
    assert s["state"] == "running", s["message"]
    assert fetch(s["url"]) == (200, "hello-node")
    assert e.hsm("stop", "ex")["state"] == "stopped"
    assert fetch(s["url"])[0] == 0
    assert e.hsm("start", "ex")["state"] == "running"
    assert '"state": "error"' in e.fails("add", "bad", "kind=express", f"dir={e.root}/broken")
    assert "boom-marker" in e.hsm("logs", "bad")
    e.hsm("remove", "bad")
    assert (e.root / "broken/server.js").exists()


def test_reload(e):
    server = e.root / "live/server.js"
    e.put("live/server.js", "require('http').createServer((q, r) => r.end('one')).listen(process.env.PORT, process.env.HOST)")
    s = e.hsm("add", "live", "kind=express", f"dir={e.root}/live", "dataDir=store", "reload=true")
    assert s["reload"] is True and fetch(s["url"]) == (200, "one")

    def restarts():
        return e.hsm("logs", "live").count("코드가 바뀌어")

    time.sleep(2.5)
    # 코드가 아닌 파일, 데이터 폴더와 node_modules 안의 파일로는 다시 시작하지 않음
    for path in ("live/app.db", "live/store/x.js", "live/node_modules/x/index.js"):
        e.put(path, "1")
    time.sleep(3.5)
    assert restarts() == 0
    code = server.read_text()
    server.write_text(code.replace("one", "two"))
    until(lambda: fetch(s["url"]) == (200, "two"))
    # 잘못 저장해 앱이 죽어도 고쳐 저장하면 되살아남
    server.write_text("throw new Error('oops')")
    until(lambda: "oops" in e.hsm("logs", "live"))
    server.write_text(code.replace("one", "three"))
    until(lambda: fetch(s["url"]) == (200, "three"))
    time.sleep(2.5)
    assert restarts() == 3
    e.hsm("update", "live", "reload=false")
    server.write_text(code)
    time.sleep(3.5)
    assert fetch(s["url"]) == (200, "three")
    # 꺼 둔 사이트는 저장해도 켜지 않음
    e.hsm("update", "live", "reload=true")
    e.hsm("stop", "live")
    server.write_text(code.replace("one", "four"))
    time.sleep(3.5)
    assert e.site("live")["state"] == "stopped"
    e.hsm("remove", "live")


def test_https_and_ca(e):
    r = e.root
    tls = "tls=" + json.dumps({"cert": f"{r}/site.crt", "key": f"{r}/site.key"})

    def ca(name):
        return "ca=" + json.dumps({"cert": f"{r}/{name}", "port": 24802})

    s = e.hsm("update", "web", tls, ca("ca.crt"))
    assert s["url"] == "https://127.0.0.1:24801/"
    assert fetch(s["url"], context=ssl.create_default_context(cafile=r / "ca.crt")) == (200, "hello-static")
    assert fetch("http://127.0.0.1:24802/ca.crt") == (200, (r / "ca.crt").read_text())
    assert fetch("http://127.0.0.1:24802/")[0] == 404
    assert "짝이 맞지 않음" in e.fails("update", "web", "tls=" + json.dumps({"cert": f"{r}/site.crt", "key": f"{r}/ca.key"}))
    # 개인 키가 섞인 파일, 다른 CA, CA 가 아닌 인증서는 내보내지 않음
    e.put("mixed.crt", (r / "ca.crt").read_text() + (r / "ca.key").read_text())
    assert "하나만 있어야 함" in e.fails("update", "web", ca("mixed.crt"))
    assert "서명되지 않음" in e.fails("update", "web", ca("other.crt"))
    assert "CA 인증서가 아님" in e.fails("update", "web", ca("site.crt"))
    openssl = subprocess.run(["openssl", "x509", "-in", r / "ca.crt", "-noout", "-fingerprint", "-sha256"], capture_output=True, text=True).stdout
    e.hsm("update", "web", "lan=true")
    share = json.loads(e.api("share", {"id": "web"})[1])
    assert share["ca"]["sha256"] == openssl.strip().split("=")[1]
    e.hsm("update", "web", "lan=false")


def test_bad_values_keep_state(e):
    assert "web 사이트가 씀" in e.fails("update", "ex", "port=24801")
    assert "관리자가 씀" in e.fails("update", "ex", f"port={PORT}")
    assert "상대 경로" in e.fails("update", "web", "root=../flask")
    assert "쓸 수 없는 이름" in e.fails("update", "fl", 'vars={"PORT":"1"}')
    assert "이름은" in e.fails("add", "../x", "kind=static", f"dir={e.root}/web")
    assert "종류는" in e.fails("add", "xx", "kind=ruby", f"dir={e.root}/web")
    assert fetch(e.site("ex")["url"])[0] == 200


def test_mcp(e):
    asks = [("initialize", {"protocolVersion": "2025-06-18"}), ("tools/list", {}),
            ("tools/call", {"name": "restart", "arguments": {"id": "ex"}}),
            ("tools/call", {"name": "stop", "arguments": {"id": "nope"}}),
            ("tools/call", {"name": "update", "arguments": {"id": "web", "auth": None}}), ("nope", {})]
    lines = "".join(json.dumps({"jsonrpc": "2.0", "id": i, "method": m, "params": p}) + "\n" for i, (m, p) in enumerate(asks))
    lines += json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n"
    out = subprocess.run([sys.executable, "-m", "hsm", "mcp"], env=e.env, input=lines, capture_output=True, text=True, timeout=60).stdout
    r = [json.loads(line) for line in out.splitlines()]
    assert len(r) == len(asks)
    assert r[0]["result"]["serverInfo"]["name"] == "hossam-site-manager"
    assert len(r[1]["result"]["tools"]) == 18
    assert json.loads(r[2]["result"]["content"][0]["text"])["state"] == "running"
    assert r[3]["result"]["isError"] and r[4]["result"]["isError"]
    assert r[5]["error"]["code"] == -32601


def test_survives_kill(e):
    """관리자가 강제로 죽어도 다시 켜면 그대로 뜨고, 문제 있는 사이트는 다른 사이트를 막지 않음"""
    pid = int(subprocess.run(["lsof", "-nP", f"-tiTCP:{PORT}", "-sTCP:LISTEN"], capture_output=True, text=True).stdout)
    os.kill(pid, signal.SIGKILL)
    (e.root / "site.crt").unlink()
    time.sleep(0.5)
    e.hsm("manager", "start")
    until(lambda: e.site("fl")["state"] == e.site("ex")["state"] == "running")
    assert fetch(e.site("fl")["url"])[0] == 200
    web = e.site("web")
    assert web["state"] == "error" and "인증서 파일이 없음" in web["message"]


def test_stop_leaves_nothing(e):
    url = e.site("fl")["url"]
    e.hsm("manager", "stop")
    assert fetch(url)[0] == 0
    assert fetch(f"http://127.0.0.1:{PORT}/")[0] == 0
    left = [line for line in subprocess.run(["ps", "-axo", "command"], capture_output=True, text=True).stdout.splitlines() if str(e.data) in line]
    assert left == []
