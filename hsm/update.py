"""자동 업데이트: GitHub 릴리스에서 새 버전을 찾아 받고, 창이 닫힌 뒤 프로그램을 바꿔 다시 엶(repo-sync 와 같은 방식).

실행 중인 프로그램은 스스로를 바꿀 수 없어 따로 띄운 보조 스크립트가 바꿈. 실패하면 원래 것을 되돌리고
오류를 파일에 적어 두며, 다시 열린 창이 그것을 읽어 알려 줌.
관리자도 같은 프로그램으로 돌므로 부르는 쪽이 start_install 전에 관리자를 꺼야 함. 다시 열린 창이 관리자를 켬.
"""
from __future__ import annotations

import hashlib
import json
import os
import re
import ssl
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path

from .util import DATA, FROZEN, WIN, HsmError, child_env, read_json, write_json

REPO = "leekh4232/hossam-site-manager"
PAGE_URL = f"https://github.com/{REPO}/releases/latest"
# .github/workflows/build.yml 이 릴리스에 붙이는 파일 이름과 같아야 함
ASSET = "hossam-site-manager-windows-x64.zip" if WIN else "hossam-site-manager-macos-arm64.zip"
# zip 맨 위의 폴더와 그 안의 실행 파일
BUNDLE = "Hossam Site Manager" if WIN else "Hossam Site Manager.app"
BINARY = "Hossam Site Manager.exe" if WIN else "Contents/MacOS/hsm"
ERROR_FILE = DATA / "update-error.txt"
_SKIP_FILE = DATA / "update.json"


@dataclass(frozen=True)
class Release:
    version: str
    notes: str
    url: str  # 이 운영체제용 첨부 파일. 없으면 빈 글자
    size: int
    sha256: str


def parse_version(text: str) -> tuple[int, ...] | None:
    m = re.fullmatch(r"v?(\d+)\.(\d+)\.(\d+)", text.strip())
    return tuple(int(x) for x in m.groups()) if m else None


def _open(url: str, timeout: float):
    # 묶은 프로그램에는 Python 의 인증서 묶음이 없어 운영체제의 인증서 저장소로 확인함
    import truststore
    req = urllib.request.Request(url, headers={"User-Agent": "hossam-site-manager"})
    return urllib.request.urlopen(req, timeout=timeout, context=truststore.SSLContext(ssl.PROTOCOL_TLS_CLIENT))


def parse_release(data: dict) -> Release | None:
    """초안·시험판이거나 태그가 vX.Y.Z 꼴이 아니면 None"""
    version = parse_version(str(data.get("tag_name", "")))
    if data.get("draft") or data.get("prerelease") or version is None:
        return None
    # 이 저장소의 릴리스 첨부 파일만 받음
    asset = next((a for a in data.get("assets") or [] if a.get("name") == ASSET
                  and str(a.get("browser_download_url")).startswith(f"https://github.com/{REPO}/releases/download/")), {})
    return Release(".".join(map(str, version)), str(data.get("body") or "").strip(), asset.get("browser_download_url", ""),
                   int(asset.get("size") or 0), str(asset.get("digest") or "").removeprefix("sha256:"))


def find_update(current: str, manual: bool, opener=_open) -> Release | None:
    """current 보다 새 릴리스. 「이 버전 건너뛰기」로 넘긴 버전은 직접 확인했을 때(manual)만 알림"""
    try:
        with opener(f"https://api.github.com/repos/{REPO}/releases/latest", 15) as r:
            release = parse_release(json.loads(r.read()))
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None  # 아직 릴리스가 없음
        raise HsmError(f"GitHub 이 요청을 받지 않음(HTTP {e.code})") from None
    except (OSError, ValueError) as e:
        raise HsmError(f"GitHub 에 연결하지 못함: {e}") from None
    if not release or parse_version(release.version) <= parse_version(current):
        return None
    if not manual and release.version == read_json(_SKIP_FILE, {}).get("skipped"):
        return None
    return release


def skip(version: str) -> None:
    write_json(_SKIP_FILE, {"skipped": version})


def download(release: Release, progress, cancelled, opener=_open) -> Path:
    """새 임시 폴더에 받고 크기·해시·내용을 확인함. progress(받은 비율 0~100)"""
    path = Path(tempfile.mkdtemp(prefix="hsm-update-")) / ASSET
    digest, done = hashlib.sha256(), 0
    try:
        with opener(release.url, 30) as r, path.open("wb") as f:
            while chunk := r.read(1 << 16):
                if cancelled():
                    raise HsmError("받기를 취소함")
                f.write(chunk)
                digest.update(chunk)
                done += len(chunk)
                progress(int(done * 100 / max(release.size, 1)))
        if done != release.size or digest.hexdigest() != release.sha256.lower():
            raise HsmError("받은 파일이 릴리스에 올라간 파일과 다름")
        if not zipfile.is_zipfile(path) or f"{BUNDLE}/{BINARY}" not in zipfile.ZipFile(path).namelist():
            raise HsmError("받은 파일에 이 프로그램이 들어 있지 않음")
    except OSError as e:
        raise HsmError(f"업데이트 파일을 받지 못함: {e}") from None
    return path


