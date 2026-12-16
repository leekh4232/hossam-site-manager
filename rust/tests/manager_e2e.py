"""Rust 관리자(hsm run)를 임시 HOME·데이터 폴더에서 띄워 tests/test_e2e.py 와 같은 순서로 확인함.

묶음 B 의 CLI 가 아직 없어 HTTP 를 바로 부르고, CLI 가 하는 「켜는 명령 뒤 45초까지 기다림」만 흉내냄.
MCP 시험(test_mcp)은 묶음 B 몫이라 뺌. Caddy·Flask 를 내려받으므로 인터넷이 필요함. 맥 전용.

    python3 rust/tests/manager_e2e.py rust/target/release/hsm
"""
import base64
import json
import os
import shutil
import signal
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

PORT = 4690
CHANGES = {"add", "update", "start", "restart"}
HSM = Path(sys.argv[1]).resolve()
ROOT = Path(tempfile.mkdtemp(prefix="hsm-rs-")).resolve()
DATA = ROOT / "data"
ENV = {**os.environ, "HOME": str(ROOT / "home"), "HSM_DATA_DIR": str(DATA), "HSM_NO_TRAY": "1"}
STEPS = []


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


def api(name, args, token=None):
    token = token if token is not None else (DATA / "token").read_text()
    return fetch(f"http://127.0.0.1:{PORT}/{name}", data=json.dumps(args).encode(), headers={"Authorization": f"Bearer {token}"})


def hsm(name, **args):
    """CLI 처럼 부름. 실패면 AssertionError, 켜는 명령은 뜨거나 실패할 때까지 기다림"""
    status, body = api(name, args)
    assert status == 200, f"{name} {args}: {status} {body}"
    site = json.loads(body)
    end = time.monotonic() + 45
    while name in CHANGES and time.monotonic() < end:
        site = next(s for s in hsm("list")["sites"] if s["id"] == site["id"])
        if site["state"] not in ("installing", "starting"):
            break
        time.sleep(0.3)
    if name in CHANGES and site.get("state") == "error":
        raise RuntimeError(json.dumps(site, ensure_ascii=False))
    return site


def fails(name, **args) -> str:
    try:
        r = hsm(name, **args)
    except (AssertionError, RuntimeError) as e:
        return str(e)
    raise AssertionError(f"실패해야 함: {name} {args} → {r}")


def site(name):
    return next(s for s in hsm("list")["sites"] if s["id"] == name)


def logs(name):
    return hsm("logs", id=name)["text"]


def put(path, text):
    (ROOT / path).parent.mkdir(parents=True, exist_ok=True)
    (ROOT / path).write_text(text)


def manager_pid():
    out = subprocess.run(["lsof", "-nP", f"-tiTCP:{PORT}", "-sTCP:LISTEN"], capture_output=True, text=True).stdout.split()
    return int(out[0]) if out else None


def rss_kb(pid):
    return int(subprocess.run(["ps", "-o", "rss=", "-p", str(pid)], capture_output=True, text=True).stdout.strip() or 0)


def footprint(pid):
    """macOS footprint 명령의 현재 값과 최고 값 줄"""
    out = subprocess.run(["footprint", "-p", str(pid)], capture_output=True, text=True).stdout
    return " / ".join(line.strip() for line in out.splitlines() if "Footprint" in line or "footprint" in line)[:300]


def launch(timed=False):
    log = open(ROOT / f"run-{time.time():.0f}.log", "ab")
    cmd = [str(HSM), "run"]
    if timed:
        cmd = ["/usr/bin/time", "-l", *cmd]
    p = subprocess.Popen(cmd, env=ENV, stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)
    until(lambda: (DATA / "token").exists() and api("list", {})[0] == 200, 20)
    return p


def step(fn):
    STEPS.append(fn)
    return fn


