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
    pub fn certs() -> PathBuf { data().join("certs.json") }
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

/// 운영체제 휴지통으로 옮김. 옮기지 못하면 파일을 그대로 두고 오류를 냄
pub fn trash(path: &Path) -> Result<()> {
    move_to_trash(path).map_err(|why| HsmError(format!("휴지통으로 옮기지 못함: {}: {why}", path.display())))
}

#[cfg(target_os = "macos")]
fn move_to_trash(path: &Path) -> std::result::Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    objc2::rc::autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).map_err(|e| e.localizedDescription().to_string())
    })
}

/// 휴지통에 넣을 수 없는 파일(네트워크 드라이브, 휴지통을 끈 드라이브)을 영구 삭제하지 않게 FOF_WANTNUKEWARNING 을 줌
#[cfg(windows)]
fn move_to_trash(path: &Path) -> std::result::Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW};
    // 경로 목록이라 끝에 0 이 둘 필요함
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING) as u16;
    let code = unsafe { SHFileOperationW(&mut op) };
    if code != 0 || op.fAnyOperationsAborted != 0 || path.exists() { Err(format!("오류 {code:#x}")) } else { Ok(()) }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn move_to_trash(_path: &Path) -> std::result::Result<(), String> {
    Err("이 운영체제에서는 되지 않음".into())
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

/// 1970년부터 초로 준 시각을 Python 의 datetime.fromtimestamp(t, timezone.utc).isoformat(timespec="milliseconds") 꼴로
pub fn utc_iso(t: f64) -> String {
    let ms_total = (t * 1000.0).floor() as i64;
    let (secs, ms) = (ms_total.div_euclid(1000), ms_total.rem_euclid(1000));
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

/// 지금 시각(1970년부터 초)
pub fn now_secs() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

/// UTC 지금 시각, Python 의 datetime.now(timezone.utc).isoformat(timespec="milliseconds") 와 같은 꼴
pub fn utc_now_iso() -> String {
    utc_iso(now_secs())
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

/// 데이터 폴더를 현재 사용자만 읽게 함
pub fn ensure_data_dir() -> Result<()> {
    std::fs::create_dir_all(data())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(data(), std::fs::Permissions::from_mode(0o700))?;
    }
    if WIN {
        // Windows 는 모드 비트가 없어 상속을 끊고 사용자와 SYSTEM(S-1-5-18)만 남김
        let _ = only_me(data(), "(OI)(CI)F");
    }
    Ok(())
}

/// Windows 에서 파일이나 폴더를 이 사용자와 SYSTEM 만 쓰게 함. rights 는 icacls 의 권한 글자
pub fn only_me(path: &Path, rights: &str) -> Result<()> {
    let me = format!("{}:{rights}", windows_user());
    let system = format!("*S-1-5-18:{rights}");
    let (code, text) = run(&["icacls", &path.to_string_lossy(), "/inheritance:r", "/grant:r", &me, &system], None, &[], 30.0, None);
    if code != 0 {
        crate::bail!("권한을 정하지 못함: {}", text.trim());
    }
    Ok(())
}

/// 포트가 비었는지. 0.0.0.0 으로 열어도 127.0.0.1 만 쓰는 다른 프로그램과 겹치지 않아 두 주소를 모두 봄
pub fn is_port_free(port: u16) -> bool {
    ["127.0.0.1", "0.0.0.0"].iter().all(|host| can_listen(host, port))
}

#[cfg(unix)]
fn can_listen(host: &str, port: u16) -> bool {
    // std 의 TcpListener 는 유닉스에서 SO_REUSEADDR 를 켬(Python 판과 같음)
    std::net::TcpListener::bind((host, port)).is_ok()
}

/// Windows 는 SO_EXCLUSIVEADDRUSE 를 켜야 남이 연 포트를 겹쳐 열지 못함
#[cfg(windows)]
fn can_listen(host: &str, port: u16) -> bool {
    use windows_sys::Win32::Networking::WinSock::*;
    let Ok(ip) = host.parse::<std::net::Ipv4Addr>() else { return false };
    unsafe {
        let mut wsa: WSADATA = std::mem::zeroed();
        WSAStartup(0x0202, &mut wsa);
        let s = socket(AF_INET as i32, SOCK_STREAM, IPPROTO_TCP);
        if s == INVALID_SOCKET {
            return false;
        }
        let on: i32 = 1;
        setsockopt(s, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, &on as *const i32 as *const u8, 4);
        let mut addr: SOCKADDR_IN = std::mem::zeroed();
        addr.sin_family = AF_INET;
        addr.sin_port = port.to_be();
        addr.sin_addr.S_un.S_addr = u32::from_ne_bytes(ip.octets());
        let ok = bind(s, &addr as *const SOCKADDR_IN as *const SOCKADDR, std::mem::size_of::<SOCKADDR_IN>() as i32) == 0
            && listen(s, 1) == 0;
        closesocket(s);
        WSACleanup();
        ok
    }
}

static LAN: std::sync::Mutex<Option<(Instant, Option<String>)>> = std::sync::Mutex::new(None);

/// 휴대폰이 닿을 이 컴퓨터의 주소. 화면이 2초마다 물으므로 10초 동안 기억함
pub fn lan_host() -> Option<String> {
    let mut saved = LAN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, host)) = saved.as_ref() {
        if at.elapsed() < Duration::from_secs(10) {
            return host.clone();
        }
    }
    let mut found = None;
    if !WIN {
        // VPN 이 켜져 있으면 기본 경로가 VPN 주소라서 실제 네트워크 장치(en*)를 먼저 봄
        found = en_address(&run(&["/sbin/ifconfig"], None, &[], 30.0, None).1);
    }
    if found.is_none() {
        // UDP 라 실제로 보내는 것은 없고 나갈 주소만 정해짐
        found = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr()))
            .ok()
            .map(|a| a.ip().to_string());
    }
    *saved = Some((Instant::now(), found.clone()));
    found
}

