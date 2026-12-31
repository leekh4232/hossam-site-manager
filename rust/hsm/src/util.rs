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

/// 데이터 폴더, 실행 파일, 자동 시작, MCP 등록에 함께 쓰는 이름
pub const NAME: &str = "mallang-site-manager";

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

pub fn default_data_dir() -> PathBuf {
    if WIN {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home().join("AppData").join("Roaming"));
        return appdata.join(NAME);
    }
    home().join("Library").join("Application Support").join(NAME)
}

/// 데이터 폴더. HSM_DATA_DIR 이 있으면 그것(시험용)
pub fn data() -> &'static Path {
    static DATA: OnceLock<PathBuf> = OnceLock::new();
    DATA.get_or_init(|| match std::env::var_os("HSM_DATA_DIR") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        // 옛 폴더를 옮기지 못했으면 그대로 씀. 창(window/src/backend.cpp 의 dataDir)도 같은 기준
        _ => crate::legacy::old_data().filter(|old| old.is_dir() && !default_data_dir().exists()).unwrap_or_else(default_data_dir),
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
    /// 창과 명령줄이 사용자에게 알릴 글. 창이 보여 주면 지움
    pub fn notice() -> PathBuf { data().join("notice.txt") }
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
    read_config().0
}

/// config.json 에서 쓰지 못해 기본값을 쓰는 것이 있으면 그 까닭
pub fn config_problem() -> Option<String> {
    read_config().1.map(|why| format!("설정 파일을 그대로 쓰지 못해 기본값으로 켬: {why}\n{}", paths::config().display()))
}

fn read_config() -> (Config, Option<String>) {
    match std::fs::read(paths::config()) {
        Ok(bytes) => parse_config(&bytes),
        Err(e) => (Config { port: DEFAULT_PORT, raw: Map::new() }, (e.kind() != std::io::ErrorKind::NotFound).then(|| e.to_string())),
    }
}

fn parse_config(bytes: &[u8]) -> (Config, Option<String>) {
    // 윈도우 메모장은 맨 앞에 BOM 을 붙이기도 함
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let (raw, mut why) = match serde_json::from_slice(bytes) {
        Ok(Value::Object(m)) => (m, None),
        Ok(_) => (Map::new(), Some("{ 로 시작해 } 로 끝나야 함".to_string())),
        Err(e) => (Map::new(), Some(format!("{}번째 줄 {}번째 글자가 JSON 형식에 맞지 않음. 윈도우 경로의 \\ 는 \\\\ 나 / 로 적음({e})", e.line(), e.column()))),
    };
    // 윈도우는 다음 번호도 Caddy 의 관리 주소로 씀
    let max = if WIN { u16::MAX - 1 } else { u16::MAX };
    let port = match raw.get("port").filter(|v| !v.is_null()) {
        None => DEFAULT_PORT,
        Some(v) => v.as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| (1..=max).contains(p)).unwrap_or_else(|| {
            why = Some(format!("port 는 1~{max} 의 숫자여야 함(지금 {v}). {DEFAULT_PORT} 를 씀"));
            DEFAULT_PORT
        }),
    };
    (Config { port, raw }, why)
}

pub fn read_json(path: &Path, fallback: Value) -> Result<Value> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(fallback),
        Err(e) => Err(e.into()),
    }
}

/// 다 써 둔 임시 파일. place 하기 전까지 원래 파일은 그대로임
pub struct Staged {
    tmp: PathBuf,
    path: PathBuf,
}

impl Staged {
    pub fn place(self) -> Result<()> {
        Ok(std::fs::rename(&self.tmp, &self.path)?)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.tmp); // 이름을 바꾼 뒤에는 없음
    }
}

/// 임시 파일에 쓴 뒤 이름을 바꿔, 쓰다 죽어도 반쯤 쓴 파일이 남지 않게 함. 현재 사용자만 읽음
pub fn write_private(path: &Path, text: &str) -> Result<()> {
    stage_private(path, text)?.place()
}

fn stage_private(path: &Path, text: &str) -> Result<Staged> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = with_tail(path, ".tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    let staged = Staged { tmp, path: path.into() };
    f.write_all(text.as_bytes())?;
    f.sync_all()?; // 이름을 바꾼 직후 전원이 끊겨도 빈 파일이 남지 않게 함
    Ok(staged)
}

