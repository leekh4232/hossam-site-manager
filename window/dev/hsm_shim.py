#!/usr/bin/env python3
"""개발용 hsm. Rust 의 hsm 을 합치기 전에 C++ 창을 지금의 Python 관리자에 붙여 보려고 씀.

인자를 그대로 `python -m hsm` 에 넘김(manager start|stop, autostart on|off). 창에는 HSM_EXE=이 파일 로 알려 줌.
시험할 때는 HOME 과 HSM_DATA_DIR 을 임시 폴더로 바꾸고 config.json 의 port 를 실제로 쓰지 않는 번호로 둠.
창이 새로 부르는 HTTP 경로(autostart_state, open_vscode 등)는 Python 관리자에 없어 실패하는 것이 맞음.
"""
import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT))
# 관리자를 띄울 때 python -m hsm 이 어디서나 hsm 을 찾게 함
os.environ["PYTHONPATH"] = os.pathsep.join(filter(None, [str(ROOT), os.environ.get("PYTHONPATH")]))
sys.argv = ["hsm", *sys.argv[1:]]
from hsm.cli import main  # noqa: E402

raise SystemExit(main())
