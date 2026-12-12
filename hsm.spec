# PyInstaller 빌드 설정: pyinstaller --noconfirm hsm.spec
# 맥은 Hossam Site Manager.app, Windows 는 Hossam Site Manager 폴더를 만듦. 안에 실행 파일이 둘 있음
#   Hossam Site Manager : 관리 창
#   hsm                 : 관리자, 명령, AI 연결. 늘 켜져 있어 메모리를 아끼려고 화면 라이브러리를 뺌
import re
import sys
from pathlib import Path

version = re.search(r'__version__ = "(.+?)"', Path("hsm/__init__.py").read_text("utf-8")).group(1)
NAME = "Hossam Site Manager"


def build(script, name, console, excludes=()):
    a = Analysis([script], pathex=["."], excludes=["tkinter", "pytest", *excludes], datas=[("hsm/assets", "hsm/assets")])
    exe = EXE(PYZ(a.pure), a.scripts, [], exclude_binaries=True, name=name, console=console, icon="hsm/assets/icon.ico" if sys.platform == "win32" else None)
    return exe, a.binaries, a.datas


window = build("tools/run_window.py", NAME, False)
# Windows 는 콘솔용이어야 표준 입출력(명령 결과, AI 연결)을 쓸 수 있음
command = build("tools/run_hsm.py", "hsm", True, ["PySide6", "shiboken6", "hsm.gui", "hsm.theme", "hsm.update"])
folder = COLLECT(*command, *window, name=NAME)

if sys.platform == "darwin":
    BUNDLE(
        folder,
        name=f"{NAME}.app",
        bundle_identifier="io.github.leekh4232.hossam-site-manager",
        version=version,
        icon="hsm/assets/icon.icns",
        info_plist={"NSHighResolutionCapable": True, "CFBundleDisplayName": NAME, "CFBundleExecutable": NAME},
    )
