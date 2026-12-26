//! 컴퓨터에 프로그램을 설치하거나 서비스를 등록해야 볼 수 있는 것. GitHub Actions 에서 브랜치를 빌드할 때만 돎.
//! 릴리스(태그)에서는 Homebrew 의 사정으로 배포가 막히지 않게 건너뜀.

mod common;

use std::process::Command;

use common::*;

fn on_actions() -> bool {
    let is = |k: &str, v: &str| std::env::var(k).is_ok_and(|x| x == v);
    is("GITHUB_ACTIONS", "true") && is("GITHUB_REF_TYPE", "branch")
}

fn ok(cmd: &str, args: &[&str]) -> String {
    let out = Command::new(cmd).args(args).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{cmd} {args:?}: {text}");
    text
}

/// 실제 Homebrew 의 Apache 와 PHP
#[cfg(target_os = "macos")]
#[test]
fn homebrew_apache_and_php() {
    if !on_actions() {
        return;
    }
    use serde_json::json;
    ok("brew", &["install", "--quiet", "httpd", "php"]);
    let e = Env::new("brew", true, json!({}));
    e.put("data/config.json", &json!({"port": port()}).to_string());
    e.hsm(&["manager", "start"]);
    let control = |action: &str| e.hsm(&["apache_control", &format!("action={action}")])["running"].clone();
    assert_eq!(control("start"), true);
    assert_eq!(control("stop"), false);
    // brew 를 거치지 않고 켠 것도 꺼짐(Q12)
    let prefix = ok("brew", &["--prefix", "httpd"]);
    ok(&format!("{}/bin/apachectl", prefix.trim()), &["start"]);
    until("apachectl 로 켜짐", || e.hsm(&["apache"])["running"] == true);
    assert_eq!(control("stop"), false);
    assert_eq!(get(8080, "/").0, 0);
    assert_eq!(control("start"), true);

    let module = e.hsm(&["apache"])["php"]["modules"][0].as_str().unwrap().to_string();
    e.hsm(&["php_connect", &format!("module={module}")]);
    let php = port();
    e.put("[01] php/index.php", "<?php echo 'APCU=', extension_loaded('apcu') ? 'ON' : 'OFF', ' MEMORY=', ini_get('memory_limit'), ' SHARE=', getenv('SHARE'), '.';");
    e.put("[01] php/.env", "HSM-SECRET");
    e.put("[01] php/.git/config", "HSM-SECRET");
    let vars = json!({"SHARE": r"\\server\share"});
    e.hsm(&["add", "php", "kind=php", &format!("dir={}", e.path("[01] php")), &format!("port={php}"), &format!("vars={vars}")]);
    until("PHP 사이트", || get(php, "/").1.contains(r"APCU=OFF MEMORY=128M SHARE=\\server\share."));
    // 맨 앞에서 접속을 받는 80 포트의 가상 호스트(S17)
    e.hsm(&["vhost", "name=v.localhost", &format!("root={}", e.path("[01] php"))]);
    until("80 포트의 가상 호스트", || get(80, "/").1.contains("APCU=OFF"));
    for p in ["/.env", "/.ENV", "/.git/config", "/.GIT/config", "/%2egit/config"] {
        assert!([php, 80].iter().all(|port| matches!(get(*port, p).0, 403 | 404)), "{p}");
    }

    // 바꾼 PHP 설정과 확장이 접속을 끊지 않는 다시 읽기만으로 적용되는지(Q13)
    e.hsm(&["php_settings", "memory_limit=200M"]);
    until("메모리 제한", || get(php, "/").1.contains("MEMORY=200M"));
    e.hsm(&["php_extension", "name=apcu", "action=install"]);
    let mut job = json!(null);
    for _ in 0..180 {
        job = e.hsm(&["php_job"]);
        if job["running"] == false {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    assert_eq!(job["ok"], true, "{job}");
    until("설치한 확장", || get(php, "/").1.contains("APCU=ON"));
    e.hsm(&["php_extension", "name=apcu", "action=disable"]);
    until("끈 확장", || get(php, "/").1.contains("APCU=OFF"));
    e.hsm(&["php_extension", "name=apcu", "action=enable"]);
    until("다시 켠 확장", || get(php, "/").1.contains("APCU=ON"));
}

/// 서비스로 등록한 Apache 를 관리자 권한이 있을 때와 없을 때 다룸(Q11)
#[cfg(windows)]
#[test]
fn apache_service() {
    if !on_actions() {
        return;
    }
    const NAME: &str = "hsm-test-apache";
    let (e, main) = with_apache("service", false);
    let httpd = e.path("Apache24/bin/httpd.exe");
    println!("{}", ok(&httpd, &["-k", "install", "-n", NAME, "-f", &e.path("httpd.conf")]));
    e.hsm(&["manager", "start"]);
    for (action, on) in [("start", true), ("restart", true), ("stop", false), ("start", true)] {
        assert_eq!(e.hsm(&["apache_control", &format!("action={action}")])["running"], on, "{action}");
        assert_eq!(get(main, "/").0 == 200, on, "{action}");
    }
    e.hsm(&["manager", "stop"]);

    // 보통 권한으로 켠 관리자. runas 는 환경 변수를 넘긴다는 약속이 없어 파일에 적음
    let exe = env!("CARGO_BIN_EXE_hsm");
    e.put("limited.cmd", &format!("@set HSM_DATA_DIR={}\r\n@set HSM_NO_TRAY=1\r\n@set https_proxy=http://127.0.0.1:9\r\n@\"{exe}\" run > \"{}\" 2>&1\r\n", e.path("data").replace('/', "\\"), e.path("limited.log").replace('/', "\\")));
    println!("{}", ok("runas", &["/trustlevel:0x20000", &e.path("limited.cmd").replace('/', "\\")]));
    until("보통 권한의 관리자", || {
        let config: serde_json::Value = serde_json::from_str(&e.read("data/config.json")).unwrap();
        std::net::TcpStream::connect(("127.0.0.1", config["port"].as_u64().unwrap() as u16)).is_ok()
    });
    let why = e.fails(&["apache_control", "action=stop"]);
    assert!(why.contains("관리자 권한") && why.contains(NAME), "{why}");
    assert_eq!(get(main, "/").0, 200);
    // 진단
    let win = |p: &str| e.path(p).replace('/', "\\");
    e.put("raw.cmd", &format!("@\"{0}\" -k restart -n {NAME} > \"{1}\" 2>&1\r\n@echo code %errorlevel% >> \"{1}\"\r\n@\"{0}\" -k stop -n {NAME} >> \"{1}\" 2>&1\r\n@echo end >> \"{1}\"\r\n", win("Apache24/bin/httpd.exe"), win("raw.log")));
    ok("runas", &["/trustlevel:0x20000", &win("raw.cmd")]);
    until("진단", || e.read("raw.log").contains("end"));
    println!("보통 권한 원문: {}", String::from_utf8_lossy(&std::fs::read(e.at("raw.log")).unwrap()));
    std::thread::sleep(std::time::Duration::from_secs(5));
    println!("오류 기록: {}", e.read("error.log"));
    // 다시 읽기는 보통 권한으로도 되므로 설정은 바꿀 수 있음
    let moved = port();
    e.hsm(&["apache_settings", &format!("listen=[\"127.0.0.1:{moved}\"]")]);
    std::thread::sleep(std::time::Duration::from_secs(15));
    println!("바꾼 뒤 {}\n오류 기록: {}\n설정: {}", get(moved, "/").0, e.read("error.log"), e.read("httpd.conf"));
    println!("관리자 권한 원문: {}", ok(&httpd, &["-k", "restart", "-n", NAME]));
    std::thread::sleep(std::time::Duration::from_secs(15));
    println!("관리자 권한 뒤 {}\n오류 기록: {}", get(moved, "/").0, e.read("error.log"));
    until("바꾼 포트로 열림", || get(moved, "/").0 == 200);
    e.hsm(&["manager", "stop"]);
    ok(&httpd, &["-k", "stop", "-n", NAME]);
    ok(&httpd, &["-k", "uninstall", "-n", NAME]);
}