/// 읽지 못하는 파일의 이름을 바꿔 남겨 둠. 바꾼 이름을 돌려줌
pub fn set_aside(path: &Path) -> std::io::Result<String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let stamp = utc_iso(now_secs())[..19].replace(['-', ':'], "");
    let kept = (0..).map(|n| format!("{name}.broken-{stamp}{}", if n == 0 { String::new() } else { format!("-{n}") })).find(|k| !path.with_file_name(k).exists()).unwrap();
    std::fs::rename(path, path.with_file_name(&kept))?;
    Ok(kept)
}

/// 이름 끝에 글자를 붙인 경로. sites.json → sites.json.bak
pub fn with_tail(path: &Path, tail: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(tail);
    name.into()
}

/// 마지막으로 잘 읽거나 저장한 내용의 사본
fn backup_of(path: &Path) -> PathBuf {
    with_tail(path, ".bak")
}

/// 사본을 남기지 못해도 하던 일에는 문제가 없어 기록만 함
pub fn keep_backup(path: &Path, value: &Value) {
    if let Err(e) = write_json(&backup_of(path), value) {
        eprintln!("{} 의 사본을 남기지 못함: {e}", path.display());
    }
}

/// 사용자의 자료를 읽음. 깨졌으면 원본의 이름을 바꿔 남기고, 마지막으로 잘 읽힌 사본에서 되살려 알림.
/// label: 알림에 쓸 이름, lost: 사본도 없을 때 할 일, count: 되살린 것의 수
pub fn load_kept<T>(path: &Path, label: &str, lost: &str, count: impl Fn(&T) -> String) -> Result<T>
where
    T: Default + PartialEq + serde::Serialize + serde::de::DeserializeOwned,
{
    use std::io::ErrorKind::NotFound;
    // 둘이 함께 되살리지 않게 함
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // 바깥 Err 는 읽지 못함(권한 등), 안쪽 None 은 깨짐
    let read = |p: &Path| std::fs::read(p).map(|b| serde_json::from_slice::<T>(&b).ok());
    let backup = read(&backup_of(path));
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let what = match read(path) {
        Ok(Some(value)) => {
            if !matches!(&backup, Ok(Some(b)) if *b == value) {
                keep_backup(path, &serde_json::to_value(&value)?);
            }
            return Ok(value);
        }
        Ok(None) => format!("{label}({file})이 깨져 있어 원본을 {} 로 남겨 둠.", set_aside(path)?),
        Err(e) if e.kind() == NotFound => {
            // 처음 켰거나 적어 둔 것이 없었음
            if matches!(&backup, Ok(Some(b)) if *b == T::default()) || matches!(&backup, Err(e) if e.kind() == NotFound) {
                return Ok(T::default());
            }
            format!("{label}({file})이 없어짐.")
        }
        Err(e) => return Err(e.into()),
    };
    let (value, then) = match backup {
        Ok(Some(value)) => {
            write_json(path, &serde_json::to_value(&value)?)?;
            let n = count(&value);
            (value, format!("마지막으로 잘 읽힌 사본에서 {n}를 되살림. 최근에 바꾼 것이 빠졌는지 확인"))
        }
        _ => (T::default(), format!("되살릴 사본이 없어 빈 목록으로 시작함. {lost}")),
    };
    notify(&format!("{what} {then}\n데이터 폴더: {}", data().display()));
    Ok(value)
}

/// 창과 명령줄이 알릴 글을 더함. 관리자를 다시 켜도 창이 보여 줄 때까지 남음
pub fn notify(text: &str) {
    eprintln!("{text}");
    let all = match notice() {
        Some(old) if old.contains(text) => return,
        Some(old) => format!("{old}\n\n{text}"),
        None => text.to_string(),
    };
    if let Err(e) = write_private(&paths::notice(), &all) {
        eprintln!("알릴 글을 남기지 못함: {e}");
    }
}

pub fn notice() -> Option<String> {
    std::fs::read_to_string(paths::notice()).ok().filter(|t| !t.is_empty())
}

/// Python 의 json.dumps(value, ensure_ascii=False, indent=2) + "\n" 과 같은 꼴
pub fn write_json(path: &Path, value: &Value) -> Result<()> {
    stage_json(path, value)?.place()
}

