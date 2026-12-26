//! 빌드한 hsm 을 임시 데이터 폴더와 다른 포트로 띄워 봄. 실제 데이터, 자동 시작 등록(맥), hosts 파일은 건드리지 않음.
//! 다른 판으로 돌려 볼 때는 HSM_TEST_EXE 에 실행 파일을 적음.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

struct Env {
    root: PathBuf,
    port: u16,
}

fn exe() -> PathBuf {
    std::env::var_os("HSM_TEST_EXE").map_or_else(|| env!("CARGO_BIN_EXE_hsm").into(), PathBuf::from)
}

impl Env {
    fn new(name: &str, port: u16) -> Env {
        let root = std::env::temp_dir().join(format!("hsm-e2e-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("home")).unwrap();
        let root = if cfg!(windows) { root } else { root.canonicalize().unwrap() };
        let e = Env { root, port };
        // httpd: 사용자의 Apache 를 건드리지 않게 막음
        e.put("data/config.json", &json!({"port": port, "httpd": "/no/httpd", "httpdConf": e.root.join("no.conf")}).to_string());
        e
    }

    fn put(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(exe());
        c.args(args).env("HSM_DATA_DIR", self.root.join("data")).env("HSM_NO_TRAY", "1").env_remove("CLAUDE_CONFIG_DIR").env_remove("CODEX_HOME");
        // Caddy 를 내려받지 않게 막음
        c.env("https_proxy", "http://127.0.0.1:9").stdin(Stdio::null());
        if !cfg!(windows) {
            c.env("HOME", self.root.join("home"));
        }
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let r = self.run(args);
        assert!(r.status.success(), "{args:?}: {}{}", text(&r.stdout), text(&r.stderr));
        text(&r.stdout)
    }

    fn fails(&self, args: &[&str]) -> String {
        let r = self.run(args);
        assert!(!r.status.success(), "실패해야 함: {args:?}");
        text(&r.stderr)
    }

    fn up(&self) -> bool {
        std::net::TcpStream::connect(("127.0.0.1", self.port)).is_ok()
    }

    #[allow(dead_code)]
    fn list(&self) -> Value {
        serde_json::from_str(&self.ok(&["list"])).unwrap()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = self.run(&["manager", "stop"]);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn closed_output_is_not_an_error() {
    let e = Env::new("pipe", 4611);
    let mut child = e.command(&["help"]).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    drop(child.stdout.take());
    let r = child.wait_with_output().unwrap();
    assert_eq!(text(&r.stderr), "");
    assert!(r.status.success());
}

#[test]
fn names_other_manager_on_same_port() {
    let (a, b) = (Env::new("one", 4612), Env::new("two", 4612));
    a.ok(&["manager", "start"]);
    b.put("data/token", "다른 폴더의 토큰");
    let why = b.fails(&["list"]);
    assert!(why.contains("4612") && why.contains("config.json") && why.contains("다른 포트"), "{why}");
}

/// 자동 시작을 등록하지 못해도 켜져 있던 관리자는 살아 있어야 함
#[cfg(target_os = "macos")]
#[test]
fn failed_autostart_keeps_manager() {
    use std::os::unix::fs::PermissionsExt;
    let e = Env::new("autostart", 4613);
    let agents = e.root.join("home/Library/LaunchAgents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::set_permissions(&agents, std::fs::Permissions::from_mode(0o555)).unwrap();
    e.ok(&["manager", "start"]);
    let why = e.fails(&["autostart", "on"]);
    assert!(e.up(), "{why}");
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
    let e = Env::new("task A&B%20", 4614);
    let tasks = || {
        let r = Command::new("schtasks").args(["/Query", "/XML"]).output().unwrap();
        let all = text(&r.stdout);
        let data = e.root.join("data").to_string_lossy().replace('&', "&amp;");
        all.split("<Task ").find(|t| t.contains(&data)).unwrap_or("").to_string()
    };
    // 화면 세션이 없는 곳(Actions)에서는 등록까지만 되고 작업이 관리자를 띄우지 못할 수 있음
    let on = e.run(&["autostart", "on"]);
    let xml = tasks();
    assert!(xml.contains("<TimeTrigger>") && xml.contains("hsm-background.exe"), "{}{xml}", text(&on.stderr));
    e.ok(&["manager", "stop"]);
    let xml = tasks();
    assert!(!e.up());
    assert!(xml.contains("<LogonTrigger>") && !xml.contains("<TimeTrigger>") && !xml.contains("<Enabled>false</Enabled>"), "{xml}");
    let _ = e.run(&["autostart", "off"]);
    assert_eq!(tasks(), "");
}

/// 창 없는 실행 파일이 & 와 % 가 든 폴더에서도 관리자를 띄우고, 관리자가 끝나면 함께 끝나야 함
#[test]
fn background_runs_manager() {
    let e = Env::new("bg A&B%20", 4615);
    let log = e.root.join("data/manager.log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_hsm-background"))
        .args([&log, &e.root.join("data")])
        .env("HSM_NO_TRAY", "1")
        .env("https_proxy", "http://127.0.0.1:9")
        .spawn()
        .unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !e.up() {
        assert!(std::time::Instant::now() < end, "{}", std::fs::read_to_string(&log).unwrap_or_default());
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    e.ok(&["manager", "stop"]);
    assert!(child.wait().unwrap().success());
    assert!(log.exists());
}
