"""사이트 목록을 들고 Caddy 와 앱을 그에 맞춰 돌리는 부분. 바깥에서는 OPS 의 명령만 부름."""
from __future__ import annotations

import copy
import http.client
import json
import re
import shutil
import threading
import time
from datetime import datetime, timezone
from pathlib import Path

from . import __version__, apache, caddy, php, runtime, watch
from .proc import Proc, cleanup_orphans
from .sites import EDITABLE, check_site, has_app, is_static, outer_ports, ports_of
from .tls import check_tls, read_ca
from .util import DATA, WIN, HsmError, append_log, config, is_port_free, lan_host, read_json, write_json

SITES = DATA / "sites.json"
READY_SECONDS = 30
AUTO_PORTS = range(24000, 25000)
INNER_PORTS = range(23000, 24000)


class App:
    def __init__(self, site_id: str):
        self.proc = Proc(f"site-{site_id}", lambda text: append_log(_app_log(site_id), text))
        self.lock = threading.Lock()
        self.state = "stopped"
        self.message: str | None = None
        self.gen = 0  # 시작·중지할 때마다 늘림. 설치하는 사이 바뀌었으면 옛 작업은 그만둠

    def fail(self, why: str) -> None:
        self.state, self.message = "error", why
        self.proc.log(f"[hsm] {why}")


_sites: list[dict] = []
_apps: dict[str, App] = {}
# 켜 두었지만 지금 열 수 없는 사이트와 그 까닭(인증서가 사라짐, 포트를 다른 프로그램이 씀 등)
_problems: dict[str, str] = {}
# Caddy 가 지금 열고 있는 포트. 우리가 연 포트를 「사용 중」으로 잘못 보지 않게 함
_served: set[int] = set()
_caddy = Proc("caddy", lambda text: append_log(DATA / "logs" / "caddy.log", text), forever=True)
_caddy_ready = False
_caddy_error: str | None = None
# 사이트를 바꾸는 일은 한 번에 하나씩만 함
_lock = threading.RLock()


def _app_log(site_id: str):
    return DATA / "logs" / site_id / "app.log"


def _find(site_id) -> dict:
    for s in _sites:
        if s["id"] == site_id:
            return s
    raise HsmError(f"그런 사이트가 없음: {site_id}")


def _free_port(ports: range, sites: list[dict]) -> int:
    used = {p for s in sites for p in ports_of(s)}
    for p in ports:
        if p not in used and is_port_free(p):
            return p
    raise HsmError(f"{ports.start}~{ports.stop - 1} 에 빈 포트가 없음")


def _port_problem(s: dict, sites: list[dict]) -> str | None:
    own = config()["port"]
    for p in outer_ports(s):
        for other in sites:
            if other["id"] != s["id"] and p in ports_of(other):
                return f"포트 {p} 는 {other['id']} 사이트가 씀"
        if p == own or (WIN and p == own + 1):
            return f"포트 {p} 는 관리자가 씀"
        if p not in _served and not is_port_free(p):
            return f"포트 {p} 를 다른 프로그램이 쓰고 있음"
    return None


def _check_new(s: dict) -> None:
    check_site(s)
    if why := _port_problem(s, _sites):
        raise HsmError(why)


def _apply(sites: list[dict], strict: bool = True) -> None:
    """열 수 있는 사이트만 골라 Caddy 와 Apache 에 넘김. 한 사이트의 문제로 나머지가 멈추지 않게 함. strict 면 Apache 의 문제를 오류로 올림"""
    global _served, _problems
    good, bad = [], {}
    for s in sites:
        if s["stopped"]:
            continue
        try:
            check_site(s)
            why = _port_problem(s, sites)
        except HsmError as e:
            why = str(e)
        if why:
            bad[s["id"]] = why
        else:
            good.append(s)
    try:
        apache.apply_sites([s for s in good if s["kind"] == "php"])
    except (HsmError, OSError):
        if strict:
            raise
    if _caddy_ready:
        caddy.apply(good)
        _served = {p for s in good for p in outer_ports(s)}
    _problems = bad


def _commit(sites: list[dict]) -> None:
    """새 목록을 적용하고 저장함. 적용이 실패하면 저장하지 않아 이전 상태가 그대로 남음"""
    global _sites
    _apply(sites)
    write_json(SITES, sites)
    _sites = sites


def _replace(s: dict) -> None:
    _commit([s if x["id"] == s["id"] else x for x in _sites])


