"""트레이 메뉴와 창 닫기, 알림, 로그 창, 폴더 끌어다 놓기. 화면 없이 확인하고 관리자는 띄우지 않음."""
import os
import subprocess
import sys
from types import SimpleNamespace

import pytest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PySide6.QtCore import QMimeData, QUrl  # noqa: E402
from PySide6.QtTest import QTest  # noqa: E402
from PySide6.QtWidgets import QApplication, QDialog  # noqa: E402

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


@pytest.mark.skipif(sys.platform != "darwin", reason="맥은 펼치는 중인 창의 활성화 요청을 무시함")
@pytest.mark.parametrize("modal", [False, True])
def test_minimized_window_asks_again(window, monkeypatch, modal):
    """펼친 뒤 한 번 더 앞으로 가져옴. 떠 있는 대화 상자가 있으면 그것을 가져옴"""
    window.showMinimized()
    top = QDialog(window) if modal else window
    if modal:
        top.setModal(True)
        top.show()
    calls = []
    monkeypatch.setattr(top, "activateWindow", lambda: calls.append(window.isMinimized()))
    window.open()
    assert calls == [False]
    QTest.qWait(400)
    assert calls == [False, False]
    window.open()  # 최소화하지 않은 창은 한 번이면 됨
    QTest.qWait(400)
    assert len(calls) == 3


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
    fake.write_text("#!/bin/sh\npwd > ran\nprintf '%s|' \"$@\" > args\n")
    fake.chmod(0o700)
    script = tmp_path / "x.command"
    script.write_text(editor.claude_script(str(folder), ["it's $HOME `x` \"q\"", "--add-dir", "/a b"]).replace("#!/bin/zsh -il\n", f"#!/bin/zsh\nPATH={tmp_path}/bin:$PATH\n"))
    script.chmod(0o700)
    subprocess.run([str(script)], stdin=subprocess.DEVNULL, capture_output=True, timeout=30)
    assert (folder / "ran").read_text().strip().endswith(folder.name)
    assert (folder / "args").read_text() == "it's $HOME `x` \"q\"|--add-dir|/a b|"
    assert not script.exists()


def test_claude_gets_the_error(window, monkeypatch, tmp_path):
    monkeypatch.setattr(editor, "DATA", tmp_path)
    bad = {**site("api", "error"), "message": "앱이\n 멈춤"}
    assert len(editor.fix_args(bad)) == 1 and "앱이 멈춤" in editor.fix_args(bad)[0]
    (tmp_path / "logs/api").mkdir(parents=True)
    (tmp_path / "logs/api/app.log").write_text("x")
    ask, flag, logs = editor.fix_args(bad)
    assert str(tmp_path / "logs/api/app.log") in ask and (flag, logs) == ("--add-dir", str(tmp_path / "logs/api"))
    # 문제 있는 사이트에만 나옴
    window._show([site("web", "running"), bad])
    window._fill_menu()
    web, api = ([b.text() for b in a.menu().actions()] for a in window.menu.actions() if a.menu())
    assert "Claude에게 맡기기" not in web and "Claude에게 맡기기" in api


def test_manager_down_is_told_once(window, monkeypatch):
    told, boots = [], []
    monkeypatch.setattr(window.tray, "showMessage", lambda title, *_: told.append(title))
    monkeypatch.setattr(gui, "in_background", lambda work, *_: boots.append(work))
    window.starting = False
    window._started()
    window._show([site("web", "running")])
    window._lost("꺼짐")
    assert told == []  # 한 번 실패한 것으로는 알리지 않음
    window._lost("꺼짐")
    window._lost("꺼짐")
    assert told == ["관리자가 꺼졌습니다"] and "관리자" in window.tray.toolTip()
    window._fill_menu()
    assert not [a for a in window.menu.actions() if a.menu()]
    boots.clear()
    window.open()
    window.open()
    assert boots == [gui.client.start_up]  # 거듭 눌러도 한 번만 켬
    window._show([site("web", "running")])
    assert window.tray.toolTip() == gui.TITLE and window.wake.isHidden()


def test_drop_folder(window, monkeypatch, tmp_path):
    (tmp_path / "shop").mkdir()
    (tmp_path / "shop/app.py").write_text("from flask import Flask\nserver = Flask(__name__)\n")

    def drop(*paths):
        data = QMimeData()
        data.setUrls([QUrl.fromLocalFile(str(p)) for p in paths])
        window.dropEvent(SimpleNamespace(mimeData=lambda: data, acceptProposedAction=lambda: None))
        QApplication.processEvents()

    got = []
    monkeypatch.setattr(window, "edit", lambda s, preset: got.append((s, preset)))
    window._show([site("shop", "running")])
    window.add.setEnabled(True)
    drop(tmp_path / "shop/app.py")
    drop(tmp_path, tmp_path / "shop")
    assert got == []
    drop(tmp_path / "shop")
    preset = {"id": "shop-2", "dir": got[0][1]["dir"], "kind": "flask", "entry": "app:server"}
    assert got == [(None, preset)] and os.path.samefile(preset["dir"], tmp_path / "shop")
    values = gui.EditDialog(window, None, preset)._values()
    assert {k: values[k] for k in preset} == preset


