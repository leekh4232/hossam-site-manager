"""Flask·Express 앱의 패키지를 설치하고 띄울 명령을 만듦."""
from __future__ import annotations

import hashlib
import os
import re
import shutil
from pathlib import Path
from typing import Callable

from .proc import Spec
from .util import ASSETS, DATA, HOME, WIN, HsmError, config, run

PYTHON_MIN = 11  # 3.11
NODE_MIN = 22


def _newest(root: Path, pattern: str) -> list[Path]:
    """판 번호가 큰 것부터"""
    return sorted(root.glob(pattern), key=lambda p: [int(n) for n in re.findall(r"\d+", str(p))], reverse=True)


# 자동 시작으로 뜬 관리자의 PATH 에는 Python·Node 가 없을 수 있어 알려진 설치 위치를 차례로 봄
def _python_candidates() -> list[Path]:
    if WIN:
        local = Path(os.environ.get("LOCALAPPDATA", HOME / "AppData" / "Local"))
        return [*_newest(local / "Programs" / "Python", "Python3*/python.exe"),
                *_newest(Path(os.environ.get("ProgramFiles", r"C:\Program Files")), "Python3*/python.exe"),
                *_newest(HOME / ".pyenv" / "pyenv-win" / "versions", "3*/python.exe")]
    brew = [Path(d, f"python{v}") for d in ("/opt/homebrew/bin", "/usr/local/bin") for v in ("3.14", "3.13", "3.12", "3.11", "3")]
    return [*brew, *_newest(Path("/Library/Frameworks/Python.framework/Versions"), "3.*/bin/python3"),
            *_newest(HOME / ".pyenv" / "versions", "3*/bin/python3"), Path("/usr/bin/python3")]


def _node_candidates() -> list[Path]:
    found = [Path(p)] if (p := shutil.which("node")) else []
    if WIN:
        return [Path(os.environ.get("ProgramFiles", r"C:\Program Files"), "nodejs", "node.exe"), *found]
    return [Path("/opt/homebrew/bin/node"), Path("/usr/local/bin/node"), *_newest(HOME / ".nvm" / "versions" / "node", "*/bin/node"),
            HOME / ".volta" / "bin" / "node", *found]


def _find(name: str, candidates: list[Path], args: list[str], ok: Callable[[int, int], bool], need: str) -> tuple[str, str]:
    """(실행 파일, 판)"""
    configured = config().get(name)
    for path in [Path(configured)] if configured else candidates:
        if not path.exists():
            continue
        code, out = run([str(path), *args], timeout=10)
        m = re.fullmatch(r"v?((\d+)\.(\d+)\.\d+)", out.strip())
        if code == 0 and m and ok(int(m[2]), int(m[3])):
            return str(path), m[1]
    raise HsmError(f'{need} 이상을 찾지 못함. {DATA / "config.json"} 에 {{"{name}": "<절대 경로>"}} 를 적음')


def _text(path: Path) -> str:
    return path.read_text("utf-8", "replace") if path.exists() else ""


def _must(what: str, cmd: list[str], **kw) -> None:
    code, out = run(cmd, timeout=600, **kw)
    if code:
        raise HsmError(f"{what} 실패: {out.strip()[-1500:]}")


def _when_changed(env_dir: Path, parts: list[str], ready: bool, install: Callable[[], None]) -> None:
    """패키지 목록이나 실행 프로그램이 바뀌었을 때만 install 을 부름"""
    stamp = env_dir / "installed"
    key = hashlib.sha256("\0".join(parts).encode()).hexdigest()
    if ready and _text(stamp) == key:
        return
    env_dir.mkdir(parents=True, exist_ok=True)
    stamp.unlink(missing_ok=True)
    install()
    stamp.write_text(key)


def prepare(s: dict, log: Callable[[str], None]) -> Spec:
    folder, env_dir = Path(s["dir"]), DATA / "envs" / s["id"]
    secrets = DATA / "secrets" / s["id"]
    secrets.mkdir(parents=True, exist_ok=True, mode=0o700)
    env = {**s.get("vars", {}), "PORT": str(s["innerPort"]), "HOST": "127.0.0.1", "APP_ENV": "production",
           "SITE_ID": s["id"], "SITE_UNIT": f"{s['id']}.prod", "SECRETS_DIR": str(secrets)}
    if s.get("dataDir"):
        data = Path(os.path.normpath(folder / s["dataDir"]))
        data.mkdir(parents=True, exist_ok=True)
        env["DATA_DIR"] = str(data)
    if WIN:
        env["HSM_STDIN_STOP"] = "1"
    return (_flask if s["kind"] == "flask" else _express)(s, folder, env_dir, env, log)


def _flask(s, folder: Path, env_dir: Path, env: dict, log) -> Spec:
    py, version = _find("python", _python_candidates(), ["-c", 'import sys;print("%d.%d.%d" % sys.version_info[:3])'],
                        lambda a, b: a == 3 and b >= PYTHON_MIN, f"Python 3.{PYTHON_MIN}")
    venv = env_dir / "venv"
    vpy = venv / ("Scripts/python.exe" if WIN else "bin/python")
    req = folder / "requirements.txt"
    req_text = _text(req)

    def install() -> None:
        log(f"[hsm] Python {version} 가상 환경을 만들고 패키지를 설치함")
        shutil.rmtree(venv, ignore_errors=True)
        _must("가상 환경 만들기", [py, "-m", "venv", str(venv)])
        waitress = [] if re.search(r"^\s*waitress\b", req_text, re.I | re.M) else ["waitress==3.0.2"]
        _must("패키지 설치", [str(vpy), "-m", "pip", "install", "--disable-pip-version-check", "--no-input", "-q",
                         *(["-r", str(req)] if req_text else []), *waitress], cwd=str(folder))

    _when_changed(env_dir, [py, version, req_text], vpy.exists(), install)
    launcher = ASSETS / "hsm_launcher.py"
    return Spec([str(vpy), str(launcher)], str(folder), match=launcher.name,
                env={**env, "HSM_ENTRY": s["entry"], "PYTHONUNBUFFERED": "1", "PYTHONDONTWRITEBYTECODE": "1"})


def _express(s, folder: Path, env_dir: Path, env: dict, log) -> Spec:
    node, version = _find("node", _node_candidates(), ["--version"], lambda a, _: a >= NODE_MIN, f"Node {NODE_MIN}")
    lock = folder / "package-lock.json"
    # 설치 스크립트와 npm 이 같은 node 를 쓰게 PATH 맨 앞에 둠
    path = {"PATH": os.pathsep.join([str(Path(node).parent), os.environ.get("PATH", "")])}

    def install() -> None:
        command = "ci" if lock.exists() else "install"
        log(f"[hsm] npm {command} 로 패키지를 설치함")
        npm = Path(node).with_name("npm.cmd" if WIN else "npm")
        _must(f"npm {command}", [str(npm), command, "--no-audit", "--no-fund"], cwd=str(folder), env=path)

    if (folder / "package.json").exists():
        _when_changed(env_dir, [version, _text(folder / "package.json"), _text(lock)], (folder / "node_modules").exists(), install)
    entry = str(folder / s["entry"])
    preload = ["--require", str(ASSETS / "hsm_stop.cjs")] if WIN else []
    return Spec([node, *preload, entry], str(folder), match=entry, env={**env, "NODE_ENV": "production"})
