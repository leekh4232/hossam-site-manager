//! 명령으로 쓰는 기능을 한 번씩 실제로 돌려 봄. 맥과 Windows 에서 돎. Caddy 를 내려받으므로 인터넷이 필요함.

mod common;

use std::process::Command;
use std::time::Duration;

use common::*;
use serde_json::{Value, json};

fn site(e: &Env, id: &str) -> Value {
    e.hsm(&["list"])["sites"].as_array().unwrap().iter().find(|s| s["id"] == id).cloned().unwrap_or_default()
}

/// 큰 본문을 보내고 상태 번호를 받음. 다 읽지 않고 끊는 답을 직접 읽으면 Windows 에서 버려지므로 curl 을 씀
fn post(e: &Env, port: u16, size: usize) -> String {
    e.put("body", &"x".repeat(size));
    let null = if WIN { "NUL" } else { "/dev/null" };
    let out = Command::new("curl").args(["-s", "--max-time", "10", "-o", null, "-w", "%{http_code}", "--data-binary", &format!("@{}", e.path("body")), &format!("http://127.0.0.1:{port}/")]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// 인증서를 믿는지 확인하며 엶
fn https(ca: &str, host: &str, port: u16) -> String {
    let null = if WIN { "--ssl-no-revoke" } else { "-s" };
    let out = Command::new("curl").args(["-s", null, "--max-time", "10", "--cacert", ca, "--resolve", &format!("{host}:{port}:127.0.0.1"), &format!("https://{host}:{port}/")]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

const APP: &str = "require('http').createServer((q, r) => {
  if (q.url === '/slow') return setTimeout(() => r.end('SLOW'), 3000);
  if (q.url === '/pid') return r.end('PID=' + process.pid + '.');
  let n = 0;
  q.on('data', d => n += d.length).on('end', () => r.end('APP ' + n + ' ' + process.env.NAME + ' ' + process.env.DATA_DIR));
}).listen(process.env.PORT, process.env.HOST);";

#[test]
fn site_commands() {
    let _one = alone();
    let e = Env::new("features", true, json!({}));
    e.put("web/index.html", "WEB");
    e.put("web/pub/index.html", "PUB");
    e.put("app/server.js", APP);
    let (web, app) = (port(), port());
    assert!(e.hsm(&["help"]).as_str().unwrap().contains("mallang-site-manager update"));
    e.hsm(&["manager", "start"]);
    e.hsm(&["add", "web", "kind=static", &format!("dir={}", e.path("web")), &format!("port={web}")]);
    e.hsm(&["add", "app", "kind=express", &format!("dir={}", e.path("app")), &format!("port={app}")]);
    until("앱이 답함", || get(app, "/").1.contains("APP 0"));

    // 설정 바꾸기: 포트, 공개 폴더, 환경 변수(JSON), 데이터 폴더
    let moved = port();
    e.hsm(&["update", "web", &format!("port={moved}"), "root=pub"]);
    until("바꾼 포트와 공개 폴더", || get(moved, "/").1.contains("PUB"));
    assert_eq!(get(web, "/").0, 0);
    e.hsm(&["update", "app", r#"vars={"NAME":"가 \"나\""}"#, "dataDir=store"]);
    until("환경 변수와 데이터 폴더", || {
        let text = get(app, "/").1;
        text.contains("가 \"나\"") && text.contains("store")
    });

    // 요청 크기와 동시 요청 제한
    e.hsm(&["update", "app", "maxBodyMB=1", "maxConcurrent=1"]);
    assert_eq!((post(&e, app, 1000), post(&e, app, 2 * 1024 * 1024)), ("200".into(), "413".into()));
    let slow = std::thread::spawn(move || get(app, "/slow"));
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(get(app, "/").0, 503);
    assert!(slow.join().unwrap().1.contains("SLOW"));
    until("다시 받음", || get(app, "/").0 == 200);

    // 관리자가 강제로 끝나면 남은 앱을 다음에 정리함
    let pid = |text: &str| text.split("PID=").nth(1).map(|t| t.split('.').next().unwrap().to_string()).unwrap_or_default();
    let old = pid(&get(app, "/pid").1);
    assert!(!old.is_empty());
    let port = serde_json::from_str::<Value>(&e.read("data/config.json")).unwrap()["port"].to_string();
    kill_owner(&port);
    until("관리자가 꺼짐", || !up(&e));
    e.hsm(&["manager", "start"]);
    until("다시 답함", || get(app, "/pid").0 == 200);
    assert_ne!(pid(&get(app, "/pid").1), old);
    assert!(!alive(&old), "옛 앱이 남음: {old}");

    // 다른 기기 접속과 공유 주소. 방화벽 창이 뜰 수 있어 CI 에서만 봄
    assert!(e.fails(&["share", "web"]).contains("다른 기기 접속"));
    if on_actions() {
        e.hsm(&["update", "web", "lan=true"]);
        let url = e.hsm(&["share", "web"])["url"].as_str().unwrap().to_string();
        assert!(url.contains(&moved.to_string()) && !url.contains("localhost") && !url.contains("127.0.0.1"), "{url}");
        until("네트워크 주소로 열림", || String::from_utf8_lossy(&Command::new("curl").args(["-s", "--max-time", "5", &url]).output().unwrap().stdout).contains("PUB"));
    }

    // 등록 삭제: 로그와 설치한 것은 지우고 사이트 폴더는 둠
    assert!(e.at("data/logs/app").exists());
    e.hsm(&["remove", "app"]);
    assert_eq!((get(app, "/").0, site(&e, "app")), (0, Value::Null));
    assert!(!e.at("data/logs/app/app.log").exists() && !e.at("data/envs/app").exists());
    assert_eq!(e.read("data/logs/app/access.log"), "");
    assert!(e.at("app/server.js").exists());

    // 같은 이름으로 다시 추가해도 접속 기록이 보이고, 남은 빈 폴더는 다시 켤 때 지워짐
    e.hsm(&["add", "app", "kind=static", &format!("dir={}", e.path("web")), &format!("port={app}")]);
    until("다시 추가한 사이트의 접속 기록", || {
        get(app, "/again");
        e.hsm(&["logs", "app", "kind=access"]).to_string().contains("/again")
    });
    e.hsm(&["remove", "app"]);
    e.hsm(&["manager", "stop"]);
    e.hsm(&["manager", "start"]);
    until("빈 로그 폴더를 지움", || !e.at("data/logs/app").exists());
}

fn kill_owner(port: &str) {
    if WIN {
        let out = Command::new("netstat").args(["-ano", "-p", "tcp"]).output().unwrap();
        let out = String::from_utf8_lossy(&out.stdout).into_owned();
        let pid = out.lines().find(|l| l.contains(&format!("127.0.0.1:{port} ")) && l.contains("LISTENING")).and_then(|l| l.split_whitespace().last()).unwrap();
        assert!(Command::new("taskkill").args(["/F", "/PID", pid]).status().unwrap().success());
    } else {
        let out = Command::new("lsof").args(["-t", "-a", "-sTCP:LISTEN", &format!("-iTCP@127.0.0.1:{port}")]).output().unwrap();
        let pid = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert!(!pid.is_empty() && !pid.contains('\n'), "{pid}");
        assert!(Command::new("kill").args(["-9", &pid]).status().unwrap().success());
    }
}

fn alive(pid: &str) -> bool {
    if WIN {
        let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&format!(" {pid} "))
    } else {
        Command::new("kill").args(["-0", pid]).stderr(std::process::Stdio::null()).status().unwrap().success()
    }
}

#[test]
fn apache_and_certificates() {
    let _one = alone();
    let (e, main) = with_apache("httpd", true);
    let ssl = if WIN { "modules" } else { "libexec/apache2" };
    e.put("httpd.conf", &format!("{}#LoadModule ssl_module {ssl}/mod_ssl.so\n", e.read("httpd.conf")));
    e.put("docs/first.html", "FIRST");
    e.put("docs/sub/a.txt", "A");
    e.put("docs/.htaccess", "Header set X-Ht yes\n");
    e.put("shop/index.html", "SHOP");
    e.hsm(&["manager", "start"]);
    e.hsm(&["apache_control", "action=start"]);

    // 서버 설정
    let moved = port();
    let docs = e.path("docs");
    let set = ["apache_settings", &format!("listen=[\"127.0.0.1:{moved}\"]"), "serverName=hsm.test", "serverAdmin=me@hsm.test", &format!("documentRoot={docs}"), "directoryIndex=first.html index.html", "htaccess=true", "indexes=true"];
    let now = e.hsm(&set)["settings"].clone();
    assert_eq!((&now["serverName"], &now["serverAdmin"], &now["directoryIndex"], &now["htaccess"], &now["indexes"]), (&json!("hsm.test"), &json!("me@hsm.test"), &json!("first.html index.html"), &json!(true), &json!(true)));
    until("바꾼 서버 설정", || {
        let r = get(moved, "/").1;
        r.contains("FIRST") && r.contains("X-Ht: yes")
    });
    assert!(get(moved, "/sub/").1.contains("a.txt"));
    e.hsm(&["apache_settings", "htaccess=false", "indexes=false"]);
    until("끈 설정", || get(moved, "/sub/").0 == 403 && !get(moved, "/").1.contains("X-Ht"));
    assert_eq!(get(main, "/").0, 0);

    // 모듈과 HTTPS 가상 호스트
    e.hsm(&["ca_create", "name=test-ca", &format!("dir={}", e.path("certs"))]);
    let ca = e.path("certs/test-ca.crt");
    e.hsm(&["cert_issue", &format!("ca={ca}"), "name=shop", &format!("dir={}", e.path("certs")), r#"hosts=["shop.localhost","localhost","127.0.0.1"]"#, "days=10"]);
    let (cert, key, port_no) = (e.path("certs/shop.crt"), e.path("certs/shop.key"), port());
    let vhost = ["vhost", "name=shop.localhost", &format!("root={}", e.path("shop")), &format!("port={port_no}"), &format!("cert={cert}"), &format!("key={key}")];
    assert!(e.fails(&vhost).contains("ssl_module"));
    e.hsm(&["apache_module", "name=ssl_module", "on=true"]);
    e.hsm(&vhost);
    until("HTTPS 가상 호스트", || https(&ca, "shop.localhost", port_no).contains("SHOP"));
    let list = e.hsm(&["apache"])["vhosts"].clone();
    let id = list.as_array().unwrap().iter().find(|v| v["name"] == "shop.localhost").unwrap()["id"].as_str().unwrap().to_string();
    e.hsm(&["vhost_remove", &format!("id={id}")]);
    until("지운 가상 호스트", || !https(&ca, "shop.localhost", port_no).contains("SHOP"));
    assert!(e.at("shop/index.html").exists());
    e.hsm(&["apache_module", "name=ssl_module", "on=false"]);
    assert_eq!(get(moved, "/").0, 200);

    // 사이트의 HTTPS 와 만료가 가까운 인증서의 경고
    e.put("web/index.html", "WEB");
    let web = port();
    e.hsm(&["add", "web", "kind=static", &format!("dir={}", e.path("web")), &format!("port={web}")]);
    let ca_port = port();
    e.hsm(&["update", "web", &format!("tls={}", json!({"cert": cert, "key": key})), &format!("ca={}", json!({"cert": ca, "port": ca_port}))]);
    until("HTTPS 사이트", || https(&ca, "localhost", web).contains("WEB"));
    let warned = site(&e, "web")["warnings"].to_string();
    assert!(warned.contains("뒤 만료됨"), "{warned}");
    e.hsm(&["cert_apply", "web", "cert=null"]);
    until("HTTPS 를 끈 사이트", || get(web, "/").1.contains("WEB"));
}