/// ifconfig 출력에서 en* 장치의 첫 IPv4 주소(169.254.* 제외)
fn en_address(text: &str) -> Option<String> {
    let mut blocks: Vec<String> = Vec::new();
    for line in text.lines() {
        if !line.starts_with(|c: char| c.is_whitespace()) || blocks.is_empty() {
            blocks.push(String::new());
        }
        let b = blocks.last_mut().unwrap();
        b.push_str(line);
        b.push('\n');
    }
    for block in blocks {
        let name = block.split(':').next().unwrap_or("");
        let is_en = name.len() > 2 && name.starts_with("en") && name[2..].chars().all(|c| c.is_ascii_digit());
        if !is_en {
            continue;
        }
        let mut words = block.split_whitespace();
        while let Some(w) = words.next() {
            if w == "inet" {
                if let Some(ip) = words.next().filter(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok()) {
                    if !ip.starts_with("169.254.") {
                        return Some(ip.to_string());
                    }
                }
                break;
            }
        }
    }
    None
}

/// PATH 에서 실행 파일을 찾음(Python 의 shutil.which). Windows 는 PATHEXT 의 확장자도 붙여 봄
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts: Vec<String> = if WIN {
        std::env::var("PATHEXT").unwrap_or(".COM;.EXE;.BAT;.CMD".into()).split(';').map(|e| e.to_lowercase()).collect()
    } else {
        vec![String::new()]
    };
    for dir in std::env::split_paths(&path) {
        for ext in &exts {
            let p = dir.join(format!("{name}{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// 로컬의 평문 HTTP 요청 하나. (상태 코드, 본문). Connection: close 로 보내 끝까지 읽음
pub fn http_request(stream: &mut (impl std::io::Read + Write), method: &str, path: &str, body: Option<&str>) -> std::io::Result<(u16, String)> {
    http_request_host(stream, "localhost", method, path, body)
}

/// Host 머리글을 정해 보냄. Caddy 의 TCP 관리 API 는 듣는 주소와 같은 Host(127.0.0.1:포트)만 받음
pub fn http_request_host(stream: &mut (impl std::io::Read + Write), host: &str, method: &str, path: &str, body: Option<&str>) -> std::io::Result<(u16, String)> {
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    if let Some(b) = body {
        head += &format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len());
    } else if method != "GET" {
        head += "Content-Length: 0\r\n";
    }
    head += "\r\n";
    stream.write_all(head.as_bytes())?;
    if let Some(b) = body {
        stream.write_all(b.as_bytes())?;
    }
    stream.flush()?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| std::io::Error::other("HTTP 응답이 아님"))?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut body = raw[split + 4..].to_vec();
    let status = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).ok_or_else(|| std::io::Error::other("HTTP 응답이 아님"))?;
    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        body = dechunk(&body);
    }
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

fn dechunk(mut raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = raw.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(String::from_utf8_lossy(&raw[..eol]).split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        if size == 0 || raw.len() < eol + 2 + size {
            break;
        }
        out.extend_from_slice(&raw[eol + 2..eol + 2 + size]);
        raw = &raw[(eol + 4 + size).min(raw.len())..];
    }
    out
}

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

    /// 시험 파일(hsm-trash-*)은 휴지통에 남음
    #[test]
    fn trash_keeps_a_copy() {
        #[cfg(windows)]
        fn count() -> i64 {
            use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};
            let mut info: SHQUERYRBINFO = unsafe { std::mem::zeroed() };
            info.cbSize = size_of::<SHQUERYRBINFO>() as u32;
            unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
            info.i64NumItems
        }
        let path = std::env::temp_dir().join(format!("hsm-trash-{} 시험.txt", std::process::id()));
        std::fs::write(&path, "x").unwrap();
        #[cfg(windows)]
        let before = count();
        trash(&path).unwrap();
        assert!(!path.exists());
        #[cfg(windows)]
        assert_eq!(count(), before + 1);
        assert!(trash(&path).is_err());
    }

    #[test]
    fn iso_time_matches_python() {
        // datetime.fromtimestamp(1765880000.1239, timezone.utc).isoformat(timespec="milliseconds")
        assert_eq!(utc_iso(1765880000.1239), "2025-12-16T10:13:20.123+00:00");
        assert_eq!(utc_iso(951782400.0), "2000-02-29T00:00:00.000+00:00");
    }

    #[test]
    fn finds_en_address() {
        let text = "lo0: flags=8049<UP>\n\tinet 127.0.0.1 netmask 0xff000000\nutun0: flags\n\tinet 10.8.0.2\nen0: flags=8863<UP>\n\tether aa\n\tinet 192.168.0.7 netmask 0xffffff00\n";
        assert_eq!(en_address(text).as_deref(), Some("192.168.0.7"));
        assert_eq!(en_address("en1: x\n\tinet 169.254.1.2 netmask\n"), None);
    }

    #[test]
    fn iso_time_shape() {
        let t = utc_now_iso();
        assert_eq!(t.len(), "2026-12-16T09:52:00.123+00:00".len());
        assert!(t.ends_with("+00:00") && t.as_bytes()[10] == b'T');
    }
}
