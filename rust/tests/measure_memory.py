"""트레이를 켠 `hsm run` 에 사이트 3개(정적, Flask, Express)를 띄우고 hsm 프로세스 하나의 메모리를 잼. 맥 전용.

    python3 rust/tests/measure_memory.py rust/target/release/mallang-site-manager <데이터를 남길 폴더> [이름]

폴더를 다시 주면 Caddy·venv·sites.json 을 그대로 써서 같은 상태로 다시 잼. 끝낼 때는 SIGTERM 을 보내
신호로 사이트까지 끄는지도 봄. 결과(footprint -v, vmmap --summary, heap)는 폴더의 <이름>-*.txt 에 남김.
"""
import json
import os
import signal
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

PORT = 4690
HSM = Path(sys.argv[1]).resolve()
ROOT = Path(sys.argv[2]).resolve()
NAME = sys.argv[3] if len(sys.argv) > 3 else "run"
DATA = ROOT / "data"
ENV = {k: v for k, v in os.environ.items() if k not in ("CLAUDE_CONFIG_DIR", "CODEX_HOME", "HSM_NO_TRAY")}
ENV |= {"HOME": str(ROOT / "home"), "HSM_DATA_DIR": str(DATA)}


def api(name, args=None):
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/{name}", json.dumps(args or {}).encode(),
                                 {"Authorization": f"Bearer {(DATA / 'token').read_text()}"})
    with urllib.request.urlopen(req, timeout=120) as r:
        return json.loads(r.read())


def until(ok, seconds):
    end = time.monotonic() + seconds
    while True:
        try:
            if ok():
                return
        except OSError:
            pass
        assert time.monotonic() < end, "시간 안에 되지 않음"
        time.sleep(0.5)


def put(path, text):
    (ROOT / path).parent.mkdir(parents=True, exist_ok=True)
    (ROOT / path).write_text(text)


def manager_pid():
    out = subprocess.run(["lsof", "-nP", f"-tiTCP:{PORT}", "-sTCP:LISTEN"], capture_output=True, text=True).stdout.split()
    return int(out[0]) if out else None


def main():
    assert manager_pid() is None, f"포트 {PORT} 를 이미 누가 씀"
    first = not DATA.exists()
    if first:
        (ROOT / "home").mkdir(parents=True)
        put("data/config.json", json.dumps({"port": PORT, "httpd": "/no/httpd", "httpdConf": str(ROOT / "no.conf")}))
        put("web/index.html", "hello")
        put("flask/requirements.txt", "flask\n")
        put("flask/wsgi.py", "from flask import Flask\napp = Flask(__name__)\n@app.get('/')\ndef home(): return 'hi'\n")
        put("express/package.json", '{"name":"t","version":"1.0.0"}')
        put("express/server.js", "require('http').createServer((q, r) => r.end('hi')).listen(process.env.PORT, process.env.HOST)")
    log = open(ROOT / f"{NAME}-hsm.log", "wb")
    p = subprocess.Popen([str(HSM), "run"], env=ENV, stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)
    until(lambda: (DATA / "token").exists() and api("list") is not None, 30)
    if first:
        api("add", {"id": "web", "kind": "static", "dir": str(ROOT / "web"), "port": 24921})
        api("add", {"id": "fl", "kind": "flask", "dir": str(ROOT / "flask")})
        api("add", {"id": "ex", "kind": "express", "dir": str(ROOT / "express")})
    until(lambda: [s["state"] for s in api("list")["sites"]] == ["running"] * 3, 240)
    time.sleep(20)  # 트레이가 몇 번 list 를 부르고 안정될 때까지
    pid = p.pid
    out = {}
    for tool, args in (("footprint", ["-v", "-p", str(pid)]), ("vmmap", ["--summary", str(pid)]), ("heap", [str(pid)])):
        text = subprocess.run([tool, *args], capture_output=True, text=True).stdout
        (ROOT / f"{NAME}-{tool}.txt").write_text(text)
    fp = (ROOT / f"{NAME}-footprint.txt").read_text()
    out["footprint"] = [line.strip() for line in fp.splitlines() if "Footprint" in line or "phys_footprint" in line][:4]
    out["threads"] = len(subprocess.run(["ps", "-M", "-p", str(pid)], capture_output=True, text=True).stdout.splitlines()) - 1
    os.kill(pid, signal.SIGTERM)
    try:
        code = p.wait(30)
    except subprocess.TimeoutExpired:
        code = "30초 안에 끝나지 않음"
    out["sigterm_exit"] = code
    time.sleep(1)
    out["left"] = [line for line in subprocess.run(["ps", "-axo", "command"], capture_output=True, text=True).stdout.splitlines() if str(DATA) in line]
    print(json.dumps(out, ensure_ascii=False, indent=1))


if __name__ == "__main__":
    main()