def _responds(port: int) -> bool:
    """앱이 응답하면 준비된 것으로 봄. /healthz 가 없는 앱(404)도 받고 5xx 만 준비 전으로 봄"""
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=2)
    try:
        c.request("GET", "/healthz")
        return c.getresponse().status < 500
    except (OSError, http.client.HTTPException):
        return False
    finally:
        c.close()


def _start_app(s: dict) -> None:
    if not has_app(s):
        return
    app = _apps.setdefault(s["id"], App(s["id"]))
    with app.lock:
        app.gen += 1
        gen = app.gen
        app.state, app.message = "installing", None

    def on_start(pid: int) -> None:
        def current() -> bool:
            return app.gen == gen and app.proc.pid == pid

        app.state = "starting"
        end = time.monotonic() + READY_SECONDS
        while time.monotonic() < end:
            if not current():
                return
            if _responds(s["innerPort"]):
                if current():
                    app.state = "running"
                return
            time.sleep(0.3)
        if current():
            app.fail(f"{READY_SECONDS}초 안에 앱이 응답하지 않아 멈춤")
            app.proc.stop()

    def work() -> None:
        try:
            spec = runtime.prepare(s, app.proc.log)
        except (HsmError, OSError) as e:
            if app.gen == gen:
                app.fail(str(e))
            return
        with app.lock:
            if app.gen == gen:
                app.state = "starting"
                app.proc.start(spec, on_start)

    threading.Thread(target=work, daemon=True).start()


def _stop_app(site_id: str) -> None:
    app = _apps.get(site_id)
    if not app:
        return
    with app.lock:
        app.gen += 1
        app.proc.stop()
        app.state, app.message = "stopped", None


def _view(s: dict) -> dict:
    app = _apps.get(s["id"])
    message = None
    if s["stopped"]:
        state = "stopped"
    else:
        state, message = ("running", None) if is_static(s) else apache.site_state(s) if s["kind"] == "php" else (app.state, app.message) if app else ("starting", None)
        if app and app.proc.state == "crashed":
            state, message = "error", "앱이 5분 안에 5번 종료돼 멈춤. 로그를 확인"
        elif app and app.proc.state == "backoff":
            state, message = "starting", "앱이 종료돼 다시 띄우는 중. 로그를 확인"
        if why := _problems.get(s["id"]) or (not _caddy_ready and _caddy_error):
            state, message = "error", why
        elif not _caddy_ready:
            state, message = "starting", "웹 서버(Caddy)를 준비하는 중"
    warnings = []
    if s.get("tls"):
        try:
            if (left := check_tls(s["tls"]["cert"], s["tls"]["key"])) < 30:
                warnings.append(f"인증서가 {left}일 뒤 만료됨")
        except HsmError:
            pass  # 문제는 message 에 나옴
    if s.get("auth") and s["lan"] and not s.get("tls"):
        warnings.append("HTTPS 가 아니라 비밀번호가 암호화되지 않고 전송됨")
    scheme = "https" if s.get("tls") else "http"
    host = lan_host() if s["lan"] else None
    return {
        **{k: v for k, v in s.items() if k not in ("auth", "vars", "stopped", "innerPort")},
        "state": state, "message": message, "warnings": warnings,
        "url": f"{scheme}://127.0.0.1:{s['port']}/", "lanUrl": f"{scheme}://{host}:{s['port']}/" if host else None,
        # 비밀번호 해시와 환경 변수 값은 목록에 넣지 않음
        "authUser": s["auth"]["user"] if s.get("auth") else None, "varNames": list(s.get("vars", {})),
    }


