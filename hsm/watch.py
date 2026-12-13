"""코드 파일이 바뀌었는지 보기 위한 폴더 훑기. 앱이 스스로 쓰는 파일(DB, 로그, 올린 파일) 때문에 다시 시작하지 않게 코드만 봄."""
from __future__ import annotations

import os

_SUFFIXES = (".py", ".js", ".mjs", ".cjs", ".ts", ".html", ".jinja", ".jinja2", ".j2", ".ejs", ".pug", ".hbs")
# package-lock.json 은 관리자가 부른 npm install 도 만들므로 보지 않음
_NAMES = {"requirements.txt", "package.json", ".env"}


def snapshot(folder: str, data_dir: str | None = None) -> dict[str, tuple[int, int]]:
    """{폴더 안의 상대 경로: (바뀐 시각, 크기)}"""
    skip = os.path.normpath(os.path.join(folder, data_dir)) if data_dir else None
    out = {}
    for root, dirs, files in os.walk(folder):
        if "pyvenv.cfg" in files:  # 이름과 상관없이 Python 가상 환경
            dirs.clear()
            continue
        dirs[:] = [d for d in dirs if not d.startswith(".") and d not in ("node_modules", "__pycache__") and os.path.join(root, d) != skip]
        for name in files:
            if name in _NAMES or name.endswith(_SUFFIXES):
                path = os.path.join(root, name)
                try:
                    st = os.stat(path)
                except OSError:
                    continue
                out[os.path.relpath(path, folder)] = (st.st_mtime_ns, st.st_size)
    return out
