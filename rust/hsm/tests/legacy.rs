//! 0.12.5 가 만든 자료와 등록을 실제 이름(데이터 폴더, 예약 작업)으로 이어받는지 봄.
//! 예약 작업의 이름은 컴퓨터에 하나뿐이라 임시 폴더로 나눌 수 없으므로, 쓰고 버리는 GitHub Actions 의 Windows 에서만 돎.
#![cfg(windows)]

mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use common::*;
use serde_json::{Value, json};

const OLD_TASK: &str = r"\hossam-site-manager\manager";
const NEW_TASK: &str = r"\mallang-site-manager\manager";

fn command(exe: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(exe);
    c.args(args).stdin(Stdio::null()).env("HSM_NO_TRAY", "1").env_remove("HSM_DATA_DIR").env_remove("CLAUDE_CONFIG_DIR").env_remove("CODEX_HOME");
    c
}

/// npm 으로 설치한 것처럼 둔 가짜 claude, codex 와 그 설정. 경로에 빈칸과 한글이 있음
fn tool_env(e: &Env) -> [(&'static str, std::ffi::OsString); 3] {
    let path = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths(std::iter::once(e.at("npm 폴더")).chain(std::env::split_paths(&path))).unwrap();
    [("PATH", path), ("CLAUDE_CONFIG_DIR", e.at("claude 설정").into()), ("CODEX_HOME", e.at("codex 설정").into())]
}

/// (성공했는지, 표준 출력과 오류). 관리자가 출력 파이프를 물려받아도 기다리지 않게 파일로 받음
fn run(e: &Env, exe: &Path, args: &[&str]) -> (bool, String) {
    let log = std::fs::File::create(e.at("out.txt")).unwrap();
    let ok = command(exe, args).envs(tool_env(e)).stdout(log.try_clone().unwrap()).stderr(log).status().unwrap().success();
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
    let child = command(exe, &["run"]).envs(tool_env(e)).current_dir(&e.root).stdout(log.try_clone().unwrap()).stderr(log).spawn().unwrap();
    until("관리자가 뜸", || std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    child
}

const VALUE: &str = "한글 \"값\" & 100% ^ C:\\가 나\\";

fn put_registrations(e: &Env, orca: &Path) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake-npm");
    std::fs::create_dir_all(e.at("npm 폴더")).unwrap();
    for f in std::fs::read_dir(from).unwrap().flatten() {
        std::fs::copy(f.path(), e.at("npm 폴더").join(f.file_name())).unwrap();
    }
    let old = r"C:\앱 폴더\Hossam Site Manager\hsm.exe";
    e.put("claude 설정/.claude.json", &json!({"mcpServers": {"hsm": {"type": "stdio", "command": old, "args": ["mcp"], "env": {"A": VALUE}}}}).to_string());
    e.put("codex 설정/config.toml", &format!("[mcp_servers.hsm]\ncommand = '{old}'\nargs = [\"mcp\"]\n[mcp_servers.hsm.env]\nA = {}\n", json!(VALUE)));
    // 옮기지 못하는 계정이 있어도 나머지는 옮김
    std::fs::create_dir_all(orca).unwrap();
    std::fs::write(orca.join("config.toml"), "[mcp_servers.hsm]\n# broken\n").unwrap();
}

#[test]
fn takes_over_data_task_and_mcp() {
    if !on_actions() {
        return;
    }
    let appdata = PathBuf::from(std::env::var_os("APPDATA").unwrap());
    let (old_data, new_data) = (appdata.join("hossam-site-manager"), appdata.join("mallang-site-manager"));
    assert!(!old_data.exists() && !new_data.exists() && task(OLD_TASK).is_empty() && task(NEW_TASK).is_empty(), "이 앱을 쓰는 컴퓨터에서는 돌리지 않음");

    let orca = appdata.join(r"orca\codex-accounts\ci\home");
    assert!(!orca.exists());

    // 0.12.5 를 받아 자료, 가상 호스트, 예약 작업을 만듦
    let (e, _) = with_apache("legacy", true);
    put_registrations(&e, &orca);
    let zip = e.path("old.zip");
    let url = "https://github.com/leekh4232/mallang-site-manager/releases/download/v0.12.5/hossam-site-manager-windows-x64.zip";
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
    let app = e.at("새 앱");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mallang-site-manager"), app.join("mallang-site-manager.exe")).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_mallang-site-manager-background"), app.join("mallang-site-manager-background.exe")).unwrap();
    std::fs::copy(r"C:\Windows\System32\hostname.exe", app.join("mallang-site-manager-window.exe")).unwrap();
    let new = app.join("mallang-site-manager.exe");
    let began = std::time::Instant::now();
    ok(&e, &new, &["__migrate"]);
    // 방화벽 규칙이 걸린 Caddy 의 경로가 그대로여야 함
    assert!(old_data.join("secrets/key.txt").is_file() && !new_data.exists(), "{}", e.read("out.txt"));
    assert!(task(OLD_TASK).is_empty(), "{}", task(OLD_TASK));
    let xml = task(NEW_TASK);
    assert!(xml.contains("mallang-site-manager-background.exe") && xml.contains(&*old_data.to_string_lossy()) && !xml.contains("<Enabled>false"), "{xml}");
    let mut new_run = serve(&e, &new, port);
    until("새 앱의 사이트", open);
    println!("사이트가 다시 열릴 때까지 {:.1}초", began.elapsed().as_secs_f64());
    assert!(ok(&e, &new, &["list"]).contains("\"web\""));
    assert!(talk.try_wait().unwrap().is_none(), "열려 있던 MCP 가 끝남");

    // MCP 등록. 빈칸, 한글, 따옴표가 든 값이 .cmd 를 거쳐도 그대로임
    let mark = old_data.join("run/move-mcp");
    let tries = |n: &str| std::fs::read_to_string(&mark).is_ok_and(|t| t == n);
    until("MCP 등록을 옮겨 봄", || tries("1"));
    let claude: Value = serde_json::from_str(&e.read("claude 설정/.claude.json")).unwrap();
    let command = new.to_string_lossy();
    assert_eq!(claude["mcpServers"], json!({"mallang-site-manager": {"type": "stdio", "command": command, "args": ["mcp"], "env": {"A": VALUE}}}));
    let codex = e.read("codex 설정/config.toml");
    assert!(codex.contains(&format!("command = {}\n", json!(command))) && codex.contains(&format!("A = {}\n", json!(VALUE))) && !codex.contains("servers.hsm"), "{codex}");
    assert!(e.read("run.txt").contains("가짜 오류"), "{}", e.read("run.txt"));
    // 끝내 옮기지 못하면 세 번에서 그만두고 알림
    for n in [Some("2"), None] {
        ok(&e, &new, &["manager", "stop"]);
        let _ = new_run.wait();
        new_run = serve(&e, &new, port);
        until("MCP 등록을 다시 옮겨 봄", || n.map_or(!mark.exists(), tries));
    }
    assert!(std::fs::read_to_string(old_data.join("notice.txt")).unwrap().contains("가짜 오류"));

    // 되돌리기: 0.12.5 를 다시 켜면 그대로 쓰고, 그 뒤에 올려도 다시 이어받음
    run(&e, &new, &["autostart", "off"]);
    assert!(task(NEW_TASK).is_empty());
    ok(&e, &new, &["manager", "stop"]);
    for c in [&mut talk, &mut old_run, &mut new_run] {
        let _ = c.kill();
        let _ = c.wait();
    }
    run(&e, &old, &["autostart", "on"]);
    let mut old_run = serve(&e, &old, port);
    until("0.12.5 로 되돌린 사이트", open);
    assert!(task(OLD_TASK).contains("hsm-background.exe"));
    ok(&e, &new, &["__migrate"]);
    assert!(task(OLD_TASK).is_empty() && task(NEW_TASK).contains("mallang-site-manager-background.exe"));

    let mut new_run = serve(&e, &new, port);
    run(&e, &new, &["autostart", "off"]);
    ok(&e, &new, &["apache_control", "action=stop"]);
    ok(&e, &new, &["manager", "stop"]);
    for c in [&mut old_run, &mut new_run] {
        let _ = c.kill();
        let _ = c.wait();
    }
    let _ = std::fs::remove_dir_all(&old_data);
    let _ = std::fs::remove_dir_all(orca.ancestors().nth(3).unwrap());
}