def _patched(s: dict, args: dict) -> dict:
    """준 항목만 덮어씀. None 은 항목을 지우고, 기본값이 있는 항목은 기본값으로 돌아감"""
    out = copy.deepcopy(s)
    for k, v in args.items():
        if k not in EDITABLE:
            raise HsmError(f"바꿀 수 없는 항목: {k}")
        if v is None:
            out.pop(k, None)
        elif k == "vars":
            if not isinstance(v, dict):
                raise HsmError('vars 는 {"이름": "값"} 형식')
            out["vars"] = {n: x for n, x in {**out.get("vars", {}), **v}.items() if x is not None}
        elif k == "auth":
            user, password = (v.get("user"), v.get("password")) if isinstance(v, dict) else (None, None)
            if not isinstance(user, str) or not re.fullmatch(r"[\w.-]{1,64}", user, re.A):
                raise HsmError("사용자 이름은 영문·숫자·. _ - 로 64자까지")
            if not password and not s.get("auth"):
                raise HsmError("비밀번호가 필요함")
            out["auth"] = {"user": user, "hash": caddy.hash_password(str(password)) if password else s["auth"]["hash"]}
        else:
            out[k] = v
    defaults = {"lan": False, "maxBodyMB": 5}
    if not has_app(s):
        defaults["root"] = "public" if Path(str(out.get("dir")), "public").is_dir() else "."
    if s["kind"] == "php":
        defaults["maxConcurrent"] = 50
    if has_app(s):
        defaults |= {"entry": "wsgi:app" if s["kind"] == "flask" else "server.js", "reload": False, "maxConcurrent": 50}
    return {**defaults, **out}


# 명령. 모두 키워드 인자를 받고 JSON 으로 바꿀 수 있는 값을 돌려줌

def op_list() -> dict:
    return {"version": __version__, "sites": [_view(s) for s in _sites], "apache": apache.listing()}


def op_get(id) -> dict:
    """편집 화면용. 환경 변수 값까지 돌려줌"""
    s = _find(id)
    return {**_view(s), "vars": s.get("vars", {})}


def op_add(id, kind, dir, **rest) -> dict:
    if any(s["id"] == id for s in _sites):
        raise HsmError(f"이미 있는 이름: {id}")
    if kind not in ("static", "flask", "express", "php"):
        raise HsmError("종류는 static, flask, express, php 중 하나")
    s = _patched({"id": id, "kind": kind, "stopped": False}, {"dir": dir, **rest})
    s.setdefault("port", None)
    if s["port"] is None:
        s["port"] = _free_port(AUTO_PORTS, _sites)
    if not is_static(s):
        s["innerPort"] = _free_port(INNER_PORTS, _sites)
    _check_new(s)
    _commit([*_sites, s])
    _start_app(s)
    return _view(s)


def op_update(id, **changes) -> dict:
    old = _find(id)
    s = _patched(old, changes)
    _check_new(s)
    _replace(s)
    if has_app(s) and not s["stopped"] and any(s.get(k) != old.get(k) for k in ("dir", "entry", "dataDir", "vars")):
        _stop_app(id)
        _start_app(s)
    return _view(s)


def op_remove(id) -> dict:
    s = _find(id)
    _commit([x for x in _sites if x is not s])
    _stop_app(id)
    _apps.pop(id, None)
    for d in ("logs", "envs"):
        shutil.rmtree(DATA / d / id, ignore_errors=True)
    return {"removed": id}


def op_start(id) -> dict:
    s = {**_find(id), "stopped": False}
    _check_new(s)
    _replace(s)
    app = _apps.get(id)
    if not app or app.state in ("stopped", "error") or app.proc.state == "crashed":
        _start_app(s)
    return _view(s)


def op_stop(id) -> dict:
    s = {**_find(id), "stopped": True}
    _replace(s)
    _stop_app(id)
    return _view(s)


def op_restart(id) -> dict:
    s = {**_find(id), "stopped": False}
    _check_new(s)
    _stop_app(id)
    _replace(s)
    if s["kind"] == "php":
        apache.reload()
    _start_app(s)
    return _view(s)


def op_logs(id, kind=None, lines=200) -> dict:
    s = _find(id)
    kind = kind or ("access" if is_static(s) else "app")
    path = caddy.access_log(id) if kind == "access" else _app_log(id)
    rows = path.read_text("utf-8", "replace").splitlines() if path.exists() else []
    rows = rows[-min(max(int(lines), 1), 2000):]
    return {"id": id, "kind": kind, "path": str(path), "text": "\n".join(map(_access_line, rows) if kind == "access" else rows)}


def _access_line(line: str) -> str:
    try:
        j = json.loads(line)
        r = j["request"]
        ts = datetime.fromtimestamp(j["ts"], timezone.utc).isoformat(timespec="milliseconds")
        return f"{ts} {j['status']} {r['method']} {r['uri']} {r['remote_ip']} {j['duration'] * 1000:.0f}ms"
    except (ValueError, KeyError, TypeError):
        return line


