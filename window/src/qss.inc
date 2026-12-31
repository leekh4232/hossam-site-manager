// hsm/theme.py 의 _QSS 를 글자 그대로 옮기고 큰 제목 세 곳에 {title_font} 만 더함. {이름} 은 색이나 글꼴로 바뀌고 {{ }} 는 중괄호 하나가 됨
R"QSS(
QMainWindow, QDialog, QMessageBox {{ background: {bg}; }}
QWidget {{ color: {text}; }}
QToolTip {{ background: {raised}; color: {text}; border: 1px solid {border}; padding: 4px 8px; }}

#card {{ background: {surface}; border: 1px solid {border}; border-radius: 14px; }}
QLabel#brand {{ {title_font} font-size: 18px; font-weight: 800; }}
QLabel#name {{ {title_font} font-size: 16px; font-weight: 700; }}
QLabel#title {{ {title_font} font-size: 20px; font-weight: 700; }}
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
QPushButton:focus {{ border: 2px solid {accent}; padding: 5px 13px; }}
QPushButton[primary="true"]:focus, QPushButton:default:focus {{ border-color: {text}; }}

QCheckBox {{ spacing: 8px; border: 1px solid transparent; border-radius: 4px; padding: 1px; }}
QCheckBox:focus {{ border-color: {accent}; }}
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
QTabBar::tab:selected:focus {{ background: {selection}; }}

QProgressBar::chunk {{ background: {accent}; border-radius: 3px; }}

QScrollBar:vertical {{ background: transparent; width: 10px; margin: 2px; }}
QScrollBar:horizontal {{ background: transparent; height: 10px; margin: 2px; }}
QScrollBar::handle {{ background: {border}; border-radius: 3px; min-height: 28px; min-width: 28px; }}
QScrollBar::handle:hover {{ background: {muted}; }}
QScrollBar::add-line, QScrollBar::sub-line {{ width: 0; height: 0; }}
QScrollBar::add-page, QScrollBar::sub-page {{ background: transparent; }}
)QSS"
