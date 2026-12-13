"""Apache 에 연결된 PHP 의 설정(php.ini)과 확장. 우리가 바꾼 값은 추가 설정 폴더의 zz-hsm.ini 에 두어 원래 php.ini 를 그대로 둠."""
from __future__ import annotations

import json
import os
import re
import subprocess
import tempfile
import threading
from pathlib import Path

from . import apache
from .httpdconf import Conf, quote, words
from .util import NO_WINDOW, WIN, HsmError, child_env, config, run

_SIZE, _COUNT, _FLAG, _ZONE = r"-1|\d{1,9}[KMG]?", r"\d{1,9}", r"On|Off", r"[A-Za-z_]+(/[A-Za-z_+-]+)*|"
# 이름: (설명, 기본값, 형식). 화면과 AI 도구가 함께 씀
SETTINGS = {
    "memory_limit": ("메모리 한도", "128M", _SIZE), "upload_max_filesize": ("올릴 파일 하나의 크기 한도", "2M", _SIZE),
    "post_max_size": ("한 번에 보내는 양의 한도", "8M", _SIZE), "max_execution_time": ("실행 시간 한도(초)", "30", _COUNT),
    "max_file_uploads": ("한 번에 올릴 파일 수", "20", _COUNT), "max_input_vars": ("입력 항목 수 한도", "1000", _COUNT),
    "session.gc_maxlifetime": ("세션 유지 시간(초)", "1440", _COUNT), "date.timezone": ("시간대", "", _ZONE),
    "display_errors": ("화면에 오류 보이기", "On", _FLAG), "log_errors": ("오류를 로그에 남기기", "On", _FLAG),
}
_ASK = """$r = ["version" => PHP_VERSION, "ini" => php_ini_loaded_file() ?: null, "scan" => getenv("PHP_INI_SCAN_DIR") ?: PHP_CONFIG_FILE_SCAN_DIR, "path" => PHP_CONFIG_FILE_PATH,
"scanned" => array_values(array_filter(array_map("trim", explode(",", php_ini_scanned_files() ?: "")))), "ext" => ini_get("extension_dir"),
"loaded" => array_values(array_unique(array_merge(get_loaded_extensions(), get_loaded_extensions(true))))]; $v = [];
foreach (array_merge($r["ini"] ? [$r["ini"]] : [], $r["scanned"]) as $f) foreach (@parse_ini_file($f, false, INI_SCANNER_RAW) ?: [] as $k => $x) if (is_string($x)) $v[$k] = $x;
$r["values"] = (object)$v; echo "\\n@@", json_encode($r, JSON_INVALID_UTF8_SUBSTITUTE);"""
_ZEND = {"xdebug", "opcache"}
_LINE = re.compile(r"^(\s*)(;?)\s*((?:zend_)?extension)\s*=\s*\"?([^\"\s;]+)\"?\s*$", re.M)
_job: dict = {"running": False, "name": "", "ok": None, "log": ""}


def _binary(module: str | None) -> str:
    if chosen := config().get("php"):
        return chosen
    if module:
        m = Path(module)
        for p in ([m.parent / "php.exe"] if WIN else [m.parents[3] / "bin/php"] if len(m.parents) > 3 else []):
            if p.exists():
                return str(p)
    for p in ("C:/php/php.exe", "C:/xampp/php/php.exe") if WIN else ("/opt/homebrew/opt/php/bin/php", "/usr/local/opt/php/bin/php", "/opt/homebrew/bin/php", "/usr/local/bin/php"):
        if Path(p).exists():
            return p
    raise HsmError("PHP 를 찾지 못함." + ("" if WIN else " 맥에서는 brew install php 로 설치함"))


def _ini_dir() -> str | None:
    """Apache 의 PHPIniDir. 터미널의 php 와 다른 php.ini 를 쓰게 함"""
    for p in apache.files():
        if p.exists() and (v := Conf(apache.read(p)).get("PHPIniDir")):
            return v[0]
    return None


def _ask() -> dict:
    exe, folder = _binary(apache.php_module()), _ini_dir()
    out = run([exe, *(["-c", folder] if folder else []), "-r", _ASK], env=apache.env())[1]
    try:
        return {**json.loads(out.rpartition("@@")[2]), "binary": exe, "iniDir": folder}
    except ValueError:
        raise HsmError(f"PHP 정보를 읽지 못함: {out.strip()[:400]}") from None


