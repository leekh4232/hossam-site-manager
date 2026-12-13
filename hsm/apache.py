"""사용자가 설치한 Apache 의 설정과 가상 호스트를 고치고, PHP 사이트를 Apache 로 엶.

설정을 바꿀 때마다 원래 파일을 보관하고 `httpd -t` 로 검사함. 검사에 걸리거나 Apache 가 죽으면 원래대로 되돌림.
우리가 만드는 설정은 데이터 폴더의 apache/hsm-*.conf 에 두고, httpd.conf 에는 이를 읽는 한 줄만 더함.
"""
from __future__ import annotations

import hashlib
import os
import re
import shutil
import socket
import threading
import time
from datetime import datetime
from pathlib import Path

from .httpdconf import Conf, quote, words
from .proc import is_alive
from .sites import site_root
from .tls import check_tls
from .util import DATA, HOME, WIN, HsmError, config, is_port_free, run

HERE = DATA / "apache"
SITES_CONF, VHOSTS_CONF = HERE / "hsm-sites.conf", HERE / "hsm-vhosts.conf"
_DEFAULT = "# hsm: 포트 {} 의 기본 사이트(이름이 맞는 가상 호스트가 없을 때 열림)"
_HOST = re.compile(r"(?:\*\.)?[a-z0-9](?:[a-z0-9-]*[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]*[a-z0-9])?)*", re.I)
_lock = threading.RLock()
_found: dict[str, str] = {}  # 실행 파일 → 기본 설정 파일


# ---- Apache 부르기

def _slash(path) -> str:
    return str(path).replace("\\", "/")


def env() -> dict[str, str]:
    """자동 시작으로 뜬 관리자의 PATH 에는 Homebrew 가 없을 수 있음"""
    extra = [] if WIN else ["/opt/homebrew/bin", "/usr/local/bin"]
    return {"PATH": os.pathsep.join([*extra, os.environ.get("PATH", "")])}


def binary() -> str:
    if chosen := config().get("httpd"):
        return chosen
    places = (["C:/Apache24/bin/httpd.exe", "C:/xampp/apache/bin/httpd.exe"] if WIN else
              ["/opt/homebrew/opt/httpd/bin/httpd", "/usr/local/opt/httpd/bin/httpd", "/usr/local/apache2/bin/httpd"])
    for p in places:
        if Path(p).exists():
            return p
    if (p := shutil.which("httpd", path=env()["PATH"])) and not p.startswith("/usr/sbin"):  # 맥에 딸린 것은 관리자 권한이 있어야 고침
        return p
    hint = "" if WIN else " 맥에서는 brew install httpd 로 설치함."
    raise HsmError(f"Apache 를 찾지 못함.{hint} 다른 곳에 설치했으면 {DATA / 'config.json'} 에 {{\"httpd\": \"<절대 경로>\"}} 를 적음")


def conf_file() -> Path:
    if chosen := config().get("httpdConf"):
        return Path(chosen)
    exe = binary()
    if exe not in _found:
        out = run([exe, "-V"], env=env())[1]
        root, file = (re.search(rf'{k}="(.*?)"', out) for k in ("HTTPD_ROOT", "SERVER_CONFIG_FILE"))
        if not file:
            raise HsmError(f"Apache 정보를 읽지 못함: {out.strip()[:300]}")
        home = Path(exe).resolve().parent.parent if WIN else Path(root[1] if root else "/")
        _found[exe] = str(home / file[1])
    return Path(_found[exe])


def _httpd(*args: str) -> tuple[int, str]:
    return run([binary(), "-f", str(conf_file()), *args], env=env(), timeout=40)


def read(path: Path) -> str:
    with open(path, encoding="utf-8", errors="surrogateescape", newline="") as f:
        return f.read()


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8", errors="surrogateescape", newline="") as f:  # 권한과 링크를 그대로 둠
        f.write(text)


def _includes() -> list[Path]:
    """Apache 가 읽는 설정 파일 모두. 설정에 문제가 있어 알 수 없으면 빈 목록"""
    out = _httpd("-t", "-D", "DUMP_INCLUDES")[1]
    return list(dict.fromkeys(Path(m[1].strip()) for m in re.finditer(r"^\s*\((?:\*|\s*\d+)\)\s+(.+)$", out, re.M)))


def files() -> list[Path]:
    return _includes() or [conf_file()]


