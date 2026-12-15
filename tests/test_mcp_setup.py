"""MCP 등록: 대상 찾기, 명령 만들기, 빈칸 경로, 중복, 다른 설정 보존. 실제 사용자 설정은 건드리지 않고 임시 폴더만 씀."""
import json
import os
import shutil
import sys
from pathlib import Path

import pytest

from hsm import mcp_setup
from hsm.mcp_setup import Target

posix = pytest.mark.skipif(sys.platform == "win32", reason="가짜 클라이언트를 셸 스크립트로 만듦")


@pytest.fixture(autouse=True)
def isolated(tmp_path, monkeypatch):
    home = tmp_path / "home"
    home.mkdir()
    monkeypatch.setattr(mcp_setup, "HOME", home)
    monkeypatch.setenv("HOME", str(home))
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(tmp_path / "claude"))
    monkeypatch.setenv("CODEX_HOME", str(tmp_path / "codex"))
    (tmp_path / "claude").mkdir()
    (tmp_path / "codex").mkdir()
    return home


def fake(folder: Path, name: str, body: str = "") -> Path:
    """받은 인자를 한 줄에 하나씩 calls 파일에 적는 가짜 클라이언트"""
    folder.mkdir(parents=True, exist_ok=True)
    path = folder / name
    log = folder / "calls"
    path.write_text(f'#!/bin/sh\nfor a in "$@"; do printf "%s\\n" "$a"; done >> "{log}"\necho --- >> "{log}"\n{body}\n')
    path.chmod(0o755)
    return path


def calls(folder: Path) -> list[list[str]]:
    text = (folder / "calls").read_text() if (folder / "calls").exists() else ""
    return [c.strip("\n").split("\n") for c in text.split("---\n") if c.strip()]


@posix
def test_finds_clients_outside_path_and_marks_missing(monkeypatch, isolated):
    fake(isolated / ".local" / "bin", "claude")
    monkeypatch.setenv("PATH", "/usr/bin:/bin")
    monkeypatch.setattr(mcp_setup, "_common_dirs", lambda: [isolated / ".local" / "bin"])
    targets, path = mcp_setup.detect(login=[])
    assert [(t.key, t.exe, t.current) for t in targets] == [("claude", isolated / ".local" / "bin" / "claude", None), ("codex", None, None)]
    assert str(isolated / ".local" / "bin") in path


@posix
def test_login_shell_path_comes_before_common_dirs(tmp_path, monkeypatch):
    first, second = fake(tmp_path / "a", "codex"), fake(tmp_path / "b", "codex")
    monkeypatch.setenv("PATH", "/usr/bin:/bin")
    path = mcp_setup.search_path(login=[str(first.parent), str(second.parent), str(first.parent)])
    assert path.count(str(first.parent)) == 1
    assert mcp_setup.find("codex", path) == first


def test_server_command_only_for_installed_app(monkeypatch):
    assert mcp_setup.server_command() is None  # 소스로 실행 중
    monkeypatch.setattr(mcp_setup, "FROZEN", True)
    monkeypatch.setattr(sys, "executable", "/Applications/Hossam Site Manager.app/Contents/MacOS/Hossam Site Manager")
    name = "hsm.exe" if sys.platform == "win32" else "hsm"
    assert mcp_setup.server_command() == [str(Path(sys.executable).with_name(name)), "mcp"]


def test_add_commands_keep_spaced_path_as_one_argument():
    command = ["/Applications/Hossam Site Manager.app/Contents/MacOS/hsm", "mcp"]
    claude, codex = Path("/x/claude"), Path("/x/codex")
    t = Target("claude", claude)
    assert mcp_setup.add_commands(t, command, replace=False) == [
        [str(claude), "mcp", "add", "--scope", "user", "hsm", "--", *command]]
    assert mcp_setup.add_commands(t, command, replace=True)[0] == [str(claude), "mcp", "remove", "--scope", "user", "hsm"]
    assert mcp_setup.add_commands(Target("codex", codex), command, replace=True) == [
        [str(codex), "mcp", "add", "hsm", "--", *command]]