def _modules() -> list[str]:
    """컴퓨터에 설치된 PHP 의 Apache 모듈"""
    if WIN:
        found = [p for d in ("C:/php", "C:/xampp/php") for p in Path(d).glob("php*apache2_4.dll")]
    else:
        found = [p for d in ("/opt/homebrew/opt", "/usr/local/opt") for p in sorted(Path(d).glob("php*/lib/httpd/modules/libphp.so"))]
    out: dict[str, str] = {}
    for p in found:
        out.setdefault(str(p.resolve()), str(p))
    return list(out.values())


def _ini_target(a: dict) -> Path:
    if a["scan"] and Path(a["scan"]).is_dir():
        return Path(a["scan"], "zz-hsm.ini")
    return Path(a["ini"] or Path(a["iniDir"] or a["path"], "php.ini"))


def _ini_files(a: dict) -> list[Path]:
    """확장을 켜고 끄는 줄이 있을 수 있는 파일. 우리가 꺼 둔 것까지 봄"""
    scan = Path(a["scan"]) if a["scan"] else None
    return [*([Path(a["ini"])] if a["ini"] else []), *(sorted(scan.glob("*.ini")) if scan and scan.is_dir() else [])]


def _ext_name(value: str) -> str:
    name = re.split(r"[\\/]", value)[-1]
    return re.sub(r"^php_|\.(so|dll)$", "", name).lower()


def _build_dir(a: dict) -> Path:
    """pecl 이 확장을 설치하는 폴더. Homebrew 에서는 PHP 가 확장을 찾는 폴더(extension_dir)와 다를 수 있음"""
    tool = Path(a["binary"]).with_name("php-config")
    if WIN or not tool.exists():
        return Path(a["ext"])
    return Path(os.path.realpath(run([str(tool), "--extension-dir"], env=apache.env())[1].strip() or a["ext"]))


def _ext_dirs(a: dict) -> list[Path]:
    return [p for p in dict.fromkeys([Path(a["ext"]), _build_dir(a), *(Path(m[4]).parent for f in _ini_files(a) for m in _LINE.finditer(apache.read(f)) if os.path.isabs(m[4]))]) if p.is_dir()]


def _extensions(a: dict) -> list[dict]:
    loaded = {"opcache" if n == "Zend OPcache" else n.lower() for n in a["loaded"]}
    files = {_ext_name(p.name): str(p) for d in _ext_dirs(a) for p in d.glob("php_*.dll" if WIN else "*.so")}
    return [{"name": n, "on": n in loaded, "builtin": n not in files, "file": files.get(n)} for n in sorted(loaded | files.keys())]


def info() -> dict:
    try:
        module = apache.php_module()
        a = _ask()
        values = {k: a["values"].get(k, d) or d for k, (_, d, _) in SETTINGS.items()}
        for k, (_, _, kind) in SETTINGS.items():
            if kind == _FLAG:
                values[k] = "Off" if values[k].lower() in ("0", "off", "no", "false", "") else "On"
        return {"found": True, "module": module, "modules": _modules(), "version": a["version"], "binary": a["binary"], "ini": a["ini"], "writes": str(_ini_target(a)),
                "settings": values, "extensions": _extensions(a), "job": _job}
    except (HsmError, OSError) as e:
        return {"found": False, "problem": str(e), "module": None, "modules": _modules(), "job": _job}


def _check_php(a: dict) -> str:
    """새 설정으로 PHP 가 남기는 경고"""
    out = run([a["binary"], *(["-c", a["iniDir"]] if a["iniDir"] else []), "-r", "echo 1;"], env=apache.env())[1]
    return "\n".join(line for line in out.splitlines() if re.search(r"Warning|Error|error", line))


def _change(a: dict, new: dict[Path, str]) -> None:
    before = _check_php(a)
    old = {p: apache.read(p) if p.exists() else None for p in new}
    apache.commit(new)
    if (bad := _check_php(a)) and bad != before:
        for p, t in old.items():
            p.unlink(missing_ok=True) if t is None else apache._write(p, t)
        apache.reload()
        raise HsmError(f"PHP 가 새 설정을 받지 않아 되돌림: {bad[:500]}")


