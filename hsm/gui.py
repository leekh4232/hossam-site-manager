"""관리 창과 트레이 아이콘. 관리자와 다른 프로세스로 뜨고, 창을 닫아도 트레이에 남음."""
from __future__ import annotations

import ctypes
import hashlib
import sys
import threading
import time
from html import escape
from pathlib import Path

from PySide6.QtCore import QLibraryInfo, QObject, QRunnable, Qt, QThreadPool, QTimer, QTranslator, QUrl, Signal
from PySide6.QtGui import (QColor, QDesktopServices, QFontDatabase, QIcon, QImage, QIntValidator, QKeySequence, QPainter, QPalette, QPixmap,
                           QShortcut, QTextCursor, QTextDocument)
from PySide6.QtNetwork import QLocalServer, QLocalSocket
from PySide6.QtWidgets import (QApplication, QCheckBox, QComboBox, QDialog, QFileDialog, QFrame, QGridLayout, QHBoxLayout, QLabel,
                               QLineEdit, QMainWindow, QMenu, QMessageBox, QPlainTextEdit, QProgressBar, QPushButton, QScrollArea,
                               QSystemTrayIcon, QTextBrowser, QVBoxLayout, QWidget)

from . import __version__, autostart, client, detect, editor, theme, update
from .util import ASSETS, DATA, FROZEN, HsmError

TITLE = "Hossam Site Manager"
# 밝은·어두운 바탕 어디에서나 읽히는 중간 밝기의 색
GREEN, RED, ORANGE, GRAY = "#2aa35e", "#e5534b", "#d08a1c", "#8b93a1"
STATES = {"running": ("실행 중", GREEN), "stopped": ("중지됨", GRAY), "starting": ("시작 중", ORANGE),
          "installing": ("패키지 설치 중", ORANGE), "error": ("문제 있음", RED)}
KINDS = {"static": "정적(HTML)", "flask": "Flask", "express": "Express", "php": "PHP"}


# ---- 공통 도구

class _Bridge(QObject):
    done = Signal(object)
    failed = Signal(str)
    progress = Signal(int)


_live: set[_Bridge] = set()  # 끝나기 전에 수거되지 않게 잡아 둠


def in_background(work, done, failed, progress=None) -> None:
    """work 를 다른 스레드에서 돌리고 결과를 화면 스레드로 돌려줌. progress 를 주면 work(알림 함수) 로 부름"""
    b = _Bridge()
    _live.add(b)
    b.done.connect(done)
    b.failed.connect(failed)
    if progress:
        b.progress.connect(progress)
    for s in (b.done, b.failed):
        s.connect(lambda *_: _live.discard(b))

    def job() -> None:
        try:
            result = work(b.progress.emit) if progress else work()
        except ConnectionError:
            b.failed.emit("관리자가 꺼져 있습니다. 관리 창에서 「다시 켜기」를 눌러 주세요.")
        except Exception as e:
            b.failed.emit(str(e) or type(e).__name__)
        else:
            b.done.emit(result)

    QThreadPool.globalInstance().start(QRunnable.create(job))


def label(text: str = "", name: str = "", wrap: bool = False) -> QLabel:
    w = QLabel(text)
    w.setObjectName(name)
    w.setWordWrap(wrap)
    return w


def button(text: str, slot, kind: str = "") -> QPushButton:
    w = QPushButton(text)
    w.setAutoDefault(False)
    w.setCursor(Qt.CursorShape.PointingHandCursor)
    if kind:
        w.setProperty(kind, True)
    w.clicked.connect(lambda: slot())
    return w


def row(*widgets, stretch: int | None = None) -> QHBoxLayout:
    """stretch 번째 자리 앞을 빈칸으로 밀어냄"""
    box = QHBoxLayout()
    box.setSpacing(8)
    for i, w in enumerate(widgets):
        if i == stretch:
            box.addStretch()
        box.addWidget(w)
    return box


def colored(text: str, color: str) -> QLabel:
    w = label(text, wrap=True)
    w.setTextFormat(Qt.TextFormat.PlainText)
    w.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
    w.setStyleSheet(f"color: {color};")
    return w


class Form(QDialog):
    """입력 칸을 만드는 도구를 가진 창"""

    form: QVBoxLayout

    def _text(self, value=None, hint: str = "") -> QLineEdit:
        w = QLineEdit("" if value is None else str(value))
        w.setPlaceholderText(hint)
        return w

    def _number(self, value=None, hint: str = "") -> QLineEdit:
        w = self._text(value, hint)
        w.setValidator(QIntValidator(1, 999999, w))
        return w

    def _field(self, title: str, w: QWidget, hint: str = "") -> QWidget:
        box = QWidget()
        lay = QVBoxLayout(box)
        lay.setContentsMargins(0, 0, 0, 0)
        lay.setSpacing(4)
        lay.addWidget(label(title, "section"))
        lay.addWidget(w)
        if hint:
            note = label(hint, "muted", wrap=True)
            lay.addWidget(note)
            box.note = note
        w.setAccessibleName(title)
        return box

    def _pair(self, *fields: QWidget) -> QWidget:
        box = QWidget()
        lay = QHBoxLayout(box)
        lay.setContentsMargins(0, 0, 0, 0)
        lay.setSpacing(14)
        for f in fields:
            lay.addWidget(f, 1, Qt.AlignmentFlag.AlignTop)
        self.form.addWidget(box)
        return box

    def _picker(self, w: QLineEdit, folder: bool = False) -> QWidget:
        def pick() -> None:
            path = QFileDialog.getExistingDirectory(self, "폴더 선택", w.text()) if folder else QFileDialog.getOpenFileName(self, "파일 선택", w.text())[0]
            if path:
                w.setText(path)

        box = QWidget()
        lay = row(w, button("선택", pick))
        lay.setContentsMargins(0, 0, 0, 0)
        box.setLayout(lay)
        return box

    def _toggled(self, check: QCheckBox, widgets: list[QWidget]) -> None:
        for w in widgets:
            w.setVisible(check.isChecked())
            check.toggled.connect(w.setVisible)


