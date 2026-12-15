"""이 컴퓨터의 Claude Code·Codex 에 hsm 의 MCP 서버를 등록하는 창."""
from __future__ import annotations

from PySide6.QtWidgets import QCheckBox, QDialog, QMessageBox, QVBoxLayout

from . import mcp_setup
from .gui import GRAY, GREEN, RED, button, colored, in_background, label, row
from .mcp_setup import Target

RESTART = "이미 열려 있는 Claude Code·Codex 는 새로 시작해야 hsm 도구가 보입니다."


class McpDialog(QDialog):
    def __init__(self, parent):
        super().__init__(parent)
        self.setWindowTitle("MCP 등록")
        self.resize(560, 360)
        self.command = mcp_setup.server_command()
        self.targets: list[Target] = []
        self.path: list[str] = []
        self.checks: list[QCheckBox] = []
        self.lay = QVBoxLayout(self)
        self.lay.setContentsMargins(20, 18, 20, 18)
        self.lay.setSpacing(10)
        self.lay.addWidget(label("Claude Code · Codex에 MCP 등록", "title"))
        where = " ".join(self.command) if self.command else "소스로 실행 중이라 등록하지 않습니다. 설치한 앱에서 등록해 주세요."
        self.lay.addWidget(colored(f"등록할 명령: {where}", GRAY if self.command else RED))
        self.box = QVBoxLayout()
        self.box.addWidget(label("설치된 프로그램을 찾는 중입니다.", "muted"))
        self.lay.addLayout(self.box)
        self.lay.addStretch()
        self.result = colored("", GRAY)
        self.lay.addWidget(self.result)
        self.go = button("등록", self._register, "primary")
        self.go.setEnabled(False)
        self.lay.addLayout(row(button("닫기", self.reject), self.go, stretch=0))
        in_background(mcp_setup.detect, self._found, lambda m: self.result.setText(f"찾지 못함: {m}"))

    def _found(self, found) -> None:
        self.targets, self.path = found
        while self.box.count():
            old = self.box.takeAt(0).widget()
            old.hide()
            old.deleteLater()
        self.checks = []
        for t in self.targets:
            check = QCheckBox(t.label)
            check.setChecked(bool(t.exe) and not t.error)
            check.setEnabled(bool(t.exe) and not t.error)
            if not check.isEnabled():
                check.setStyleSheet(f"color: {GRAY};")
            self.checks.append(check)
            self.box.addWidget(check)
            self.box.addWidget(colored(self._state(t), RED if t.error else GRAY))
        self.go.setEnabled(bool(self.command) and any(c.isEnabled() for c in self.checks))
        if not any(t.exe for t in self.targets):
            self.result.setText("Claude Code와 Codex를 찾지 못했습니다. 설치한 뒤 이 창을 다시 열어 주세요")

    def _state(self, t: Target) -> str:
        if not t.exe:
            return "설치되어 있지 않음 · 설치한 뒤 이 창을 다시 열면 등록할 수 있음"
        if t.error:
            return f"{t.exe} · 등록 상태를 읽지 못함: {t.error}"
        if t.current is None:
            return f"{t.exe} · 등록되지 않음"
        if t.current == self.command:
            return f"{t.exe} · 이미 등록됨"
        return f"{t.exe} · 다른 명령으로 등록됨: {' '.join(t.current)}"

    def _register(self) -> None:
        chosen = [t for t, c in zip(self.targets, self.checks) if c.isChecked()]
        same = [t for t in chosen if t.current == self.command]
        other = [t for t in chosen if t.current is not None and t.current != self.command]
        if other:
            lines = "\n".join(f"{t.label}: {' '.join(t.current)}" for t in other)
            ask = f"이미 hsm 이라는 이름으로 다른 명령이 등록되어 있습니다.\n\n{lines}\n\n지금 실행 중인 앱의 명령으로 바꿀까요?"
            if QMessageBox.question(self, "MCP 등록", ask) != QMessageBox.StandardButton.Yes:
                return
        work = [t for t in chosen if t not in same]
        self.go.setEnabled(False)
        self.result.setText("등록하는 중입니다.")

        def done(errors: list[str]) -> None:
            lines = [f"{t.label}: 이미 등록됨" for t in same]
            lines += [f"{t.label}: 실패 · {e}" if e else f"{t.label}: 등록함" for t, e in zip(work, errors)]
            if not any(errors) and work:
                lines.append(RESTART)
            self.result.setStyleSheet(f"color: {RED if any(errors) else GREEN};")
            self.result.setText("\n".join(lines) or "고른 대상이 없습니다.")
            in_background(mcp_setup.detect, self._found, lambda m: None)

        in_background(lambda: [mcp_setup.register(t, self.command, self.path) for t in work], done,
                      lambda m: (self.go.setEnabled(True), self.result.setText(f"실패: {m}")))