def op_share(id) -> dict:
    s = _find(id)
    if not s["lan"]:
        raise HsmError("이 컴퓨터에서만 열리는 사이트임. 「다른 기기 접속」을 켜야 공유할 수 있음")
    host = lan_host()
    if not host:
        raise HsmError("이 컴퓨터의 네트워크 주소를 찾지 못함")
    ca = None
    if s.get("ca"):
        ca = {"url": f"http://{host}:{s['ca']['port']}{caddy.CA_PATH}", "sha256": read_ca(s["ca"]["cert"], s["tls"]["cert"], s["tls"]["key"])[1]}
    return {"url": _view(s)["lanUrl"], "ca": ca}


OPS = {name[3:]: fn for name, fn in list(globals().items()) if name.startswith("op_")}
OPS |= {name[3:]: fn for m in (apache, php) for name, fn in vars(m).items() if name.startswith("op_")}
_READ_ONLY = {"list", "get", "logs", "share", "apache", "php_job"}


def call(name: str, args: dict):
    fn = OPS.get(name)
    if not fn:
        raise HsmError(f"없는 명령: {name}")
    try:
        if name in _READ_ONLY:
            return fn(**args)
        with _lock:
            return fn(**args)
    except TypeError as e:
        # 빠지거나 모르는 인자만 사용자 오류로 바꿈. 안쪽에서 난 TypeError 는 그대로 올림
        if fn.__name__ + "()" in str(e):
            raise HsmError(f"인자가 맞지 않음: {e}") from None
        raise


def _caddy_started(_pid: int) -> None:
    global _caddy_ready, _caddy_error
    with _lock:
        _caddy_ready = False
        _served.clear()
        try:
            caddy.wait_ready()
            _caddy_ready = True
            _apply(_sites, strict=False)
            _caddy_error = None
        except (HsmError, OSError) as e:
            _caddy_error = str(e)
            _caddy.log(f"[hsm] {e}")


def _watch_code() -> None:
    """reload 를 켠 사이트의 코드가 바뀌면 다시 시작함. 저장이 이어지는 동안은 기다려 한 번만 다시 시작함"""
    known: dict[tuple, dict] = {}  # 지금 떠 있는 코드
    last: dict[tuple, dict] = {}  # 바로 앞에 훑은 결과
    while True:
        began = time.monotonic()
        now = {}
        for s in _sites:
            if not has_app(s) or s["stopped"] or not s.get("reload"):
                continue
            key = (s["id"], s["dir"], s.get("dataDir"))
            files = now[key] = watch.snapshot(s["dir"], s.get("dataDir"))
            old = known.setdefault(key, files)
            app = _apps.get(s["id"])
            # 설치 도중에 다시 시작하면 같은 폴더에 두 번 설치하게 되므로 끝난 뒤에 함
            if files == old or files != last.get(key) or not app or app.state == "installing":
                continue
            with _lock:
                if s not in _sites:  # 훑는 사이 설정이 바뀌거나 꺼짐
                    continue
                changed = sorted(n for n in files.keys() | old.keys() if files.get(n) != old.get(n))
                app.proc.log(f"[hsm] 코드가 바뀌어 다시 시작함: {', '.join(changed[:5])}{' 등' if len(changed) > 5 else ''}")
                _stop_app(s["id"])
                _start_app(s)
            known[key] = files
        known = {k: v for k, v in known.items() if k in now}
        last = now
        # 폴더가 커서 오래 걸리면 그만큼 드물게 훑음
        time.sleep(max(1.0, (time.monotonic() - began) * 10))


def start() -> None:
    """관리자를 켤 때 한 번 부름. Caddy 를 내려받을 때까지 돌아오지 않을 수 있어 별도 스레드에서 부름"""
    global _sites, _caddy_error
    with _lock:
        _sites = read_json(SITES, [])
        cleanup_orphans()
        for s in _sites:
            if not s["stopped"]:
                _start_app(s)
    threading.Thread(target=_watch_code, daemon=True).start()
    while True:
        try:
            caddy.ensure()
            break
        except (HsmError, OSError) as e:
            # 첫 실행 때 인터넷이 끊겨 있으면 이어질 때까지 다시 받음
            _caddy_error = str(e)
            time.sleep(15)
    _caddy_error = None
    _caddy.start(caddy.spec(), _caddy_started)


def stop() -> None:
    jobs = [threading.Thread(target=_stop_app, args=(i,)) for i in list(_apps)]
    jobs.append(threading.Thread(target=_caddy.stop, args=(caddy.request_stop if WIN else None,)))
    for t in jobs:
        t.start()
    for t in jobs:
        t.join()