def _pid_file() -> Path:
    main = Conf(read(conf_file()))
    root = Path((main.get("ServerRoot") or ["/"])[0])
    if set_ := main.get("PidFile"):
        return root / set_[0]
    if m := re.search(r'^PidFile: "(.+)"', _httpd("-S")[1], re.M):
        return Path(m[1])
    return root / "logs" / "httpd.pid"


def running(pid_file: Path | None = None) -> bool:
    try:
        return is_alive(int((pid_file or _pid_file()).read_text().strip()))
    except (OSError, ValueError):
        return False


def _brew() -> str | None:
    """Homebrew 가 로그인 항목으로 돌리는 Apache 면 brew 의 경로. -k stop 으로 꺼도 다시 살아나므로 brew 로 끔"""
    if WIN or config().get("httpdConf") or "/opt/httpd/" not in binary():
        return None
    return next((p for p in ("/opt/homebrew/bin/brew", "/usr/local/bin/brew") if Path(p).exists() and binary().startswith(str(Path(p).parent.parent))), None)


def _command(action: str) -> None:
    if brew := _brew():
        code, out = run([brew, "services", action, "httpd"], env=env(), timeout=60)
    else:
        code, out = _httpd("-k", action)
    if code:
        raise HsmError(f"Apache 명령 실패({action}): {out.strip()[-500:]}")


def _wait(up: bool) -> bool:
    end = time.monotonic() + 10
    while running() != up:
        if time.monotonic() > end:
            return False
        time.sleep(0.2)
    return True


def reload() -> None:
    """접속을 끊지 않고 설정을 다시 읽음. 꺼져 있으면 아무것도 하지 않음"""
    if not running():
        return
    code, out = _httpd("-k", "restart" if WIN else "graceful")
    if code:
        raise HsmError(f"Apache 를 다시 읽히지 못함: {out.strip()[-500:]}")
    for _ in range(8):  # 포트를 잡지 못하는 등의 문제는 조금 뒤에 드러남
        time.sleep(0.2)
        if not running():
            raise HsmError("새 설정으로 Apache 가 꺼짐. Apache 오류 기록을 확인")


def commit(new: dict[Path, str]) -> None:
    """파일을 바꾸고 검사한 뒤 다시 읽힘. 문제가 있으면 모두 되돌림"""
    with _lock:
        old = {p: read(p) if p.exists() else None for p in new}
        new = {p: t for p, t in new.items() if t != old[p]}
        if not new:
            return
        if locked := [p for p in new if not os.access(p if p.exists() else next(d for d in p.parents if d.exists()), os.W_OK)]:
            raise HsmError(f"고칠 권한이 없는 파일: {locked[0]}")
        keep = HERE / "backup" / datetime.now().strftime("%Y%m%d-%H%M%S-%f")
        for p in new:
            if old[p] is not None:
                _write(keep / p.name, old[p])
        for d in sorted((HERE / "backup").glob("*"))[:-20]:
            shutil.rmtree(d, ignore_errors=True)
        was = running()

        def restore() -> None:
            for p in new:
                if old[p] is None:
                    p.unlink(missing_ok=True)
                else:
                    _write(p, old[p])

        try:
            for p, text in new.items():
                _write(p, text)
            code, out = _httpd("-t")
            if code:
                raise HsmError(f"Apache 가 새 설정을 받지 않아 되돌림: {out.strip()[-600:]}")
            reload()
        except (HsmError, OSError):
            restore()
            if was and not running():
                _command("start")
            raise


def _main_with_include() -> dict[Path, str]:
    """httpd.conf 가 우리 설정을 읽게 하는 한 줄"""
    path = conf_file()
    text = read(path)
    line = f'IncludeOptional "{_slash(HERE)}/hsm-*.conf"'
    if line in text:
        return {}
    c = Conf(text)
    c.append(f"\n# Hossam Site Manager 가 만든 가상 호스트와 PHP 사이트\n{line}")
    return {path: c.text()}


# ---- PHP 사이트

def _port_open(port: int) -> bool:
    try:
        socket.create_connection(("127.0.0.1", port), 1).close()
        return True
    except OSError:
        return False


def php_module() -> str | None:
    """Apache 에 연결된 PHP 모듈 파일"""
    for p in [conf_file()]:
        c = Conf(read(p))
        for n in c.find("LoadModule"):
            w = words(c.items[n].args)
            if len(w) == 2 and re.fullmatch(r"php\d*_module", w[0]):
                return str(Path((c.get("ServerRoot") or ["/"])[0]) / w[1])
    return None