def test_reads_claude_registration_from_its_config(tmp_path):
    t = Target("claude", Path("/x/claude"))
    assert mcp_setup.registered(t, []) is None  # 설정 파일 없음
    servers = {"other": {"type": "stdio", "command": "o", "args": []},
               "hsm": {"type": "stdio", "command": "/A B/hsm", "args": ["mcp"], "env": {}}}
    (tmp_path / "claude" / ".claude.json").write_text(json.dumps({"mcpServers": servers}))
    assert mcp_setup.registered(t, []) == ["/A B/hsm", "mcp"]


@posix
def test_reads_codex_registration_through_its_cli(tmp_path):
    bin = tmp_path / "bin"
    none = Target("codex", fake(bin, "codex", "echo \"Error: No MCP server named 'hsm' found.\"; exit 1"))
    assert mcp_setup.registered(none, []) is None
    there = Target("codex", fake(bin, "codex2", """echo '{"name":"hsm","transport":{"type":"stdio","command":"/A B/hsm","args":["mcp"]}}'"""))
    assert mcp_setup.registered(there, []) == ["/A B/hsm", "mcp"]
    broken = Target("codex", fake(bin, "codex3", "echo 'Error: config.toml 를 읽지 못함'; exit 1"))
    with pytest.raises(RuntimeError, match="config.toml"):
        mcp_setup.registered(broken, [])


@posix
def test_register_passes_spaced_path_intact_and_replaces_duplicate(tmp_path):
    bin = tmp_path / "my bin"
    command = [str(tmp_path / "Hossam Site Manager.app" / "hsm"), "mcp"]
    t = Target("claude", fake(bin, "claude"), current=["/old/hsm", "mcp"])
    assert mcp_setup.register(t, command, []) == ""
    assert calls(bin) == [["mcp", "remove", "--scope", "user", "hsm"], ["mcp", "add", "--scope", "user", "hsm", "--", *command]]


@posix
def test_register_reports_first_error_line(tmp_path):
    t = Target("codex", fake(tmp_path / "bin", "codex", "echo; echo 'Error: 권한 없음'; echo 자세히; exit 2"))
    assert mcp_setup.register(t, ["/x/hsm", "mcp"], []) == "Error: 권한 없음"


# 실제 클라이언트로 임시 설정에 등록해 봄. 설치되어 있지 않으면(CI 등) 건너뜀
REAL = {k: shutil.which(k) for k in mcp_setup.LABELS}


@pytest.mark.parametrize("key", list(mcp_setup.LABELS))
def test_real_client_keeps_other_settings(key, tmp_path):
    if not REAL[key]:
        pytest.skip(f"{key} 가 설치되어 있지 않음")
    if key == "claude":
        config = tmp_path / "claude" / ".claude.json"
        config.write_text(json.dumps({"numStartups": 3, "mcpServers": {"other": {"type": "stdio", "command": "o", "args": ["a b"], "env": {}}}}))
    else:
        config = tmp_path / "codex" / "config.toml"
        config.write_text('# 내 주석\nmodel = "gpt-5"   # 줄 끝 주석\n\n[mcp_servers.other]\ncommand = "o"\nargs = ["a b"]\n')
    before = config.read_text()
    path = [str(Path(REAL[key]).parent), *os.environ["PATH"].split(os.pathsep)]
    t = Target(key, Path(REAL[key]))
    command = [str(tmp_path / "Hossam Site Manager.app" / "hsm"), "mcp"]
    assert mcp_setup.register(t, command, path) == ""
    t.current = mcp_setup.registered(t, path)
    assert t.current == command
    assert mcp_setup.register(t, [command[0] + "2", "mcp"], path) == ""  # 같은 이름을 다른 명령으로 바꿈
    assert mcp_setup.registered(t, path) == [command[0] + "2", "mcp"]
    after = config.read_text()
    if key == "claude":
        data = json.loads(after)
        assert data["numStartups"] == 3 and data["mcpServers"]["other"] == json.loads(before)["mcpServers"]["other"]
    else:
        assert after.startswith(before)
