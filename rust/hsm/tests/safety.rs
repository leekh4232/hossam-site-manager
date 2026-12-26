//! 숨긴 파일, 남은 PID 파일, 깨진 자료 파일을 실제로 띄워 확인함. 맥과 Windows 에서 돎.
//! Caddy 를 내려받으므로 인터넷이 필요함.

mod common;

use common::*;
use serde_json::{Value, json};

const SECRET: &str = "HSM-SECRET";
const OPEN: &str = "HSM-OPEN";

/// 공개 폴더 하나. 숨겨야 할 파일에는 SECRET, 열려야 할 파일에는 OPEN 이 들어 있음
fn site_files(e: &Env, dir: &str) {
    for f in [".env", ".env.local", ".git/config", ".vscode/sftp.json", ".DS_Store", ".well-known/.env", "sub/.env", "sub/.git/config"] {
        e.put(&format!("{dir}/{f}"), SECRET);
    }
    for f in OPENED {
        e.put(&format!("{dir}/{}", f.trim_start_matches('/').replace("%20", " ").replace("%7E", "~")), OPEN);
    }
}

const OPENED: &[&str] = &["/index.html", "/a.env.txt", "/env", "/git/config", "/sub/v1.2..3.txt", "/my%20file.txt", "/notes%7E.txt", "/.well-known/acme.txt", "/sub/.well-known/x.txt"];

/// 어느 사이트에서도 열리면 안 되는 주소
const HIDDEN: &[&str] = &[
    "/.env", "/.ENV", "/.Env.Local", "/.git/config", "/.GIT/config", "/.Git/CONFIG", "/sub/.ENV", "/sub/.GIT/config", "/.well-known/.ENV", "/.ds_store",
    // 인코딩
    "/%2eenv", "/%2E%65NV", "/.%47IT/config", "/%252eenv", "/%252e%2567it/config", "/.GIT%2fconfig", "/sub%2f.ENV",
    // 폴더 오르내리기와 겹친 구분자
    "/sub/../.ENV", "/sub/%2e%2e/.GIT/config", "//.ENV", "/./.GIT//config", "/index.html/../.ENV",
    // 끝의 점, 공백, 구분자
    "/.ENV/", "/.ENV.", "/.ENV%20", "/.ENV..%20", "/.GIT./config", "/.GIT%20/config", "/.GIT/config.",
    // Windows: 역슬래시, 대체 데이터 스트림, 짧은 이름
    "/.GIT%5cconfig", "/sub%5c.ENV", "/%5c.ENV", "/.ENV::$DATA", "/.ENV%3a%3a$DATA", "/.GIT::$INDEX_ALLOCATION/config", "/ENV~1", "/ENV~1.LOC", "/GIT~1/config", "/git~1/config",
    "/GIT~1./config", "/GIT~1::$INDEX_ALLOCATION/config", "/sub/GIT~1/config", "/sub/ENV~1", "/DS_STO~1", "/DS_STO~1.",
    // 유니코드: HFS+ 가 없는 셈 치는 글자, 대소문자를 바꾸면 같아지는 글자, 전각 점
    "/%e2%80%8c.env", "/.g%e2%80%8dit/config", "/.%ef%bb%bfenv", "/.d%c5%bf_%c5%bftore", "/.DS_%ef%ac%86ore", "/.g%c4%b1t/config", "/%ef%bc%8eenv", "/%e2%80%a4env",
];
/// 파일을 그대로 여는 사이트에서만 막는 주소. 앱(Flask·Express·Hono)은 점으로 시작하는 주소를 스스로 만들 수 있음
const HIDDEN_FILES: &[&str] = &["/.vscode/sftp.json", "/.VSCode/sftp.json", "/%2evscode/sftp.json", "/VSCODE~1/sftp.json"];