# ---- 사이트 추가·설정

class EditDialog(Form):
    def __init__(self, parent, site: dict | None, preset: dict | None = None):
        """preset: 새로 추가할 때 미리 채울 값"""
        super().__init__(parent)
        self.site = site
        s = site or preset or {}
        self.setWindowTitle(f"{s['id']} 설정" if site else "사이트 추가")
        self.form = QVBoxLayout()
        self.form.setContentsMargins(24, 20, 24, 8)
        self.form.setSpacing(12)

        self.id = self._text(s.get("id"), "my-site")
        self.kind = QComboBox()
        for k, name in KINDS.items():
            self.kind.addItem(name, k)
        self.kind.setCurrentIndex(max(self.kind.findData(s.get("kind")), 0))
        self.kind.currentIndexChanged.connect(self._sync)
        if not site:
            self._pair(self._field("이름", self.id, "영문 소문자·숫자·- 로 2~32자"), self._field("종류", self.kind))
        self.dir = self._text(s.get("dir"))
        self.form.addWidget(self._field("사이트 폴더", self._picker(self.dir, folder=True)))
        self.root = self._text(s.get("root"), "public")
        self.entry = self._text(s.get("entry"))
        self.port = self._number(s.get("port"), "자동" if not site else "")
        self.root_field = self._field("공개 폴더", self.root, "사이트 폴더 안의 폴더. 폴더 전체는 .")
        self.entry_field = self._field("진입점", self.entry, " ")
        self._pair(self.root_field, self.entry_field, self._field("포트", self.port, "" if site else "비우면 빈 포트를 고름"))

        self.lan = QCheckBox("다른 기기 접속(같은 네트워크의 휴대폰과 컴퓨터에서도 열림)")
        self.lan.setChecked(bool(s.get("lan")))
        self.form.addWidget(self.lan)
        self.reload = QCheckBox("저장하면 자동 재시작(코드 파일을 저장할 때마다 다시 시작함)")
        self.reload.setChecked(bool(s.get("reload")))
        self.form.addWidget(self.reload)

        self.use_auth = QCheckBox("비밀번호 보호")
        self.use_auth.setChecked(bool(s.get("authUser")))
        self.form.addWidget(self.use_auth)
        self.user = self._text(s.get("authUser"))
        self.password = self._text()
        self.password.setEchoMode(QLineEdit.EchoMode.Password)
        self._toggled(self.use_auth, [self._pair(
            self._field("사용자 이름", self.user, " "), self._field("비밀번호", self.password, "비우면 그대로 둠" if s.get("authUser") else " "))])

        tls, ca = s.get("tls") or {}, s.get("ca") or {}
        self.use_tls = QCheckBox("HTTPS")
        self.use_tls.setChecked(bool(tls))
        self.form.addWidget(self.use_tls)
        self.cert, self.key = self._text(tls.get("cert")), self._text(tls.get("key"))
        self.ca_cert, self.ca_port = self._text(ca.get("cert")), self._number(ca.get("port"))
        fields = [self._field("인증서 파일", self._picker(self.cert)), self._field("키 파일", self._picker(self.key)),
                  self._field("휴대폰에 설치할 CA 인증서(선택)", self._picker(self.ca_cert)), self._field("CA 내려받기 포트", self.ca_port)]
        for w in fields:
            self.form.addWidget(w)
        self._toggled(self.use_tls, fields)

        more = QCheckBox("고급 설정 보기")
        self.form.addWidget(more)
        self.data_dir = self._text(s.get("dataDir"), "data")
        self.vars = QPlainTextEdit("\n".join(f"{k}={v}" for k, v in s.get("vars", {}).items()))
        self.vars.setPlaceholderText("이름=값")
        self.vars.setFixedHeight(90)
        self.body, self.concurrent = self._number(s.get("maxBodyMB"), "5"), self._number(s.get("maxConcurrent"), "50")
        self.app_fields = [self._field("데이터 폴더", self.data_dir, "앱이 파일을 저장할 사이트 폴더 안의 폴더. DATA_DIR 로 넘김"),
                           self._field("환경 변수", self.vars, "한 줄에 하나씩")]
        for w in self.app_fields:
            self.form.addWidget(w)
        self.concurrent_field = self._field("동시 요청 제한", self.concurrent)
        limits = self._pair(self._field("요청 크기 제한(MB)", self.body), self.concurrent_field)
        self.more, self.limits = more, limits
        more.toggled.connect(self._sync)

        self.fail = colored("", RED)
        self.form.addWidget(self.fail)
        self.form.addStretch()

        self.remove = button("등록 삭제", self._remove, "danger")
        self.remove.setVisible(bool(site))
        self.save = button("저장", self._save, "primary")
        self.save.setDefault(True)
        foot = row(self.remove, button("취소", self.reject), self.save, stretch=1)
        foot.setContentsMargins(24, 8, 24, 18)

        inner = QWidget()
        inner.setLayout(self.form)
        self.scroll = QScrollArea()
        self.scroll.setWidget(inner)
        self.scroll.setWidgetResizable(True)
        self.scroll.setFrameShape(QFrame.Shape.NoFrame)
        self.scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        lay = QVBoxLayout(self)
        lay.setContentsMargins(0, 0, 0, 0)
        lay.addWidget(self.scroll)
        lay.addLayout(foot)
        self._sync()
        self.resize(620, 600)

    def _sync(self) -> None:
        kind, more = self.kind.currentData(), self.more.isChecked()
        app = kind in ("flask", "express")
        self.root_field.setVisible(not app)
        self.entry_field.setVisible(app)
        self.reload.setVisible(app)
        self.entry.setPlaceholderText("server.js" if kind == "express" else "wsgi:app")
        self.entry_field.note.setText("앱은 환경 변수 HOST 와 PORT 로 열어야 함" if kind == "express" else "모듈:속성 형식")
        data_dir, variables = self.app_fields
        data_dir.setVisible(app and more)
        variables.setVisible(kind != "static" and more)
        self.limits.setVisible(more)
        self.concurrent_field.setVisible(kind != "static")

    def _values(self) -> dict:
        def text(w: QLineEdit):
            return w.text().strip() or None

        def number(w: QLineEdit):
            return int(w.text()) if w.text().strip() else None

        out = {"id": self.id.text().strip(), "dir": self.dir.text().strip(), "port": number(self.port), "lan": self.lan.isChecked(),
               "maxBodyMB": number(self.body), "auth": None, "tls": None, "ca": None}
        kind = self.kind.currentData()
        if kind in ("static", "php"):
            out["root"] = text(self.root)
        else:
            out |= {"entry": text(self.entry), "dataDir": text(self.data_dir), "reload": self.reload.isChecked()}
        if kind != "static":
            new = {}
            for line in filter(str.strip, self.vars.toPlainText().splitlines()):
                name, eq, value = line.partition("=")
                if not eq or not name.strip():
                    raise HsmError(f"환경 변수는 이름=값 형식: {line}")
                new[name.strip()] = value.strip()
            old = self.site["vars"] if self.site else {}
            out |= {"maxConcurrent": number(self.concurrent), "vars": {**dict.fromkeys(old), **new}}
        if self.use_auth.isChecked():
            out["auth"] = {"user": self.user.text().strip(), "password": self.password.text()}
        if self.use_tls.isChecked():
            out["tls"] = {"cert": self.cert.text().strip(), "key": self.key.text().strip()}
            if self.ca_cert.text().strip():
                out["ca"] = {"cert": self.ca_cert.text().strip(), "port": number(self.ca_port)}
        return out if self.site else {**out, "kind": self.kind.currentData()}

    def _failed(self, message: str) -> None:
        self.save.setEnabled(True)
        self.save.setText("저장")
        self.fail.setText(message)
        QTimer.singleShot(0, lambda: self.scroll.ensureWidgetVisible(self.fail))

    def _save(self) -> None:
        try:
            values = self._values()
        except HsmError as e:
            return self._failed(str(e))
        self.save.setEnabled(False)
        self.save.setText("저장 중")
        in_background(lambda: client.post("update" if self.site else "add", values), lambda _: self.accept(), self._failed)

    def _remove(self) -> None:
        name = self.site["id"]
        ask = QMessageBox.question(self, "등록 삭제", f"{name} 의 등록과 로그를 지울까요?\n사이트 폴더는 그대로 둡니다.")
        if ask == QMessageBox.StandardButton.Yes:
            in_background(lambda: client.post("remove", {"id": name}), lambda _: self.accept(), self._failed)