pub fn stage_json(path: &Path, value: &Value) -> Result<Staged> {
    stage_private(path, &(serde_json::to_string_pretty(value)? + "\n"))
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

/// 띄운 명령과, 표준 출력과 오류를 합쳐 끝까지 읽는 스레드
pub fn spawn_merged(mut c: Command) -> std::io::Result<(std::process::Child, std::thread::JoinHandle<Vec<u8>>)> {
    let (mut reader, writer) = std::io::pipe()?;
    c.stdout(writer.try_clone()?).stderr(writer);
    let child = c.spawn()?;
    drop(c); // 부모 쪽 쓰기 끝을 닫아야 자식이 끝날 때 읽기가 끝남
    let out = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut reader, &mut buf);
        buf
    });
    Ok((child, out))
}

/// 명령을 실행해 (종료 코드, 표준 출력과 오류를 합친 글)을 돌려줌. Python 의 util.run 과 같은 약속:
/// 실행하지 못하면 127, timeout 초 안에 끝나지 않으면 죽이고 124
pub fn run(cmd: &[&str], cwd: Option<&Path>, env: &[(&str, &str)], timeout: f64, input: Option<&str>) -> (i32, String) {
    use std::process::Stdio;
    let Some((program, args)) = cmd.split_first() else { return (127, "빈 명령".into()) };
    let mut c = Command::new(program);
    c.args(args);
    if let Some(dir) = cwd {
        c.current_dir(dir);
    }
    child_env(&mut c, env);
    no_window(&mut c);
    c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
    let (mut child, out) = match spawn_merged(c) {
        Ok(v) => v,
        Err(e) => return (127, e.to_string()),
    };
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        let text = text.to_string();
        std::thread::spawn(move || {
            let _ = stdin.write_all(text.as_bytes());
        });
    }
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
    (code, decode_output(&bytes))
}

/// 명령이 남긴 글. Windows 의 오류 글은 UTF-8 이 아니라 시스템 코드 페이지(한국어는 949)일 수 있음
pub fn decode_output(bytes: &[u8]) -> String {
    #[cfg(windows)]
    if std::str::from_utf8(bytes).is_err() {
        use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar};
        let mut wide = vec![0u16; bytes.len()];
        let n = unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), bytes.len() as i32, wide.as_mut_ptr(), wide.len() as i32) };
        if n > 0 {
            return String::from_utf16_lossy(&wide[..n as usize]);
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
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
        std::fs::rename(path, with_tail(path, ".1"))?;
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

pub fn cannot_write(e: std::io::Error) -> HsmError {
    HsmError(format!("데이터 폴더에 쓸 수 없음: {} ({e})", data().display()))
}

/// 데이터 폴더를 현재 사용자만 읽게 함
pub fn ensure_data_dir() -> Result<()> {
    let made = std::fs::create_dir_all(data());
    #[cfg(unix)]
    let made = made.and_then(|_| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(data(), std::fs::Permissions::from_mode(0o700))
    });
    made.map_err(cannot_write)?;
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
    match std::net::TcpListener::bind((host, port)) {
        Ok(_) => true,
        // 맥은 1024 아래를 0.0.0.0 으로만 열어 줌. 127.0.0.1 은 접속해 보아 쓰는 프로그램이 있는지 가림
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(1)).is_err()
        }
        Err(_) => false,
    }
}

/// Windows 는 SO_EXCLUSIVEADDRUSE 를 켜야 남이 연 포트를 겹쳐 열지 못함.
/// 0.0.0.0 에서 listen 까지 하면 방화벽 허용 창이 뜰 수 있어 bind 만 해 봄(남이 쓰는 포트는 bind 에서 걸림)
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
        let ok = bind(s, &addr as *const SOCKADDR_IN as *const SOCKADDR, std::mem::size_of::<SOCKADDR_IN>() as i32) == 0;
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