def _sites_text(sites: list[dict]) -> str:
    out = ["# Hossam Site Manager 가 다시 만드는 파일. 직접 고치면 지워짐"]
    for s in sites:
        root, port = quote(_slash(site_root(s))), s["innerPort"]
        log = DATA / "logs" / s["id"] / "app.log"
        log.parent.mkdir(parents=True, exist_ok=True)
        out.append(f"""
Listen 127.0.0.1:{port}
<VirtualHost 127.0.0.1:{port}>
    ServerName localhost
    DocumentRoot {root}
    DirectoryIndex index.php index.html
    ErrorLog {quote(_slash(log))}
    <Directory {root}>
        Options FollowSymLinks
        AllowOverride All
        Require all granted
    </Directory>
    <FilesMatch "\\.php$">
        SetHandler application/x-httpd-php
    </FilesMatch>
    <FilesMatch "^\\.">
        Require all denied
    </FilesMatch>
    <DirectoryMatch "/\\.git(/|$)">
        Require all denied
    </DirectoryMatch>
    <IfModule setenvif_module>
        SetEnvIf X-Forwarded-Proto "^https$" HTTPS=on
    </IfModule>
    <IfModule remoteip_module>
        RemoteIPHeader X-Forwarded-For
        RemoteIPInternalProxy 127.0.0.1
    </IfModule>""" + "".join(f"\n    SetEnv {k} {_env_value(v)}" for k, v in s.get("vars", {}).items()) + "\n</VirtualHost>")
    return "\n".join(out) + "\n"


def _env_value(v: str) -> str:
    if '"' in v or "${" in v or v.endswith("\\"):
        raise HsmError('PHP 사이트의 환경 변수 값에는 " 와 ${ 를 쓸 수 없음')
    return f'"{v}"'


def apply_sites(sites: list[dict]) -> None:
    """켜 둔 PHP 사이트만 Apache 가 열게 함. 바뀐 것이 없으면 Apache 를 부르지 않음"""
    if not sites and not SITES_CONF.exists():
        return
    text = _sites_text(sites)
    if SITES_CONF.exists() and read(SITES_CONF) == text:
        return
    if sites and not php_module():
        raise HsmError("Apache 에 PHP 가 연결되어 있지 않음. 「Apache · PHP 설정」의 「PHP 설정」에서 연결함")
    for s in sites:
        log = DATA / "logs" / s["id"] / "app.log"
        if log.exists() and log.stat().st_size > 5 * 1024 * 1024:
            os.replace(log, log.with_name("app.log.1"))
    commit({**_main_with_include(), SITES_CONF: text})


def site_state(s: dict) -> tuple[str, str | None]:
    if _port_open(s["innerPort"]):
        return "running", None
    try:
        if not running():
            return "error", "Apache 가 꺼져 있음. 「Apache · PHP 설정」에서 시작함"
        if not php_module():
            return "error", "Apache 에 PHP 가 연결되어 있지 않음"
    except (HsmError, OSError) as e:
        return "error", str(e)
    return "error", "Apache 가 이 사이트를 열지 못함. 재시작해도 같으면 로그를 확인"


# ---- 가상 호스트

def _port_of(args: str) -> int:
    m = re.search(r":(\d+)$", (words(args) or [""])[0])
    return int(m[1]) if m else 80


def _docdir(c: Conf, scope: int | None, root: str | None) -> int | None:
    """문서 폴더의 <Directory> 구역"""
    return next((n for n in c.find("Directory", scope) if root and words(c.items[n].args)[:1] == [root]), None)


def _access(c: Conf, scope: int | None, root: str | None) -> dict:
    d = _docdir(c, scope, root)
    allow, options = (c.get("AllowOverride", d), c.get("Options", d)) if d is not None else (None, None)
    return {"htaccess": bool(allow) and allow[0].lower() != "none",
            "indexes": bool(options) and any(o.lower() in ("indexes", "+indexes", "all") for o in options)}


