//! 여러 곳에서 함께 쓰는 경로, 파일, 명령 실행 함수. hsm/util.py 대응.
#![allow(dead_code)] // 채우는 동안 아직 부르지 않는 함수가 있음

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

pub const WIN: bool = cfg!(windows);

/// 사용자에게 그대로 보여 줄 오류. Python 의 HsmError 와 같이 글 하나만 들고 다님
#[derive(Debug, Clone, PartialEq)]
pub struct HsmError(pub String);

impl fmt::Display for HsmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HsmError {}

impl From<std::io::Error> for HsmError {
    fn from(e: std::io::Error) -> Self {
        HsmError(e.to_string())
    }
}

impl From<serde_json::Error> for HsmError {
    fn from(e: serde_json::Error) -> Self {
        HsmError(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, HsmError>;

/// `bail!("...")` 은 `return Err(HsmError(format!(...)))`
#[macro_export]
macro_rules! bail {
    ($($arg:tt)*) => { return Err($crate::util::HsmError(format!($($arg)*))) };
}

pub fn home() -> &'static Path {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let var = if WIN { "USERPROFILE" } else { "HOME" };
        std::env::var_os(var).map(PathBuf::from).unwrap_or_default()
    })
}

fn default_data_dir() -> PathBuf {
    if WIN {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Roaming"));
        return appdata.join("hossam-site-manager");
    }
    home().join("Library").join("Application Support").join("hossam-site-manager")
}

/// 데이터 폴더. HSM_DATA_DIR 이 있으면 그것(시험용)
pub fn data() -> &'static Path {
    static DATA: OnceLock<PathBuf> = OnceLock::new();
    DATA.get_or_init(|| match std::env::var_os("HSM_DATA_DIR") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => default_data_dir(),
    })
}

/// 사이트 쪽 Python·Node 가 실행하는 파일(hsm_launcher.py, hsm_stop.cjs)이 있는 폴더.
/// 묶음 안: 맥은 Contents/Resources/hsm/assets, Windows 는 실행 파일 옆 hsm/assets.
/// 개발 중(cargo run)에는 저장소의 hsm/assets
pub fn assets() -> &'static Path {
    static ASSETS: OnceLock<PathBuf> = OnceLock::new();
    ASSETS.get_or_init(|| {
        if let Ok(exe) = std::env::current_exe() {
            let dir = exe.parent().unwrap_or(Path::new("."));
            let bundled = if WIN { dir.join("hsm").join("assets") } else { dir.join("../Resources/hsm/assets") };
            if bundled.join("hsm_launcher.py").exists() {
                return bundled;
            }
        }
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../hsm/assets")
    })
}

/// 데이터 폴더 안의 자주 쓰는 경로. 이름과 위치는 Python 판과 같아야 함(이미 설치한 컴퓨터의 데이터를 그대로 씀)
pub mod paths {
    use super::data;
    use std::path::PathBuf;

    pub fn config() -> PathBuf { data().join("config.json") }
    pub fn sites() -> PathBuf { data().join("sites.json") }
    pub fn token() -> PathBuf { data().join("token") }
    pub fn logs() -> PathBuf { data().join("logs") }
    pub fn manager_log() -> PathBuf { logs().join("manager.log") }
    pub fn caddy_log() -> PathBuf { logs().join("caddy.log") }
    pub fn site_logs(id: &str) -> PathBuf { logs().join(id) }
    pub fn app_log(id: &str) -> PathBuf { site_logs(id).join("app.log") }
    pub fn access_log(id: &str) -> PathBuf { site_logs(id).join("access.log") }
    pub fn envs(id: &str) -> PathBuf { data().join("envs").join(id) }
    pub fn secrets(id: &str) -> PathBuf { data().join("secrets").join(id) }
    pub fn run() -> PathBuf { data().join("run") }
    pub fn bin() -> PathBuf { data().join("bin") }
    pub fn apache() -> PathBuf { data().join("apache") }
    pub fn update_error() -> PathBuf { data().join("update-error.txt") }
    pub fn update_skip() -> PathBuf { data().join("update.json") }
}

/// 관리자 포트의 기본값
pub const DEFAULT_PORT: u16 = 4480;

/// config.json. 없어도 됨. port: 관리자 포트, python·node·php·httpd·httpdConf: 실행 파일·설정의 절대 경로
#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    pub raw: Map<String, Value>,
}

impl Config {
    /// 글자 항목(python, node, php, httpd, httpdConf)
    pub fn text(&self, key: &str) -> Option<&str> {
        self.raw.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
    }
}

/// 부를 때마다 파일을 다시 읽음(Python 과 같음. 관리자가 떠 있는 동안 고쳐도 반영됨)
pub fn config() -> Config {
    let raw = match read_json(&paths::config(), Value::Object(Map::new())) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let port = raw.get("port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()).unwrap_or(DEFAULT_PORT);
    Config { port, raw }
}

pub fn read_json(path: &Path, fallback: Value) -> Result<Value> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(fallback),
        Err(e) => Err(e.into()),
    }
}