def _set_value(text: str, key: str, value: str) -> str:
    line, found = f"{key} = {value or chr(34) * 2}", re.compile(rf"^[ \t]*{re.escape(key)}[ \t]*=.*$", re.M)
    return found.sub(lambda _: line, text) if found.search(text) else f"{text.rstrip()}\n{line}\n".lstrip()


def op_php_settings(**values) -> dict:
    for k, v in values.items():
        if k not in SETTINGS:
            raise HsmError(f"바꿀 수 없는 PHP 설정: {k}")
        if not re.fullmatch(SETTINGS[k][2], str(v)):
            raise HsmError(f"{SETTINGS[k][0]}({k})에 쓸 수 없는 값: {v}")
    with apache._lock:
        a = _ask()
        path = _ini_target(a)
        text = apache.read(path) if path.exists() else "; Hossam Site Manager 에서 바꾼 PHP 설정\n"
        for k, v in values.items():
            text = _set_value(text, k, str(v))
        _change(a, {path: text})
        return {"settings": info()["settings"]}


def op_php_connect(module) -> dict:
    """Apache 에 PHP 를 연결하거나 다른 버전으로 바꿈"""
    if module not in _modules():
        raise HsmError(f"설치된 PHP 모듈이 아님: {module}")
    with apache._lock:
        conf = apache.conf_file()
        c = Conf(apache.read(conf))
        loads = [n for n in c.find("LoadModule") if re.fullmatch(r"php\d*_module", words(c.items[n].args)[0])]
        name = "php_module" if not re.search(r"libphp7|php7apache", module) else "php7_module"
        line = f"LoadModule {name} {quote(apache._slash(module))}"
        if loads:
            c.lines[c.items[loads[0]].start:c.items[loads[0]].end] = [line]
        else:
            all_ = c.find("LoadModule")
            at = c.items[all_[-1]].end if all_ else 0
            c.lines[at:at] = [line]
        c._parse()
        if not loads:
            c.append('<FilesMatch "\\.php$">\n    SetHandler application/x-httpd-php\n</FilesMatch>')
            for n in [None, *c.find("IfModule")]:
                if (now := c.get("DirectoryIndex", n)) and "index.php" not in now:
                    c.set("DirectoryIndex", " ".join(["index.php", *now]), n)
        apache.commit({conf: c.text()})
        return {"module": apache.php_module()}


def _toggle(a: dict, name: str, on: bool) -> dict[Path, str]:
    file = next((p for d in _ext_dirs(a) if (p := d / f"{name}.so").exists()), None)
    new, done = {}, False
    for f in _ini_files(a):
        text = apache.read(f)

        def change(m) -> str:
            nonlocal done
            if _ext_name(m[4]) != name or (on and done):
                return m[0]
            done = True
            value = f'"{m[4]}"' if re.search(r"[^\w./@:\\-]", m[4]) else m[4]
            return f"{m[1]}{'' if on else ';'}{m[3]}={value}"

        if (changed := _LINE.sub(change, text)) != text:
            new[f] = changed
    if on and not done:
        line = f"{'zend_extension' if name in _ZEND else 'extension'}={quote(file) if file else name}\n"
        if a["scan"] and Path(a["scan"]).is_dir():
            new[Path(a["scan"], f"ext-{name}.ini")] = line
        else:
            path = _ini_target(a)
            new[path] = (apache.read(path).rstrip() + "\n" if path.exists() else "") + line
    return new


