"""사이트 폴더를 VS Code 나 터미널의 Claude Code 로 엶."""
from __future__ import annotations

import os
import shlex
import shutil
import subprocess
from pathlib import Path

from .util import DATA, WIN, HsmError, child_env, run, write_private


def _need_folder(folder: str) -> None:
    if not Path(folder).is_dir():
        raise HsmError(f"사이트 폴더가 없음: {folder}")


def open_vscode(folder: str) -> None:
    _need_folder(folder)
    if not WIN:
        code, out = run(["open", "-b", "com.microsoft.VSCode", folder])
        if code:
            raise HsmError(f"VS Code 를 열지 못함. 설치했는지 확인: {out.strip()}")
        return
    places = [Path(os.environ[v], *sub, "Microsoft VS Code", "Code.exe")
              for v, sub in (("LOCALAPPDATA", ("Programs",)), ("ProgramFiles", ())) if v in os.environ]
    exe = next((p for p in places if p.exists()), None)
    if not exe:
        raise HsmError("VS Code 를 찾지 못함. 설치했는지 확인")
    subprocess.Popen([str(exe), folder], env=child_env(), stdin=subprocess.DEVNULL)


def claude_script(folder: str) -> str:
    # claude 의 위치를 .zshrc 에서 PATH 에 넣는 경우가 많아 대화형 로그인 셸로 돌림. 끝나도 그 폴더의 셸이 남음
    return f"""#!/bin/zsh -il
rm -f -- "$0"
cd -- {shlex.quote(folder)} || exit 1
clear
if command -v claude >/dev/null; then claude; else echo 'claude 명령을 찾지 못했습니다. Claude Code 를 설치했는지 확인해 주세요.'; fi
exec /bin/zsh -il
"""


def open_claude(folder: str, name: str) -> None:
    _need_folder(folder)
    if WIN:
        if not shutil.which("claude"):
            raise HsmError("claude 명령을 찾지 못함. Claude Code 를 설치했는지 확인")
        subprocess.Popen(["cmd", "/k", "claude"], cwd=folder, env=child_env(), creationflags=subprocess.CREATE_NEW_CONSOLE)
        return
    # .command 파일은 맥이 터미널에서 실행함. AppleScript 와 달리 자동화 권한을 묻지 않음
    path = DATA / "run" / f"{name}.command"
    write_private(path, claude_script(folder))
    path.chmod(0o700)
    code, out = run(["open", str(path)])
    if code:
        raise HsmError(f"터미널을 열지 못함: {out.strip()}")
