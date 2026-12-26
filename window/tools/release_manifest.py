"""릴리스에 함께 올리는 목록 파일 latest.json 을 만듦. 앱의 업데이트 확인(rust/hsm/src/update.rs)이 이 파일만 읽음.

python3 window/tools/release_manifest.py <vX.Y.Z> <zip 이 있는 폴더> <바뀐 점이 든 파일>
"""
import hashlib
import json
import pathlib
import re
import sys

tag, folder, notes = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
    sys.exit(f"태그가 vX.Y.Z 꼴이 아님: {tag}")
files = []
for path in sorted(folder.glob("hossam-site-manager-*.zip")):
    with path.open("rb") as f:
        files.append({"name": path.name, "size": path.stat().st_size, "sha256": hashlib.file_digest(f, "sha256").hexdigest()})
if not files:
    sys.exit(f"zip 이 없음: {folder}")
text = json.dumps({"version": tag[1:], "notes": notes.read_text(encoding="utf-8").strip(), "files": files}, ensure_ascii=False, indent=2)
(folder / "latest.json").write_text(text + "\n", encoding="utf-8")
print(text)