# ---- 로그, 공유, 업데이트

class LogDialog(QDialog):
    def __init__(self, parent, site: dict):
        super().__init__(parent)
        self.site = site
        self.setWindowTitle(f"{site['id']} 로그")
        self.resize(900, 560)
        self.kind = QComboBox()
        if site["kind"] != "static":
            self.kind.addItem("PHP 오류 기록" if site["kind"] == "php" else "앱 로그", "app")
        self.kind.addItem("접속 기록", "access")
        self.kind.currentIndexChanged.connect(self._switch)
        self.rows: list[str] | None = None  # 지금 보이는 기록. None 이면 새로 채움
        self.loading = False
        self.word = QLineEdit(placeholderText="찾기")
        self.word.setAccessibleName("찾기")
        self.word.setFixedWidth(220)
        self.word.returnPressed.connect(self.find_word)
        self.word.textEdited.connect(lambda: self.missing.setText(""))
        self.missing = label("", "muted")
        QShortcut(QKeySequence(QKeySequence.StandardKey.Find), self, self.word.setFocus)
        self.view = QPlainTextEdit(readOnly=True)
        self.view.setMaximumBlockCount(5000)
        colors = self.view.palette()  # 찾기 칸에 커서가 있어도 찾은 글자가 또렷하게 보이게 함
        for role in (QPalette.ColorRole.Highlight, QPalette.ColorRole.HighlightedText):
            colors.setColor(QPalette.ColorGroup.Inactive, role, colors.color(QPalette.ColorGroup.Active, role))
        self.view.setPalette(colors)
        self.view.setFont(QFontDatabase.systemFont(QFontDatabase.SystemFont.FixedFont))
        lay = QVBoxLayout(self)
        lay.setContentsMargins(18, 16, 18, 16)
        lay.addLayout(row(self.kind, self.missing, self.word, button("이전", self.find_word), button("다음", lambda: self.find_word(False)),
                          button("닫기", self.accept), stretch=1))
        lay.addWidget(self.view)
        self.timer = QTimer(self, interval=1000)
        self.timer.timeout.connect(self.load)
        self.finished.connect(self.timer.stop)
        self.timer.start()
        self.load()

    def _switch(self) -> None:
        self.rows, self.loading = None, False
        self.load()

    def load(self) -> None:
        if self.loading:
            return
        self.loading = True
        kind = self.kind.currentData()
        args = {"id": self.site["id"], "kind": kind, "lines": 500}

        def done(text: str, failed: bool = False) -> None:
            if kind != self.kind.currentData():  # 종류를 바꾸기 전에 물은 답
                return
            self.loading = False
            if failed:
                self.rows = None
                self.view.setPlainText(text)
            else:
                self._show(text)

        in_background(lambda: client.post("logs", args)["text"], done, lambda m: done(m, True))

    def _show(self, text: str) -> None:
        """새로 생긴 줄만 뒤에 붙임. 맨 아래를 보고 있을 때만 따라 내려가고, 위를 읽는 중이면 그 자리에 둠"""
        new, old = text.split("\n") if text else [], self.rows
        if new == old:
            return
        self.rows = new
        same = next((n for n in range(min(len(old), len(new)), 0, -1) if old[-n:] == new[:n]), 0) if old else 0
        if same:
            self.view.appendPlainText("\n".join(new[same:]))
            return
        self.view.setPlainText(text or "기록이 없습니다.")
        self.view.verticalScrollBar().setValue(self.view.verticalScrollBar().maximum())

    def find_word(self, up: bool = True) -> None:
        """최근 기록이 아래에 있으므로 아래에서 위로 찾음. 끝에 닿으면 반대쪽 끝에서 이어 찾음"""
        word = self.word.text()
        if not word:
            return
        how = QTextDocument.FindFlag.FindBackward if up else QTextDocument.FindFlag(0)
        doc, cursor = self.view.document(), self.view.textCursor()
        if not cursor.hasSelection():
            cursor.movePosition(QTextCursor.MoveOperation.End if up else QTextCursor.MoveOperation.Start)
        hit = doc.find(word, cursor, how)
        if hit.isNull():
            cursor.movePosition(QTextCursor.MoveOperation.End if up else QTextCursor.MoveOperation.Start)
            hit = doc.find(word, cursor, how)
        self.missing.setText("찾는 글자가 없습니다." if hit.isNull() else "")
        if not hit.isNull():
            self.view.setTextCursor(hit)


