//! 관리자를 켜고 끄는 일. 실제 데이터, 자동 시작 등록(맥), hosts 파일은 건드리지 않음.

mod common;

use std::process::{Command, Stdio};

use common::*;
use serde_json::json;

/// 관리자가 떠 있는지
fn up(e: &Env) -> bool {
    let config: serde_json::Value = serde_json::from_str(&e.read("data/config.json")).unwrap();
    std::net::TcpStream::connect(("127.0.0.1", config["port"].as_u64().unwrap() as u16)).is_ok()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn closed_output_is_not_an_error() {
    let e = Env::new("pipe", false, json!({}));
    let mut child = e.command(&["help"]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    drop(child.stdout.take());
    let r = child.wait_with_output().unwrap();
    assert_eq!(text(&r.stderr), "");
    assert!(r.status.success());
}

#[test]
fn names_other_manager_on_same_port() {
    let (a, b) = (Env::new("one", false, json!({})), Env::new("two", false, json!({})));
    let mine = b.read("data/config.json");
    b.put("data/config.json", &a.read("data/config.json"));
    a.hsm(&["manager", "start"]);
    b.put("data/token", "다른 폴더의 토큰");
    let why = b.fails(&["list"]);
    b.put("data/config.json", &mine);
    assert!(why.contains("config.json") && why.contains("다른 포트"), "{why}");
}

/// 자동 시작을 등록하지 못해도 켜져 있던 관리자는 살아 있어야 함
#[cfg(target_os = "macos")]
#[test]
fn failed_autostart_keeps_manager() {
    use std::os::unix::fs::PermissionsExt;
    let e = Env::new("autostart", false, json!({}));
    let agents = e.at("home/Library/LaunchAgents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::set_permissions(&agents, std::fs::Permissions::from_mode(0o555)).unwrap();
    e.hsm(&["manager", "start"]);
    let why = e.fails(&["autostart", "on"]);
    assert!(up(&e), "{why}");
    assert_eq!(files(&agents), 0);
}

#[cfg(target_os = "macos")]
fn files(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

/// 작업 스케줄러에 시험용 이름으로 등록함. 「모두 끄기」 뒤에도 로그인 때 켜지는 작업이 남아야 함
#[cfg(windows)]
#[test]
fn stopped_task_still_starts_at_logon() {
    let e = Env::new("task A&B%20", false, json!({}));
    let tasks = || {
        let r = Command::new("schtasks").args(["/Query", "/XML"]).output().unwrap();
        let all = text(&r.stdout);
        let data = e.at("data").to_string_lossy().replace('&', "&amp;");
        all.split("<Task ").find(|t| t.contains(&data)).unwrap_or("").to_string()
    };
    // 화면 세션이 없는 곳(Actions)에서는 등록까지만 되고 작업이 관리자를 띄우지 못할 수 있음
    let on = e.run(&["autostart", "on"]);
    let xml = tasks();
    assert!(xml.contains("<TimeTrigger>") && xml.contains("hsm-background.exe"), "{}{xml}", on.2);
    e.hsm(&["manager", "stop"]);
    let xml = tasks();
    assert!(!up(&e));
    assert!(xml.contains("<LogonTrigger>") && !xml.contains("<TimeTrigger>") && !xml.contains("<Enabled>false</Enabled>"), "{xml}");
    let _ = e.run(&["autostart", "off"]);
    assert_eq!(tasks(), "");
}

/// 창 없는 실행 파일이 & 와 % 가 든 폴더에서도 관리자를 띄우고, 관리자가 끝나면 함께 끝나야 함
#[test]
fn background_runs_manager() {
    let e = Env::new("bg A&B%20", false, json!({}));
    let log = e.at("data/manager.log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_hsm-background"))
        .args([&log, &e.at("data")])
        .env("HSM_NO_TRAY", "1")
        .env("https_proxy", "http://127.0.0.1:9")
        .spawn()
        .unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !up(&e) {
        assert!(std::time::Instant::now() < end, "{}", std::fs::read_to_string(&log).unwrap_or_default());
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    e.hsm(&["manager", "stop"]);
    assert!(child.wait().unwrap().success());
    assert!(log.exists());
}
