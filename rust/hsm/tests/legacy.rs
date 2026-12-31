//! 0.12.5 가 만든 자료와 등록을 실제 이름(데이터 폴더, 예약 작업)으로 이어받는지 봄.
//! 예약 작업의 이름은 컴퓨터에 하나뿐이라 임시 폴더로 나눌 수 없으므로, 쓰고 버리는 GitHub Actions 의 Windows 에서만 돎.
#![cfg(windows)]

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use common::*;
use serde_json::Value;

const OLD_TASK: &str = r"\hossam-site-manager\manager";
const NEW_TASK: &str = r"\mallang-site-manager\manager";

fn command(exe: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(exe);
    c.args(args).stdin(Stdio::null()).env("HSM_NO_TRAY", "1").env_remove("HSM_DATA_DIR").env_remove("CLAUDE_CONFIG_DIR").env_remove("CODEX_HOME");
    c
}

/// (성공했는지, 표준 출력과 오류). 관리자가 출력 파이프를 물려받아도 기다리지 않게 파일로 받음
fn run(e: &Env, exe: &Path, args: &[&str]) -> (bool, String) {
    let log = std::fs::File::create(e.at("out.txt")).unwrap();
    let ok = command(exe, args).stdout(log.try_clone().unwrap()).stderr(log).status().unwrap().success();
    let out = String::from_utf8_lossy(&std::fs::read(e.at("out.txt")).unwrap()).into_owned();
    println!("{} {args:?} → {ok} {out}", exe.file_name().unwrap().display());
    (ok, out)
}

fn ok(e: &Env, exe: &Path, args: &[&str]) -> String {
    let (done, out) = run(e, exe, args);
    assert!(done, "{args:?}: {out}");
    out
}

/// 등록된 예약 작업의 XML. 없으면 빈 글
fn task(name: &str) -> String {
    let out = Command::new("schtasks").args(["/Query", "/XML", "/TN", name]).output().unwrap();
    if out.status.success() { String::from_utf8_lossy(&out.stdout).replace('\0', "") } else { String::new() }
}

/// 화면 세션이 없으면 예약 작업이 관리자를 띄우지 못하므로, 작업이 부르는 명령을 직접 띄움. 이미 떠 있으면 스스로 끝남
fn serve(e: &Env, exe: &Path, port: u16) -> Child {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(e.at("run.txt")).unwrap();
    let child = command(exe, &["run"]).current_dir(&e.root).stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap();
    until("관리자가 뜸", || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    child
}

fn is_link(p: &Path) -> bool {
    p.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink())
}