def install_target() -> Path | None:
    """바꿀 대상(맥은 .app, Windows 는 프로그램 폴더). 소스로 실행 중이거나 쓸 수 없는 위치면 None"""
    if not FROZEN:
        return None
    exe = Path(sys.executable)
    target = exe.parent if WIN else next((p for p in exe.parents if p.suffix == ".app"), None)
    # 내려받은 자리에서 바로 열면 맥이 읽기 전용 임시 위치(App Translocation)에서 실행함
    if target is None or "AppTranslocation" in target.parts or not os.access(target.parent, os.W_OK):
        return None
    return target


def take_error() -> str:
    """지난 업데이트가 실패해 남은 오류. 읽고 나면 지움"""
    if not ERROR_FILE.exists():
        return ""
    text = ERROR_FILE.read_text("utf-8-sig").strip()
    ERROR_FILE.unlink()
    return text


def _sh(value) -> str:
    return "'" + str(value).replace("'", "'\\''") + "'"


def _ps(value) -> str:
    return "'" + str(value).replace("'", "''") + "'"


def mac_script(app: Path, archive: Path, pid: int, relaunch: bool = True) -> str:
    return f"""#!/bin/sh
APP={_sh(app)}
ZIP={_sh(archive)}
WORK={_sh(archive.parent)}
NEW="$WORK/new/{BUNDLE}"
OLD="$APP.old"
finish() {{
    {'open "$APP"' if relaunch else ':'}
    rm -rf "$WORK"
    exit "$1"
}}
fail() {{
    printf '%s\\n' "$1" > {_sh(ERROR_FILE)}
    finish 1
}}
i=0
while kill -0 {int(pid)} 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -gt 120 ] && fail "프로그램이 끝나지 않아 업데이트하지 못함"
    sleep 0.5
done
/usr/bin/ditto -x -k "$ZIP" "$WORK/new" || fail "받은 파일의 압축을 풀지 못함"
[ -x "$NEW/{BINARY}" ] || fail "받은 파일 안에 실행할 수 있는 프로그램이 없음"
/usr/bin/xattr -dr com.apple.quarantine "$NEW" 2>/dev/null
rm -rf "$OLD"
mv "$APP" "$OLD" || fail "지금 프로그램을 옮기지 못함. 프로그램이 있는 폴더에 쓸 권한이 있는지 확인"
if ! mv "$NEW" "$APP"; then
    rm -rf "$APP"
    mv "$OLD" "$APP"
    fail "새 프로그램을 제자리에 놓지 못해 원래 것으로 되돌림"
fi
rm -rf "$OLD"
finish 0
"""


def windows_script(folder: Path, archive: Path, pid: int) -> str:
    return f"""$app = {_ps(folder)}
$work = {_ps(archive.parent)}
$old = "$app.old"
try {{
    for ($i = 0; $i -lt 120 -and (Get-Process -Id {int(pid)} -ErrorAction SilentlyContinue); $i++) {{ Start-Sleep -Milliseconds 500 }}
    Expand-Archive -LiteralPath {_ps(archive)} -DestinationPath "$work\\new" -Force -ErrorAction Stop
    $new = "$work\\new\\{BUNDLE}"
    if (-not (Test-Path -LiteralPath "$new\\{BINARY}")) {{ throw '받은 파일 안에 프로그램이 없음' }}
    # AI 연결(hsm.exe mcp)이 이 폴더의 파일을 잡고 있으면 폴더를 옮길 수 없음
    Get-Process | Where-Object {{ $_.Path -and $_.Path.StartsWith("$app\\", 'OrdinalIgnoreCase') }} | Stop-Process -Force
    Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue
    $moved = $false
    for ($i = 0; $i -lt 60 -and -not $moved; $i++) {{
        try {{ Move-Item -LiteralPath $app -Destination $old -ErrorAction Stop; $moved = $true }} catch {{ Start-Sleep -Milliseconds 500 }}
    }}
    if (-not $moved) {{ throw '프로그램이 끝나지 않아 바꾸지 못함' }}
    try {{ Move-Item -LiteralPath $new -Destination $app -ErrorAction Stop }} catch {{
        Remove-Item -LiteralPath $app -Recurse -Force -ErrorAction SilentlyContinue
        Move-Item -LiteralPath $old -Destination $app
        throw '새 프로그램을 제자리에 놓지 못해 원래 것으로 되돌림'
    }}
    Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue
}} catch {{
    Set-Content -LiteralPath {_ps(ERROR_FILE)} -Value $_.Exception.Message -Encoding UTF8
}}
Start-Process -FilePath "$app\\{BINARY}"
Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
"""


def start_install(target: Path, archive: Path, pid: int | None = None, relaunch: bool = True) -> subprocess.Popen:
    """보조 스크립트를 따로 띄움. 부른 쪽은 곧바로 프로그램을 끝내야 함"""
    pid = pid or os.getpid()
    # 묶은 프로그램이 넘겨주는 실행 환경을 새 프로그램이 물려받지 않게 함
    common = {"env": child_env({"PYINSTALLER_RESET_ENVIRONMENT": "1"}), "cwd": tempfile.gettempdir(),
              "stdin": subprocess.DEVNULL, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    if WIN:
        script = archive.with_name("update.ps1")
        script.write_text(windows_script(target, archive, pid), "utf-8-sig")
        return subprocess.Popen(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(script)],
                                creationflags=0x08000000 | 0x00000200, **common)
    script = archive.with_name("update.sh")
    script.write_text(mac_script(target, archive, pid, relaunch), "utf-8")
    return subprocess.Popen(["/bin/sh", str(script)], start_new_session=True, **common)
