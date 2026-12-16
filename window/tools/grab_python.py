"""지금의 Python 창(hsm/gui*.py)의 화면을 그림 파일로 뜸. grab.cpp 와 같은 데이터, 같은 차례로 뜸.

QT_QPA_PLATFORM=offscreen HSM_DATA_DIR=<임시> python grab_python.py <폴더> dark|light
관리자는 부르지 않음(in_background 를 막음). QR 코드에 segno 가 필요함
"""
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from PySide6.QtCore import QLibraryInfo, QTranslator  # noqa: E402
from PySide6.QtWidgets import QApplication, QMessageBox  # noqa: E402

from hsm import autostart, gui, gui_apache, gui_mcp, mcp_setup, theme, update  # noqa: E402

out, mode = Path(sys.argv[1]), sys.argv[2]
out.mkdir(parents=True, exist_ok=True)
data = json.loads((Path(__file__).with_name("canned.json")).read_text("utf-8"))
for m in (gui, gui_apache, gui_mcp):
    m.in_background = lambda *a, **k: None
autostart.enabled = lambda: False
update.install_target = lambda: None
mcp_setup.server_command = lambda: None

app = QApplication([])
app.setApplicationName(gui.TITLE)
ko = QTranslator(app)
if ko.load("qtbase_ko", QLibraryInfo.path(QLibraryInfo.LibraryPath.TranslationsPath)):
    app.installTranslator(ko)
theme.apply(app)
theme._is_dark = lambda: mode == "dark"
theme._restyle(app)


def shot(name, w):
    w.show()
    for _ in range(5):
        app.processEvents()
    w.grab().save(str(out / f"{name}.png"))
    w.hide()


win = gui.Window()
win.tray.hide()
win.add.setEnabled(True)
win.apache.setEnabled(True)
shot("main-loading", win)
win._show(data["sites"], data["hosts"])
shot("main", win)
win._show([], None)
shot("main-empty", win)
shot("edit-new", gui.EditDialog(win, None))
d = gui.EditDialog(win, data["detail"])
shot("edit-site", d)
d.more.setChecked(True)
shot("edit-site-more", d)
d = gui.LogDialog(win, data["sites"][1])
d.timer.stop()
d._show(data["log"])
shot("log", d)
shot("share", gui.ShareDialog(win, "web", data["share"]))
shot("update", gui.UpdateDialog(win, update.Release(**data["release"])))
d = gui_apache.ApacheDialog(win)
d.show_data(data["apache"])
for i in range(4):
    d.tabs.setCurrentIndex(i)
    shot(f"apache-{i}", d)
shot("vhost-new", gui_apache.VhostDialog(win, None))
shot("vhost-edit", gui_apache.VhostDialog(win, data["vhost"]))
d = gui_mcp.McpDialog(win)
d._found(([mcp_setup.Target(t["key"], t["exe"], t["current"], t["error"]) for t in data["mcp"]], []))
shot("mcp", d)
box = QMessageBox(QMessageBox.Icon.Question, "모두 끄기", "관리자와 모든 사이트를 끌까요?\n창만 닫으면 사이트는 계속 열려 있습니다.",
                  QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No, win)
shot("question", box)
