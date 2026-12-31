//! 통합 시험이 함께 쓰는 도구. 빌드한 hsm 을 임시 데이터 폴더와 빈 포트로 실제로 띄움.
//! Apache 는 운영체제나 CI 에 있는 것을 따로 만든 설정으로 띄움.
//! HSM_TEST_EXE 를 주면 빌드한 것 대신 그 실행 파일(배포한 앱 등)을 시험함.
#![allow(dead_code)] // 시험 파일마다 쓰는 것이 다름

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

pub const WIN: bool = cfg!(windows);

/// 겹치지 않는 빈 포트. Windows 의 Caddy 관리 주소가 관리자 포트 + 1 이라 하나씩 띄움
pub fn port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let base = 26000 + (std::process::id() % 300) as u16 * 20;
    loop {
        let p = base + NEXT.fetch_add(2, Ordering::SeqCst);
        if TcpListener::bind(("127.0.0.1", p)).is_ok() && TcpListener::bind(("127.0.0.1", p + 1)).is_ok() {
            return p;
        }
    }
}

/// GitHub Actions 에서 브랜치를 빌드하는 중인지
pub fn on_actions() -> bool {
    let is = |k: &str, v: &str| std::env::var(k).is_ok_and(|x| x == v);
    is("GITHUB_ACTIONS", "true") && is("GITHUB_REF_TYPE", "branch")
}

/// 같은 파일의 시험을 하나씩 돌림. 함께 띄운 관리자는 같은 안쪽 포트를 고르고, 다른 시험이 띄운 콘솔 창도 보임
pub fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Env {
    pub root: PathBuf,
    pub online: bool,
}