def _set_access(c: Conf, scope: int | None, old: str | None, root: str, htaccess: bool | None, indexes: bool | None) -> None:
    if (d := _docdir(c, scope, old)) is None and (d := _docdir(c, scope, root)) is None:
        text = f"<Directory {quote(root)}>\n    Options FollowSymLinks\n    AllowOverride None\n    Require all granted\n</Directory>"
        if scope is None:
            c.append(text)
        else:
            c.insert(scope, "\n".join("    " + line for line in text.split("\n")))
        d = _docdir(c, scope, root)
    if words(c.items[d].args)[:1] != [root]:
        c.rename(d, quote(root))
    if htaccess is not None and htaccess != _access(c, scope, root)["htaccess"]:
        c.set("AllowOverride", "All" if htaccess else "None", d)
    if indexes is not None and indexes != _access(c, scope, root)["indexes"]:
        options = [o for o in c.get("Options", d) or ["FollowSymLinks"] if o.lower().lstrip("+-") not in ("indexes", "all", "none")]
        signed = bool(options) and all(o[0] in "+-" for o in options)
        c.set("Options", " ".join([*(["+Indexes" if signed else "Indexes"] if indexes else []), *options]) or "None", d)


def _is_default(c: Conf, n: int) -> bool:
    at = c.items[n].start
    return at > 0 and c.lines[at - 1].startswith("# hsm: 포트 ")


def _blocks(paths: list[Path]):
    """(id, 파일, Conf, 구역 차례)"""
    for p in paths:
        if p == SITES_CONF or not p.exists():
            continue
        c = Conf(read(p))
        for k, n in enumerate(c.find("VirtualHost")):
            if not _is_default(c, n):
                yield hashlib.sha256(f"{p}\0{k}\0{c.block(n)}".encode("utf-8", "replace")).hexdigest()[:12], p, c, n


def vhosts(paths: list[Path]) -> list[dict]:
    out = []
    for vid, p, c, n in _blocks(paths):
        root = (c.get("DocumentRoot", n) or [None])[0]
        names = c.get("ServerName", n) or [""]
        name = re.sub(r"^https?://|:\d+$", "", names[0])
        ssl = (c.get("SSLEngine", n) or ["off"])[0].lower() == "on"
        port = _port_of(c.items[n].args)
        aliases = [w for i in c.find("ServerAlias", n) for w in words(c.items[i].args)]
        out.append({"id": vid, "file": str(p), "managed": p == VHOSTS_CONF, "name": name, "aliases": aliases, "port": port, "root": root,
                    "cert": (c.get("SSLCertificateFile", n) or [None])[0] if ssl else None,
                    "key": (c.get("SSLCertificateKeyFile", n) or [None])[0] if ssl else None, **_access(c, n, root),
                    "url": f"{'https' if ssl else 'http'}://{name or 'localhost'}{'' if port == (443 if ssl else 80) else f':{port}'}/"})
    return out


_seen: dict = {"at": 0.0, "stamp": None, "paths": [], "vhosts": [], "pid": None}


def listing() -> dict | None:
    """관리 창이 2초마다 묻는 가상 호스트 목록. Apache 가 없으면 None. 설정 파일이 바뀌거나 30초가 지났을 때만 다시 읽음"""
    def stamp(paths: list[Path]) -> list:
        return [(p, p.stat().st_mtime_ns) for p in paths if p.exists()]

    try:
        conf = conf_file()
        if time.monotonic() - _seen["at"] > 30 or _seen["stamp"] != stamp(_seen["paths"]):
            # 설정에 문제가 있는 동안에도 목록이 비지 않게 전에 알던 파일을 씀
            paths = _includes() or _seen["paths"] or [conf, VHOSTS_CONF]
            now = stamp(paths)  # 읽는 사이에 바뀌면 다음에 다시 읽게 먼저 적어 둠
            _seen.update(paths=paths, vhosts=vhosts(paths), pid=_pid_file(), stamp=now, at=time.monotonic())
        return {"running": running(_seen["pid"]), "vhosts": _seen["vhosts"]}
    except (HsmError, OSError):
        return None


def _listens(texts: dict[Path, Conf]) -> set[int]:
    out = set()
    for c in texts.values():
        for x in c.items:
            if x.name == "listen" and (m := re.search(r"(\d+)$", (words(x.args) or [""])[0])):
                out.add(int(m[1]))
    return out


