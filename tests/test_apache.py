"""따로 만든 설정과 포트로 설치된 Apache 를 실제로 띄워 확인함. 사용자의 Apache 설정은 건드리지 않음."""
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

from hsm.httpdconf import Conf
from tests.test_e2e import Env, fetch, until

HTTPD = Path("/opt/homebrew/opt/httpd/bin/httpd")
PHP = sorted(Path("/opt/homebrew/opt").glob("php*/lib/httpd/modules/libphp.so"))
PORT, WEB, VHOST, SITE = 4591, 4592, 4593, 4594


def test_conf_edit_keeps_the_rest():
    text = '# 주석\nListen 80\nListen 81\n<IfModule dir_module>\n    DirectoryIndex a.html \\\n        b.html\n</IfModule>\n<VirtualHost *:80>\n  ServerName a.test\n</VirtualHost>\n'
    c = Conf(text)
    assert c.text() == text
    assert c.get("directoryindex") == ["a.html", "b.html"]
    c.set("Listen", "8080")
    c.set("ServerName", "b.test", c.find("VirtualHost")[0])
    c.set("ServerAlias", "c.test", c.find("VirtualHost")[0])
    assert c.text() == text.replace("Listen 80\nListen 81\n", "Listen 8080\n").replace("  ServerName a.test\n", "  ServerName b.test\n    ServerAlias c.test\n")


@pytest.fixture(scope="module")
def e(tmp_path_factory):
    if sys.platform != "darwin" or not HTTPD.exists() or not PHP:
        pytest.skip("Homebrew 의 Apache 와 PHP 가 필요함")
    e = Env(tmp_path_factory.mktemp("apache").resolve())
    for d in ("www", "shop", "blog/public", "php.d"):
        (e.root / d).mkdir(parents=True)
    e.put("www/index.html", "main")
    e.put("shop/index.php", "<?php echo 'shop', ini_get('memory_limit'), extension_loaded('Zend OPcache') ? 'Y' : 'N';")
    e.put("blog/public/index.php", "<?php echo $_SERVER['APP_NAME'] ?? '', $_SERVER['REMOTE_ADDR'];")
    e.put("blog/public/.htpasswd", "x")
    modules = "/opt/homebrew/opt/httpd/lib/httpd/modules"
    loads = "\n".join(f"LoadModule {m}_module {modules}/mod_{m}.so" for m in ("mpm_prefork", "unixd", "authz_core", "authz_host", "dir", "mime", "log_config", "setenvif", "env"))
    e.put("httpd.conf", f"""ServerRoot "{e.root}"
PidFile "{e.root}/httpd.pid"
{loads}
#LoadModule rewrite_module {modules}/mod_rewrite.so
Listen 127.0.0.1:{WEB}
ServerName localhost
DocumentRoot "{e.root}/www"
ErrorLog "{e.root}/error.log"
PHPIniDir "{e.root}"
<Directory "{e.root}/www">
    Require all granted
</Directory>
""")
    e.put("php.ini", "display_errors = On\n")
    e.put("data/config.json", json.dumps({"port": PORT, "httpd": str(HTTPD), "httpdConf": str(e.root / "httpd.conf")}))
    e.env["PHP_INI_SCAN_DIR"] = str(e.root / "php.d")
    e.hsm("manager", "start")
    yield e
    e.run("apache_control", "action=stop")
    e.run("manager", "stop")


