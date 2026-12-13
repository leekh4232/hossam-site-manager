"""Apache 의 가상 호스트, 서버 설정, 모듈과 PHP 설정, 확장을 다루는 창."""
from __future__ import annotations

from html import escape

from PySide6.QtCore import Qt, QTimer, QUrl
from PySide6.QtGui import QDesktopServices, QFontDatabase
from PySide6.QtWidgets import (QCheckBox, QComboBox, QFrame, QGridLayout, QLineEdit, QMessageBox, QPlainTextEdit, QScrollArea, QTabWidget,
                               QVBoxLayout, QWidget)

from . import apache, client
from .gui import GRAY, GREEN, ORANGE, RED, Form, button, colored, in_background, label, row
from .php import _FLAG, SETTINGS
from .util import WIN, HsmError

# 자주 쓰는 확장. 이름을 직접 적어도 됨
POPULAR = {"xdebug": "디버거", "redis": "Redis 접속", "apcu": "메모리 캐시", "mongodb": "MongoDB 접속", "pcov": "테스트 범위 측정",
           "imagick": "이미지 처리(ImageMagick 필요)", "yaml": "YAML 읽기(libyaml 필요)", "memcached": "Memcached 접속(libmemcached 필요)", "swoole": "비동기 서버"}


def scrolled(layout: QVBoxLayout) -> QScrollArea:
    inner = QWidget()
    inner.setLayout(layout)
    area = QScrollArea()
    area.setWidget(inner)
    area.setWidgetResizable(True)
    area.setFrameShape(QFrame.Shape.NoFrame)
    area.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
    return area


class VhostDialog(Form):
    def __init__(self, parent, v: dict | None):
        super().__init__(parent)
        self.v = v
        v = v or {}
        self.setWindowTitle(f"{v['name']} 가상 호스트" if v else "가상 호스트 추가")
        self.resize(600, 560)
        self.form = QVBoxLayout()
        self.form.setContentsMargins(24, 20, 24, 8)
        self.form.setSpacing(12)
        self.name, self.port = self._text(v.get("name"), "shop.localhost"), self._number(v.get("port", 80))
        self._pair(self._field("도메인", self.name, "이름.localhost 는 다른 설정 없이 바로 열림"), self._field("포트", self.port, " "))
        self.root = self._text(v.get("root"))
        self.form.addWidget(self._field("문서 폴더", self._picker(self.root, folder=True)))
        self.aliases = self._text(" ".join(v.get("aliases", [])), "www.shop.localhost")
        self.form.addWidget(self._field("함께 열 다른 도메인(선택)", self.aliases, "여러 개면 빈칸으로 나눔"))
        self.htaccess = QCheckBox(".htaccess 사용")
        self.htaccess.setChecked(v.get("htaccess", True))
        self.indexes = QCheckBox("첫 페이지가 없으면 파일 목록 보이기")
        self.indexes.setChecked(v.get("indexes", False))
        self.tls = QCheckBox("HTTPS")
        self.tls.setChecked(bool(v.get("cert")))
        for w in (self.htaccess, self.indexes, self.tls):
            self.form.addWidget(w)
        self.cert, self.key = self._text(v.get("cert")), self._text(v.get("key"))
        files = [self._field("인증서 파일", self._picker(self.cert)), self._field("키 파일", self._picker(self.key))]
        for w in files:
            self.form.addWidget(w)
        self._toggled(self.tls, files)
        if v and not v["managed"]:
            self.form.addWidget(label(f"직접 만드신 설정 파일({v['file']})에서 이 항목들만 바꿉니다. 나머지 내용은 그대로 둡니다.", "muted", wrap=True))
        self.fail = colored("", RED)
        self.form.addWidget(self.fail)
        self.form.addStretch()
        remove = button("삭제", self._remove, "danger")
        remove.setVisible(bool(v))
        self.save = button("저장", self._save, "primary")
        self.save.setDefault(True)
        foot = row(remove, button("취소", self.reject), self.save, stretch=1)
        foot.setContentsMargins(24, 8, 24, 18)
        lay = QVBoxLayout(self)
        lay.setContentsMargins(0, 0, 0, 0)
        lay.addWidget(scrolled(self.form))
        lay.addLayout(foot)

    def values(self) -> dict:
        out = {"name": self.name.text().strip(), "root": self.root.text().strip(), "port": int(self.port.text() or 80), "aliases": self.aliases.text().split(),
               "htaccess": self.htaccess.isChecked(), "indexes": self.indexes.isChecked()}
        if self.tls.isChecked():
            out |= {"cert": self.cert.text().strip(), "key": self.key.text().strip()}
        return {**out, "id": self.v["id"]} if self.v else out

    def _failed(self, message: str) -> None:
        self.save.setEnabled(True)
        self.fail.setText(message)

    def _save(self) -> None:
        values = self.values()
        self.save.setEnabled(False)
        self.fail.setText("")

        def work() -> bool:
            if values.get("cert") is not None and not (values["cert"] and values["key"]):
                raise HsmError("HTTPS 는 인증서와 키가 모두 필요함")
            client.post("vhost", values)
            return apache.opens_here(values["name"])

        def done(opens: bool) -> None:
            self.accept()
            text = f"{values['name']} 은(는) 이 컴퓨터가 모르는 이름입니다.\nhosts 파일에 더해 이 컴퓨터로 열리게 할까요?\n관리자 비밀번호를 묻는 창이 뜹니다."
            if not opens and not WIN and QMessageBox.question(self.parent(), "hosts 파일", text) == QMessageBox.StandardButton.Yes:
                in_background(lambda: apache.add_host(values["name"]), lambda _: None, self.parent().say)

        in_background(work, done, self._failed)

    def _remove(self) -> None:
        ask = QMessageBox.question(self, "가상 호스트 삭제", f"{self.v['name']} 가상 호스트를 지울까요?\n문서 폴더는 그대로 둡니다.")
        if ask == QMessageBox.StandardButton.Yes:
            in_background(lambda: client.post("vhost_remove", {"id": self.v["id"]}), lambda _: self.accept(), self._failed)