def test_apache_window(window, monkeypatch):
    from hsm import gui_apache
    asked = []
    monkeypatch.setattr(gui_apache, "in_background", lambda work, done, failed: asked.append(work))
    monkeypatch.setattr(gui_apache.client, "post", lambda name, args=None: (name, args))
    settings = {"listen": ["80"], "serverName": "a", "serverAdmin": "", "documentRoot": "/w", "directoryIndex": "index.php", "htaccess": True, "indexes": False}
    host = {"id": "1", "file": "/c", "managed": True, "name": "a.test", "aliases": [], "port": 80, "root": "/w", "cert": None, "key": None,
            "htaccess": True, "indexes": False, "url": "http://a.test/"}
    php = {"found": True, "module": "/m", "modules": ["/m"], "version": "8.3", "ini": None, "writes": "/z", "settings": {k: d for k, (_, d, _) in gui_apache.SETTINGS.items()},
           "extensions": [{"name": "redis", "on": True, "builtin": False, "file": "/r"}], "job": {"running": False, "name": "", "ok": None, "log": ""}}
    d = gui_apache.ApacheDialog(window)
    d.show_data({"found": True, "problem": None, "conf": "/c", "version": "2.4", "running": True, "settings": settings, "backup": "/b",
                 "modules": [{"name": "rewrite_module", "on": False}], "vhosts": [host], "php": php})
    assert d.tabs.count() == 4
    asked.clear()
    d.tabs.widget(1).findChild(gui.QCheckBox).click()
    assert asked.pop()() == ("apache_module", {"name": "rewrite_module", "on": True})
    assert gui_apache.VhostDialog(window, host).values() == {"id": "1", "name": "a.test", "root": "/w", "port": 80, "aliases": [], "htaccess": True, "indexes": False}
    d.show_data({"found": False, "problem": "없음"})
    assert d.tabs.isHidden()


def test_vhosts_share_the_list(window, monkeypatch):
    host = {"id": "1", "managed": True, "name": "shop.test", "port": 80, "root": "/w", "url": "http://shop.test/"}
    asked = []
    monkeypatch.setattr(window, "_request", lambda *a: asked.append(a))
    window._show([site("web", "running")], {"running": False, "vhosts": [host]})
    assert not window.add_host.isHidden()
    card, = window.findChildren(gui.VhostCard)
    card.actions[0].click()
    assert asked == [("apache_control", {"action": "start"})]
    window._show([site("web", "running")], {"running": True, "vhosts": [host]})
    window._fill_menu()
    subs = {a.text(): [b.text() for b in a.menu().actions()] for a in window.menu.actions() if a.menu()}
    assert subs["shop.test · 실행 중"] == ["브라우저로 열기", *EDITORS] and len(subs) == 2
    window._show([site("web", "running")])
    assert window.add_host.isHidden()


def test_mcp_dialog_shows_targets_and_asks_before_replacing(monkeypatch):
    from PySide6.QtWidgets import QMessageBox
    from hsm import gui_mcp, mcp_setup
    QApplication.instance() or QApplication([])
    command = ["/Apps/Hossam Site Manager.app/Contents/MacOS/hsm", "mcp"]
    targets = [mcp_setup.Target("claude", "/bin/claude", current=["/old/hsm", "mcp"]), mcp_setup.Target("codex", None)]
    monkeypatch.setattr(mcp_setup, "server_command", lambda: command)
    monkeypatch.setattr(gui_mcp, "in_background", lambda work, done, failed: done(work()))
    monkeypatch.setattr(mcp_setup, "detect", lambda: (targets, []))
    done = []
    monkeypatch.setattr(mcp_setup, "register", lambda t, c, p: done.append((t.key, c)) or "")
    d = gui_mcp.McpDialog(None)
    claude, codex = d.checks
    assert claude.isChecked() and not codex.isEnabled()
    assert any(w.text().startswith("설치되어 있지 않음") for w in d.findChildren(gui.QLabel))
    monkeypatch.setattr(QMessageBox, "question", lambda *a: QMessageBox.StandardButton.No)
    d._register()
    assert done == []  # 바꿀지 물었을 때 아니요
    monkeypatch.setattr(QMessageBox, "question", lambda *a: QMessageBox.StandardButton.Yes)
    d._register()
    assert done == [("claude", command)]
    assert "Claude Code: 등록함" in d.result.text() and "새로 시작" in d.result.text()


def test_mcp_dialog_refuses_source_run(monkeypatch):
    from hsm import gui_mcp, mcp_setup
    QApplication.instance() or QApplication([])
    monkeypatch.setattr(gui_mcp, "in_background", lambda work, done, failed: done(work()))
    monkeypatch.setattr(mcp_setup, "detect", lambda: ([mcp_setup.Target("claude", "/bin/claude")], []))
    d = gui_mcp.McpDialog(None)
    assert not d.go.isEnabled()
    assert any("소스로 실행 중" in w.text() for w in d.findChildren(gui.QLabel))
