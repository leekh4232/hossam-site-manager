"""tests/test_e2e.py 를 Rust 실행 파일로 돌림. 맥 전용, Caddy·Flask 를 내려받으므로 인터넷이 필요함.

    python3 rust/tests/run_e2e.py rust/target/release/mallang-site-manager

시험 파일은 고치지 않고, 임시 폴더에 복사하며 `python -m hsm` 을 Rust 실행 파일로, 포트를 4690·24911·24912 로 바꿈
(다른 작업이 Python 판 시험에 4590·24801 을 쓸 수 있음). 임시 HOME 을 쓰고, MCP 등록 설정을 실제 프로필에
쓰지 않게 CLAUDE_CONFIG_DIR·CODEX_HOME 을 지움. 트레이는 HSM_NO_TRAY=1 로 끔. pytest 는 임시 venv 에 설치함.
"""
import os
import subprocess
import sys
import tempfile
from pathlib import Path

HSM = Path(sys.argv[1]).resolve()
REPO = Path(__file__).resolve().parents[2]
work = Path(tempfile.mkdtemp(prefix="hsm-e2e-")).resolve()

text = (REPO / "tests/test_e2e.py").read_text()
for old, new in [
    ('[sys.executable, "-m", "hsm", *args]', f'[{str(HSM)!r}, *args]'),
    ('[sys.executable, "-m", "hsm", "mcp"]', f'[{str(HSM)!r}, "mcp"]'),
    ("PORT = 4590", "PORT = 4690"),
    ("24801", "24911"),
    ("24802", "24912"),
    ("== 18", "== 26"),  # 인증서 도구 8개는 Rust 판에만 있음
]:
    assert old in text, old
    text = text.replace(old, new)
(work / "test_e2e_rust.py").write_text(text)

venv = work / "venv"
subprocess.run([sys.executable, "-m", "venv", str(venv)], check=True)
subprocess.run([str(venv / "bin/pip"), "install", "-q", "pytest"], check=True)
(work / "home").mkdir()
env = {k: v for k, v in os.environ.items() if k not in ("CLAUDE_CONFIG_DIR", "CODEX_HOME")}
env |= {"HOME": str(work / "home"), "HSM_NO_TRAY": "1", "TMPDIR": str(work) + "/"}
r = subprocess.run([str(venv / "bin/python"), "-m", "pytest", "-v", "-p", "no:cacheprovider", "test_e2e_rust.py"], cwd=work, env=env)
print("시험 폴더:", work)
sys.exit(r.returncode)