#[test]
fn takes_over_data_task_apache_and_folder() {
    if !on_actions() {
        return;
    }
    let appdata = PathBuf::from(std::env::var_os("APPDATA").unwrap());
    let (old_data, new_data) = (appdata.join("hossam-site-manager"), appdata.join("mallang-site-manager"));
    assert!(!old_data.exists() && !new_data.exists() && task(OLD_TASK).is_empty() && task(NEW_TASK).is_empty(), "이 앱을 쓰는 컴퓨터에서는 돌리지 않음");

    // 0.12.5 를 받아 자료, 가상 호스트, 예약 작업을 만듦
    let (e, _) = with_apache("legacy", true);
    let zip = e.path("old.zip");
    let url = "https://github.com/leekh4232/hossam-site-manager/releases/download/v0.12.5/hossam-site-manager-windows-x64.zip";
    assert!(Command::new("curl").args(["-fsSL", "--retry", "3", "-o", &zip, url]).status().unwrap().success());
    assert!(Command::new("tar").args(["-xf", &zip, "-C", &e.path("")]).status().unwrap().success());
    let old = e.at("Hossam Site Manager").join("hsm.exe");
    let config = e.read("data/config.json");
    let port = serde_json::from_str::<Value>(&config).unwrap()["port"].as_u64().unwrap() as u16;
    std::fs::create_dir_all(old_data.join("secrets")).unwrap();
    std::fs::write(old_data.join("config.json"), &config).unwrap();
    std::fs::write(old_data.join("secrets/key.txt"), "keep").unwrap();
    e.put("web/index.html", "WEB");
    e.put("vhost/index.html", "VHOST");
    let (web, vhost) = (common::port(), common::port());
    ok(&e, &old, &["manager", "start"]);
    ok(&e, &old, &["add", "web", "kind=static", &format!("dir={}", e.path("web")), &format!("port={web}")]);
    ok(&e, &old, &["ca_create", "name=ca", &format!("dir={}", old_data.join("certs").display())]);
    ok(&e, &old, &["vhost", "name=v.localhost", &format!("root={}", e.path("vhost")), &format!("port={vhost}")]);
    ok(&e, &old, &["apache_control", "action=start"]); // 앱이 직접 띄워 데이터 폴더의 start.log 를 잡고 있음
    run(&e, &old, &["autostart", "on"]);
    assert!(task(OLD_TASK).contains("hsm-background.exe"), "{}", task(OLD_TASK));
    let mut old_run = serve(&e, &old, port);
    let open = || get(web, "/").1.contains("WEB") && get(vhost, "/").1.contains("VHOST");
    until("옛 앱의 사이트", open);
    // 열려 있는 AI 대화
    let mut talk = command(&old, &["mcp"]).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();

    // 새 앱. 창은 띄우지 않으므로 자리만 채움
    let app = e.at("new");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mallang-site-manager"), app.join("mallang-site-manager.exe")).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mallang-site-manager-background"), app.join("mallang-site-manager-background.exe")).unwrap();
    std::fs::copy(r"C:\Windows\System32\hostname.exe", app.join("mallang-site-manager-window.exe")).unwrap();
    let new = app.join("mallang-site-manager.exe");
    let began = std::time::Instant::now();
    ok(&e, &new, &["__migrate"]);
    println!("자료를 옮기는 데 {:.1}초", began.elapsed().as_secs_f64());
    assert!(is_link(&old_data) && new_data.is_dir() && !is_link(&new_data), "{}", e.read("out.txt"));
    assert_eq!(std::fs::read_to_string(old_data.join("secrets/key.txt")).unwrap(), "keep");
    assert!(task(OLD_TASK).is_empty(), "{}", task(OLD_TASK));
    let xml = task(NEW_TASK);
    assert!(xml.contains("mallang-site-manager-background.exe") && xml.contains(&*new_data.to_string_lossy()) && !xml.contains("<Enabled>false"), "{xml}");
    let mut new_run = serve(&e, &new, port);
    until("새 앱의 사이트", open);
    println!("사이트가 다시 열릴 때까지 {:.1}초", began.elapsed().as_secs_f64());
    let marks = ["move-apache", "start-apache", "move-mcp"].map(|m| new_data.join("run").join(m));
    until("Apache 와 MCP 를 옮김", || marks.iter().all(|m| !m.exists()));
    for f in ["config.json", "sites.json", "certs.json"] {
        let text = std::fs::read_to_string(new_data.join(f)).unwrap();
        assert!(!text.contains("hossam-site-manager"), "{f}: {text}");
    }
    let conf = e.read("httpd.conf");
    assert!(!conf.contains("hossam-site-manager") && conf.matches("IncludeOptional").count() == 1, "{conf}");
    assert!(ok(&e, &new, &["list"]).contains("\"web\""));
    assert!(talk.try_wait().unwrap().is_none(), "열려 있던 MCP 가 끝남");

    // 업데이트로 옛 이름의 폴더에 들어온 앱을 옮김. 관리자가 꺼져 있을 때만 함
    run(&e, &new, &["autostart", "off"]);
    assert!(task(NEW_TASK).is_empty());
    ok(&e, &new, &["manager", "stop"]);
    for c in [&mut talk, &mut old_run, &mut new_run] {
        let _ = c.kill();
        let _ = c.wait();
    }
    let (from, to) = (e.at("Hossam Site Manager"), e.at("mallang-site-manager"));
    // 방금 끝난 프로그램의 파일은 잠깐 더 잡혀 있을 수 있음
    until("옛 앱 폴더를 치움", || std::fs::rename(&from, e.at("before")).is_ok());
    until("새 앱을 옛 이름의 폴더로 둠", || std::fs::rename(&app, &from).is_ok());
    let code = command(&from.join("mallang-site-manager.exe"), &["__relocate", &talk.id().to_string()]).status().unwrap().code();
    assert_eq!(code, Some(3));
    until("앱 폴더를 옮김", || is_link(&from) && to.join("mallang-site-manager.exe").exists());
    let new = to.join("mallang-site-manager.exe");
    ok(&e, &new, &["manager", "start"]);
    until("옮긴 앱의 사이트", open);
    until("앱 폴더의 옛 링크를 지움", || !is_link(&from));

    // 되돌리기: 0.12.5 를 다시 켜도 정션으로 같은 자료를 씀
    ok(&e, &new, &["manager", "stop"]);
    let old = e.at("before").join("hsm.exe");
    ok(&e, &old, &["manager", "start"]);
    until("0.12.5 로 되돌린 사이트", open);
    assert!(ok(&e, &old, &["list"]).contains("\"web\""));

    ok(&e, &old, &["apache_control", "action=stop"]);
    ok(&e, &old, &["manager", "stop"]);
    let _ = std::fs::remove_dir(&old_data);
    let _ = std::fs::remove_dir_all(&new_data);
}
