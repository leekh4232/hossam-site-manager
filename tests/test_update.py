"""자동 업데이트: 릴리스 해석, 받은 파일 확인, 프로그램 바꿔 끼우기."""
import hashlib
import io
import json
import subprocess
import sys
import urllib.error
import zipfile
from pathlib import Path

import pytest

from hsm import update as U
from hsm.util import HsmError

BASE = f"https://github.com/{U.REPO}/releases/download/v0.2.0/"


def bundle(content=b"new") -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        info = zipfile.ZipInfo(f"{U.BUNDLE}/{U.BINARY}")
        info.external_attr = 0o100755 << 16
        z.writestr(info, content)
    return buf.getvalue()


def answer(tag="v0.2.0", url=BASE + U.ASSET, **more):
    data = {"tag_name": tag, "body": "바뀐 점", "assets": [{"name": U.ASSET, "browser_download_url": url, "size": 3, "digest": "sha256:" + "a" * 64}], **more}
    return lambda _url, _timeout: io.BytesIO(json.dumps(data).encode())


@pytest.fixture(autouse=True)
def files(tmp_path, monkeypatch):
    monkeypatch.setattr(U, "ERROR_FILE", tmp_path / "update-error.txt")
    monkeypatch.setattr(U, "_SKIP_FILE", tmp_path / "update.json")


def test_finds_only_newer_release():
    assert U.find_update("0.1.0", False, answer()).version == "0.2.0"
    assert U.find_update("0.9.0", False, answer("v0.10.0")).version == "0.10.0"
    for current, opener in (("0.2.0", answer()), ("0.3.0", answer()), ("0.1.0", answer(draft=True)), ("0.1.0", answer(prerelease=True)), ("0.1.0", answer("nightly"))):
        assert U.find_update(current, False, opener) is None


def test_skipped_version_shows_only_when_asked():
    U.skip("0.2.0")
    assert U.find_update("0.1.0", False, answer()) is None
    assert U.find_update("0.1.0", True, answer()).version == "0.2.0"
    assert U.find_update("0.1.0", False, answer("v0.3.0")).version == "0.3.0"


def test_no_release_and_network_errors():
    def fail(error):
        def opener(*_):
            raise error
        return opener

    assert U.find_update("0.1.0", False, fail(urllib.error.HTTPError("", 404, "", None, None))) is None
    for error in (urllib.error.HTTPError("", 403, "", None, None), urllib.error.URLError("x")):
        with pytest.raises(HsmError):
            U.find_update("0.1.0", False, fail(error))


def test_takes_only_files_from_own_repo():
    assert U.find_update("0.1.0", False, answer(url="https://example.com/x.zip")).url == ""


def test_download_checks_file():
    good = bundle()

    def get(data, sha=None, size=None, cancelled=False):
        r = U.Release("0.2.0", "", BASE + U.ASSET, size or len(data), sha or hashlib.sha256(data).hexdigest())
        return U.download(r, lambda _: None, lambda: cancelled, lambda *_: io.BytesIO(data))

    assert get(good).read_bytes() == good
    with pytest.raises(HsmError):
        get(good, sha="0" * 64)
    with pytest.raises(HsmError):
        get(good, size=5)
    with pytest.raises(HsmError):
        get(b"not a zip")
    with pytest.raises(HsmError):
        get(good, cancelled=True)


def test_release_file_names_match_build():
    text = (Path(__file__).parent.parent / ".github/workflows/build.yml").read_text("utf-8")
    assert "hossam-site-manager-macos-arm64.zip" in text and "hossam-site-manager-windows-x64.zip" in text


@pytest.mark.skipif(sys.platform != "darwin", reason="맥용 스크립트")
@pytest.mark.parametrize("ok", [True, False])
def test_mac_swap(tmp_path, ok):
    """실행 중인 프로그램이 끝난 뒤 바꾸고, 새 파일이 깨졌으면 원래 것을 남김"""
    app = tmp_path / "It's here" / U.BUNDLE
    (app / "Contents/MacOS").mkdir(parents=True)
    (app / U.BINARY).write_text("old")
    work = tmp_path / "work"
    work.mkdir()
    (work / U.ASSET).write_bytes(bundle() if ok else b"broken")
    running = subprocess.Popen(["sleep", "1"])
    p = U.start_install(app, work / U.ASSET, pid=running.pid, relaunch=False)
    assert (app / U.BINARY).read_text() == "old"
    running.wait()
    assert p.wait(20) == (0 if ok else 1)
    assert (app / U.BINARY).read_text() == ("new" if ok else "old")
    assert ("압축" in U.take_error()) is not ok
    assert U.take_error() == ""
    assert not work.exists() and not Path(f"{app}.old").exists()