def op_php_extension(name, action) -> dict:
    if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_]{1,40}(-[A-Za-z0-9.]{1,20})?", name):
        raise HsmError(f"확장 이름으로 쓸 수 없음: {name}")
    if action not in ("install", "enable", "disable", "uninstall"):
        raise HsmError("action 은 install, enable, disable, uninstall 중 하나")
    with apache._lock:
        a = _ask()
        if action in ("enable", "disable"):
            x = next((x for x in _extensions(a) if x["name"] == name.lower()), None)
            if not x or x["builtin"]:
                raise HsmError(f"PHP 에 들어 있어 켜고 끌 수 없는 확장: {name}" if x else f"설치되지 않은 확장: {name}")
            if x["on"] != (action == "enable"):
                _change(a, _toggle(a, name.lower(), action == "enable"))
            return {"extensions": _extensions(_ask())}
        if WIN:
            raise HsmError("윈도우에서는 확장의 dll 을 PHP 의 ext 폴더에 넣은 뒤 목록에서 켬")
        if _job["running"]:
            raise HsmError(f"{_job['name']} 작업이 끝난 뒤에 할 수 있음")
        pecl = next((p for p in (Path(a["binary"]).with_name("pecl"), Path(a["binary"]).resolve().with_name("pecl")) if p.exists()), None)
        if not pecl:
            raise HsmError("pecl 을 찾지 못함. PHP 를 Homebrew 로 설치하면 함께 들어 있음")
        _job.update(running=True, name=name, ok=None, log="")
        threading.Thread(target=_work, args=(a, str(pecl), name, action), daemon=True).start()
    return {"job": _job}


def _work(a: dict, pecl: str, name: str, action: str) -> None:
    """시간이 오래 걸려 따로 돌림. 나온 글은 php_job 으로 봄"""
    short = name.split("-")[0].lower()
    try:
        # Homebrew 는 확장 폴더를 링크로만 두고 실제 폴더는 만들지 않아 첫 설치가 실패함
        folder = _build_dir(a)
        folder.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory() as d:
            # pecl 은 설치한 뒤 php.ini 를 직접 고침. 명령줄의 -d php_ini 는 이때 쓰지 않아, 설정 파일로 빈 파일을 줌
            ini, conf = Path(d, "php.ini"), Path(d, "pearrc")
            ini.touch()
            conf.write_text(f'#PEAR_Config 0.9\na:1:{{s:7:"php_ini";s:{len(os.fsencode(ini))}:"{ini}";}}')
            # ext_dir: pecl 에 적힌 폴더가 다른 PHP 의 것일 수 있음
            cmd = [pecl, "-c", str(conf), "-d", f"php_ini={ini}", "-d", f"ext_dir={folder}", "-d", f"php_bin={a['binary']}", action, name]
            if action == "install" and not (folder / f"{short}.so").exists():
                run([*cmd[:-2], "uninstall", short], env=apache.env(), timeout=60)  # 파일은 없고 기록만 남아 있으면 이미 설치했다며 멈춤
            path = os.pathsep.join([str(Path(a["binary"]).parent), str(Path(a["binary"]).resolve().parent), apache.env()["PATH"]])
            # 확장의 C 코드가 Homebrew 로 설치한 라이브러리(pcre2 등)를 찾게 함
            brew = [b for b in ("/opt/homebrew", "/usr/local") if a["binary"].startswith(b) or os.path.realpath(a["binary"]).startswith(b)]
            build = {"CPATH": f"{brew[0]}/include", "LIBRARY_PATH": f"{brew[0]}/lib"} if brew else {}
            p = subprocess.Popen(cmd, env=child_env({"PATH": path, **build}), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, **NO_WINDOW)
            p.stdin.write(b"\n" * 30)  # 설치할 때 묻는 것은 모두 기본값으로 답함
            p.stdin.close()
            for line in p.stdout:
                _job["log"] = (_job["log"] + line.decode("utf-8", "replace"))[-60_000:]
            code = p.wait()
        file = folder / f"{short}.so"
        with apache._lock:
            if action == "uninstall":
                if code and file.exists():
                    raise HsmError("pecl 이 확장을 지우지 못함")
                _change(a, {f: t for f, t in _toggle(a, short, False).items()})
            elif not file.exists():
                raise HsmError("설치하지 못함. 위 글에서 까닭을 확인. 필요한 라이브러리가 없으면 brew install 로 먼저 설치함")
            else:
                _change(a, _toggle(a, short, True))
        _job["ok"] = True
        _job["log"] += f"\n{name}: {'설치하고 켬' if action == 'install' else '지움'}\n"
    except Exception as e:
        _job["ok"] = False
        _job["log"] += f"\n{e}\n"
    finally:
        _job["running"] = False


def op_php_job() -> dict:
    return _job