def _tidy_ports(texts: dict[Path, Conf], before: set[int]) -> None:
    """가상 호스트가 쓰는 포트를 열고, 안 쓰게 된 우리 포트를 닫음. 이미 열던 기본 사이트가 가려지지 않게 함"""
    ours = texts.setdefault(VHOSTS_CONF, Conf("# Hossam Site Manager 로 추가한 가상 호스트\n"))
    main = texts[conf_file()]
    for n in reversed([n for n in ours.find("VirtualHost") if _is_default(ours, n)]):
        at = ours.items[n].start
        ours.remove(n)
        del ours.lines[at - 1]
        ours._parse()
    used = {_port_of(c.items[n].args) for c in texts.values() for n in c.find("VirtualHost")}
    foreign = {p: c for p, c in texts.items() if p != VHOSTS_CONF}
    for n in reversed(ours.find("Listen")):
        if int(words(ours.items[n].args)[0]) not in used or int(words(ours.items[n].args)[0]) in _listens(foreign):
            del ours.lines[ours.items[n].start:ours.items[n].end]
            ours._parse()
    for port in sorted(used - _listens(texts)):
        if port not in before and not is_port_free(port):
            raise HsmError(f"포트 {port} 를 다른 프로그램이 쓰고 있음")
        ours.append(f"Listen {port}")
    # 어떤 포트에 가상 호스트가 하나라도 생기면 Apache 는 그 포트의 원래 사이트를 열지 않음. 원래 사이트도 맨 앞의 가상 호스트로 둠
    theirs = {_port_of(c.items[n].args) for c in foreign.values() for n in c.find("VirtualHost")}
    mine = {_port_of(ours.items[n].args) for n in ours.find("VirtualHost")}
    root = (main.get("DocumentRoot") or [None])[0]
    for port in sorted((mine - theirs) & _listens({conf_file(): main})) if root else []:
        name = re.sub(r":\d+$", "", (main.get("ServerName") or ["localhost"])[0])
        block = f"{_DEFAULT.format(port)}\n<VirtualHost *:{port}>\n    ServerName {quote(name)}\n    DocumentRoot {quote(root)}\n</VirtualHost>"
        first = ours.items[ours.find("VirtualHost")[0]].start
        ours.lines[first:first] = block.split("\n")
        ours._parse()


def _load() -> tuple[dict[Path, Conf], set[int]]:
    texts = {p: Conf(read(p)) for p in files() if p != SITES_CONF and p.exists()}
    if VHOSTS_CONF.exists():
        texts.setdefault(VHOSTS_CONF, Conf(read(VHOSTS_CONF)))
    texts.setdefault(conf_file(), Conf(read(conf_file())))
    return texts, _listens(texts)


def _save(texts: dict[Path, Conf]) -> None:
    new = {p: c.text() for p, c in texts.items()}
    if line := _main_with_include():
        c = Conf(new[conf_file()])
        c.append(line[conf_file()].split("\n")[-3] + "\n" + line[conf_file()].split("\n")[-2])
        new[conf_file()] = c.text()
    commit(new)


def _locate(texts: dict[Path, Conf], vid: str) -> tuple[Conf, int]:
    for found, p, _, n in _blocks(list(texts)):
        if found == vid:
            return texts[p], n
    raise HsmError("가상 호스트를 찾지 못함. 그 사이 설정이 바뀌었으면 목록을 새로 고침")