def qr_pixmap(text: str, size: int = 210) -> QPixmap:
    import segno
    rows = [list(r) for r in segno.make(text, micro=False).matrix_iter(scale=1, border=4)]
    img = QImage(len(rows), len(rows), QImage.Format.Format_RGB32)
    for y, cells in enumerate(rows):
        for x, on in enumerate(cells):
            img.setPixel(x, y, 0xFF000000 if on else 0xFFFFFFFF)
    # 화소가 흐려지지 않게 정수배로 키움. Retina 에서도 또렷하게 세 배로 그려 줄여 보임
    pix = QPixmap.fromImage(img.scaled(len(rows) * (size * 3 // len(rows)), len(rows) * (size * 3 // len(rows))))
    pix.setDevicePixelRatio(3)
    return pix


class ShareDialog(QDialog):
    def __init__(self, parent, name: str, share: dict):
        super().__init__(parent)
        self.setWindowTitle(f"{name} 공유")
        cards = QHBoxLayout()
        cards.setSpacing(28)
        ca = share["ca"]
        if ca:
            cards.addLayout(self._card("1. CA 인증서 설치", ca["url"], "지문(SHA-256)\n" + "\n".join(ca["sha256"][i:i + 48] for i in range(0, 95, 48))))
        cards.addLayout(self._card("2. 사이트 열기" if ca else "사이트 열기", share["url"]))
        lay = QVBoxLayout(self)
        lay.setContentsMargins(24, 20, 24, 18)
        lay.setSpacing(16)
        lay.addLayout(cards)
        lay.addLayout(row(button("닫기", self.accept), stretch=0))

    def _card(self, title: str, url: str, note: str = "") -> QVBoxLayout:
        box = QVBoxLayout()
        box.setSpacing(8)
        box.addWidget(label(title, "section"))
        pic = QLabel()
        pic.setPixmap(qr_pixmap(url))
        pic.setAccessibleName(f"{url} QR 코드")
        box.addWidget(pic)
        for text, name in ((url, ""), (note, "muted")):
            if text:
                w = label(text, name)
                w.setTextInteractionFlags(Qt.TextInteractionFlag.TextSelectableByMouse)
                box.addWidget(w)
        box.addStretch()
        return box


class UpdateDialog(QDialog):
    """accept 로 끝나면 부른 쪽이 프로그램을 바로 끝내야 함(보조 스크립트가 그것을 기다림)"""

    def __init__(self, parent, release: update.Release):
        super().__init__(parent)
        self.release, self.target = release, update.install_target()
        self.cancel = threading.Event()
        self.setWindowTitle("업데이트")
        self.resize(560, 440)
        notes = QTextBrowser()
        notes.setOpenExternalLinks(True)
        notes.setMarkdown(release.notes or "릴리스 노트가 없습니다.")
        self.note = label(self._how(), "muted", wrap=True)
        self.bar = QProgressBar(textVisible=False, visible=False)
        self.skip = button("이 버전 건너뛰기", self._skip)
        self.later = button("나중에", self.reject)
        self.go = button("지금 업데이트", self._start, "primary") if self.target and release.url else button("릴리스 페이지 열기", self._page, "primary")
        lay = QVBoxLayout(self)
        lay.setContentsMargins(20, 18, 20, 18)
        lay.setSpacing(10)
        lay.addWidget(label(f"새 버전 {release.version} 이 나왔습니다", "title"))
        lay.addWidget(label(f"지금 버전 {__version__}", "muted"))
        lay.addWidget(notes, 1)
        lay.addWidget(self.note)
        lay.addWidget(self.bar)
        lay.addLayout(row(self.skip, self.later, self.go, stretch=1))

    def _how(self) -> str:
        if self.target and self.release.url:
            return "새 버전을 받은 뒤 프로그램을 바꾸고 다시 엽니다. 그동안 사이트가 몇 초에서 몇십 초 끊깁니다."
        if not FROZEN:
            return "소스로 실행 중이라 자동으로 바꾸지 않습니다. 저장소를 pull 해서 올려 주세요."
        if not self.release.url:
            return "이 릴리스에는 이 컴퓨터에 맞는 파일이 없습니다."
        return "프로그램이 있는 폴더에 쓸 수 없어 자동으로 바꾸지 못합니다. 맥은 앱을 응용 프로그램 폴더로 옮긴 뒤 다시 열어 주세요."

    def _page(self) -> None:
        QDesktopServices.openUrl(QUrl(update.PAGE_URL))
        self.reject()

    def _skip(self) -> None:
        update.skip(self.release.version)
        self.reject()

    def reject(self) -> None:
        self.cancel.set()
        super().reject()

    def _start(self) -> None:
        for w in (self.go, self.skip):
            w.setEnabled(False)
        self.later.setText("취소")
        self.bar.setVisible(True)
        self.note.setText("새 버전을 받는 중")
        in_background(lambda progress: update.download(self.release, progress, self.cancel.is_set), self._downloaded, self._failed, self.bar.setValue)

    def _downloaded(self, path) -> None:
        if self.cancel.is_set():
            return
        self.later.setEnabled(False)
        self.note.setText("사이트를 멈추고 프로그램을 바꾸는 중")

        def install() -> None:
            # 관리자도 같은 프로그램으로 돌고 있어 먼저 끔. 다시 열린 창이 관리자와 사이트를 켬
            client.shut_down()
            update.start_install(self.target, path)

        in_background(install, lambda _: self.accept(), self._install_failed)

    def _install_failed(self, message: str) -> None:
        in_background(client.start_up, lambda _: None, lambda _: None)
        self._failed(message)

    def _failed(self, message: str) -> None:
        if self.cancel.is_set():
            return
        for w in (self.go, self.skip, self.later):
            w.setEnabled(True)
        self.later.setText("나중에")
        self.bar.setVisible(False)
        self.note.setText(message)


# ---- 사이트 목록

class SiteCard(QFrame):
    def __init__(self, window: Window, s: dict):
        super().__init__(objectName="card")
        on = s["state"] != "stopped"
        text, color = STATES[s["state"]]
        name = label(escape(s["id"]), "name")
        state = label(f"● {text}")
        state.setStyleSheet(f"color: {color}; font-weight: 600;")
        self.actions = [button("중지", lambda: window.act("stop", s)) if on else button("시작", lambda: window.act("start", s), "primary")]
        if on:
            self.actions.append(button("재시작", lambda: window.act("restart", s)))
        buttons = [*self.actions, button("로그", lambda: LogDialog(window, s).exec())]
        if on:
            buttons.append(button("QR 코드", lambda: window.share(s)))
        buttons.append(button("설정", lambda: window.edit(s)))

        def link(url: str) -> str:
            return f'<a href="{escape(url)}">{escape(url.rstrip("/"))}</a>'

        where = [link(s["url"]), *([link(s["lanUrl"])] if s["lanUrl"] else [])] if on else [f"포트 {s['port']}"]
        info = label("&nbsp;&nbsp;·&nbsp;&nbsp;".join([KINDS[s["kind"]], *where, *(["비밀번호 보호"] if s["authUser"] else [])]), "muted", wrap=True)
        info.setTextFormat(Qt.TextFormat.RichText)
        info.setOpenExternalLinks(True)
        lay = QGridLayout(self)
        lay.setContentsMargins(18, 14, 18, 14)
        lay.setVerticalSpacing(6)
        lay.setColumnStretch(0, 1)
        lay.addLayout(row(name, state, label(), stretch=2), 0, 0)
        lay.addLayout(row(*buttons), 0, 1)
        lay.addWidget(info, 1, 0)
        lay.addLayout(row(*(button(text, go) for text, go in window.editors(s)), stretch=0), 1, 1)
        notes = [(s["message"], color)] if s["message"] else []
        for i, (note, c) in enumerate(notes + [(w, ORANGE) for w in s["warnings"]]):
            lay.addWidget(colored(note, c), 2 + i, 0, 1, 2)
        if s["state"] == "error":
            lay.addLayout(row(button("Claude에게 맡기기", window.opener(lambda: editor.open_claude(s["dir"], s["id"], editor.fix_args(s))), "primary"), stretch=0),
                          2 + len(notes) + len(s["warnings"]), 0, 1, 2)


class VhostCard(QFrame):
    """Apache 의 가상 호스트. 사이트와 같은 모양으로 목록에 나옴"""

    def __init__(self, window: Window, v: dict, on: bool):
        super().__init__(objectName="card")
        state = label("● 실행 중" if on else "● 중지됨")
        state.setStyleSheet(f"color: {GREEN if on else GRAY}; font-weight: 600;")
        url = escape(v["url"])
        info = label("&nbsp;&nbsp;·&nbsp;&nbsp;".join(["Apache 가상 호스트", f'<a href="{url}">{url.rstrip("/")}</a>' if on else f"포트 {v['port']}",
                                                      *([] if v["root"] else ["문서 폴더 없음"]), *([] if v["managed"] else ["직접 만든 설정"])]), "muted", wrap=True)
        info.setToolTip(v["root"] or "")
        info.setTextFormat(Qt.TextFormat.RichText)
        info.setOpenExternalLinks(True)
        self.actions = [] if on else [button("Apache 시작", window.start_apache, "primary")]
        lay = QGridLayout(self)
        lay.setContentsMargins(18, 14, 18, 14)
        lay.setVerticalSpacing(6)
        lay.setColumnStretch(0, 1)
        lay.addLayout(row(label(escape(v["name"] or "(이름 없음)"), "name"), state, label(), stretch=2), 0, 0)
        lay.addLayout(row(*self.actions, button("설정", lambda: window.vhost(v)), stretch=0), 0, 1)
        lay.addWidget(info, 1, 0)
        lay.addLayout(row(*(button(text, go) for text, go in window.vhost_editors(v)), stretch=0), 1, 1)


def alert_icon(icon: QIcon) -> QIcon:
    """오른쪽 아래에 빨간 점을 찍은 아이콘"""
    pix = icon.pixmap(64, 64)
    pix.setDevicePixelRatio(1)
    w = pix.width()
    p = QPainter(pix)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setPen(Qt.PenStyle.NoPen)
    p.setBrush(QColor(RED))
    p.drawEllipse(w // 2, w // 2, w // 2, w // 2)
    p.end()
    return QIcon(pix)


class Window(QMainWindow):
    def __init__(self):
        super().__init__()
        self.setWindowTitle(TITLE)
        self.resize(860, 560)
        self.shown: list | None = None
        self.hosts: dict | None = None  # Apache 의 상태와 가상 호스트. Apache 가 없으면 None
        self.errors: dict[str, str] = {}  # 문제 있는 사이트와 그 까닭
        self.loading = self.ready = self.starting = False
        self.lost = False  # 바로 앞 조회가 실패함
        self.down = False  # 거듭 실패해 관리자가 꺼진 것으로 봄
        self.born = time.monotonic()

        self.add = button("사이트 추가", lambda: self.edit(None), "primary")
        self.add.setEnabled(False)
        self.note = colored("", RED)
        self.wake = button("다시 켜기", self._boot, "primary")
        self.note.hide()
        self.wake.hide()
        self.setAcceptDrops(True)
        self.list = QVBoxLayout()
        self.list.setSpacing(10)
        self.list.setContentsMargins(0, 0, 0, 0)
        self.list.addWidget(label("관리자를 켜는 중입니다.", "muted"))
        self.list.addStretch()
        inner = QWidget()
        inner.setLayout(self.list)
        scroll = QScrollArea()
        scroll.setWidget(inner)
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QFrame.Shape.NoFrame)

        self.auto = QCheckBox("로그인할 때 자동 시작")
        self.auto.setChecked(autostart.enabled())
        self.auto.clicked.connect(self._autostart)
        self.check = button(f"v{__version__} · 업데이트 확인", lambda: self.check_update(True))

        body = QWidget()
        lay = QVBoxLayout(body)
        lay.setContentsMargins(24, 18, 24, 16)
        lay.setSpacing(14)
        self.apache = button("Apache · PHP 설정", self._apache)
        self.apache.setEnabled(False)
        self.add_host = button("가상 호스트 추가", lambda: self.vhost(None))
        self.add_host.hide()
        lay.addLayout(row(label(TITLE, "brand"), self.apache, self.add_host, self.add, stretch=1))
        notice = QHBoxLayout()
        notice.addWidget(self.note, 1)
        notice.addWidget(self.wake)
        lay.addLayout(notice)
        lay.addWidget(scroll, 1)
        lay.addLayout(row(self.auto, button("모두 끄고 닫기", self._shut_down), self.check, stretch=1))
        self.setCentralWidget(body)

        self.timer = QTimer(self, interval=2000)
        self.timer.timeout.connect(self.refresh)
        self.menu = QMenu(self)
        self.menu.aboutToShow.connect(self._fill_menu)
        self._fill_menu()  # 맥은 빈 메뉴를 열지 않음
        self.icons = QApplication.windowIcon(), alert_icon(QApplication.windowIcon())
        self.tray = QSystemTrayIcon(self.icons[0], self)
        self.tray.setToolTip(TITLE)
        self.tray.setContextMenu(self.menu)
        self.tray.activated.connect(self._tray_clicked)
        self.tray.messageClicked.connect(self.open)
        self.tray.show()
        QApplication.instance().applicationStateChanged.connect(self._activated)
        self._boot()

    def _boot(self) -> None:
        """관리자를 켬. 이미 켜져 있으면 그대로 둠"""
        if self.starting:
            return
        self.starting = True
        self.wake.setEnabled(False)

        def done(_=None) -> None:
            self.starting = False
            self.wake.setEnabled(True)

        in_background(client.start_up, lambda _: (done(), self._started()), lambda m: (done(), self.say(m)))

    # ---- 트레이와 창 열기

    def _fill_menu(self) -> None:
        m = self.menu
        m.clear()
        m.addAction("관리 창 열기", self.open)
        m.addSeparator()
        if self.down:
            m.addAction("관리자가 꺼져 있음 · 다시 켜기", self._boot)
        for s in [] if self.down else self.shown or []:
            sub = m.addMenu(f"{s['id']} · {STATES[s['state']][0]}")
            if s["state"] == "stopped":
                sub.addAction("시작", lambda s=s: self.act("start", s))
            else:
                sub.addAction("브라우저로 열기", lambda s=s: QDesktopServices.openUrl(QUrl(s["url"]))).setEnabled(s["state"] == "running")
                sub.addAction("재시작", lambda s=s: self.act("restart", s))
                sub.addAction("중지", lambda s=s: self.act("stop", s))
            sub.addSeparator()
            for text, go in self.editors(s):
                sub.addAction(text, go)
            if s["state"] == "error":
                sub.addAction("Claude에게 맡기기", self.opener(lambda s=s: editor.open_claude(s["dir"], s["id"], editor.fix_args(s))))
        hosts = None if self.down else self.hosts
        for v in hosts["vhosts"] if hosts else []:
            sub = m.addMenu(f"{v['name'] or '(이름 없음)'} · {'실행 중' if hosts['running'] else '중지됨'}")
            if hosts["running"]:
                sub.addAction("브라우저로 열기", lambda v=v: QDesktopServices.openUrl(QUrl(v["url"])))
            else:
                sub.addAction("Apache 시작", self.start_apache)
            for text, go in self.vhost_editors(v):
                sub.addAction(text, go)
        if not self.shown and not (hosts and hosts["vhosts"]) and not self.down:
            m.addAction("등록한 사이트 없음" if self.ready else "관리자를 켜는 중").setEnabled(False)
        m.addSeparator()
        auto = m.addAction("로그인할 때 자동 시작", lambda: self._autostart(not autostart.enabled()))
        auto.setCheckable(True)
        auto.setChecked(autostart.enabled())
        auto.setEnabled(self.auto.isEnabled())
        m.addAction("업데이트 확인", self._check_from_tray)
        m.addSeparator()
        m.addAction("앱 종료 (사이트는 계속 열림)", QApplication.quit)
        m.addAction("모두 끄고 종료", self._shut_down)

    def _tray_clicked(self, reason) -> None:
        # 맥은 왼쪽 단추로 눌러도 메뉴가 열리므로 창은 메뉴에서 엶
        if sys.platform != "darwin" and reason == QSystemTrayIcon.ActivationReason.Trigger:
            self.open()

    def _activated(self, state) -> None:
        # 맥에서 실행 중인 앱을 다시 열면 새로 뜨지 않고 활성화만 됨. 시작할 때의 활성화는 건너뜀
        if sys.platform == "darwin" and state == Qt.ApplicationState.ApplicationActive and not self.isVisible() and time.monotonic() - self.born > 3:
            self.open()

    def showEvent(self, event) -> None:
        show_in_dock(True)
        super().showEvent(event)

    def hideEvent(self, event) -> None:
        super().hideEvent(event)
        if not event.spontaneous():  # 최소화가 아니라 닫은 것
            show_in_dock(False)

    def open(self, check: bool = True) -> None:
        hidden = not self.isVisible()
        self.setWindowState(self.windowState() & ~Qt.WindowState.WindowMinimized)
        self.show()
        top = QApplication.activeModalWidget() or self
        top.raise_()
        top.activateWindow()
        if self.lost or (hidden and not self.ready):
            self._boot()
        elif hidden:
            self.refresh()
            if check:
                self._news()

    def _check_from_tray(self) -> None:
        self.open(check=False)
        if not QApplication.activeModalWidget():
            self.check_update(True)

    def _started(self, _=None) -> None:
        self.ready = True
        self.add.setEnabled(True)
        self.apache.setEnabled(True)
        self.refresh()
        self.timer.start()
        if self.isVisible():
            self._news()

    def _news(self) -> None:
        """지난 업데이트의 실패나 새 버전을 알림. 트레이에만 있을 때는 창을 열 때까지 미룸"""
        if error := update.take_error():
            QMessageBox.warning(self, "업데이트 실패", f"업데이트하지 못해 원래 버전({__version__})으로 다시 열었습니다.\n\n{error}")
        else:
            self.check_update(False)

    def say(self, message: str = "") -> None:
        self.note.setText(message)
        self.note.setVisible(bool(message))

    def refresh(self) -> None:
        if self.loading:
            return
        # 창이 안 보이면 트레이 메뉴에 쓸 상태만 있으면 되므로 천천히 물음
        self.timer.setInterval(2000 if self.isVisible() and not self.isMinimized() else 5000)
        self.loading = True
        in_background(lambda: client.post("list"), lambda d: self._show(d["sites"], d.get("apache")), self._lost)

    def _lost(self, message: str) -> None:
        self.loading = False
        if self.lost and not self.down and self.timer.isActive():  # 자동 시작을 켜면 저절로 다시 뜨므로 한 번 더 확인하고 알림
            self.down = True
            self._badge()
            if not self.isActiveWindow():
                self.tray.showMessage("관리자가 꺼졌습니다", "사이트를 관리할 수 없습니다. 누르면 다시 켭니다.", QSystemTrayIcon.MessageIcon.Warning, 0)
        self.lost = True
        self.say(message)
        self.wake.show()

    def _show(self, sites: list, hosts: dict | None = None) -> None:
        self.loading = False
        if self.lost:
            self.lost = self.down = False
            self.say()
            self.wake.hide()
            self._badge()
        self._alert(sites)
        if sites == self.shown and hosts == self.hosts:
            return
        self.shown, self.hosts = sites, hosts
        self.add_host.setVisible(bool(hosts))
        while item := self.list.takeAt(0):
            if item.widget():
                item.widget().hide()
                item.widget().deleteLater()
        for s in sites:
            self.list.addWidget(SiteCard(self, s))
        for v in hosts["vhosts"] if hosts else []:
            self.list.addWidget(VhostCard(self, v, hosts["running"]))
        if not sites and not (hosts and hosts["vhosts"]):
            empty = label("등록한 사이트가 없습니다.\n「사이트 추가」에서 폴더를 고르면 바로 열 수 있습니다.\n폴더를 이 창에 끌어다 놓아도 됩니다.", "muted")
            empty.setAlignment(Qt.AlignmentFlag.AlignCenter)
            empty.setMinimumHeight(220)
            self.list.addWidget(empty)
        self.list.addStretch()

    def _badge(self) -> None:
        self.tray.setIcon(self.icons[bool(self.down or self.errors)])
        trouble = "관리자가 꺼져 있음" if self.down else f"문제 있음: {', '.join(self.errors)}" if self.errors else ""
        self.tray.setToolTip(f"{TITLE}\n{trouble}" if trouble else TITLE)

    def _alert(self, sites: list) -> None:
        """문제가 새로 생긴 사이트를 한 번만 알림. 관리 창을 보고 있으면 거기에 나오므로 아이콘만 바꿈"""
        errors = {s["id"]: s["message"] or "" for s in sites if s["state"] == "error"}
        new = [i for i in errors if i not in self.errors]
        changed, self.errors = errors.keys() != self.errors.keys(), errors
        if changed:
            self._badge()
        if new and not self.isActiveWindow():
            self.tray.showMessage(f"사이트 문제: {', '.join(new)}", errors[new[0]] if len(new) == 1 else f"사이트 {len(new)}개가 열리지 않습니다.",
                                  QSystemTrayIcon.MessageIcon.Warning, 0)  # 0: 자리를 비운 사이에 떠도 알림 센터에 남음

    def opener(self, work):
        """다른 프로그램을 여는 단추가 할 일. 실패하면 알림"""
        def failed(message: str) -> None:
            self.say(message)
            if not self.isVisible():
                self.tray.showMessage(TITLE, message, QSystemTrayIcon.MessageIcon.Warning)

        return lambda: in_background(work, lambda _: self.say(), failed)

    def editors(self, s: dict) -> list[tuple]:
        """(단추 이름, 누르면 할 일)"""
        return [("VS Code로 열기", self.opener(lambda: editor.open_vscode(s["dir"]))),
                ("Claude Code로 열기", self.opener(lambda: editor.open_claude(s["dir"], s["id"])))]

    # ---- Apache 의 가상 호스트

    def vhost_editors(self, v: dict) -> list[tuple]:
        return self.editors({"id": v["id"], "dir": v["root"]}) if v["root"] else []

    def vhost(self, v: dict | None) -> None:
        from .gui_apache import VhostDialog
        self.say()
        if VhostDialog(self, v).exec():
            self.refresh()

    def start_apache(self) -> None:
        self._request("apache_control", {"action": "start"})

    # ---- 폴더 끌어다 놓기

    def _dropped(self, event) -> str | None:
        """폴더 하나일 때만 그 경로"""
        urls = event.mimeData().urls()
        path = urls[0].toLocalFile().rstrip("/") if len(urls) == 1 else ""
        return path if path and self.add.isEnabled() and Path(path).is_dir() else None

    def dragEnterEvent(self, event) -> None:
        if self._dropped(event):
            event.acceptProposedAction()

    def dropEvent(self, event) -> None:
        if path := self._dropped(event):
            event.acceptProposedAction()
            preset = detect.guess(path, {s["id"] for s in self.shown or []})
            # 끌어 놓기가 끝난 뒤에 열어야 Finder·탐색기가 기다리지 않음
            QTimer.singleShot(0, lambda: self.edit(None, preset))

    def act(self, name: str, s: dict) -> None:
        self._request(name, {"id": s["id"]})

    def _request(self, name: str, args: dict) -> None:
        # 같은 단추를 거듭 누르지 못하게 하고, 끝나면 목록을 새로 그려 되살림
        for card in [*self.findChildren(SiteCard), *self.findChildren(VhostCard)]:
            for b in card.actions:
                b.setEnabled(False)

        def done(message: str) -> None:
            self.say(message)
            if message and not self.isVisible():
                self.tray.showMessage(TITLE, message, QSystemTrayIcon.MessageIcon.Warning)
            self.shown = None
            self.refresh()

        in_background(lambda: client.post(name, args), lambda _: done(""), done)

    def edit(self, s: dict | None, preset: dict | None = None) -> None:
        def show(site: dict | None) -> None:
            self.say()
            if EditDialog(self, site, preset).exec():
                self.refresh()

        if s:
            in_background(lambda: client.post("get", {"id": s["id"]}), show, self.say)
        else:
            show(None)

    def _apache(self) -> None:
        from .gui_apache import ApacheDialog
        ApacheDialog(self).exec()
        self.refresh()

    def share(self, s: dict) -> None:
        in_background(lambda: client.post("share", {"id": s["id"]}), lambda r: ShareDialog(self, s["id"], r).exec(), self.say)

    def _autostart(self, on: bool) -> None:
        self.auto.setEnabled(False)
        self.timer.stop()

        def done(message: str) -> None:
            self.auto.setEnabled(True)
            self.auto.setChecked(autostart.enabled())
            self.timer.start()
            self.say(message)

        in_background(lambda: autostart.set_enabled(on), lambda _: done(""), done)

    def _shut_down(self) -> None:
        self.open(check=False)
        if QApplication.activeModalWidget():
            return
        if QMessageBox.question(self, "모두 끄기", "관리자와 모든 사이트를 끌까요?\n창만 닫으면 사이트는 계속 열려 있습니다.") != QMessageBox.StandardButton.Yes:
            return
        self.timer.stop()
        self.setEnabled(False)
        in_background(client.shut_down, lambda _: QApplication.quit(), lambda m: (self.setEnabled(True), self.say(m)))

    def check_update(self, manual: bool) -> None:
        """창을 열 때의 자동 확인(manual=False)은 새 버전이 있을 때만 알리고 나머지는 조용히 넘어감"""
        self.check.setEnabled(False)

        def done(release: update.Release | None) -> None:
            self.check.setEnabled(True)
            if release:
                if UpdateDialog(self, release).exec():
                    QApplication.quit()
            elif manual:
                QMessageBox.information(self, "업데이트 확인", f"지금 버전 {__version__} 이 가장 새 버전입니다.")

        def failed(message: str) -> None:
            self.check.setEnabled(True)
            if manual:
                QMessageBox.warning(self, "업데이트 확인", message)

        in_background(lambda: update.find_update(__version__, manual), done, failed)


def show_in_dock(on: bool) -> None:
    """맥에서 창이 없을 때는 Dock 에서 빠지고 메뉴 막대에만 남음"""
    if sys.platform != "darwin" or QApplication.platformName() != "cocoa":
        return
    objc = ctypes.CDLL("/usr/lib/libobjc.dylib")
    objc.objc_getClass.restype = objc.sel_registerName.restype = ctypes.c_void_p
    objc.objc_getClass.argtypes = objc.sel_registerName.argtypes = [ctypes.c_char_p]
    address = ctypes.cast(objc.objc_msgSend, ctypes.c_void_p).value
    ns_app = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p)(address)(
        objc.objc_getClass(b"NSApplication"), objc.sel_registerName(b"sharedApplication"))
    # 0: 일반 앱, 1: Dock 에 나오지 않는 앱
    ctypes.CFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_long)(address)(
        ns_app, objc.sel_registerName(b"setActivationPolicy:"), 0 if on else 1)


def main() -> int:
    in_tray = autostart.TRAY_FLAG in sys.argv
    app = QApplication(sys.argv[:1])
    # 이미 떠 있으면 그 창을 열고 끝냄. 트레이 아이콘이 둘 생기지 않게 함
    channel = f"hsm-{hashlib.sha256(str(DATA).encode()).hexdigest()[:12]}"
    other = QLocalSocket()
    other.connectToServer(channel)
    if other.waitForConnected(1000):
        other.write(b"tray" if in_tray else b"open")
        other.waitForBytesWritten(1000)
        other.disconnectFromServer()
        return 0
    QLocalServer.removeServer(channel)  # 강제로 끝난 앱이 남긴 것
    server = QLocalServer(app)
    server.setSocketOptions(QLocalServer.SocketOption.UserAccessOption)
    server.listen(channel)
    app.setQuitOnLastWindowClosed(False)
    app.setApplicationName(TITLE)
    app.setWindowIcon(QIcon(str(ASSETS / "icon.png")))
    ko = QTranslator(app)  # 확인 창의 Yes·No 를 한글로 보임
    if ko.load("qtbase_ko", QLibraryInfo.path(QLibraryInfo.LibraryPath.TranslationsPath)):
        app.installTranslator(ko)
    theme.apply(app)
    window = Window()

    def called() -> None:
        peer = server.nextPendingConnection()
        peer.disconnected.connect(peer.deleteLater)
        peer.readyRead.connect(lambda: window.open() if bytes(peer.readAll().data()) == b"open" else None)

    server.newConnection.connect(called)
    if in_tray:
        show_in_dock(False)
    else:
        window.show()
    return app.exec()