/// 실행 파일의 이름으로 찾아볼 파일들. Windows 는 PATHEXT 의 확장자가 붙은 것만 봄.
/// npm 은 codex(sh 스크립트), codex.cmd, codex.ps1 을 함께 두는데 확장자 없는 것은 Windows 에서 실행되지 않음
pub fn exe_names(name: &str) -> Vec<String> {
    let pathext = std::env::var("PATHEXT").ok().filter(|e| !e.is_empty()).unwrap_or(".COM;.EXE;.BAT;.CMD".into()).to_lowercase();
    names_with(name, WIN.then_some(&pathext))
}

fn names_with(name: &str, pathext: Option<&str>) -> Vec<String> {
    let exts: Vec<&str> = pathext.unwrap_or("").split(';').filter(|e| !e.is_empty()).collect();
    if exts.is_empty() || exts.iter().any(|e| name.to_lowercase().ends_with(e)) {
        return vec![name.into()];
    }
    exts.iter().map(|e| format!("{name}{e}")).collect()
}

/// PATH 에서 실행 파일을 찾음(Python 의 shutil.which). Windows 는 PATHEXT 의 확장자도 붙여 봄
pub fn which(name: &str) -> Option<PathBuf> {
    which_all(name).into_iter().find(|p| p.is_file())
}

/// PATH 에 있는 같은 이름의 것을 차례대로 모두. Windows 의 Store 별칭은 파일로 읽히지 않으므로 그 자리에 있는지만 봄
pub fn which_all(name: &str) -> Vec<PathBuf> {
    let Some(path) = std::env::var_os("PATH") else { return Vec::new() };
    let names = exe_names(name);
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).filter(|p| p.symlink_metadata().is_ok()).collect()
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

    /// npm 이 함께 두는 확장자 없는 sh 스크립트를 윈도우에서 고르지 않음
    #[test]
    fn windows_looks_only_for_runnable_names() {
        let ext = Some(".com;.exe;.cmd;");
        assert_eq!(names_with("codex", ext), ["codex.com", "codex.exe", "codex.cmd"]);
        assert_eq!(names_with("Codex.CMD", ext), ["Codex.CMD"]);
        assert_eq!(names_with("node18.2", ext)[1], "node18.2.exe");
        assert_eq!(names_with("codex", None), ["codex"]);
    }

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
    fn iso_time_matches_python() {
        // datetime.fromtimestamp(1765880000.1239, timezone.utc).isoformat(timespec="milliseconds")
        assert_eq!(utc_iso(1765880000.1239), "2025-12-16T10:13:20.123+00:00");
        assert_eq!(utc_iso(951782400.0), "2000-02-29T00:00:00.000+00:00");
    }

    /// 맥은 1024 아래의 127.0.0.1 을 권한 문제로 거절함. 쓰는 프로그램이 있다는 뜻이 아님(S17)
    #[cfg(target_os = "macos")]
    #[test]
    fn low_port_is_free_when_nobody_listens() {
        let nobody = (600..1024u16).find(|p| std::net::TcpStream::connect(("127.0.0.1", *p)).is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionRefused));
        assert!(is_port_free(nobody.unwrap()));
        let used = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(!is_port_free(used.local_addr().unwrap().port()));
    }

    /// 깨진 설정은 까닭을 알리고 기본값을 씀. BOM 은 문제가 아님(S24 P7)
    #[test]
    fn config_problems_are_told() {
        let parse = |t: &str| {
            let (c, why) = parse_config(t.as_bytes());
            (c.port, why.unwrap_or_default())
        };
        assert_eq!(parse("{\"port\": 4600}"), (4600, String::new()));
        assert_eq!(parse("\u{feff}{\"port\": 4600}"), (4600, String::new()));
        assert_eq!(parse("{}"), (DEFAULT_PORT, String::new()));
        let (port, why) = parse("{\n  \"port\": 4600,\n  \"httpd\": \"C:\\Apache24\\httpd.exe\"\n}");
        assert!(port == DEFAULT_PORT && why.contains("3번째 줄") && why.contains("\\\\"), "{why}");
        assert!(parse("").1.contains("JSON") && !parse("[1]").1.is_empty());
        for bad in ["0", "65536", "-1", "\"4600\""] {
            let (port, why) = parse(&format!("{{\"port\": {bad}}}"));
            assert!(port == DEFAULT_PORT && why.contains(bad), "{why}");
        }
        assert_eq!(parse("{\"port\": 65535}").1.is_empty(), !WIN);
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