class ApacheDialog(Form):
    def __init__(self, parent):
        super().__init__(parent)
        self.setWindowTitle("Apache · PHP")
        self.resize(860, 640)
        self.data: dict = {}
        self.busy = False
        self.state = label("Apache 를 확인하는 중입니다.", "muted")
        self.state.setTextFormat(Qt.TextFormat.RichText)
        self.controls = {k: button(t, lambda k=k: self.do("apache_control", {"action": k})) for k, t in (("start", "시작"), ("restart", "재시작"), ("stop", "중지"))}
        self.note = colored("", RED)
        self.tabs = QTabWidget()
        lay = QVBoxLayout(self)
        lay.setContentsMargins(24, 18, 24, 16)
        lay.setSpacing(12)
        lay.addLayout(row(self.state, *self.controls.values(), stretch=1))
        lay.addWidget(self.note)
        lay.addWidget(self.tabs, 1)
        self.foot = label("", "muted", wrap=True)
        foot = row(self.foot, button("닫기", self.accept))
        foot.setStretch(0, 1)
        lay.addLayout(foot)
        self.timer = QTimer(self, interval=1000)
        self.timer.timeout.connect(self._poll)
        self.finished.connect(self.timer.stop)
        self.load()

    def say(self, message: str = "") -> None:
        self.note.setText(message)
        self.note.setVisible(bool(message))

    def load(self) -> None:
        in_background(lambda: client.post("apache"), self.show_data, self._done)

    def do(self, name: str, args: dict) -> None:
        """바꾸는 동안에는 다시 누르지 못하게 함"""
        if self.busy:
            return
        self.busy = True
        self.tabs.setEnabled(False)
        for b in self.controls.values():
            b.setEnabled(False)
        self.say()
        in_background(lambda: client.post(name, args), lambda _: self.load(), lambda m: (self._done(m), self.show_data(self.data, m)))

    def _done(self, message: str) -> None:
        self.busy = False
        self.tabs.setEnabled(True)
        self.say(message)

    def show_data(self, d: dict, message: str = "") -> None:
        self._done(message)
        self.data = d
        if not d.get("found"):
            self.tabs.hide()
            for b in self.controls.values():
                b.hide()
            self.state.setText("Apache 가 설치되어 있지 않습니다.")
            return self.say(message or d.get("problem", ""))
        on = d["running"]
        self.state.setText(f"<b style='color:{GREEN if on else GRAY}'>● {'실행 중' if on else '중지됨'}</b>&nbsp;&nbsp;Apache {escape(d['version'])}"
                           + (f"&nbsp;&nbsp;·&nbsp;&nbsp;PHP {escape(d['php']['version'])}" if d["php"].get("module") and d["php"]["found"] else ""))
        for k, b in self.controls.items():
            b.setVisible((k == "start") != on)
            b.setEnabled(True)
        if d["problem"] and not message:
            self.say(f"지금 설정 파일에 문제가 있습니다.\n{d['problem']}")
        self.foot.setText(f"바꾸기 전의 설정 파일은 {d['backup']} 에 보관합니다.")
        at, scroll = self.tabs.currentIndex(), self._scroll()
        while self.tabs.count():
            w = self.tabs.widget(0)
            self.tabs.removeTab(0)
            w.deleteLater()
        for title, make in (("가상 호스트", self._vhosts), ("서버 설정", self._server), ("모듈", self._modules), ("PHP 설정", self._php), ("PHP 확장", self._extensions)):
            self.form = QVBoxLayout()
            self.form.setContentsMargins(0, 12, 8, 8)
            self.form.setSpacing(10)
            make(d)
            self.form.addStretch()
            self.tabs.addTab(scrolled(self.form), title)
        self.tabs.setCurrentIndex(max(at, 0))
        QTimer.singleShot(0, lambda: self.tabs.currentWidget() and self.tabs.currentWidget().verticalScrollBar().setValue(scroll))

    def _scroll(self) -> int:
        w = self.tabs.currentWidget()
        return w.verticalScrollBar().value() if w else 0

    # ---- 가상 호스트

    def _vhosts(self, d: dict) -> None:
        self.form.addLayout(row(label("도메인마다 다른 폴더를 엽니다.", "muted"), button("가상 호스트 추가", lambda: self._edit(None), "primary"), stretch=1))
        for v in d["vhosts"]:
            card = QFrame(objectName="card")
            g = QGridLayout(card)
            g.setContentsMargins(18, 12, 18, 12)
            g.setColumnStretch(0, 1)
            g.addWidget(label(escape(v["name"] or "(이름 없음)"), "name"), 0, 0)
            g.addLayout(row(button("열기", lambda v=v: QDesktopServices.openUrl(QUrl(v["url"]))), button("설정", lambda v=v: self._edit(v))), 0, 1, 2, 1)
            parts = [v["url"].rstrip("/"), v["root"] or "문서 폴더 없음", *(["직접 만든 설정"] if not v["managed"] else [])]
            g.addWidget(label("  ·  ".join(parts), "muted", wrap=True), 1, 0)
            self.form.addWidget(card)
        if not d["vhosts"]:
            self.form.addWidget(label("가상 호스트가 없습니다.", "muted"))

    def _edit(self, v: dict | None) -> None:
        if VhostDialog(self, v).exec():
            self.say()
            self.load()

    # ---- 서버 설정, 모듈

    def _server(self, d: dict) -> None:
        s = d["settings"]
        name, listen = self._text(s["serverName"], "localhost:80"), self._text(" ".join(s["listen"]), "80")
        self._pair(self._field("서버 이름", name), self._field("여는 포트", listen, "여러 개면 빈칸으로 나눔. 이 컴퓨터에서만 열려면 127.0.0.1:80"))
        root = self._text(s["documentRoot"])
        self.form.addWidget(self._field("기본 문서 폴더", self._picker(root, folder=True)))
        index, admin = self._text(s["directoryIndex"], "index.php index.html"), self._text(s["serverAdmin"])
        self._pair(self._field("첫 페이지 파일", index, "앞에 적은 것부터 찾음"), self._field("관리자 메일", admin))
        htaccess, indexes = QCheckBox("기본 문서 폴더에서 .htaccess 사용"), QCheckBox("첫 페이지가 없으면 파일 목록 보이기")
        htaccess.setChecked(s["htaccess"])
        indexes.setChecked(s["indexes"])
        self.form.addWidget(htaccess)
        self.form.addWidget(indexes)

        def save() -> None:
            new = {"serverName": name.text().strip(), "listen": listen.text().split(), "documentRoot": root.text().strip(), "directoryIndex": index.text().strip(),
                   "serverAdmin": admin.text().strip(), "htaccess": htaccess.isChecked(), "indexes": indexes.isChecked()}
            if changed := {k: v for k, v in new.items() if v != (s[k] or "" if k == "documentRoot" else s[k])}:
                self.do("apache_settings", changed)

        self.form.addLayout(row(button("저장하고 적용", save, "primary"), stretch=0))
        self.form.addWidget(label(f"설정 파일  {d['conf']}", "muted", wrap=True))

    def _switches(self, items: list[tuple[str, bool, object]], columns: int) -> None:
        """찾기 칸과 켜고 끄는 목록"""
        find = QLineEdit(placeholderText="찾기")
        find.setAccessibleName("찾기")
        self.form.addWidget(find)
        grid, boxes = QGridLayout(), []
        for i, (text, on, go) in enumerate(items):
            c = QCheckBox(text)
            c.setChecked(on)
            c.clicked.connect(go)
            grid.addWidget(c, i // columns, i % columns)
            boxes.append(c)
        find.textChanged.connect(lambda t: [c.setVisible(t.strip().lower() in c.text().lower()) for c in boxes])
        self.form.addLayout(grid)

    def _modules(self, d: dict) -> None:
        self.form.addWidget(label("체크하면 모듈을 켜고 바로 적용합니다. 다른 설정이 쓰는 모듈이라 끌 수 없으면 원래대로 되돌립니다.", "muted", wrap=True))
        items = sorted(d["modules"], key=lambda m: m["name"])
        self._switches([(m["name"].removesuffix("_module"), m["on"], lambda on, n=m["name"]: self.do("apache_module", {"name": n, "on": on})) for m in items], 4)

    # ---- PHP

    def _php_problem(self, p: dict) -> bool:
        if not p["found"]:
            self.form.addWidget(colored(p["problem"], ORANGE))
        return not p["found"]

    def _php(self, d: dict) -> None:
        p = d["php"]
        if p["modules"]:
            pick = QComboBox()
            for m in p["modules"]:
                pick.addItem(m, m)
            pick.setCurrentIndex(max(pick.findData(p["module"]), 0))
            go = button("바꾸기" if p["module"] else "연결", lambda: self.do("php_connect", {"module": pick.currentData()}), "" if p["module"] else "primary")
            box = QWidget()
            lay = row(pick, go)
            lay.setContentsMargins(0, 0, 0, 0)
            lay.setStretch(0, 1)
            box.setLayout(lay)
            if len(p["modules"]) > 1 or not p["module"]:
                self.form.addWidget(self._field("Apache 에 연결할 PHP", box))
        if self._php_problem(p):
            return
        if not p["ini"]:
            self.form.addWidget(label("Apache 가 읽는 php.ini 가 없어 기본값으로 움직입니다. 터미널의 php 와 설정이 다를 수 있습니다.", "muted", wrap=True))
        fields, cells = {}, []
        for k, (title, default, kind) in SETTINGS.items():
            if kind == _FLAG:
                w = fields[k] = QCheckBox(title)
                w.setChecked(p["settings"][k] == "On")
            else:
                w = fields[k] = self._text(p["settings"][k], default or "Asia/Seoul")
                cells.append(self._field(title, w))
        for i in range(0, len(cells), 2):
            self._pair(*cells[i:i + 2])
        for w in fields.values():
            if isinstance(w, QCheckBox):
                self.form.addWidget(w)

        def save() -> None:
            new = {k: ("On" if w.isChecked() else "Off") if isinstance(w, QCheckBox) else w.text().strip() for k, w in fields.items()}
            if changed := {k: v for k, v in new.items() if v != p["settings"][k]}:
                self.do("php_settings", changed)

        self.form.addLayout(row(button("저장하고 적용", save, "primary"), stretch=0))
        self.form.addWidget(label(f"바꾼 값은 {p['writes']} 에 적습니다.", "muted", wrap=True))

    def _extensions(self, d: dict) -> None:
        p = d["php"]
        if self._php_problem(p):
            return
        have = {x["name"] for x in p["extensions"]}
        pick = QComboBox(editable=True)
        for k, text in POPULAR.items():
            if k not in have:
                pick.addItem(f"{k}  ·  {text}", k)
        pick.setCurrentIndex(-1)
        pick.lineEdit().setPlaceholderText("설치할 확장 이름. 예: redis")

        def install() -> None:
            if name := pick.currentText().split("·")[0].strip():
                self.do("php_extension", {"name": name, "action": "install"})

        lay = row(pick, button("설치", install, "primary"))
        lay.setStretch(0, 1)
        self.form.addLayout(lay)
        self.log = QPlainTextEdit(readOnly=True)
        self.log.setFont(QFontDatabase.systemFont(QFontDatabase.SystemFont.FixedFont))
        self.log.setFixedHeight(170)
        self.form.addWidget(self.log)
        self._job(p["job"])
        if p["job"]["running"]:
            self.timer.start()
        for x in [x for x in p["extensions"] if not x["builtin"]]:
            c = QCheckBox(x["name"])
            c.setChecked(x["on"])
            c.clicked.connect(lambda on, n=x["name"]: self.do("php_extension", {"name": n, "action": "enable" if on else "disable"}))
            self.form.addLayout(row(c, *([] if x["name"] == "opcache" else [button("지우기", lambda n=x["name"]: self._uninstall(n))]), stretch=1))
        builtin = [x["name"] for x in p["extensions"] if x["builtin"]]
        self.form.addWidget(label(f"PHP 에 들어 있는 확장 {len(builtin)}개", "section"))
        self.form.addWidget(label(", ".join(builtin), "muted", wrap=True))

    def _uninstall(self, name: str) -> None:
        if QMessageBox.question(self, "확장 지우기", f"{name} 확장을 지울까요? 다시 설치할 수 있습니다.") == QMessageBox.StandardButton.Yes:
            self.do("php_extension", {"name": name, "action": "uninstall"})

    def _job(self, job: dict) -> None:
        self.log.setVisible(bool(job["name"]))
        if self.log.toPlainText() != job["log"]:
            self.log.setPlainText(job["log"])
            self.log.verticalScrollBar().setValue(self.log.verticalScrollBar().maximum())

    def _poll(self) -> None:
        """설치가 끝날 때까지 나오는 글을 이어서 보여 줌"""
        def done(job: dict) -> None:
            if job["running"]:
                return self._job(job)
            if self.timer.isActive():
                self.timer.stop()
                self.load()

        in_background(lambda: client.post("php_job"), done, lambda _: None)
