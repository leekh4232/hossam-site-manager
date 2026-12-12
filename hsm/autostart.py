"""로그인하면 관리자와 트레이 아이콘이 저절로 켜지게 등록함. 관리자는 죽으면 다시 뜸.

관리자는 맥은 LaunchAgent, Windows 는 작업 스케줄러로 등록함. 트레이는 맥은 또 다른 LaunchAgent, Windows 는 Run 키를 씀.
"""
from __future__ import annotations

import hashlib
import os
import plistlib
import subprocess
import sys
import time
from datetime import datetime
from pathlib import Path
from xml.sax.saxutils import escape

from .client import command, shut_down, start_up
from .util import DATA, FROZEN, HOME, WIN, HsmError, run, windows_user

# 데이터 폴더를 따로 준 경우(시험) 실제 등록과 이름이 겹치지 않게 함
_TEST = os.environ.get("HSM_DATA_DIR")
_SUFFIX = f"-{hashlib.sha256(str(DATA).encode()).hexdigest()[:8]}" if _TEST else ""
LABEL = f"io.github.leekh4232.hossam-site-manager{_SUFFIX}"
_TASK = f"\\hossam-site-manager\\manager{_SUFFIX}"
_FILE = DATA / "run" / "task.xml" if WIN else HOME / "Library" / "LaunchAgents" / f"{LABEL}.plist"
TRAY_FLAG = "--tray"  # 창 없이 트레이에만 뜸
_TRAY_FILE = HOME / "Library" / "LaunchAgents" / f"{LABEL}.tray.plist"
_RUN_KEY = r"Software\Microsoft\Windows\CurrentVersion\Run"
_LOG = DATA / "logs" / "manager.log"


def enabled() -> bool:
    return _FILE.exists()


def _must(what: str, cmd: list[str]) -> None:
    code, out = run(cmd)
    if code:
        raise HsmError(f"{what} 실패({code}): {out.strip()}")


def _loaded() -> bool:
    return run(["launchctl", "print", f"gui/{os.getuid()}/{LABEL}"])[0] == 0


def boot() -> None:
    """등록된 자동 시작을 지금 켬"""
    if WIN:
        _must("작업 켜기", ["schtasks", "/Change", "/TN", _TASK, "/ENABLE"])
        _must("작업 실행", ["schtasks", "/Run", "/TN", _TASK])
    elif not _loaded():
        _must("자동 시작 등록", ["launchctl", "bootstrap", f"gui/{os.getuid()}", str(_FILE)])


def pause() -> None:
    """관리자를 꺼도 다시 띄우지 않게 함. 맥은 이때 관리자도 꺼지고 다음 로그인 때 다시 켜짐"""
    if not enabled():
        return
    if WIN:
        run(["schtasks", "/Change", "/TN", _TASK, "/DISABLE"])
        return
    run(["launchctl", "bootout", f"gui/{os.getuid()}/{LABEL}"])
    # 완전히 내려가기 전에 다시 등록하면 실패함
    end = time.monotonic() + 30
    while _loaded():
        if time.monotonic() > end:
            raise HsmError("관리자가 30초 안에 끝나지 않음")
        time.sleep(0.2)


def set_enabled(on: bool) -> None:
    """등록하거나 풀고 관리자를 다시 켬. 그동안 사이트가 몇 초 끊김"""
    shut_down()
    if on:
        _LOG.parent.mkdir(parents=True, exist_ok=True)
        _FILE.parent.mkdir(parents=True, exist_ok=True)
        _register()
        _register_tray()
    else:
        if WIN:
            run(["schtasks", "/Delete", "/TN", _TASK, "/F"])
        _FILE.unlink(missing_ok=True)
        _unregister_tray()
    start_up()


def _tray_command() -> list[str]:
    exe = Path(sys.executable)
    if FROZEN:
        return [str(exe.with_name("Hossam Site Manager.exe" if WIN else "Hossam Site Manager")), TRAY_FLAG]
    return [str(exe.with_name("pythonw.exe") if WIN else exe), "-m", "hsm", TRAY_FLAG]


def _register_tray() -> None:
    """다음 로그인부터 적용됨. 지금 떠 있는 트레이는 그대로 둠"""
    if WIN:
        import winreg
        with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, _RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
            winreg.SetValueEx(key, f"hossam-site-manager{_SUFFIX}", 0, winreg.REG_SZ, subprocess.list2cmdline(_tray_command()))
        return
    _TRAY_FILE.write_bytes(plistlib.dumps({
        "Label": f"{LABEL}.tray", "ProgramArguments": _tray_command(), "RunAtLoad": True, "LimitLoadToSessionType": "Aqua",
        **({"EnvironmentVariables": {"HSM_DATA_DIR": str(DATA)}} if _TEST else {}),
    }))


def _unregister_tray() -> None:
    # 맥에서 bootout 하면 이 명령을 부른 트레이 앱까지 꺼지므로 파일만 지움
    if WIN:
        import winreg
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, _RUN_KEY, 0, winreg.KEY_SET_VALUE) as key:
                winreg.DeleteValue(key, f"hossam-site-manager{_SUFFIX}")
        except FileNotFoundError:
            pass
        return
    _TRAY_FILE.unlink(missing_ok=True)


def _register() -> None:
    if not WIN:
        _FILE.write_bytes(plistlib.dumps({
            "Label": LABEL, "ProgramArguments": command("run"), "WorkingDirectory": str(DATA),
            **({"EnvironmentVariables": {"HSM_DATA_DIR": str(DATA)}} if _TEST else {}),
            "RunAtLoad": True, "KeepAlive": True, "ThrottleInterval": 5, "ExitTimeOut": 30,
            "StandardOutPath": str(_LOG), "StandardErrorPath": str(_LOG),
        }))
        return
    user = escape(windows_user())
    now = datetime.now().strftime("%Y-%m-%dT%H:%M:00")
    # 작업 스케줄러는 죽은 프로그램을 되살리지 않아 1분마다 다시 부름. 이미 돌고 있으면 무시됨(IgnoreNew)
    repeat = "<Repetition><Interval>PT1M</Interval><StopAtDurationEnd>false</StopAtDurationEnd></Repetition>"
    args = f'/d /s /c "set "HSM_DATA_DIR={DATA}" && {subprocess.list2cmdline(command("run"))} >> "{_LOG}" 2>&1"' if _TEST else \
        f'/d /s /c "{subprocess.list2cmdline(command("run"))} >> "{_LOG}" 2>&1"'
    _FILE.write_text(f"""<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><Enabled>true</Enabled>{repeat}<UserId>{user}</UserId></LogonTrigger><TimeTrigger><Enabled>true</Enabled><StartBoundary>{now}</StartBoundary>{repeat}</TimeTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Hidden>true</Hidden></Settings>
  <Actions Context="Author"><Exec><Command>cmd.exe</Command><Arguments>{escape(args)}</Arguments><WorkingDirectory>{escape(str(DATA))}</WorkingDirectory></Exec></Actions>
</Task>""", "utf-16")
    _must("작업 등록", ["schtasks", "/Create", "/TN", _TASK, "/XML", str(_FILE), "/F"])
