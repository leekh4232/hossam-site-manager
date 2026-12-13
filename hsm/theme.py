"""창의 색과 모양. 시스템의 밝은·어두운 모드를 따름(repo-sync 와 같은 모양)."""
from __future__ import annotations

from PySide6.QtCore import QPointF, Qt
from PySide6.QtGui import QColor, QGuiApplication, QPainter, QPalette, QPen, QPixmap

from .util import DATA

_DARK = dict(bg="#14161b", surface="#1c1f26", field="#171a20", raised="#262a33", hover="#2a2f3a",
             border="#2e333e", text="#e7e9ee", muted="#8b93a1", accent="#5b8def",
             accent_hover="#6f9cf5", selection="#27375a", danger="#ef5b55")
_LIGHT = dict(bg="#f3f4f7", surface="#ffffff", field="#fafbfc", raised="#f1f3f6", hover="#e9ecf1",
              border="#dde1e8", text="#1c2230", muted="#6a7381", accent="#3b6fe0",
              accent_hover="#2f61cf", selection="#dce7fc", danger="#d6403b")

_QSS = """
QMainWindow, QDialog, QMessageBox {{ background: {bg}; }}
QWidget {{ color: {text}; }}
QToolTip {{ background: {raised}; color: {text}; border: 1px solid {border}; padding: 4px 8px; }}

#card {{ background: {surface}; border: 1px solid {border}; border-radius: 14px; }}
QLabel#brand {{ font-size: 18px; font-weight: 800; }}
QLabel#name {{ font-size: 16px; font-weight: 700; }}
QLabel#title {{ font-size: 20px; font-weight: 700; }}
QLabel#muted {{ color: {muted}; }}
QLabel#section {{ color: {muted}; font-size: 12px; font-weight: 700; }}

QPushButton {{ background: {raised}; border: 1px solid {border}; border-radius: 8px;
                            padding: 6px 14px; }}
QPushButton:hover {{ background: {hover}; }}
QPushButton:pressed {{ background: {border}; }}
QPushButton:disabled {{ color: {muted}; background: transparent; }}
QPushButton[primary="true"], QPushButton:default {{ background: {accent}; border-color: {accent};
                                                   color: #ffffff; font-weight: 700; }}
QPushButton[primary="true"]:hover, QPushButton:default:hover {{ background: {accent_hover}; }}
QPushButton[primary="true"]:disabled, QPushButton:default:disabled {{
    background: {raised}; border-color: {border}; color: {muted}; }}
QPushButton[danger="true"] {{ color: {danger}; border-color: {danger}; }}

QCheckBox {{ spacing: 8px; }}
QCheckBox::indicator {{
    width: 15px; height: 15px; border: 1px solid {muted}; border-radius: 4px; background: {field}; }}
QCheckBox::indicator:hover {{ border-color: {accent}; }}
QCheckBox::indicator:checked {{
    background: {accent}; border-color: {accent}; image: url("{check}"); }}
QCheckBox::indicator:disabled {{ border-color: {border}; }}

QLineEdit, QComboBox {{ background: {field}; border: 1px solid {border}; border-radius: 8px;
                        padding: 6px 10px; selection-background-color: {accent}; }}
QLineEdit:focus, QComboBox:focus, QPlainTextEdit:focus {{ border-color: {accent}; }}
QLineEdit:disabled, QComboBox:disabled {{ color: {muted}; }}
QComboBox::drop-down {{ border: none; width: 22px; }}
QComboBox QAbstractItemView {{ background: {surface}; border: 1px solid {border};
                               selection-background-color: {selection}; selection-color: {text}; }}

QPlainTextEdit, QTextBrowser {{ background: {field}; border: 1px solid {border};
                                            border-radius: 10px; outline: 0; padding: 4px; }}

QProgressBar {{ background: {raised}; border: none; border-radius: 3px; max-height: 6px; }}
QTabWidget::pane {{ border: none; }}
QTabBar::tab {{ background: transparent; color: {muted}; padding: 8px 14px; border-bottom: 2px solid transparent; }}
QTabBar::tab:hover {{ color: {text}; }}
QTabBar::tab:selected {{ color: {text}; border-bottom: 2px solid {accent}; }}

QProgressBar::chunk {{ background: {accent}; border-radius: 3px; }}

QScrollBar:vertical {{ background: transparent; width: 10px; margin: 2px; }}
QScrollBar:horizontal {{ background: transparent; height: 10px; margin: 2px; }}
QScrollBar::handle {{ background: {border}; border-radius: 3px; min-height: 28px; min-width: 28px; }}
QScrollBar::handle:hover {{ background: {muted}; }}
QScrollBar::add-line, QScrollBar::sub-line {{ width: 0; height: 0; }}
QScrollBar::add-page, QScrollBar::sub-page {{ background: transparent; }}
"""


def _is_dark() -> bool:
    return QGuiApplication.styleHints().colorScheme() != Qt.ColorScheme.Light


def apply(app) -> None:
    """앱 전체에 꾸밈을 입힘 시스템 모드가 바뀌면 다시 입힘"""
    app.setStyle("Fusion")
    _restyle(app)
    QGuiApplication.styleHints().colorSchemeChanged.connect(lambda _scheme: _restyle(app))


def _check_icon() -> str:
    """체크 상자 안에 넣을 흰 체크 표시. 스타일시트는 그림 파일만 받으므로 한 번 그려 저장해 둠"""
    path = DATA / "run" / "check.png"
    if not path.exists():
        pix = QPixmap(30, 30)
        pix.fill(Qt.GlobalColor.transparent)
        painter = QPainter(pix)
        painter.setRenderHint(QPainter.RenderHint.Antialiasing)
        painter.setPen(QPen(QColor("#ffffff"), 4, Qt.PenStyle.SolidLine, Qt.PenCapStyle.RoundCap,
                            Qt.PenJoinStyle.RoundJoin))
        painter.drawPolyline([QPointF(7, 16), QPointF(13, 21), QPointF(23, 9)])
        painter.end()
        path.parent.mkdir(parents=True, exist_ok=True)
        pix.save(str(path))
    return path.as_posix()


def _restyle(app) -> None:
    c = dict(_DARK if _is_dark() else _LIGHT, check=_check_icon())
    pal = QPalette()
    roles = QPalette.ColorRole
    for role, key in ((roles.Window, "bg"), (roles.Base, "field"), (roles.AlternateBase, "raised"),
                      (roles.Button, "raised"), (roles.Text, "text"), (roles.WindowText, "text"),
                      (roles.ButtonText, "text"), (roles.ToolTipBase, "raised"),
                      (roles.ToolTipText, "text"), (roles.PlaceholderText, "muted"),
                      (roles.Highlight, "accent"), (roles.Link, "accent")):
        pal.setColor(role, QColor(c[key]))
    pal.setColor(roles.HighlightedText, QColor("#ffffff"))
    for role in (roles.Text, roles.WindowText, roles.ButtonText):
        pal.setColor(QPalette.ColorGroup.Disabled, role, QColor(c["muted"]))
    app.setPalette(pal)
    app.setStyleSheet(_QSS.format(**c))
