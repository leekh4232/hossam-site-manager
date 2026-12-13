"""트레이 메뉴와 창 닫기, 알림, 로그 창. 화면 없이 확인하고 관리자는 띄우지 않음."""
import os
import subprocess

import pytest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PySide6.QtWidgets import QApplication  # noqa: E402

from hsm import autostart, editor, gui  # noqa: E402

EDITORS = ["VS Code로 열기", "Claude Code로 열기"]


def site(name, state):
    return {"id": name, "kind": "static", "dir": f"/sites/{name}", "port": 8000, "state": state, "message": None, "warnings": [],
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
    subs = {a.text(): [b.text() for b in a.menu().actions() if b.text()] for a in window.menu.actions() if a.menu()}
    assert subs == {"web · 실행 중": ["브라우저로 열기", "재시작", "중지", *EDITORS], "api · 중지됨": ["시작", *EDITORS]}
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


def test_error_is_told_once(window, monkeypatch):
    told = []
    monkeypatch.setattr(window.tray, "showMessage", lambda title, text, *_: told.append((title, text)))
    bad = {**site("api", "error"), "message": "포트를 다른 프로그램이 쓰고 있음"}
    window._show([site("web", "running"), site("api", "running")])
    assert told == []
    window._show([site("web", "running"), bad])
    window._show([site("web", "running"), {**bad, "message": "다른 까닭"}])
    assert told == [("사이트 문제: api", "포트를 다른 프로그램이 쓰고 있음")]
    assert "api" in window.tray.toolTip()
    window._show([site("web", "running"), site("api", "running")])
    assert window.tray.toolTip() == gui.TITLE
    window._show([{**bad, "id": "web"}, bad])
    assert told[1:] == [("사이트 문제: web, api", "사이트 2개가 열리지 않습니다.")]


def test_log_follows_only_at_bottom(window):
    d = gui.LogDialog(window, site("web", "running"))
    d.resize(600, 300)
    d.show()
    bar = d.view.verticalScrollBar()
    rows = [f"줄 {i}" for i in range(100)]
    d._show("\n".join(rows))
    assert bar.value() == bar.maximum()
    # 앞줄이 밀려난 응답이 와도 새 줄만 붙음
    d._show("\n".join([*rows[10:], "줄 100"]))
    assert d.view.toPlainText().splitlines() == [*rows, "줄 100"] and bar.value() == bar.maximum()
    bar.setValue(5)
    d._show("\n".join([*rows[20:], "줄 100", "줄 101"]))
    assert bar.value() == 5 and d.view.toPlainText().endswith("줄 101")
    # 아래에서 위로 찾고, 끝에 닿으면 이어서 찾음
    d.word.setText("줄 10")
    found = []
    for _ in range(4):
        d.find_word()
        found.append(d.view.textCursor().block().text())
    assert found == ["줄 101", "줄 100", "줄 10", "줄 101"]
    d.find_word(False)
    assert d.view.textCursor().block().text() == "줄 10"
    d.word.setText("없는 글자")
    d.find_word()
    assert d.missing.text()
    d.close()
    assert not d.timer.isActive()


def test_editors_open_their_own_folder(window, monkeypatch):
    opened = []
    monkeypatch.setattr(gui, "in_background", lambda work, *_: work())
    monkeypatch.setattr(editor, "open_vscode", lambda folder: opened.append(folder))
    monkeypatch.setattr(editor, "open_claude", lambda folder, name: opened.append((folder, name)))
    for s in (site("web", "running"), site("api", "stopped")):
        for _, go in window.editors(s):
            go()
    assert opened == ["/sites/web", ("/sites/web", "web"), "/sites/api", ("/sites/api", "api")]


@pytest.mark.skipif(os.name == "nt", reason="맥에서만 씀")
def test_claude_script_runs_in_odd_folder(tmp_path):
    folder = tmp_path / "it's [01] 한글 $HOME"
    folder.mkdir()
    (tmp_path / "bin").mkdir()
    fake = tmp_path / "bin/claude"
    fake.write_text("#!/bin/sh\npwd > ran\n")
    fake.chmod(0o700)
    script = tmp_path / "x.command"
    script.write_text(editor.claude_script(str(folder)).replace("#!/bin/zsh -il\n", f"#!/bin/zsh\nPATH={tmp_path}/bin:$PATH\n"))
    script.chmod(0o700)
    subprocess.run([str(script)], stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
    assert (folder / "ran").read_text().strip().endswith(folder.name)
    assert not script.exists()
