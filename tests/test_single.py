"""한 번만 실행: 두 번째 실행은 자리를 얻지 못하고 첫 실행에 창 띄우기를 알린다."""
import os
import shutil
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

import pytest
from PySide6.QtCore import QThread
from PySide6.QtWidgets import QApplication

from hsm import single

# 시험이 끝나도 자리를 살려 둔다. 파이썬이 먼저 지우면 Qt 가 늦게 오는 신호를 지운 객체에 보낼 수 있다
_kept = []


def _app():
    return QApplication.instance() or QApplication([])


def _pump(app, until, tries=50):
    for _ in range(tries):
        app.processEvents()
        if until():
            return True
        QThread.msleep(20)
    return False


def _first():
    name = "hsm-test-" + uuid.uuid4().hex[:8]
    inst = single.acquire(name)
    assert inst is not None
    _kept.append(inst)
    got = []
    inst.on_message(got.append)
    return name, inst, got


def _second(name, message=b"open"):
    """다른 프로세스에서 두 번째로 실행한다. 자리를 얻으면 1, 못 얻으면 0 을 출력한다."""
    code = ("from PySide6.QtCore import QCoreApplication; from hsm import single; "
            "app = QCoreApplication([]); "
            f"print(0 if single.acquire({name!r}, {message!r}) is None else 1)")
    return subprocess.Popen([sys.executable, "-c", code], stdout=subprocess.PIPE, text=True)


def _result(app, p):
    assert _pump(app, lambda: p.poll() is not None, tries=500)
    return p.stdout.read().strip()


def test_두번째_실행은_자리를_얻지_못하고_창을_띄우게_알림():
    app = _app()
    name, _, got = _first()
    assert _result(app, _second(name)) == "0"
    assert _pump(app, lambda: got)
    assert got == [b"open"]


def test_자동시작으로_켠_두번째_실행은_tray_를_알림():
    app = _app()
    name, _, got = _first()
    assert _result(app, _second(name, b"tray")) == "0"
    assert _pump(app, lambda: got)
    assert got == [b"tray"]


def test_앞의_실행이_끝나면_다시_실행됨():
    app = _app()
    name, inst, _ = _first()
    inst.close()
    assert _result(app, _second(name)) == "1"


def test_이름은_사용자별():
    assert single.default_name("hsm").startswith("hsm-")


def test_강제로_끝난_실행의_잠금은_무시함():
    app = _app()
    name = "hsm-test-" + uuid.uuid4().hex[:8]
    code = ("import sys, time; from PySide6.QtCore import QCoreApplication; from hsm import single; "
            f"app = QCoreApplication([]); i = single.acquire({name!r}); print(1, flush=True); time.sleep(60)")
    p = subprocess.Popen([sys.executable, "-c", code], stdout=subprocess.PIPE, text=True)
    assert p.stdout.readline().strip() == "1"
    p.kill()
    p.wait()
    inst = single.acquire(name)
    assert inst is not None
    _kept.append(inst)


@pytest.mark.skipif(sys.platform != "darwin", reason="맥은 며칠 쓰지 않은 임시 파일을 지움")
def test_임시_폴더가_청소돼도_하나만_남고_창을_띄움():
    root = Path(tempfile.mkdtemp(prefix="hsm-", dir="/tmp"))  # 유닉스 소켓 경로가 길면 열리지 않아 짧은 곳에 만듦
    tmp = root / "tmp"
    tmp.mkdir()
    env = {**os.environ, "HSM_DATA_DIR": str(root / "data"), "TMPDIR": str(tmp), "QT_QPA_PLATFORM": "offscreen"}
    code = ("import sys; from PySide6.QtCore import QTimer; from hsm import gui; "
            "gui.Window._boot = lambda self: QTimer.singleShot(0, lambda: print('떴음', flush=True)); "
            "gui.Window.open = lambda self: print('창', flush=True); sys.argv = ['hsm', *sys.argv[1:]]; gui.main()")

    def launch(*args):
        return subprocess.Popen([sys.executable, "-c", code, *args], env=env, stdout=subprocess.PIPE, text=True)

    first = launch("--tray")
    try:
        assert first.stdout.readline().strip() == "떴음"
        for p in tmp.iterdir():
            p.unlink()
        second = launch()
        try:
            assert second.communicate(timeout=10)[0] == ""
        finally:
            second.kill()
        assert first.stdout.readline().strip() == "창"
        first.kill()  # 강제로 끝난 뒤에는 다시 켜짐
        first.wait()
        first = launch()
        assert first.stdout.readline().strip() == "떴음"
    finally:
        first.kill()
        first.wait()
        shutil.rmtree(root)
