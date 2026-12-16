"""Windows 용 Qt 를 Qt 공식 저장소에서 바로 받아 풂(CI 용).

aqtinstall 3.3.0 은 Qt 6.12 의 Windows 저장소 구조(qt6_6121/qt6_6121_msvc2022_64)를 찾지 못해 이 스크립트로 받음.
쓰는 법: python fetch_qt_windows.py <버전(예: 6.12.1)> <풀 폴더>  →  <풀 폴더>/<버전>/msvc2022_64
받는 것: qtbase(windeployqt 포함), qttools, qttranslations(qtbase_ko.qm)
"""
import subprocess
import sys
import urllib.request
import xml.etree.ElementTree as ET
from pathlib import Path

version, out = sys.argv[1], Path(sys.argv[2])
tag = version.replace(".", "")
base = f"https://download.qt.io/online/qtsdkrepository/windows_x86/desktop/qt6_{tag}/qt6_{tag}_msvc2022_64"
name = f"qt.qt6.{tag}.win64_msvc2022_64"
root = ET.fromstring(urllib.request.urlopen(f"{base}/Updates.xml", timeout=60).read())
pkg = next(p for p in root.findall("PackageUpdate") if p.findtext("Name") == name)
archives = [a.strip() for a in pkg.findtext("DownloadableArchives").split(",")]
qt = out / version / "msvc2022_64"
# 6.12 의 묶음은 <버전>/msvc2022_64 폴더 없이 바로 풀려서 그 폴더 안에 풂
qt.mkdir(parents=True, exist_ok=True)
for archive in archives:
    if archive.split("-")[0] not in ("qtbase", "qttools", "qttranslations"):
        continue
    url = f"{base}/{name}/{pkg.findtext('Version')}{archive}"
    file = qt / archive
    print("받음:", url, flush=True)
    urllib.request.urlretrieve(url, file)
    subprocess.run(["7z", "x", "-y", f"-o{qt}", str(file)], check=True, stdout=subprocess.DEVNULL)
    file.unlink()
assert (qt / "bin" / "windeployqt.exe").exists(), "windeployqt.exe 가 없음"
print(qt)