def op_vhost(name, root, id=None, port=80, aliases=None, htaccess=True, indexes=False, cert=None, key=None) -> dict:
    """id 가 없으면 새로 만듦"""
    aliases = aliases or []
    for h in (name, *aliases):
        if not isinstance(h, str) or not _HOST.fullmatch(h):
            raise HsmError(f"도메인으로 쓸 수 없는 이름: {h}")
    if type(port) is not int or not 1 <= port <= 65535:
        raise HsmError("포트는 1~65535")
    if not isinstance(root, str) or not os.path.isabs(root) or not Path(root).is_dir():
        raise HsmError(f"문서 폴더가 없음(절대 경로로 적음): {root}")
    if bool(cert) != bool(key):
        raise HsmError("HTTPS 는 인증서와 키가 모두 필요함")
    root = _slash(root)
    with _lock:
        if cert:
            check_tls(cert, key)  # 짝이 맞지 않으면 Apache 가 검사는 통과시키고 켤 때 죽음
            if "ssl_module" not in _httpd("-t", "-D", "DUMP_MODULES")[1]:
                raise HsmError("HTTPS 를 쓰려면 「모듈」에서 ssl_module 을 켬")
        texts, before = _load()
        for other in vhosts(list(texts)):
            if other["id"] != id and other["port"] == port and {name, *aliases} & {other["name"], *other["aliases"]}:
                raise HsmError(f"포트 {port} 에 같은 이름의 가상 호스트가 있음: {name}")
        if id:
            c, n = _locate(texts, id)
            if _port_of(c.items[n].args) != port:
                first = words(c.items[n].args)[0]
                c.rename(n, f"{re.sub(r':[0-9]+$', '', first)}:{port}")
            old = (c.get("DocumentRoot", n) or [None])[0]
        else:
            c, old = texts.setdefault(VHOSTS_CONF, Conf("# Hossam Site Manager 로 추가한 가상 호스트\n")), None
            c.append(f"\n<VirtualHost *:{port}>\n</VirtualHost>")
            n = c.find("VirtualHost")[-1]
        now = (c.get("ServerName", n) or [""])[0]
        if re.sub(r"^https?://|:\d+$", "", now) != name:
            c.set("ServerName", name, n)
        if [w for i in c.find("ServerAlias", n) for w in words(c.items[i].args)] != aliases:
            c.set("ServerAlias", " ".join(aliases) or None, n)
        if old != root:
            c.set("DocumentRoot", quote(root), n)
        _set_access(c, n, old, root, htaccess, indexes)
        if cert:
            for k, v in (("SSLEngine", "on"), ("SSLCertificateFile", quote(_slash(cert))), ("SSLCertificateKeyFile", quote(_slash(key)))):
                if c.get(k, n) != words(v):
                    c.set(k, v, n)
        elif c.get("SSLEngine", n):
            for k in ("SSLEngine", "SSLCertificateFile", "SSLCertificateKeyFile", "SSLCertificateChainFile"):
                c.set(k, None, n)
        _tidy_ports(texts, before)
        _save(texts)
        return {"vhosts": vhosts(list(texts))}


def op_vhost_remove(id) -> dict:
    with _lock:
        texts, before = _load()
        c, n = _locate(texts, id)
        c.remove(n)
        _tidy_ports(texts, before)
        _save(texts)
        return {"vhosts": vhosts(list(texts))}


# ---- 서버 설정, 모듈

def _settings(c: Conf) -> dict:
    root = (c.get("DocumentRoot") or [None])[0]
    return {"listen": [words(c.items[n].args)[0] for n in c.find("Listen")], "serverName": (c.get("ServerName") or [""])[0],
            "serverAdmin": (c.get("ServerAdmin") or [""])[0], "documentRoot": root, "directoryIndex": " ".join(c.get("DirectoryIndex") or []),
            **_access(c, None, root)}


def op_apache_settings(listen=None, serverName=None, serverAdmin=None, documentRoot=None, directoryIndex=None, htaccess=None, indexes=None) -> dict:
    with _lock:
        texts, before = _load()
        c = texts[conf_file()]
        old = _settings(c)
        if listen is not None:
            if not isinstance(listen, list) or not listen or not all(re.fullmatch(r"(?:(?:[\d.]+|\[[\da-fA-F:]+\]):)?\d{1,5}", str(x)) for x in listen):
                raise HsmError("포트는 80 또는 127.0.0.1:8080 형식")
            listen = list(dict.fromkeys(map(str, listen)))
            for x in listen:
                port = int(x.rpartition(":")[2])
                if x not in old["listen"] and port not in before and not is_port_free(port):
                    raise HsmError(f"포트 {port} 를 다른 프로그램이 쓰고 있음")
            if listen != old["listen"]:
                c.set("Listen", listen[0])
                at = c.items[c.find("Listen")[0]].end
                c.lines[at:at] = [f"Listen {x}" for x in listen[1:]]
                c._parse()
        for k, v, pattern in (("ServerName", serverName, r"[\w.-]+(:\d+)?"), ("ServerAdmin", serverAdmin, r"\S+"), ("DirectoryIndex", directoryIndex, r"[\w./ -]+")):
            if v is not None and v != old[k[0].lower() + k[1:]]:
                if v and not re.fullmatch(pattern, v, re.A):
                    raise HsmError(f"{k} 에 쓸 수 없는 값: {v}")
                c.set(k, v or None)
        if documentRoot is not None and documentRoot != old["documentRoot"]:
            if not os.path.isabs(documentRoot) or not Path(documentRoot).is_dir():
                raise HsmError(f"문서 폴더가 없음(절대 경로로 적음): {documentRoot}")
            c.set("DocumentRoot", quote(_slash(documentRoot)))
        root = (c.get("DocumentRoot") or [None])[0]
        if root and (documentRoot is not None or htaccess is not None or indexes is not None):
            _set_access(c, None, old["documentRoot"], root, htaccess, indexes)
        if VHOSTS_CONF in texts:
            _tidy_ports(texts, before)
            _save(texts)
        else:
            commit({p: t.text() for p, t in texts.items()})
        return {"settings": _settings(c)}


