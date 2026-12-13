"""창에 끌어다 놓은 폴더를 보고 사이트 설정을 짐작함. 사용자가 저장 전에 확인하므로 모르는 항목은 비워 둠."""
from __future__ import annotations

import json
import re
from pathlib import Path

_FLASK_APP = re.compile(r"^([A-Za-z_]\w*)\s*(?::[^=\n]+)?=\s*(?:flask\.)?(?:Flask|create_app|make_app)\(", re.M)


def _text(path: Path) -> str:
    try:
        return path.read_text("utf-8", "replace")
    except OSError:
        return ""


def _name(folder: Path, taken: set[str]) -> str:
    base = re.sub(r"[^a-z0-9]+", "-", folder.name.lower()).strip("-")[:28].strip("-")
    if len(base) < 2:  # 한글로만 된 이름 등
        base = "site"
    name, n = base, 2
    while name in taken:
        name, n = f"{base}-{n}", n + 1
    return name


def _flask_entry(folder: Path) -> str | None:
    first = ["wsgi.py", "app.py", "main.py", "run.py", "server.py"]
    files = sorted(folder.glob("*.py"), key=lambda p: (first.index(p.name) if p.name in first else len(first), p.name))
    for path in [*files, *sorted(folder.glob("*/__init__.py"))]:
        module = path.parent.name if path.name == "__init__.py" else path.stem
        if module.isidentifier() and (m := _FLASK_APP.search(_text(path))):
            return f"{module}:{m[1]}"
    return None


def _express_entry(folder: Path, package: dict) -> str | None:
    scripts = package.get("scripts")
    start = re.search(r"\bnode\s+(?:--\S+\s+)*([\w./-]+)", str(scripts.get("start", ""))) if isinstance(scripts, dict) else None
    for name in (start and start[1], package.get("main"), "server.js", "app.js", "index.js", "src/server.js", "src/app.js", "src/index.js"):
        if isinstance(name, str):
            name = name.removeprefix("./")
            for full in (name, name + ".js"):
                if re.search(r"\.(m?js|cjs)$", full) and (folder / full).is_file():
                    return full
    return None


def guess(path: str, taken: set[str]) -> dict:
    """사이트 추가 화면에 미리 채울 값. taken: 이미 쓰는 이름"""
    folder = Path(path)
    out = {"id": _name(folder, taken), "dir": str(folder)}
    try:
        package = json.loads(_text(folder / "package.json") or "{}")
    except ValueError:
        package = {}
    if not isinstance(package, dict):
        package = {}
    if "express" in (package.get("dependencies") or {}):
        return {**out, "kind": "express", "entry": _express_entry(folder, package)}
    entry = _flask_entry(folder)
    if entry or re.search(r"^\s*flask\b(?!-)", _text(folder / "requirements.txt"), re.I | re.M):
        return {**out, "kind": "flask", "entry": entry}
    if any((folder / n).exists() for n in ("index.php", "public/index.php", "composer.json")) or next(folder.glob("*.php"), None):
        return {**out, "kind": "php", "root": "public" if (folder / "public/index.php").is_file() else "."}
    out["kind"] = "static"
    if (folder / "index.html").is_file() and not (folder / "public" / "index.html").is_file():
        out["root"] = "."
    return out