fn check(name: &str, port: u16, files: bool) {
    let mut bad = Vec::new();
    let more = if files { HIDDEN_FILES } else { &[] };
    for p in HIDDEN.iter().chain(more) {
        let (status, body) = get(port, p);
        println!("{name}\t{p}\t{status}");
        if status == 200 || status == 0 || body.contains(SECRET) {
            bad.push(format!("{name}: 막혀야 함 {p} → {status}"));
        }
    }
    for p in OPENED {
        let (status, body) = get(port, p);
        println!("{name}\t{p}\t{status}\t(열려야 함)");
        if status != 200 || !body.contains(OPEN) {
            bad.push(format!("{name}: 열려야 함 {p} → {status}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn hidden_files_stay_hidden() {
    let (e, _) = with_apache("hidden", true);
    for d in ["web/public", "php/public", "vhost", "app/files"] {
        site_files(&e, d);
    }
    if WIN {
        println!("짧은 이름으로 디스크에서 열리는지: {}", e.at("vhost/GIT~1/config").exists());
    }
    // 주소를 그대로 파일로 바꾸는 서툰 앱
    e.put("app/server.js", "const fs = require('fs'), path = require('path');
require('http').createServer((q, r) => {
  if (q.url === '/.auth/me') return r.end('HSM-OPEN');
  fs.readFile(path.join(__dirname, 'files', decodeURIComponent(q.url)), (e, b) => { r.statusCode = e ? 404 : 200; r.end(b); });
}).listen(process.env.PORT, process.env.HOST);");
    let (web, php, app, vhost) = (port(), port(), port(), port());
    e.hsm(&["manager", "start"]);
    e.hsm(&["apache_control", "action=start"]);
    let v = e.hsm(&["vhost", "name=v.localhost", &format!("root={}", e.path("vhost")), &format!("port={vhost}"), "indexes=true"]);
    assert_eq!(v["vhosts"].as_array().unwrap().len(), 1);
    e.hsm(&["add", "web", "kind=static", &format!("dir={}", e.path("web")), &format!("port={web}")]);
    e.hsm(&["add", "php", "kind=php", &format!("dir={}", e.path("php")), &format!("port={php}")]);
    e.hsm(&["add", "app", "kind=express", &format!("dir={}", e.path("app")), &format!("port={app}")]);
    until("사이트가 뜸", || [web, php, app, vhost].iter().all(|p| get(*p, "/index.html").0 == 200));
    check("정적", web, true);
    check("PHP", php, true);
    check("가상 호스트", vhost, true);
    check("앱", app, false);
    assert_eq!(get(app, "/.auth/me").0, 200);
    // 사용자가 다른 이름으로 직접 건 링크는 막지 않음(이름으로만 막음). 점으로 시작하는 이름이면 링크라도 막음
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(".git", e.at("web/public/linked")).unwrap();
        std::os::unix::fs::symlink("../public", e.at("web/public/up")).unwrap();
        println!("정적\t/linked/config(링크)\t{}", get(web, "/linked/config").0);
        assert_eq!(get(web, "/up/.GIT/config").0, 404);
        assert_eq!(get(web, "/up/index.html").0, 200);
    }
    // PHP 사이트의 Apache 는 앞의 Caddy 없이도 막음
    let inner = e.read("data/sites.json");
    let inner: Value = serde_json::from_str(&inner).unwrap();
    check("PHP 의 Apache", inner[1]["innerPort"].as_u64().unwrap() as u16, true);
    // 폴더 목록에도 나오지 않음
    let listing = {
        std::fs::remove_file(e.at("vhost/index.html")).unwrap();
        get(vhost, "/")
    };
    assert!(listing.0 == 200 && listing.1.contains("a.env.txt") && !listing.1.contains(".git") && !listing.1.contains("\".env"), "{}", listing.1);
    e.put("vhost/index.html", OPEN);

    // 0.12.2 에서 올라온 것처럼 규칙이 없는 설정으로 되돌리고, 손으로 고친 내용을 더함
    let strip = |text: &str| {
        let mut out = Vec::new();
        let mut skip = false;
        for l in text.lines().filter(|l| !l.starts_with("# hsm: 가상 호스트마다")) {
            skip |= l.contains("<LocationMatch");
            if !skip {
                out.push(l);
            }
            skip &= !l.contains("</LocationMatch>");
        }
        out.join("\n") + "\n"
    };
    let (vconf, sconf) = ("data/apache/hsm-vhosts.conf", "data/apache/hsm-sites.conf");
    let by_hand = strip(&e.read(vconf)).replace("    ServerName v.localhost", "    # 손으로 적은 줄\n    ServerName v.localhost\n    SetEnv BY_HAND 1");
    assert!(by_hand.contains("BY_HAND") && !by_hand.contains("LocationMatch"));
    e.put(vconf, &by_hand);
    e.put(sconf, &strip(&e.read(sconf)).replace("(?i)/\\.git", "/\\.git"));
    e.hsm(&["apache_control", "action=restart"]);
    until("옛 설정", || get(vhost, "/.git/config").0 == 200);
    e.hsm(&["manager", "stop"]);
    e.hsm(&["manager", "start"]);
    until("다시 켜기만 해도 막힘", || get(vhost, "/.GIT/config").0 == 403 && get(web, "/index.html").0 == 200 && get(php, "/index.html").0 == 200);
    check("되돌린 뒤 가상 호스트", vhost, true);
    check("되돌린 뒤 PHP", php, true);
    let now = e.read(vconf);
    assert!(now.contains("# 손으로 적은 줄") && now.contains("SetEnv BY_HAND 1") && now.contains("<LocationMatch"));
    assert_eq!(strip(&now).trim_end(), by_hand.trim_end(), "규칙 말고는 그대로임");
    assert!(e.read(sconf).contains("<LocationMatch"));
    let kept = std::fs::read_dir(e.at("data/apache/backup")).unwrap().flatten().any(|d| std::fs::read_to_string(d.path().join("hsm-vhosts.conf")).is_ok_and(|t| t == by_hand));
    assert!(kept, "바꾸기 전 파일을 보관함");
    // 사용자가 규칙을 일부러 지우면 다시 넣지 않음
    let opened = now.lines().filter(|l| !l.contains("LocationMatch") && !l.contains("Require all denied")).collect::<Vec<_>>().join("\n") + "\n";
    e.put(vconf, &opened);
    e.hsm(&["manager", "stop"]);
    e.hsm(&["manager", "start"]);
    until("다시 켜짐", || get(web, "/index.html").0 == 200);
    assert_eq!(e.read(vconf), opened);
}

#[cfg(unix)]
#[test]
fn stale_pid_file_does_not_hurt_others() {
    let (e, main) = with_apache("pid", false);
    let mut other = std::process::Command::new("/bin/sleep").arg("300").spawn().unwrap();
    let pid = format!("{}\n", other.id());
    e.put("httpd.pid", &pid);
    let a = e.hsm(&["apache"]);
    let vhost = port();
    let saved = e.run(&["vhost", "name=v.localhost", &format!("root={}", e.path("www")), &format!("port={vhost}")]);
    std::thread::sleep(std::time::Duration::from_millis(500));
    let alive = other.try_wait().unwrap().is_none();
    assert!(alive, "관계없는 프로그램이 죽음");
    assert_eq!(a["running"], false, "꺼진 것으로 봄");
    assert!(saved.0, "{}", saved.2);
    assert_eq!(e.read("httpd.pid"), pid);
    // 남은 PID 파일이 있어도 켜지고, 그 뒤에는 그대로 다룸
    assert_eq!(e.hsm(&["apache_control", "action=start"])["running"], true);
    assert_eq!(get(main, "/").0, 200);
    e.hsm(&["vhost", "name=w.localhost", &format!("root={}", e.path("www")), &format!("port={vhost}")]);
    assert_eq!(e.hsm(&["apache_control", "action=restart"])["running"], true);
    assert_eq!(get(vhost, "/").0, 200);
    assert_eq!(e.hsm(&["apache_control", "action=stop"])["running"], false);
    assert!(other.try_wait().unwrap().is_none());
    other.kill().unwrap();
    other.wait().unwrap();
}

#[test]
fn broken_files_do_not_lock_the_user_out() {
    let e = Env::new("broken", false, json!({}));
    e.put("web/public/index.html", OPEN);
    let list = || e.hsm(&["list"]);
    let ids = |v: &Value| v["sites"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    // Caddy 를 받지 않아 사이트는 오류 상태가 되지만 목록에는 저장됨
    let add = |id: &str| {
        e.run(&["add", id, "kind=static", &format!("dir={}", e.path("web")), &format!("port={}", port())]);
        assert_eq!(ids(&list()), [id]);
    };
    e.hsm(&["manager", "start"]);
    assert!(list()["notice"].is_null() && ids(&list()).is_empty());
    add("one");
    e.hsm(&["manager", "stop"]);
    let good = e.read("data/sites.json");

    // 비었거나 잘렸거나 다른 꼴이면 사본에서 되살리고, 원본은 남김
    for broken in ["", &good[..good.len() / 2], "{\"a\": 1}", "\0\0\0\0"] {
        let before = e.kept("sites.json.broken-");
        e.put("data/sites.json", broken);
        e.hsm(&["manager", "start"]);
        let now = list();
        assert_eq!(ids(&now), ["one"], "{broken:?}");
        assert!(now["notice"].as_str().unwrap().contains("되살림"), "{now}");
        let kept: Vec<String> = e.kept("sites.json.broken-").into_iter().filter(|k| !before.contains(k)).collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(e.read(&format!("data/{}", kept[0])), broken);
        assert_eq!(e.read("data/sites.json"), good);
        e.hsm(&["manager", "stop"]);
    }

    // 없어진 것도 되살림
    std::fs::remove_file(e.at("data/sites.json")).unwrap();
    e.hsm(&["manager", "start"]);
    assert_eq!(ids(&list()), ["one"]);
    e.hsm(&["manager", "stop"]);

    // 사본까지 깨졌으면 빈 목록으로 시작하되 원본을 남기고 알림
    std::fs::remove_file(e.at("data/notice.txt")).unwrap();
    e.put("data/sites.json", "[{");
    e.put("data/sites.json.bak", "");
    let (ok, out, _) = e.run(&["manager", "start"]);
    assert!(ok && out.contains("되살릴 사본이 없어"), "{out}");
    assert!(ids(&list()).is_empty() && e.kept("sites.json.broken-").iter().any(|k| e.read(&format!("data/{k}")) == "[{"));
    add("two");
    e.hsm(&["manager", "stop"]);
    assert!(e.read("data/sites.json.bak").contains("two"));

    // 토큰: 켜기 전에 깨진 것과, 떠 있는 동안 깨진 것
    for broken in ["", "abc", "a\r\nb"] {
        e.put("data/token", broken);
        e.hsm(&["manager", "start"]);
        assert_eq!(e.read("data/token").len(), 64);
        e.put("data/token", broken);
        assert_eq!(ids(&list()), ["two"], "{broken:?}");
        e.put("data/token", broken);
        e.hsm(&["manager", "stop"]);
    }
    std::fs::remove_file(e.at("data/token")).unwrap();
    e.hsm(&["manager", "start"]);
    e.hsm(&["manager", "stop"]);
}

/// 깨진 인증서 목록도 사본에서 되살리고 원본을 남김. 사본까지 깨졌으면 빈 목록으로 시작함
#[test]
fn broken_certificate_list_is_restored() {
    let e = Env::new("certs", false, json!({}));
    std::fs::create_dir_all(e.at("ca")).unwrap();
    e.hsm(&["manager", "start"]);
    e.hsm(&["ca_create", "name=test-ca", &format!("dir={}", e.path("ca"))]);
    let good = e.read("data/certs.json");
    for broken in ["", &good[..good.len() / 2], "[]"] {
        let before = e.kept("certs.json.broken-");
        e.put("data/certs.json", broken);
        assert_eq!(e.hsm(&["certs"])["cas"].as_array().unwrap().len(), 1, "{broken:?}");
        assert_eq!(e.read("data/certs.json"), good);
        let kept: Vec<String> = e.kept("certs.json.broken-").into_iter().filter(|k| !before.contains(k)).collect();
        assert!(kept.len() == 1 && e.read(&format!("data/{}", kept[0])) == broken);
    }
    assert!(e.hsm(&["list"])["notice"].as_str().unwrap().contains("인증서 목록(certs.json)"));
    e.put("data/certs.json", "{");
    e.put("data/certs.json.bak", "");
    assert!(e.hsm(&["certs"])["cas"].as_array().unwrap().is_empty());
    assert!(e.read("data/notice.txt").contains("CA 를 다시 가져오거나"));
    assert!(e.at("ca/test-ca.crt").exists());
}

/// 목록을 읽을 수 없어도(깨진 것이 아니라 권한 문제) 덮어쓰지 않고, 끌 수는 있음
#[cfg(unix)]
#[test]
fn unreadable_list_is_left_alone_and_unwritable_folder_is_explained() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: std::path::PathBuf, m: u32| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    let e = Env::new("perm", false, json!({}));
    e.put("data/sites.json", "[]");
    mode(e.at("data/sites.json"), 0);
    e.hsm(&["manager", "start"]);
    assert!(!e.run(&["list"]).0);
    e.hsm(&["manager", "stop"]);
    mode(e.at("data/sites.json"), 0o600);
    assert_eq!(e.read("data/sites.json"), "[]");

    let _ = std::fs::remove_dir_all(e.at("data/logs"));
    mode(e.at("data"), 0o500);
    let (ok, _, err) = e.run(&["manager", "start"]);
    mode(e.at("data"), 0o700);
    assert!(!ok && err.contains("데이터 폴더에 쓸 수 없음") && err.contains("perm"), "{err}");
}