def test_apache(e):
    # 연결 전에는 PHPIniDir 를 아는 모듈이 없어 검사에 걸림. 문제를 그대로 보여 줌
    assert "PHPIniDir" in e.hsm("apache")["problem"]
    e.hsm("php_connect", f"module={PHP[0]}")
    a = e.hsm("apache")
    assert a["problem"] is None and a["php"]["module"] and not a["running"]
    assert e.hsm("apache_control", "action=start")["running"]
    assert fetch(f"http://127.0.0.1:{WEB}/") == (200, "main")

    # 설정과 모듈. 잘못된 값은 파일을 바꾸지 않음
    before = (e.root / "httpd.conf").read_text()
    e.hsm("apache_module", "name=rewrite_module", "on=true")
    assert e.hsm("apache_settings", "directoryIndex=index.php index.html", "indexes=true")["settings"]["indexes"]
    assert "#LoadModule rewrite" not in (e.root / "httpd.conf").read_text() != before
    e.fails("apache_settings", 'listen=["abc"]')
    e.fails("apache_settings", "documentRoot=/no/such")

    # 가상 호스트를 원래 포트에 더해도 원래 사이트가 그대로 열림
    v = e.hsm("vhost", "name=shop.localhost", f"root={e.root}/shop", f"port={WEB}")["vhosts"]
    assert [x["name"] for x in v] == ["shop.localhost"] and v[0]["managed"] and v[0]["htaccess"]
    assert fetch(f"http://127.0.0.1:{WEB}/", headers={"Host": "shop.localhost"})[1].startswith("shop128M")
    listed = e.hsm("list")["apache"]
    assert listed["running"] and listed["vhosts"] == v
    assert fetch(f"http://127.0.0.1:{WEB}/", headers={"Host": "other.test"}) == (200, "main")
    assert "같은 이름" in e.fails("vhost", "name=shop.localhost", f"root={e.root}/shop", f"port={WEB}")
    v = e.hsm("vhost", f"id={v[0]['id']}", "name=shop.localhost", f"root={e.root}/shop", f"port={VHOST}", "htaccess=false")["vhosts"]
    assert fetch(f"http://127.0.0.1:{VHOST}/")[1].startswith("shop") and not v[0]["htaccess"]

    # PHP 설정과 확장. 쓰는 곳이 시험 폴더 안이 아니면 사용자의 PHP 를 바꾸게 되므로 먼저 확인
    assert a["php"]["writes"] == str(e.root / "php.d/zz-hsm.ini")
    e.hsm("php_settings", "memory_limit=300M")
    until(lambda: fetch(f"http://127.0.0.1:{VHOST}/")[1].startswith("shop300M"))
    assert "쓸 수 없는 값" in e.fails("php_settings", "memory_limit=many")
    if any(x["name"] == "opcache" and not x["builtin"] for x in a["php"]["extensions"]):  # 8.5 부터는 PHP 에 들어 있음
        assert [x["on"] for x in e.hsm("php_extension", "name=opcache", "action=enable")["extensions"] if x["name"] == "opcache"] == [True]
        until(lambda: fetch(f"http://127.0.0.1:{VHOST}/")[1] == "shop300MY")
        e.hsm("php_extension", "name=opcache", "action=disable")
        until(lambda: fetch(f"http://127.0.0.1:{VHOST}/")[1] == "shop300MN")

    # PHP 사이트: Caddy 가 앞에서 받아 Apache 로 넘김
    e.hsm("add", "blog", "kind=php", f"dir={e.root}/blog", f"port={SITE}", 'vars={"APP_NAME":"hi "}')
    until(lambda: fetch(f"http://127.0.0.1:{SITE}/") == (200, "hi 127.0.0.1"), 60)
    assert e.site("blog")["state"] == "running"
    assert fetch(f"http://127.0.0.1:{SITE}/.htpasswd")[0] == 403
    e.hsm("stop", "blog")
    assert fetch(f"http://127.0.0.1:{SITE}/")[0] == 0
    e.hsm("start", "blog")
    until(lambda: fetch(f"http://127.0.0.1:{SITE}/")[0] == 200)
    e.hsm("apache_control", "action=stop")
    assert not e.hsm("list")["apache"]["running"]
    assert "꺼져 있음" in e.site("blog")["message"]
    e.hsm("remove", "blog")

    e.hsm("vhost_remove", v[0]["id"])
    assert e.hsm("apache")["vhosts"] == [] and str(VHOST) not in (e.data / "apache/hsm-vhosts.conf").read_text()
