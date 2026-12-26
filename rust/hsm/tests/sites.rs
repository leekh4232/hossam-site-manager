//! 사이트를 바꾸다 실패했을 때와 Apache 를 함께 쓰는 사이트를 실제로 띄워 확인함. 맥과 Windows 에서 돎.
//! Caddy 를 내려받으므로 인터넷이 필요함.

mod common;

use std::net::TcpListener;

use common::*;
use serde_json::{Value, json};

fn site(e: &Env, id: &str) -> Value {
    let list = e.hsm(&["list"]);
    list["sites"].as_array().unwrap().iter().find(|s| s["id"] == id).cloned().unwrap_or_default()
}

fn inner_port(e: &Env, id: &str) -> u16 {
    let saved: Value = serde_json::from_str(&e.read("data/sites.json")).unwrap();
    saved.as_array().unwrap().iter().find(|s| s["id"] == id).unwrap()["innerPort"].as_u64().unwrap() as u16
}

/// 대괄호가 든 폴더, 환경 변수의 역슬래시, 커진 로그, 틀린 줄이 든 사용자의 설정
#[test]
fn apache_sites() {
    let _one = alone();
    let (e, main) = with_apache("apache", true);
    let (php, vhost) = (port(), port());
    e.put("[01] 수업/php/index.html", "PHP-FOLDER");
    e.put("[01] 수업/php/.htaccess", "Header set X-Share \"%{SHARE}e\"\nHeader set X-Tail \"%{TAIL}e\"\n");
    e.put("[01] 수업/vhost/index.html", "VHOST-FOLDER");
    e.hsm(&["manager", "start"]);
    e.hsm(&["apache_control", "action=start"]);

    let args = ["vhost", "name=v.localhost", &format!("root={}", e.path("[01] 수업/vhost")), &format!("port={vhost}")];
    e.hsm(&args);
    until("대괄호 폴더의 가상 호스트", || get(vhost, "/").1.contains("VHOST-FOLDER"));
    let vars = json!({"SHARE": r"\\server\share", "TAIL": r"C:\data\"});
    e.hsm(&["add", "php", "kind=php", &format!("dir={}", e.path("[01] 수업/php")), &format!("port={php}"), &format!("vars={vars}")]);
    until("대괄호 폴더의 PHP 사이트", || get(php, "/").1.contains("PHP-FOLDER"));
    let answer = get(php, "/").1;
    assert!(answer.contains("X-Share: \\\\server\\share\r\n") && answer.contains("X-Tail: C:\\data\\\r\n"), "{answer}");

    // 설정을 바꾸지 않아도 커진 로그를 넘기고, Apache 는 새 파일에 씀
    e.put("data/logs/php/app.log", &"x".repeat(5 * 1024 * 1024 + 1));
    until("로그가 넘어감", || e.at("data/logs/php/app.log.1").exists());
    until("새 로그에 씀", || {
        get(inner_port(&e, "php"), "/.env");
        e.read("data/logs/php/app.log").contains(".env")
    });

    // 사용자가 적다 만 설정으로 다시 읽히면 Apache 가 꺼지므로 신호를 보내지 않음
    let good = e.read("httpd.conf");
    e.put("httpd.conf", &format!("{good}NoSuchDirective on\n"));
    assert!(e.fails(&["restart", "php"]).contains("NoSuchDirective"));
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert_eq!((get(main, "/").0, get(vhost, "/").0), (200, 200));
    e.put("httpd.conf", &good);
    e.hsm(&["restart", "php"]);
    until("고친 뒤 다시 열림", || get(php, "/").0 == 200);
}

/// 저장하지 못하면 사이트도 그대로 두고, Apache 가 없어져도 다른 사이트는 다룸
#[test]
fn failed_change_leaves_sites_alone() {
    let _one = alone();
    let (e, _) = with_apache("change", true);
    e.put("web/index.html", "WEB");
    e.put("php/index.html", "PHP");
    e.put("app/server.js", "require('http').createServer((q, r) => r.end('APP')).listen(process.env.PORT, process.env.HOST);");
    let web = port();
    e.hsm(&["manager", "start"]);
    let dir = |d: &str| format!("dir={}", e.path(d));
    e.hsm(&["add", "web", "kind=static", &dir("web"), &format!("port={web}")]);
    // Apache 를 켜지 않아 등록은 되지만 「문제 있음」이라 실패로 끝남
    e.run(&["add", "php", "kind=php", &dir("php")]);
    assert_eq!(site(&e, "php")["state"], "error");

    // 앱이 안쪽 포트로 맨 먼저 고를 번호
    let app = (23000..24000).find(|p| *p != inner_port(&e, "php") && ["127.0.0.1", "0.0.0.0"].iter().all(|h| TcpListener::bind((*h, *p)).is_ok())).unwrap();
    e.hsm(&["add", "app", "kind=express", &dir("app"), &format!("port={app}")]);
    until("안쪽 포트 범위의 번호를 쓰는 앱", || get(app, "/").1.contains("APP"));
    let inner = inner_port(&e, "app");
    assert_ne!(inner, app);
    e.hsm(&["stop", "app"]);
    e.hsm(&["update", "app", &format!("port={inner}")]);
    e.hsm(&["start", "app"]);
    until("자기 안쪽 포트를 접속 포트로 바꾼 앱", || get(inner, "/").1.contains("APP") && inner_port(&e, "app") != inner);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |m| std::fs::set_permissions(e.at("data"), std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o500);
        e.fails(&["stop", "web"]);
        e.fails(&["update", "web", &format!("port={}", port())]);
        let (answer, state) = (get(web, "/").0, site(&e, "web")["state"].clone());
        mode(0o700);
        assert_eq!((answer, state), (200, json!("running")));
    }

    let mut config: Value = serde_json::from_str(&e.read("data/config.json")).unwrap();
    config["httpd"] = json!("/no/httpd");
    config["httpdConf"] = json!(e.path("no.conf"));
    e.put("data/config.json", &config.to_string());
    std::fs::remove_file(e.at("data/apache/hsm-sites.conf")).unwrap();
    e.hsm(&["stop", "web"]);
    assert_eq!(get(web, "/").0, 0);
    e.hsm(&["start", "web"]);
    assert_eq!(get(web, "/").0, 200);
    e.hsm(&["add", "web2", "kind=static", &dir("web")]);
    e.hsm(&["stop", "php"]);
    let why = e.fails(&["start", "php"]);
    assert!(why.contains("/no/httpd") || why.contains("no.conf"), "{why}");
    e.hsm(&["remove", "php"]);
    assert_eq!(site(&e, "php"), Value::Null);
}

/// 한글 주석이 든 요구 파일과 이모지를 출력하는 앱. Windows 의 파이썬은 기본 인코딩이 UTF-8 이 아님(Q7 Q8)
#[test]
fn flask_speaks_utf8() {
    let _one = alone();
    let e = Env::new("flask", true, json!({}));
    e.put("A&B%20 앱/requirements.txt", "# 한글 주석: 웹 서버\nflask\n");
    e.put("A&B%20 앱/wsgi.py", "from flask import Flask\napp = Flask(__name__)\nprint('한글 로그 🚀', flush=True)\n\n@app.get('/')\ndef home():\n    print('요청 ✅', flush=True)\n    return 'FLASK'\n");
    let web = port();
    e.hsm(&["manager", "start"]);
    e.hsm(&["add", "fl", "kind=flask", &format!("dir={}", e.path("A&B%20 앱")), &format!("port={web}")]);
    until("설치가 끝남", || {
        let s = site(&e, "fl");
        assert_ne!(s["state"], "error", "{s}\n{}", e.read("data/logs/fl/app.log"));
        s["state"] == "running"
    });
    assert!(get(web, "/").1.contains("FLASK"));
    let log = e.read("data/logs/fl/app.log");
    assert!(log.contains("한글 로그 🚀") && log.contains("요청 ✅"), "{log}");
}

/// 꺼 둔 사이에 다른 프로그램이 안쪽 포트를 가져가도 다시 켜면 열림(S44)
#[test]
fn taken_inner_port_is_replaced() {
    let _one = alone();
    let e = Env::new("taken", true, json!({}));
    e.put("app/server.js", "require('http').createServer((q, r) => r.end('APP')).listen(process.env.PORT, process.env.HOST);");
    let web = port();
    let opens = || until("앱이 답함", || get(web, "/").1.contains("APP"));
    e.hsm(&["manager", "start"]);
    e.hsm(&["add", "app", "kind=express", &format!("dir={}", e.path("app")), &format!("port={web}")]);
    opens();
    let first = inner_port(&e, "app");
    e.hsm(&["restart", "app"]);
    opens();
    assert_eq!(inner_port(&e, "app"), first);

    e.hsm(&["stop", "app"]);
    let _first = TcpListener::bind(("127.0.0.1", first)).unwrap();
    e.hsm(&["start", "app"]);
    opens();
    let second = inner_port(&e, "app");
    assert_ne!(second, first);

    e.hsm(&["manager", "stop"]);
    let _second = TcpListener::bind(("127.0.0.1", second)).unwrap();
    e.hsm(&["manager", "start"]);
    opens();
    assert!(![first, second].contains(&inner_port(&e, "app")));
}

/// 느린 컴퓨터에서 Caddy 가 15초를 넘겨 떠도 사이트가 열림
#[cfg(unix)]
#[test]
fn late_caddy_still_serves() {
    use std::os::unix::fs::PermissionsExt;
    let _one = alone();
    let e = Env::new("late", true, json!({}));
    let web = port();
    e.put("web/index.html", "WEB");
    e.hsm(&["manager", "start"]);
    e.hsm(&["add", "web", "kind=static", &format!("dir={}", e.path("web")), &format!("port={web}")]);
    until("사이트가 열림", || get(web, "/").0 == 200);
    e.hsm(&["manager", "stop"]);

    let exe = std::fs::read_dir(e.at("data/bin")).unwrap().flatten().map(|f| f.path()).find(|p| p.to_string_lossy().contains("caddy-")).unwrap();
    let real = e.at("data/bin/real");
    std::fs::rename(&exe, &real).unwrap();
    std::fs::write(&exe, format!("#!/bin/sh\nsleep 20\nexec '{}' \"$@\"\n", real.display())).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    e.hsm(&["manager", "start"]);
    until("늦은 까닭이 보임", || site(&e, "web").to_string().contains("15초"));
    until("늦게라도 열림", || get(web, "/").0 == 200);
    assert!(!site(&e, "web").to_string().contains("15초"));
}