impl Env {
    pub fn new(name: &str, online: bool, mut config: Value) -> Env {
        let root = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("hsm-{name}-{}", std::process::id()));
        // Windows 의 \\?\ 는 Apache 가 읽지 못함
        let root = PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
        let e = Env { root, online };
        config["port"] = json!(port());
        if config.get("httpd").is_none() {
            // 이 컴퓨터의 Apache 를 건드리지 않게 막음
            config["httpd"] = json!("/no/httpd");
            config["httpdConf"] = json!(e.path("no.conf"));
        }
        e.put("data/config.json", &config.to_string());
        e
    }

    pub fn at(&self, p: &str) -> PathBuf {
        self.root.join(p)
    }

    pub fn path(&self, p: &str) -> String {
        self.at(p).to_string_lossy().replace('\\', "/")
    }

    pub fn put(&self, p: &str, text: &str) {
        let p = self.at(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    pub fn read(&self, p: &str) -> String {
        std::fs::read_to_string(self.at(p)).unwrap_or_default()
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let exe = std::env::var("HSM_TEST_EXE").unwrap_or(env!("CARGO_BIN_EXE_mallang-site-manager").into());
        let mut c = Command::new(exe);
        c.args(args).stdin(Stdio::null()).env("HSM_DATA_DIR", self.at("data")).env("HSM_NO_TRAY", "1").env_remove("CLAUDE_CONFIG_DIR").env_remove("CODEX_HOME");
        if !self.online {
            c.env("https_proxy", "http://127.0.0.1:9"); // Caddy 를 받지 않음
        }
        if self.at("home").exists() {
            c.env("HOME", self.at("home"));
        }
        c
    }

    /// (성공했는지, 표준 출력, 표준 오류)
    pub fn run(&self, args: &[&str]) -> (bool, String, String) {
        let out = self.command(args).output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    }

    /// 실패해야 하는 명령의 오류 글
    pub fn fails(&self, args: &[&str]) -> String {
        let (ok, out, err) = self.run(args);
        assert!(!ok, "실패해야 함: {args:?} {out}");
        err
    }

    pub fn hsm(&self, args: &[&str]) -> Value {
        let (ok, out, err) = self.run(args);
        assert!(ok, "{args:?}: {out}{err}\n{}", self.read("data/logs/manager.log"));
        serde_json::from_str(&out).unwrap_or(Value::String(out))
    }

    pub fn kept(&self, prefix: &str) -> Vec<String> {
        std::fs::read_dir(self.at("data")).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(prefix)).collect()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.run(&["apache_control", "action=stop"]);
        self.run(&["manager", "stop"]);
        if std::thread::panicking() {
            eprintln!("시험 폴더: {}", self.root.display());
        } else {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

/// 관리자가 떠 있는지
pub fn up(e: &Env) -> bool {
    let config: Value = serde_json::from_str(&e.read("data/config.json")).unwrap();
    TcpStream::connect(("127.0.0.1", config["port"].as_u64().unwrap() as u16)).is_ok()
}

/// 주소를 다듬지 않고 그대로 보냄. (상태, 본문). 연결하지 못하면 0
pub fn get(port: u16, path: &str) -> (u16, String) {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else { return (0, String::new()) };
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).into_owned();
    (text.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), text)
}

pub fn until(what: &str, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(120);
    while !ok() {
        assert!(Instant::now() < end, "120초 안에 되지 않음: {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// (실행 파일, 설정의 앞부분)
fn apache(e: &Env) -> (String, String) {
    let load = |dir: &str, names: &[&str]| names.iter().map(|m| format!("LoadModule {m}_module {dir}/mod_{m}.so\n")).collect::<String>();
    let common = ["authz_core", "authz_host", "dir", "log_config", "setenvif", "env", "headers", "autoindex"];
    if WIN {
        // 등록된 서비스와 섞이지 않게 복사해 씀
        let from = std::env::var("HSM_TEST_APACHE").unwrap_or("C:/tools/Apache24".into());
        for d in ["bin", "modules", "conf"] {
            copy(&Path::new(&from).join(d), &e.at("Apache24").join(d));
        }
        let home = e.path("Apache24");
        return (format!("{home}/bin/httpd.exe"), format!("ServerRoot \"{home}\"\n{}", load("modules", &common)));
    }
    std::fs::create_dir_all(e.at("locks")).unwrap();
    ("/usr/sbin/httpd".into(), format!("ServerRoot \"/usr\"\nMutex \"file:{}\" default\n{}{}", e.path("locks"), load("libexec/apache2", &["mpm_prefork", "unixd"]), load("libexec/apache2", &common)))
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for f in std::fs::read_dir(from).unwrap_or_else(|e| panic!("{}: {e}", from.display())).flatten() {
        if f.path().is_dir() { copy(&f.path(), &to.join(f.file_name())) } else { std::fs::copy(f.path(), to.join(f.file_name())).map(|_| ()).unwrap() }
    }
}

pub fn with_apache(name: &str, online: bool) -> (Env, u16) {
    let mut e = Env::new(name, online, json!({}));
    let (exe, head) = apache(&e);
    let main = port();
    e.put("www/index.html", "main");
    // PHP 모듈은 이름만 적음. IfDefine 안이라 Apache 는 읽지 않고, 앱은 PHP 가 연결된 것으로 봄
    e.put("httpd.conf", &format!(
        "{head}<IfDefine NO_PHP_IN_TEST>\nLoadModule php_module no/php.so\n</IfDefine>\nPidFile \"{0}/httpd.pid\"\nListen 127.0.0.1:{main}\nServerName localhost\nDocumentRoot \"{0}/www\"\nErrorLog \"{0}/error.log\"\n<Directory />\n    AllowOverride none\n    Require all denied\n</Directory>\n<Directory \"{0}/www\">\n    Require all granted\n</Directory>\n",
        e.path("")
            .trim_end_matches('/')
    ));
    let port = port();
    e.put("data/config.json", &json!({"port": port, "httpd": exe, "httpdConf": e.path("httpd.conf")}).to_string());
    e.online = online;
    (e, main)
}