def setup():
    (ROOT / "home").mkdir()
    put("data/config.json", json.dumps({"port": PORT, "httpd": "/no/httpd", "httpdConf": str(ROOT / "no.conf")}))
    put("web/public/index.html", "hello-static")
    put("web/public/.env", "SECRET=1")
    put("web/public/.git/config", "x")
    put("flask/requirements.txt", "flask\n")
    put("flask/wsgi.py", """import os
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
    put("express/package.json", '{"name":"t","version":"1.0.0"}')
    put("express/server.js", "require('http').createServer((q, r) => r.end('hello-node')).listen(process.env.PORT, process.env.HOST)")
    put("broken/server.js", "throw new Error('boom-marker')")
    put("ca.cnf", "[req]\ndistinguished_name=dn\nx509_extensions=v3\n[dn]\n[v3]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n")
    put("site.ext", "subjectAltName=IP:127.0.0.1\nauthorityKeyIdentifier=keyid\n")

    def openssl(line):
        subprocess.run(["openssl", *line.split()], cwd=ROOT, check=True, capture_output=True)

    for ca in ("ca", "other"):
        openssl(f"req -x509 -newkey rsa:2048 -nodes -keyout {ca}.key -out {ca}.crt -days 90 -subj /CN=hsm-{ca} -config ca.cnf")
    openssl("req -newkey rsa:2048 -nodes -keyout site.key -out site.csr -subj /CN=localhost")
    openssl("x509 -req -in site.csr -CA ca.crt -CAkey ca.key -CAcreateserial -out site.crt -days 60 -extfile site.ext")


@step
def test_static():
    s = hsm("add", id="web", kind="static", dir=f"{ROOT}/web", port=24911)
    assert (s["state"], s["root"]) == ("running", "public"), s
    assert fetch(s["url"]) == (200, "hello-static")
    assert fetch(s["url"] + ".env")[0] == 404
    assert fetch(s["url"] + ".git/config")[0] == 404
    until(lambda: "200 GET /" in logs("web"), 5)


@step
def test_api_needs_token():
    assert api("list", {}, token="x")[0] == 401
    assert api("list", {}, token="")[0] == 401
    assert api("__class__", {})[0] == 400
    assert api("stop", {"nope": 1})[0] == 400
    assert (DATA / "token").stat().st_mode & 0o077 == 0
    assert DATA.stat().st_mode & 0o077 == 0


@step
def test_password():
    url = "http://127.0.0.1:24911/"

    def basic(text):
        return fetch(url, headers={"Authorization": "Basic " + base64.b64encode(text.encode()).decode()})[0]

    assert api("update", {"id": "web", "auth": {"user": "me", "password": "pw-plain"}})[0] == 200
    assert (fetch(url)[0], basic("me:pw-plain"), basic("me:wrong")) == (401, 200, 401)
    assert "pw-plain" not in (DATA / "sites.json").read_text()
    assert "$2" not in json.dumps(hsm("list"))
    assert api("update", {"id": "web", "auth": {"user": "you"}})[0] == 200
    assert basic("you:pw-plain") == 200
    assert api("update", {"id": "web", "auth": None})[0] == 200
    assert fetch(url)[0] == 200


@step
def test_flask():
    api("add", {"id": "fl", "kind": "flask", "dir": f"{ROOT}/flask", "dataDir": "data/", "maxBodyMB": 1, "vars": {"GREETING": "hi"}})
    until(lambda: site("fl")["state"] not in ("installing", "starting"), 180)
    s = site("fl")
    assert s["state"] == "running", s["message"]
    assert fetch(s["url"]) == (200, f"v1 hi {ROOT}/flask/data")
    assert fetch(s["url"] + "ip")[1] == "127.0.0.1 http"
    assert fetch(s["url"] + "up", data=b"x" * 2 * 1024 * 1024)[0] in (413, 0)
    assert fetch(s["url"] + "up", data=b"x" * 1000) == (200, "1000")
    assert '"hi"' not in json.dumps(s)
    fetch(s["url"] + "die")
    until(lambda: fetch(s["url"])[0] == 200)
    assert "code=3" in logs("fl")
    wsgi = ROOT / "flask/wsgi.py"
    wsgi.write_text(wsgi.read_text().replace("v1 ", "v2 "))
    assert hsm("restart", id="fl")["state"] == "running"
    assert fetch(s["url"])[1].startswith("v2 hi")
    assert hsm("update", id="fl", vars={"GREETING": None})["state"] == "running"
    assert fetch(s["url"])[1].startswith("v2 - ")


@step
def test_express():
    s = hsm("add", id="ex", kind="express", dir=f"{ROOT}/express")
    assert s["state"] == "running", s["message"]
    assert fetch(s["url"]) == (200, "hello-node")
    assert hsm("stop", id="ex")["state"] == "stopped"
    assert fetch(s["url"])[0] == 0
    assert hsm("start", id="ex")["state"] == "running"
    assert '"state": "error"' in fails("add", id="bad", kind="express", dir=f"{ROOT}/broken")
    assert "boom-marker" in logs("bad")
    hsm("remove", id="bad")
    assert (ROOT / "broken/server.js").exists()


@step
def test_reload():
    server = ROOT / "live/server.js"
    put("live/server.js", "require('http').createServer((q, r) => r.end('one')).listen(process.env.PORT, process.env.HOST)")
    s = hsm("add", id="live", kind="express", dir=f"{ROOT}/live", dataDir="store", reload=True)
    assert s["reload"] is True and fetch(s["url"]) == (200, "one")

    def restarts():
        return logs("live").count("코드가 바뀌어")

    time.sleep(2.5)
    for path in ("live/app.db", "live/store/x.js", "live/node_modules/x/index.js"):
        put(path, "1")
    time.sleep(3.5)
    assert restarts() == 0
    code = server.read_text()
    server.write_text(code.replace("one", "two"))
    until(lambda: fetch(s["url"]) == (200, "two"))
    server.write_text("throw new Error('oops')")
    until(lambda: "oops" in logs("live"))
    server.write_text(code.replace("one", "three"))
    until(lambda: fetch(s["url"]) == (200, "three"))
    time.sleep(2.5)
    assert restarts() == 3, restarts()
    hsm("update", id="live", reload=False)
    server.write_text(code)
    time.sleep(3.5)
    assert fetch(s["url"]) == (200, "three")
    hsm("update", id="live", reload=True)
    hsm("stop", id="live")
    server.write_text(code.replace("one", "four"))
    time.sleep(3.5)
    assert site("live")["state"] == "stopped"
    hsm("remove", id="live")


@step
def test_https_and_ca():
    r = ROOT
    tls = {"cert": f"{r}/site.crt", "key": f"{r}/site.key"}

    def ca(name):
        return {"cert": f"{r}/{name}", "port": 24912}

    s = hsm("update", id="web", tls=tls, ca=ca("ca.crt"))
    assert s["url"] == "https://127.0.0.1:24911/"
    assert fetch(s["url"], context=ssl.create_default_context(cafile=r / "ca.crt")) == (200, "hello-static")
    assert fetch("http://127.0.0.1:24912/ca.crt") == (200, (r / "ca.crt").read_text())
    assert fetch("http://127.0.0.1:24912/")[0] == 404
    assert "짝이 맞지 않음" in fails("update", id="web", tls={"cert": f"{r}/site.crt", "key": f"{r}/ca.key"})
    put("mixed.crt", (r / "ca.crt").read_text() + (r / "ca.key").read_text())
    assert "하나만 있어야 함" in fails("update", id="web", ca=ca("mixed.crt"))
    assert "서명되지 않음" in fails("update", id="web", ca=ca("other.crt"))
    assert "CA 인증서가 아님" in fails("update", id="web", ca=ca("site.crt"))
    openssl = subprocess.run(["openssl", "x509", "-in", r / "ca.crt", "-noout", "-fingerprint", "-sha256"], capture_output=True, text=True).stdout
    hsm("update", id="web", lan=True)
    share = json.loads(api("share", {"id": "web"})[1])
    assert share["ca"]["sha256"] == openssl.strip().split("=")[1], share
    hsm("update", id="web", lan=False)


@step
def test_bad_values_keep_state():
    assert "web 사이트가 씀" in fails("update", id="ex", port=24911)
    assert "관리자가 씀" in fails("update", id="ex", port=PORT)
    assert "상대 경로" in fails("update", id="web", root="../flask")
    assert "쓸 수 없는 이름" in fails("update", id="fl", vars={"PORT": "1"})
    assert "이름은" in fails("add", id="../x", kind="static", dir=f"{ROOT}/web")
    assert "종류는" in fails("add", id="xx", kind="ruby", dir=f"{ROOT}/web")
    assert fetch(site("ex")["url"])[0] == 200


MEASURE = {}


@step
def measure_with_sites():
    pid = manager_pid()
    MEASURE["sites_rss_kb"] = rss_kb(pid)
    MEASURE["sites_footprint"] = footprint(pid)
    MEASURE["sites_running"] = [s["id"] for s in hsm("list")["sites"] if s["state"] == "running"]


@step
def test_survives_kill():
    os.kill(manager_pid(), signal.SIGKILL)
    (ROOT / "site.crt").unlink()
    time.sleep(0.5)
    launch()
    until(lambda: site("fl")["state"] == site("ex")["state"] == "running", 60)
    assert fetch(site("fl")["url"])[0] == 200
    web = site("web")
    assert web["state"] == "error" and "인증서 파일이 없음" in web["message"], web


@step
def test_stop_leaves_nothing():
    url = site("fl")["url"]
    api("shutdown", {})
    until(lambda: manager_pid() is None, 25)
    assert fetch(url)[0] == 0
    assert fetch(f"http://127.0.0.1:{PORT}/")[0] == 0
    left = [line for line in subprocess.run(["ps", "-axo", "command"], capture_output=True, text=True).stdout.splitlines() if str(DATA) in line]
    assert left == [], left


def main():
    assert manager_pid() is None, f"포트 {PORT} 를 이미 누가 씀"
    setup()
    # 사이트 없는 상태: Caddy 가 떠 준비될 때까지 기다린 뒤 잼
    first = launch(timed=True)
    until(lambda: hsm("list") is not None and (DATA / "bin").exists() and any((DATA / "run").glob("caddy*")), 120)
    time.sleep(3)
    pid = manager_pid()
    MEASURE["idle_rss_kb"] = rss_kb(pid)
    MEASURE["idle_footprint"] = footprint(pid)
    ok = True
    try:
        for fn in STEPS:
            began = time.monotonic()
            try:
                fn()
                print(f"통과 {fn.__name__} ({time.monotonic() - began:.1f}초)", flush=True)
            except Exception as e:  # noqa: BLE001 - 실패를 적고 멈춤
                ok = False
                print(f"실패 {fn.__name__}: {type(e).__name__}: {e}", flush=True)
                break
    finally:
        if manager_pid():
            api("shutdown", {})
            until(lambda: manager_pid() is None, 25)
    time.sleep(1)
    print(json.dumps(MEASURE, ensure_ascii=False, indent=1))
    for log in sorted(ROOT.glob("run-*.log")):
        text = log.read_text(errors="replace")
        print(log.name, [line.strip() for line in text.splitlines() if "peak memory footprint" in line or "maximum resident" in line])
        if not ok:
            print(text[-3000:])
    if ok:
        shutil.rmtree(ROOT, ignore_errors=True)
    else:
        print("남긴 폴더:", ROOT)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
