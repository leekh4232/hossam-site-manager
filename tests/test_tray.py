"""트레이 메뉴와 창 닫기. 화면 없이 확인하고 관리자는 띄우지 않음."""
import os

import pytest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PySide6.QtWidgets import QApplication  # noqa: E402

from hsm import autostart, gui  # noqa: E402


def site(name, state):
    return {"id": name, "kind": "static", "port": 8000, "state": state, "message": None, "warnings": [],
            "url": "http://127.0.0.1:8000/", "lanUrl": None, "authUser": None}


@pytest.fixture
def window(monkeypatch):
    app = QApplication.instance() or QApplication([])
    app.setQuitOnLastWindowClosed(False)
    monkeypatch.setattr(gui, "in_background", lambda *a: None)
    monkeypatch.setattr(autostart, "enabled", lambda: False)
    w = gui.Window()
    yield w
    w.tray.hide()
    w.deleteLater()


def test_menu_follows_state(window):
    window.ready = True
    window._show([site("web", "running"), site("api", "stopped")])
    window.menu.aboutToShow.emit()
    subs = {a.text(): [b.text() for b in a.menu().actions()] for a in window.menu.actions() if a.menu()}
    assert subs == {"web · 실행 중": ["브라우저로 열기", "재시작", "중지"], "api · 중지됨": ["시작"]}
    texts = [a.text() for a in window.menu.actions()]
    assert "관리 창 열기" in texts and "앱 종료 (사이트는 계속 열림)" in texts and "모두 끄고 종료" in texts


def test_menu_acts_on_its_own_site(window, monkeypatch):
    called = []
    monkeypatch.setattr(window, "act", lambda name, s: called.append((name, s["id"])))
    window._show([site("web", "running"), site("api", "stopped")])
    window._fill_menu()
    web, api = (a.menu() for a in window.menu.actions() if a.menu())
    web.actions()[2].trigger()
    api.actions()[0].trigger()
    assert called == [("stop", "web"), ("start", "api")]


def test_close_keeps_tray(window):
    window.show()
    assert window.close() and not window.isVisible() and window.tray.isVisible()
    window.open()
    assert window.isVisible()