/// 임시 파일에 쓴 뒤 이름을 바꿔, 쓰다 죽어도 반쯤 쓴 파일이 남지 않게 함. 현재 사용자만 읽음
pub fn write_private(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(&tmp)?.write_all(text.as_bytes())?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Python 의 json.dumps(value, ensure_ascii=False, indent=2) + "\n" 과 같은 꼴
pub fn write_json(path: &Path, value: &Value) -> Result<()> {
    write_private(path, &(serde_json::to_string_pretty(value)? + "\n"))
}

/// 64자리 소문자 16진수 SHA-256
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// 데이터 폴더 경로의 SHA-256 앞부분. 자동 시작 이름(8자)과 중복 실행 이름(12자)에 씀. Python 의 str(DATA) 와 같은 글자로 계산해야 같은 값이 나옴
pub fn data_hash(len: usize) -> String {
    sha256_hex(data().to_string_lossy().as_bytes())[..len].to_string()
}

/// 자식에게 넘길 환경 변수. 맥의 Python 이 남기는 __PYVENV_LAUNCHER__ 는 뺌(다른 가상 환경의 Python 이 엉뚱한 환경을 씀)
pub fn child_env(cmd: &mut Command, extra: &[(&str, &str)]) {
    cmd.env_remove("__PYVENV_LAUNCHER__");
    for (k, v) in extra {
        cmd.env(k, v);
    }
}

/// Windows 에서 자식 프로세스가 검은 창을 띄우지 않게 함(CREATE_NO_WINDOW)
pub fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let _ = cmd;
}

/// 명령을 실행해 (종료 코드, 표준 출력과 오류를 합친 글)을 돌려줌. Python 의 util.run 과 같은 약속:
/// 실행하지 못하면 127, timeout 초 안에 끝나지 않으면 죽이고 124
pub fn run(cmd: &[&str], cwd: Option<&Path>, env: &[(&str, &str)], timeout: f64, input: Option<&str>) -> (i32, String) {
    use std::io::Read;
    use std::process::Stdio;
    let Some((program, args)) = cmd.split_first() else { return (127, "빈 명령".into()) };
    let mut c = Command::new(program);
    c.args(args);
    if let Some(dir) = cwd {
        c.current_dir(dir);
    }
    child_env(&mut c, env);
    no_window(&mut c);
    let (mut reader, writer) = match std::io::pipe() {
        Ok(p) => p,
        Err(e) => return (127, e.to_string()),
    };
    let Ok(writer2) = writer.try_clone() else { return (127, "파이프를 만들지 못함".into()) };
    c.stdout(writer).stderr(writer2).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => return (127, e.to_string()),
    };
    drop(c); // 부모 쪽 쓰기 끝을 닫아야 자식이 끝날 때 읽기가 끝남
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let text = text.to_string();
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
    let out = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = reader.read_to_end(&mut buf);
        buf
    });
    let end = Instant::now() + Duration::from_secs_f64(timeout);
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(1),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return (124, format!("{}초 안에 끝나지 않음: {program}", timeout as i64));
            }
        }
    };
    let bytes = out.join().unwrap_or_default();
    (code, String::from_utf8_lossy(&bytes).into_owned())
}

pub fn powershell(script: &str) -> (i32, String) {
    let full = format!("[Console]::OutputEncoding = [Text.Encoding]::UTF8; {script}");
    run(&["powershell.exe", "-NoProfile", "-Command", &full], None, &[], 30.0, None)
}

/// Windows 의 「도메인\사용자」
pub fn windows_user() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    match std::env::var("USERDOMAIN") {
        Ok(d) if !d.is_empty() => format!("{d}\\{user}"),
        _ => user,
    }
}

/// UTC 지금 시각, Python 의 datetime.now(timezone.utc).isoformat(timespec="milliseconds") 와 같은 꼴
pub fn utc_now_iso() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let (secs, ms) = (now.as_secs() as i64, now.subsec_millis());
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // 1970-01-01 부터의 날 수를 연·월·일로(Howard Hinnant 의 civil_from_days)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}+00:00", rem / 3600, rem / 60 % 60, rem % 60)
}

static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 줄마다 시각을 붙여 덧붙임. 5MB 를 넘으면 <path>.1 로 넘기고 새로 씀(옛것 하나만 남김)
pub fn append_log(path: &Path, text: &str) -> Result<()> {
    let ts = utc_now_iso();
    let lines: String = text.lines().filter(|l| !l.trim().is_empty()).map(|l| format!("{ts} {l}\n")).collect();
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::metadata(path).map(|m| m.len() > 5 * 1024 * 1024).unwrap_or(false) {
        let mut old = path.as_os_str().to_os_string();
        old.push(".1");
        std::fs::rename(path, old)?;
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)?.write_all(lines.as_bytes())?;
    Ok(())
}

// 아래는 util.py 에서 옮길 함수. 묶음 A(PORTING.md) 몫
// ensure_data_dir(맥 700, Windows icacls), is_port_free(127.0.0.1 과 0.0.0.0 둘 다), lan_host(en* 장치 먼저, 10초 기억)

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_merges_output_and_reports_codes() {
        if WIN {
            return;
        }
        let (code, out) = run(&["sh", "-c", "echo out; echo err >&2; exit 3"], None, &[], 5.0, None);
        assert_eq!(code, 3);
        assert!(out.contains("out") && out.contains("err"));
        assert_eq!(run(&["cat"], None, &[], 5.0, Some("hi")), (0, "hi".to_string()));
        assert_eq!(run(&["sleep", "5"], None, &[], 0.2, None).0, 124);
        assert_eq!(run(&["/no/such/program"], None, &[], 1.0, None).0, 127);
    }

    #[test]
    fn iso_time_shape() {
        let t = utc_now_iso();
        assert_eq!(t.len(), "2026-12-16T09:52:00.123+00:00".len());
        assert!(t.ends_with("+00:00") && t.as_bytes()[10] == b'T');
    }
}
