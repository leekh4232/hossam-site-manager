"""폴더를 보고 사이트 설정을 짐작함."""
import json

import pytest

from hsm.detect import guess


def made(root, files):
    for name, text in files.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text, encoding="utf-8")
    got = guess(str(root), set())
    return got["kind"], got.get("entry") or got.get("root")


EXPRESS = {"dependencies": {"express": "^5"}}


@pytest.mark.parametrize("files, want", [
    ({"index.html": ""}, ("static", ".")),
    ({"public/index.html": "", "index.html": ""}, ("static", None)),
    ({}, ("static", None)),
    ({"wsgi.py": "from shop import create_app\napp = create_app()", "app.py": "app = Flask(__name__)"}, ("flask", "wsgi:app")),
    ({"blog/__init__.py": "import flask\nweb: flask.Flask = flask.Flask(__name__)"}, ("flask", "blog:web")),
    ({"requirements.txt": "Flask==3.1\n", "x.py": "def make():\n    app = Flask(__name__)"}, ("flask", None)),
    ({"requirements.txt": "flask-login\n"}, ("static", None)),
    ({"package.json": json.dumps({**EXPRESS, "scripts": {"start": "node --watch ./src/main.mjs"}}), "src/main.mjs": "", "app.js": ""}, ("express", "src/main.mjs")),
    ({"package.json": json.dumps({**EXPRESS, "main": "bin/www"}), "bin/www.js": ""}, ("express", "bin/www.js")),
    ({"package.json": json.dumps(EXPRESS)}, ("express", None)),
    # Tailwind 처럼 화면만 만드는 package.json 은 Express 가 아님
    ({"package.json": json.dumps({"devDependencies": {"tailwindcss": "4"}}), "app.py": "app = Flask(__name__)"}, ("flask", "app:app")),
    ({"package.json": "{broken", "index.html": ""}, ("static", ".")),
    ({"package.json": "[]"}, ("static", None)),
])
def test_kind_and_entry(tmp_path, files, want):
    assert made(tmp_path, files) == want


@pytest.mark.parametrize("folder, taken, want", [
    ("My Shop_2", set(), "my-shop-2"), ("한글", {"site"}, "site-2"), ("[015] 실습", set(), "015"), ("a" * 50, {"a" * 28}, "a" * 28 + "-2"),
])
def test_name(tmp_path, folder, taken, want):
    (tmp_path / folder).mkdir()
    assert guess(str(tmp_path / folder), taken)["id"] == want


def test_php(tmp_path):
    (tmp_path / "public").mkdir()
    (tmp_path / "public/index.php").touch()
    s = guess(str(tmp_path), set())
    assert (s["kind"], s["root"]) == ("php", "public")
