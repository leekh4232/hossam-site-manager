"""프로그램 아이콘을 그려 hsm/assets 에 저장함 (icon.png, icon.ico, icon.icns).

    python tools/make_icon.py

icon.icns 는 macOS 의 iconutil 이 있어야 만들어지므로 맥에서 실행함
"""
from __future__ import annotations

import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

from PySide6.QtCore import QBuffer, QPointF, QRectF, Qt
from PySide6.QtGui import QColor, QGuiApplication, QImage, QLinearGradient, QPainter

OUT = Path(__file__).resolve().parent.parent / "hsm" / "assets"
ICO_SIZES = [16, 24, 32, 48, 64, 128, 256]
ICNS_SIZES = [16, 32, 64, 128, 256, 512, 1024]


def draw(size: int) -> QImage:
    """size × size 아이콘. 좌표는 100 × 100 기준으로 그리고 크기에 맞춰 늘림"""
    img = QImage(size, size, QImage.Format.Format_ARGB32)
    img.fill(Qt.GlobalColor.transparent)
    p = QPainter(img)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.scale(size / 100, size / 100)

    shade = QLinearGradient(0, 4, 0, 96)
    shade.setColorAt(0, QColor("#6f9cf5"))
    shade.setColorAt(1, QColor("#2f5fd0"))
    p.setPen(Qt.PenStyle.NoPen)
    p.setBrush(shade)
    p.drawRoundedRect(QRectF(4, 4, 92, 92), 21, 21)

    for y in (22, 42, 62):  # 서버 세 대와 켜짐 표시등
        p.setBrush(QColor("white"))
        p.drawRoundedRect(QRectF(22, y, 56, 16), 5, 5)
        p.setBrush(QColor("#34b36a"))
        p.drawEllipse(QPointF(31, y + 8), 3.2, 3.2)
        p.setBrush(QColor("#b9c8ec"))
        p.drawRoundedRect(QRectF(50, y + 6, 20, 4), 2, 2)
    p.end()
    return img


def png_bytes(img: QImage) -> bytes:
    buf = QBuffer()
    buf.open(QBuffer.OpenModeFlag.WriteOnly)
    img.save(buf, "PNG")
    return bytes(buf.data())


def write_ico(path: Path) -> None:
    """PNG 를 그대로 담은 여러 크기의 ICO."""
    images = [png_bytes(draw(s)) for s in ICO_SIZES]
    head = struct.pack("<HHH", 0, 1, len(images))
    offset = len(head) + 16 * len(images)
    entries = b""
    for size, data in zip(ICO_SIZES, images):
        entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    path.write_bytes(head + entries + b"".join(images))


def write_icns(path: Path) -> None:
    with tempfile.TemporaryDirectory() as tmp:
        iconset = Path(tmp) / "icon.iconset"
        iconset.mkdir()
        for size in ICNS_SIZES:
            img = draw(size)
            if size <= 512:
                img.save(str(iconset / f"icon_{size}x{size}.png"))
            if size >= 32:
                half = size // 2
                img.save(str(iconset / f"icon_{half}x{half}@2x.png"))
        subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(path)], check=True)


def main() -> None:
    app = QGuiApplication.instance() or QGuiApplication(sys.argv)  # noqa: F841 — 그리기에 필요
    OUT.mkdir(parents=True, exist_ok=True)
    draw(512).save(str(OUT / "icon.png"))
    write_ico(OUT / "icon.ico")
    if shutil.which("iconutil"):
        write_icns(OUT / "icon.icns")
    else:
        print("iconutil 이 없어 icon.icns 는 만들지 않았습니다 (맥에서 실행하세요).")
    print("만든 파일:", ", ".join(sorted(f.name for f in OUT.iterdir())))


if __name__ == "__main__":
    main()