_MODULE = re.compile(r"^(\s*)(#?)\s*(LoadModule\s+(\w+_module)\s+.+?)\s*$", re.M)


def _modules(text: str) -> list[dict]:
    out = {}
    for m in _MODULE.finditer(text):
        out[m[4]] = {"name": m[4], "on": not m[2] or out.get(m[4], {}).get("on", False)}
    return list(out.values())


def op_apache_module(name, on) -> dict:
    with _lock:
        text = read(conf_file())
        if name not in [m["name"] for m in _modules(text)]:
            raise HsmError(f"httpd.conf 에 없는 모듈: {name}")
        done = []

        def change(m) -> str:
            if m[4] != name or (on and done):
                return m[0]
            done.append(1)
            return f"{m[1]}{'' if on else '#'}{m[3]}"

        commit({conf_file(): _MODULE.sub(change, text)})
        return {"modules": _modules(read(conf_file()))}


def op_apache_control(action) -> dict:
    if action not in ("start", "stop", "restart"):
        raise HsmError("action 은 start, stop, restart 중 하나")
    with _lock:
        if action == "stop":
            if running():
                _command("stop")
                if not _wait(False):
                    raise HsmError("Apache 가 10초 안에 꺼지지 않음")
        elif action == "restart" and running():
            code, out = _httpd("-t")
            if code:
                raise HsmError(f"설정에 문제가 있어 다시 시작하지 않음: {out.strip()[-600:]}")
            reload()
        elif not running():
            code, out = _httpd("-t")
            if code:
                raise HsmError(f"설정에 문제가 있어 시작하지 않음: {out.strip()[-600:]}")
            _command("start")
            if not _wait(True):
                raise HsmError("Apache 가 10초 안에 켜지지 않음. 포트를 다른 프로그램이 쓰는지 확인")
        return {"running": running()}


def op_apache() -> dict:
    from . import php
    try:
        exe, conf = binary(), conf_file()
        text = read(conf)
    except (HsmError, OSError) as e:
        return {"found": False, "problem": str(e)}
    code, out = _httpd("-t")
    paths = files() if not code else [conf, *([VHOSTS_CONF] if VHOSTS_CONF.exists() else [])]
    version = re.search(r"Apache/([\d.]+)", run([exe, "-v"], env=env())[1])
    return {"found": True, "binary": exe, "conf": str(conf), "version": version[1] if version else "", "running": running(),
            "problem": out.strip()[-600:] if code else None, "settings": _settings(Conf(text)), "modules": _modules(text),
            "vhosts": vhosts(paths), "php": php.info(), "backup": str(HERE / "backup")}


# ---- hosts 파일. 관리 창이 직접 부름(관리자 권한을 묻는 창이 떠야 함)

def opens_here(name: str) -> bool:
    """이 컴퓨터에서 이름이 주소로 바뀌는지"""
    if name.endswith(".localhost"):  # 브라우저가 스스로 이 컴퓨터로 봄
        return True
    try:
        socket.gethostbyname(name)
        return True
    except OSError:
        return False


def add_host(name: str) -> None:
    """hosts 파일에 이름을 더함. 맥이 관리자 비밀번호를 묻고, 비밀번호는 우리에게 오지 않음"""
    if WIN or not _HOST.fullmatch(name):
        raise HsmError("윈도우에서는 hosts 파일에 직접 적어야 함" if WIN else f"hosts 에 쓸 수 없는 이름: {name}")
    script = f"do shell script \"printf '\\\\n127.0.0.1 {name}\\\\n' >> /etc/hosts\" with administrator privileges"
    code, out = run(["osascript", "-e", script], timeout=180)
    if code:
        raise HsmError("hosts 파일에 더하지 않음" if "-128" in out else f"hosts 파일에 더하지 못함: {out.strip()[:200]}")
