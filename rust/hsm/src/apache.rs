//! 사용자가 설치한 Apache 의 설정과 가상 호스트를 고치고, PHP 사이트를 Apache 로 엶. hsm/apache.py 대응.
//!
//! 설정을 바꿀 때마다 원래 파일을 보관하고 `httpd -t` 로 검사함. 검사에 걸리거나 Apache 가 죽으면 원래대로 되돌림.
//! 우리가 만드는 설정은 데이터 폴더의 apache/hsm-*.conf 에 두고, httpd.conf 에는 이를 읽는 한 줄만 더함.
//! 만드는 파일은 Python 판과 글자까지 같아야 함(두 판이 같은 데이터 폴더를 번갈아 쓸 수 있음).

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use regex_lite::Regex;
use serde_json::{Map, Value, json};

use crate::httpdconf::{Conf, decode, encode, py_repr, py_space, quote, replace_escapes, words};
use crate::sites::{Site, State};
use crate::util::{self, HsmError, Result, WIN};

/// hsm-vhosts.conf 의 가상 호스트에 숨김 규칙을 넣었다는 표시. 이 줄이 있으면 다시 넣지 않아, 사용자가 손으로 고치거나 지운 규칙을 지킴
const HIDE_MARK: &str = "# hsm: 가상 호스트마다 점으로 시작하는 파일과 폴더를 막는 규칙을 넣음";
/// 점으로 시작하는 파일과 폴더(.env, .git 등)를 주소로 막음. /.well-known 은 엶.
/// \x 로 적은 것은 이름에 끼어도 맥의 HFS+ 디스크가 없는 셈 치는 글자
const HIDE_RULE: &str = r#"    <LocationMatch "(?i)/(?:\xE2\x80[\x8C-\x8F\xAA-\xAE]|\xE2\x81[\xAA-\xAF]|\xEF\xBB\xBF)*\.(?!well-known(?:/|$))">
        Require all denied
    </LocationMatch>"#;
/// Windows 의 짧은 이름(8.3). .git 은 GIT~1 로도 열림
const HIDE_SHORT_NAMES: &str = r#"
    <LocationMatch "/[^/.]{1,6}~[0-9]+(?:\.[^/]{0,3})?[. ]*(?:/|$)">
        Require all denied
    </LocationMatch>"#;
const INCLUDE_NOTE: &str = "# 말랑말랑 Site Manager 가 만든 가상 호스트와 PHP 사이트";

/// 설정 파일을 고치는 일은 한 번에 하나만. php.rs 도 같은 잠금을 씀(Python 의 apache._lock).
/// Python 은 RLock 이지만 여기서는 바깥 입구(op_*, apply_sites, php 의 op_*)에서만 잡고 안쪽 함수는 잡지 않음
static LOCK: Mutex<()> = Mutex::new(());

fn hide_rules() -> String {
    format!("{HIDE_RULE}{}", if WIN { HIDE_SHORT_NAMES } else { "" })
}

fn vhosts_header() -> String {
    format!("# 말랑말랑 Site Manager 로 추가한 가상 호스트\n{HIDE_MARK}\n")
}

pub(crate) fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- 경로. Python 의 Path 를 str() 로 바꾼 글자와 같게 맞춤(가상 호스트 id 와 답의 file 이 이 글자로 만들어짐)

fn is_sep(c: char) -> bool {
    c == '/' || (WIN && c == '\\')
}

/// str(Path(s)): 겹친 구분자와 . 을 없애고 끝의 구분자를 뗌. Windows 는 \ 로 바꿈
pub(crate) fn pyp(s: &str) -> String {
    let sep = if WIN { "\\" } else { "/" };
    let mut rest = s;
    let mut head = String::new();
    if WIN && rest.len() >= 2 && rest.as_bytes()[1] == b':' {
        head.push_str(&rest[..2]);
        rest = &rest[2..];
    }
    let lead = rest.chars().take_while(|c| is_sep(*c)).count();
    if lead > 0 {
        head.push_str(if lead == 2 { if WIN { "\\\\" } else { "//" } } else { sep });
    }
    let parts: Vec<&str> = rest.split(is_sep).filter(|p| !p.is_empty() && *p != ".").collect();
    if head.is_empty() && parts.is_empty() {
        return ".".into();
    }
    head + &parts.join(sep)
}

/// Path(a) / b
pub(crate) fn join(a: &str, b: &str) -> String {
    pyp(&Path::new(a).join(b).to_string_lossy())
}

pub(crate) fn parent(p: &str) -> String {
    Path::new(p).parent().map(|x| pyp(&x.to_string_lossy())).unwrap_or_else(|| p.to_string())
}

pub(crate) fn file_name(p: &str) -> String {
    Path::new(p).file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default()
}

/// os.path.normpath: .. 까지 풂
pub(crate) fn normpath(s: &str) -> String {
    let sep = if WIN { "\\" } else { "/" };
    let mut rest = s;
    let mut drive = "";
    if WIN && rest.len() >= 2 && rest.as_bytes()[1] == b':' {
        (drive, rest) = rest.split_at(2);
    }
    let lead = rest.chars().take_while(|c| is_sep(*c)).count();
    let root = match lead {
        0 => "",
        2 if !WIN => "//",
        _ => sep,
    };
    let mut parts: Vec<&str> = Vec::new();
    for p in rest.split(is_sep) {
        match p {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            ".." if !root.is_empty() => {}
            p => parts.push(p),
        }
    }
    let out = format!("{drive}{root}{}", parts.join(sep));
    if out.is_empty() { ".".into() } else { out }
}

pub(crate) fn slash(p: &str) -> String {
    p.replace('\\', "/")
}

pub(crate) fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

pub(crate) fn is_dir(p: &str) -> bool {
    Path::new(p).is_dir()
}

/// Path 끼리의 == (Windows 는 대소문자를 가리지 않음)
fn same(a: &str, b: &str) -> bool {
    if WIN { a.to_lowercase() == b.to_lowercase() } else { a == b }
}

pub(crate) fn resolve(p: &str) -> String {
    match std::fs::canonicalize(p) {
        Ok(r) => {
            let r = r.to_string_lossy().into_owned();
            pyp(r.strip_prefix(r"\\?\").unwrap_or(&r))
        }
        Err(_) => pyp(p),
    }
}

fn data() -> String {
    pyp(&util::data().to_string_lossy())
}

pub(crate) fn here() -> String {
    join(&data(), "apache")
}

pub(crate) fn sites_conf() -> String {
    join(&here(), "hsm-sites.conf")
}

pub(crate) fn vhosts_conf() -> String {
    join(&here(), "hsm-vhosts.conf")
}

/// 끝에서 n 글자(Python 의 s[-n:])
pub(crate) fn tail(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

pub(crate) fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// 오류 글에 넣는 값. Python 의 str(value)
pub(crate) fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => py_value_repr(other),
    }
}

fn py_value_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => py_repr(s),
        Value::Array(a) => format!("[{}]", a.iter().map(py_value_repr).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", py_repr(k), py_value_repr(v))).collect::<Vec<_>>().join(", ")),
    }
}

pub(crate) fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Python 이 함수 인자를 맞출 때 내는 TypeError 글을 그대로 만듦. params: (이름, 꼭 필요한지)
pub(crate) fn bind(func: &str, args: &Map<String, Value>, params: &[(&str, bool)]) -> Result<()> {
    if let Some(k) = args.keys().find(|k| !params.iter().any(|(p, _)| p == k)) {
        crate::bail!("인자가 맞지 않음: {func}() got an unexpected keyword argument {}", py_repr(k));
    }
    let missing: Vec<String> = params.iter().filter(|(p, need)| *need && !args.contains_key(*p)).map(|(p, _)| py_repr(p)).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let list = match missing.len() {
        1 => missing[0].clone(),
        2 => format!("{} and {}", missing[0], missing[1]),
        n => format!("{}, and {}", missing[..n - 1].join(", "), missing[n - 1]),
    };
    let s = if missing.len() == 1 { "argument" } else { "arguments" };
    crate::bail!("인자가 맞지 않음: {func}() missing {} required positional {s}: {list}", missing.len())
}

/// 인자 값. 없거나 null 이면 None(Python 의 기본값 None 과 같음)
pub(crate) fn arg<'a>(args: &'a Map<String, Value>, k: &str) -> Option<&'a Value> {
    args.get(k).filter(|v| !v.is_null())
}

// ---- 파일

pub(crate) fn read(path: &str) -> std::io::Result<String> {
    Ok(decode(&std::fs::read(path)?))
}

/// 디스크가 가득 차도 사용자의 설정이 잘리지 않게, 옆에 다 쓴 뒤 바꿔 넣음. 링크와 권한은 그대로 둠
pub(crate) fn write(path: &str, text: &str) -> std::io::Result<()> {
    Staged::new(path, text)?.place()
}

/// 바꿔 넣을 준비가 된 설정 파일. place 하기 전까지 원래 파일은 그대로임
struct Staged {
    /// 링크가 가리키는 실제 파일
    path: PathBuf,
    /// 바꿔 넣을 수 없는 파일(새 파일, 주인이 다른 파일 등)이면 None 이고 그 자리에 씀
    tmp: Option<PathBuf>,
    bytes: Vec<u8>,
}

impl Staged {
    fn new(path: &str, text: &str) -> std::io::Result<Staged> {
        use std::io::Write;
        if let Some(dir) = Path::new(path).parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut s = Staged { path: std::fs::canonicalize(path).unwrap_or_else(|_| path.into()), tmp: None, bytes: encode(text) };
        if !s.path.exists() {
            return Ok(s);
        }
        #[cfg(unix)]
        let old = std::fs::metadata(&s.path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if old.uid() != unsafe { libc::geteuid() } || old.nlink() > 1 {
                return Ok(s);
            }
        }
        let tmp = util::with_tail(&s.path, ".hsm-tmp");
        let mut f = match std::fs::File::create(&tmp) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => return Ok(s), // 파일만 고칠 수 있는 폴더
            Err(e) => return Err(e),
        };
        s.tmp = Some(tmp);
        f.write_all(&s.bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, fchown};
            let _ = fchown(&f, None, Some(old.gid()));
            f.set_permissions(old.permissions())?;
        }
        f.sync_all()?;
        Ok(s)
    }

    fn place(mut self) -> std::io::Result<()> {
        if let Some(tmp) = &self.tmp
            && swap_in(tmp, &self.path).is_ok()
        {
            self.tmp = None;
            return Ok(());
        }
        std::fs::write(&self.path, &self.bytes)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(tmp) = &self.tmp {
            let _ = std::fs::remove_file(tmp);
        }
    }
}

#[cfg(unix)]
fn swap_in(tmp: &Path, path: &Path) -> std::io::Result<()> {
    std::fs::rename(tmp, path)
}

/// 이름만 바꾸면 원래 파일의 접근 권한(ACL)을 잃음
#[cfg(windows)]
fn swap_in(tmp: &Path, path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::ReplaceFileW(wide(path).as_ptr(), wide(tmp).as_ptr(), std::ptr::null(), 0, std::ptr::null(), std::ptr::null()) };
    if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

fn writable(path: &str) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
        }
        let Ok(c) = std::ffi::CString::new(Path::new(path).as_os_str().as_bytes()) else { return false };
        unsafe { access(c.as_ptr(), 2) == 0 }
    }
    #[cfg(not(unix))]
    {
        // Windows 의 os.access(W_OK) 는 읽기 전용 표시만 봄. 폴더는 늘 쓸 수 있다고 봄
        match std::fs::metadata(path) {
            Ok(m) if m.is_dir() => true,
            Ok(m) => !m.permissions().readonly(),
            Err(_) => false,
        }
    }
}

/// 지금 시각 "%Y%m%d-%H%M%S-%f"(지역 시간). 보관 폴더 이름
fn backup_stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let micros = now.subsec_micros();
    #[cfg(unix)]
    {
        #[repr(C)]
        struct Tm {
            sec: i32,
            min: i32,
            hour: i32,
            mday: i32,
            mon: i32,
            year: i32,
            wday: i32,
            yday: i32,
            isdst: i32,
            gmtoff: i64,
            zone: *const std::ffi::c_char,
        }
        unsafe extern "C" {
            fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
        }
        let secs = now.as_secs() as i64;
        let mut tm = Tm { sec: 0, min: 0, hour: 0, mday: 0, mon: 0, year: 0, wday: 0, yday: 0, isdst: 0, gmtoff: 0, zone: std::ptr::null() };
        unsafe { localtime_r(&secs, &mut tm) };
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}-{micros:06}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min, tm.sec)
    }
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            millis: u16,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetLocalTime(t: *mut SystemTime);
        }
        let mut t = SystemTime { year: 0, month: 0, day_of_week: 0, day: 0, hour: 0, minute: 0, second: 0, millis: 0 };
        unsafe { GetLocalTime(&mut t) };
        let micros = u32::from(t.millis) * 1000 + micros % 1000;
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}-{micros:06}", t.year, t.month, t.day, t.hour, t.minute, t.second)
    }
}

// ---- Apache 부르기

/// 자동 시작으로 뜬 관리자의 PATH 에는 Homebrew 가 없을 수 있음
pub(crate) fn env_path() -> String {
    let now = std::env::var("PATH").unwrap_or_default();
    let sep = if WIN { ";" } else { ":" };
    if WIN { now } else { ["/opt/homebrew/bin", "/usr/local/bin", &now].join(sep) }
}

/// shutil.which(name, path=...)
fn which(name: &str, path: &str) -> Option<String> {
    let sep = if WIN { ';' } else { ':' };
    let exts: Vec<String> = if WIN {
        std::env::var("PATHEXT").unwrap_or(".COM;.EXE;.BAT;.CMD".into()).split(';').map(str::to_string).collect()
    } else {
        vec![String::new()]
    };
    for dir in path.split(sep) {
        for ext in &exts {
            let p = Path::new(dir).join(format!("{name}{ext}"));
            #[cfg(unix)]
            let ok = {
                use std::os::unix::fs::PermissionsExt;
                std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            };
            #[cfg(not(unix))]
            let ok = p.is_file();
            if ok {
                return Some(p.to_string_lossy().into_owned());
            }
        }
    }
    None
}

pub(crate) fn binary() -> Result<String> {
    if let Some(chosen) = util::config().text("httpd") {
        if !exists(chosen) {
            crate::bail!("Apache 실행 파일이 없음: {chosen}. {} 의 httpd 를 고치거나 지움", join(&data(), "config.json"));
        }
        return Ok(chosen.to_string());
    }
    let places: &[&str] = if WIN {
        &["C:/Apache24/bin/httpd.exe", "C:/xampp/apache/bin/httpd.exe"]
    } else {
        &["/opt/homebrew/opt/httpd/bin/httpd", "/usr/local/opt/httpd/bin/httpd", "/usr/local/apache2/bin/httpd"]
    };
    if let Some(p) = places.iter().find(|p| exists(p)) {
        return Ok(p.to_string());
    }
    // 맥에 딸린 것은 관리자 권한이 있어야 고침
    if let Some(p) = which("httpd", &env_path()).filter(|p| !p.starts_with("/usr/sbin")) {
        return Ok(p);
    }
    let hint = if WIN { "" } else { " 맥에서는 brew install httpd 로 설치함." };
    crate::bail!("Apache 를 찾지 못함.{hint} 다른 곳에 설치했으면 {} 에 {{\"httpd\": \"<절대 경로>\"}} 를 적음", join(&data(), "config.json"))
}

pub(crate) fn run(cmd: &[&str], timeout: f64) -> (i32, String) {
    let path = env_path();
    util::run(cmd, None, &[("PATH", &path)], timeout, None)
}

/// 실행 파일 → 기본 설정 파일
static FOUND: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// 「-V」 출력에서 KEY="값"
fn v_value(out: &str, key: &str) -> Option<String> {
    let at = out.find(&format!("{key}=\""))? + key.len() + 2;
    let rest = &out[at..];
    let end = rest.find(['"', '\n'])?;
    (rest.as_bytes()[end] == b'"').then(|| rest[..end].to_string())
}

pub(crate) fn conf_file() -> Result<String> {
    let path = find_conf()?;
    if !exists(&path) {
        crate::bail!("Apache 설정 파일이 없음: {path}");
    }
    Ok(path)
}

fn find_conf() -> Result<String> {
    if let Some(chosen) = util::config().text("httpdConf") {
        return Ok(pyp(chosen));
    }
    let exe = binary()?;
    if let Some(f) = FOUND.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(&exe) {
        return Ok(f.clone());
    }
    let out = run(&[&exe, "-V"], 30.0).1;
    let (root, file) = (v_value(&out, "HTTPD_ROOT"), v_value(&out, "SERVER_CONFIG_FILE"));
    let Some(file) = file else { crate::bail!("Apache 정보를 읽지 못함: {}", head(out.trim_matches(py_space), 300)) };
    let home = if WIN {
        parent(&parent(&resolve(&exe)))
    } else {
        pyp(root.as_deref().unwrap_or("/"))
    };
    let found = join(&home, &file);
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(exe, found.clone());
    Ok(found)
}

fn httpd(args: &[&str]) -> Result<(i32, String)> {
    let (exe, conf) = (binary()?, conf_file()?);
    let mut cmd = vec![exe.as_str(), "-f", conf.as_str()];
    cmd.extend_from_slice(args);
    Ok(run(&cmd, 40.0))
}

/// Apache 가 읽는 설정 파일 모두. 설정에 문제가 있어 알 수 없으면 빈 목록
fn includes() -> Result<Vec<String>> {
    let out = httpd(&["-t", "-D", "DUMP_INCLUDES"])?.1;
    let re = Regex::new(r"(?m)^\s*\((?:\*|\s*\d+)\)\s+(.+)$").unwrap();
    let mut seen: Vec<String> = Vec::new();
    for m in re.captures_iter(&out) {
        let p = pyp(m[1].trim_matches(py_space));
        if !seen.iter().any(|s| same(s, &p)) {
            seen.push(p);
        }
    }
    Ok(seen)
}

pub(crate) fn files() -> Result<Vec<String>> {
    let found = includes()?;
    if found.is_empty() { Ok(vec![conf_file()?]) } else { Ok(found) }
}

/// Ok(Err(..)) 는 설정 파일을 읽지 못한 것(Python 의 OSError)
fn pid_file() -> Result<std::io::Result<String>> {
    let text = match read(&conf_file()?) {
        Ok(t) => t,
        Err(e) => return Ok(Err(e)),
    };
    let main = Conf::new(&text);
    let root = main.first("ServerRoot", None).unwrap_or("/".into());
    if let Some(set) = main.get("PidFile", None).filter(|w| !w.is_empty()) {
        return Ok(Ok(join(&root, &set[0])));
    }
    let re = Regex::new(r#"(?m)^PidFile: "(.+)""#).unwrap();
    if let Some(m) = re.captures(&httpd(&["-S"])?.1) {
        return Ok(Ok(pyp(&m[1])));
    }
    Ok(Ok(join(&join(&root, "logs"), "httpd.pid")))
}

fn read_pid(pid_file: &str) -> Option<u32> {
    read(pid_file).ok()?.trim_matches(py_space).parse().ok()
}

fn running_at(pid_file: &str) -> bool {
    let Some(pid) = read_pid(pid_file) else { return false };
    // 강제로 꺼지면 PID 파일이 남고, 그 번호를 다른 프로그램이 받을 수 있음
    match crate::proc::image(pid) {
        Some(exe) => is_our_exe(&exe),
        // Windows 의 서비스는 권한이 없어 실행 파일을 읽지 못할 수 있음
        None => WIN && crate::proc::is_alive(pid),
    }
}

fn is_our_exe(path: &str) -> bool {
    // Homebrew 가 Apache 를 올린 뒤에도 옛 판이 돌고 있을 수 있어 판 번호의 폴더는 견주지 않음
    let id = |p: &str| match resolve(p).split_once("/Cellar/") {
        Some((home, rest)) => format!("{home}/{}/{}", rest.split('/').next().unwrap_or(""), file_name(rest)),
        None => resolve(p),
    };
    binary().is_ok_and(|exe| same(&id(path), &id(&exe)))
}

/// PID 파일의 프로세스가 이 Apache 일 때만 그 번호. 신호를 보내기 직전에 부름
fn our_pid() -> Result<u32> {
    let pid = read_pid(&pid_file()??).filter(|&pid| crate::proc::image(pid).is_some_and(|exe| is_our_exe(&exe)));
    pid.ok_or_else(|| HsmError(format!("PID 파일의 프로세스가 이 Apache({})인지 확인하지 못함", binary().unwrap_or_default())))
}

/// 강제로 꺼진 Apache 가 남긴 PID 파일을 지움. 그 번호를 다른 프로그램이 받았으면 httpd 가 이미 켜진 줄 알고 뜨지 않음
#[cfg(not(windows))]
fn drop_stale_pid() -> Result<()> {
    if let Ok(path) = pid_file()?
        && read_pid(&path).is_some()
        && !running_at(&path)
    {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

pub(crate) fn running() -> Result<bool> {
    Ok(match pid_file()? {
        Ok(p) => running_at(&p),
        Err(_) => false,
    })
}

/// Homebrew 가 로그인 항목으로 돌리는 Apache 면 brew 의 경로. -k stop 으로 꺼도 다시 살아나므로 brew 로 끔
fn brew() -> Result<Option<String>> {
    let exe = binary()?;
    if WIN || util::config().text("httpdConf").is_some() || !exe.contains("/opt/httpd/") {
        return Ok(None);
    }
    Ok(["/opt/homebrew/bin/brew", "/usr/local/bin/brew"].iter().find(|p| exists(p) && exe.starts_with(&parent(&parent(p)))).map(|p| p.to_string()))
}

fn command(action: &str) -> Result<()> {
    #[cfg(not(windows))]
    if action == "start" {
        drop_stale_pid()?;
    }
    let (code, out) = match brew()? {
        Some(b) => {
            let done = run(&[&b, "services", action, "httpd"], 60.0);
            if action == "stop" && done.0 == 0 && running()? {
                // apachectl 로 켠 것은 brew 가 모름
                signal(action)?
            } else {
                done
            }
        }
        None => signal(action)?,
    };
    if code != 0 {
        crate::bail!("Apache 명령 실패({action}): {}", tail(out.trim_matches(py_space), 500));
    }
    Ok(())
}

/// httpd -k 는 PID 파일의 번호를 확인하지 않고 신호를 보내므로, 켤 때 말고는 직접 확인하고 보냄
#[cfg(not(windows))]
fn signal(action: &str) -> Result<(i32, String)> {
    if action == "start" {
        return httpd(&["-k", action]);
    }
    let sig = if action == "stop" { libc::SIGTERM } else { libc::SIGUSR1 }; // SIGUSR1: 접속을 끊지 않고 다시 읽음
    if unsafe { libc::kill(our_pid()? as i32, sig) } != 0 {
        return Ok((1, std::io::Error::last_os_error().to_string()));
    }
    Ok((0, String::new()))
}

/// 서비스로 등록한 Apache 는 서비스 관리자(sc)로 다룸. httpd -k restart 는 권한이 없어도 성공으로 끝나고 까닭을 Apache 오류
/// 기록에만 남김. 압축만 푼 Apache 는 직접 띄우고, 끄기와 다시 읽기는 httpd 가 기다리는 이벤트(apPID_shutdown, apPID_restart)로 알림
#[cfg(windows)]
fn signal(action: &str) -> Result<(i32, String)> {
    if let Some(name) = service()? {
        let args: &[&str] = match action {
            "restart" => &["sc", "control", &name, "128"], // 128: Apache 가 다시 읽기로 정한 번호. 보통 권한으로도 됨
            _ => &["sc", action, &name],
        };
        let end = Instant::now() + Duration::from_secs(10);
        let (code, out) = loop {
            let done = run(args, 30.0);
            // 1056: 이미 실행 중. 방금 끈 서비스가 멈추는 동안에도 나옴
            if done.0 != 1056 || Instant::now() > end {
                break done;
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        // sc 는 윈도우의 오류 번호로 끝남. 5: 액세스 거부
        if code == 5 {
            crate::bail!("Apache 가 윈도우 서비스({name})라 관리자 권한이 있어야 켜고 끔. 윈도우의 「서비스」 앱에서 {name} 을 켜거나 끔");
        }
        return Ok((code, out));
    }
    if action == "start" {
        start_directly()?;
    } else {
        let pid = our_pid()?;
        let event = if action == "stop" { "shutdown" } else { "restart" };
        crate::proc::set_event(&format!("ap{pid}_{event}"))?;
    }
    Ok((0, String::new()))
}

/// 이 Apache 를 가리키는 서비스의 이름. 꺼져 있는 서비스도 찾음
#[cfg(windows)]
fn service() -> Result<Option<String>> {
    let (code, out) = run(&["reg", "query", r"HKLM\SYSTEM\CurrentControlSet\Services", "/s", "/v", "ImagePath"], 30.0);
    if code != 0 {
        crate::bail!("Windows 서비스 목록을 읽지 못함: {}", tail(out.trim_matches(py_space), 300));
    }
    Ok(service_programs(&out).into_iter().find(|(_, exe)| is_our_exe(exe)).map(|(name, _)| name))
}

/// reg query 의 출력에서 (서비스 이름, 실행 파일)
#[cfg(any(windows, test))]
fn service_programs(out: &str) -> Vec<(String, String)> {
    let re = Regex::new(r#"(?i)^\s+ImagePath\s+REG_\w+\s+(?:"([^"]+)"|(.+?\.exe)(?:\s|$))"#).unwrap();
    let mut name = "";
    let mut found = Vec::new();
    for line in out.lines() {
        if line.starts_with("HKEY_") {
            name = line.trim_end().rsplit('\\').next().unwrap_or("");
        } else if let Some(m) = re.captures(line) {
            let exe = m.get(1).or(m.get(2)).map_or("", |g| g.as_str());
            found.push((name.to_string(), exe.to_string()));
        }
    }
    found
}

/// 창 없이 띄움. 관리자가 끝나도 남음
#[cfg(windows)]
fn start_directly() -> Result<()> {
    use std::os::windows::process::CommandExt;
    let mut confs = Vec::new();
    for p in files()? {
        confs.push(Conf::new(&read(&p)?));
    }
    for port in listens(confs.iter()) {
        if u16::try_from(port).is_ok_and(|p| !util::is_port_free(p)) {
            crate::bail!("{port} 포트를 다른 프로그램이 쓰고 있어 Apache 를 시작하지 않음");
        }
    }
    let (exe, conf, log) = (binary()?, conf_file()?, join(&here(), "start.log"));
    std::fs::create_dir_all(here())?;
    let out = std::fs::File::create(&log)?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["-f", &conf]).current_dir(parent(&exe)).stdin(std::process::Stdio::null()).stdout(out.try_clone()?).stderr(out);
    cmd.creation_flags(0x0800_0000 | 0x0000_0200); // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
    let mut child = cmd.spawn()?;
    let end = Instant::now() + Duration::from_secs(10);
    while !running()? && Instant::now() < end {
        if child.try_wait()?.is_some() {
            let why = util::decode_output(&std::fs::read(&log)?);
            crate::bail!("Apache 가 켜지지 않고 끝남: {}", tail(why.trim_matches(py_space), 500));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

fn wait(up: bool) -> Result<bool> {
    let end = Instant::now() + Duration::from_secs(10);
    while running()? != up {
        if Instant::now() > end {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(true)
}

/// 설정에 문제가 있으면 what 을 앞에 붙여 알림
fn check_conf(what: &str) -> Result<()> {
    let (code, out) = httpd(&["-t"])?;
    if code != 0 {
        crate::bail!("{what}: {}", tail(out.trim_matches(py_space), 600));
    }
    Ok(())
}

/// 접속을 끊지 않고 설정을 다시 읽음. 꺼져 있으면 아무것도 하지 않음
pub fn reload() -> Result<()> {
    if running()? {
        // 설정이 틀린 채 다시 읽으면 Apache 가 꺼져 다른 사이트까지 닫힘
        check_conf("설정에 문제가 있어 Apache 를 다시 읽히지 않음")?;
    }
    reread()
}

/// 검사한 설정을 다시 읽음
fn reread() -> Result<()> {
    if !running()? {
        return Ok(());
    }
    let (code, out) = signal(if WIN { "restart" } else { "graceful" })?;
    if code != 0 {
        crate::bail!("Apache 를 다시 읽히지 못함: {}", tail(out.trim_matches(py_space), 500));
    }
    for _ in 0..8 {
        // 포트를 잡지 못하는 등의 문제는 조금 뒤에 드러남
        std::thread::sleep(Duration::from_millis(200));
        if !running()? {
            crate::bail!("새 설정으로 Apache 가 꺼짐. Apache 오류 기록을 확인");
        }
    }
    Ok(())
}

/// 보관한 파일의 원래 자리를 적은 파일
const PLACES: &str = "원래 자리.txt";

/// 보관할 이름. 다른 폴더의 같은 이름(대소문자만 다른 것도)이 있으면 뒤에 차례를 붙임
fn backup_names<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in paths {
        let base = file_name(p);
        let free = |n: &String| !out.iter().any(|o| o.to_lowercase() == n.to_lowercase());
        let name = (1..).map(|k| if k == 1 { base.clone() } else { format!("{base}.{k}") }).find(free).unwrap();
        out.push(name);
    }
    out
}

/// 파일을 바꾸고 검사한 뒤 다시 읽힘. 문제가 있으면 모두 되돌림. 부르는 쪽이 lock() 을 잡고 있어야 함
pub(crate) fn commit_locked(new: Vec<(String, String)>) -> Result<()> {
    let mut changed: Vec<(String, String, Option<String>)> = Vec::new();
    for (p, text) in new {
        let old = if exists(&p) { Some(read(&p)?) } else { None };
        if old.as_deref() != Some(text.as_str()) {
            changed.push((p, text, old));
        }
    }
    if changed.is_empty() {
        return Ok(());
    }
    for (p, _, _) in &changed {
        let target = if exists(p) {
            p.clone()
        } else {
            Path::new(p).ancestors().skip(1).map(|a| a.to_string_lossy().into_owned()).find(|a| exists(if a.is_empty() { "." } else { a })).unwrap_or(".".into())
        };
        if !writable(if target.is_empty() { "." } else { &target }) {
            crate::bail!("고칠 권한이 없는 파일: {p}");
        }
    }
    let backup = join(&here(), "backup");
    let keep = join(&backup, &backup_stamp());
    let olds: Vec<(&str, &str)> = changed.iter().filter_map(|(p, _, old)| Some((p.as_str(), old.as_deref()?))).collect();
    let mut places = String::new();
    for ((p, old), name) in olds.iter().zip(backup_names(olds.iter().map(|(p, _)| *p))) {
        write(&join(&keep, &name), old)?;
        places += &format!("{name}\t{p}\n");
    }
    if !places.is_empty() {
        write(&join(&keep, PLACES), &places)?;
    }
    if let Ok(dir) = std::fs::read_dir(&backup) {
        let mut all: Vec<String> = dir.flatten().map(|e| pyp(&e.path().to_string_lossy())).collect();
        all.sort();
        for d in &all[..all.len().saturating_sub(20)] {
            let _ = std::fs::remove_dir_all(d);
        }
    }
    let was = running()?;
    let restore = |changed: &[(String, String, Option<String>)]| -> Result<()> {
        // 하나를 되돌리지 못해도 나머지는 되돌림
        let mut failed = Ok(());
        for (p, _, old) in changed {
            let done = match old {
                None => std::fs::remove_file(p).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
                Some(t) if read(p).is_ok_and(|now| now == *t) => Ok(()),
                Some(t) => write(p, t),
            };
            if let Err(e) = done {
                failed = Err(HsmError(format!("{p} 를 되돌리지 못함({e}). 원래 내용은 {keep} 에 있음")));
            }
        }
        failed
    };
    let attempt = || -> Result<()> {
        let ready = changed.iter().map(|(p, text, _)| Staged::new(p, text)).collect::<std::io::Result<Vec<_>>>()?;
        for file in ready {
            file.place()?;
        }
        check_conf("Apache 가 새 설정을 받지 않아 되돌림")?;
        reread()
    };
    if let Err(e) = attempt() {
        restore(&changed)?;
        if was && !running()? {
            command("start")?;
        }
        return Err(e);
    }
    Ok(())
}

/// httpd.conf 가 우리 설정을 읽게 하는 한 줄
fn include_line() -> String {
    format!("IncludeOptional \"{}/hsm-*.conf\"", slash(&here()))
}

/// httpd.conf 의 글에 우리 설정을 읽는 줄을 더함. 이미 있으면 그대로
fn with_include(text: &str) -> String {
    let line = include_line();
    if text.contains(&line) {
        return text.to_string();
    }
    // 옛 경로로 읽는 줄이 남은 채 새 줄을 더하면 같은 설정을 두 번 읽음
    let text = crate::legacy::old_data().map_or(text.to_string(), |old| with_moved_paths(text, &old));
    if text.contains(&line) {
        return text;
    }
    let mut c = Conf::new(&text);
    c.append(&format!("\n{INCLUDE_NOTE}\n{line}"));
    c.text()
}

/// 옛 데이터 폴더의 경로를 지금 폴더로 바꾼 글
fn with_moved_paths(text: &str, old: &Path) -> String {
    let (old, new) = (slash(&old.to_string_lossy()), slash(&data()));
    let back = |s: &str| s.replace('/', "\\");
    let text = text.replace(&format!("{old}/"), &format!("{new}/"));
    if WIN { text.replace(&format!("{}\\", back(&old)), &format!("{}\\", back(&new))) } else { text }
}

/// Apache 가 읽는 모든 설정에서 옛 데이터 폴더의 경로를 바꿈. 옛 자리의 링크로도 열리므로 못 바꿔도 사이트는 그대로임
pub fn move_data_paths(old: &Path) -> Result<()> {
    if !is_dir(&here()) {
        return Ok(()); // 이 앱으로 Apache 를 다룬 적이 없음
    }
    let _g = lock();
    let mut new = Vec::new();
    for p in files()? {
        let text = with_moved_paths(&read(&p)?, old);
        new.push((p, text));
    }
    commit_locked(new)
}

/// 데이터 폴더의 이름을 바꿀 수 있게 Apache 가 잡은 로그를 놓게 함. PHP 사이트의 설정은 apply_sites 가 다시 만듦.
/// 앱이 직접 띄운 Apache 는 출력 파일까지 잡고 있어 끔. 껐으면 true
#[cfg(windows)]
pub fn release() -> Result<bool> {
    if !is_dir(&here()) || !running().unwrap_or(false) {
        return Ok(false);
    }
    if exists(&sites_conf()) {
        let _g = lock();
        commit_locked(vec![(sites_conf(), sites_text(&[])?)])?;
    }
    if service()?.is_some() {
        return Ok(false);
    }
    command("stop")?;
    wait(false)
}

#[cfg(not(windows))]
pub fn release() -> Result<bool> {
    Ok(false)
}

// ---- PHP 사이트

fn port_open(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(1)).is_ok()
}

fn is_php_module_name(w: &str) -> bool {
    w.strip_prefix("php").and_then(|r| r.strip_suffix("_module")).is_some_and(|d| d.chars().all(|c| c.is_ascii_digit()))
}

/// Apache 에 연결된 PHP 모듈 파일
pub(crate) fn php_module() -> Result<Option<String>> {
    let c = Conf::new(&read(&conf_file()?)?);
    for n in c.find("LoadModule", None) {
        let w = words(&c.items[n].args);
        if w.len() == 2 && is_php_module_name(&w[0]) {
            return Ok(Some(join(&c.first("ServerRoot", None).unwrap_or("/".into()), &w[1])));
        }
    }
    Ok(None)
}

fn env_value(v: &str) -> Result<String> {
    if v.contains('"') || v.contains("${") {
        crate::bail!("PHP 사이트의 환경 변수 값에는 \" 와 ${{ 를 쓸 수 없음");
    }
    // Apache 는 따옴표 안의 \\ 를 \ 하나로 읽음
    Ok(format!("\"{}\"", v.replace('\\', "\\\\")))
}

/// <Directory> 에 적을 경로. Apache 가 무늬로 읽는 글자를 그 글자만 뜻하게 함(윈도우에서는 \ 가 폴더 구분자라 [ ] 로 묶음)
fn dir_pattern(path: &str) -> String {
    path.replace('[', "[[]").replace('*', "[*]").replace('?', "[?]")
}

fn app_log(id: &str) -> String {
    join(&join(&join(&data(), "logs"), id), "app.log")
}

fn sites_text(sites: &[Site]) -> Result<String> {
    let mut out = vec!["# 말랑말랑 Site Manager 가 다시 만드는 파일. 직접 고치면 지워짐".to_string()];
    for s in sites {
        let root = slash(&normpath(&Path::new(&s.dir).join(s.root.as_deref().filter(|r| !r.is_empty()).unwrap_or(".")).to_string_lossy()));
        let (root, pattern) = (quote(&root)?, quote(&dir_pattern(&root))?);
        let Some(port) = s.inner_port else { crate::bail!("PHP 사이트 {} 의 innerPort 가 없음", s.id) };
        let log = app_log(&s.id);
        std::fs::create_dir_all(parent(&log))?;
        let log = quote(&slash(&log))?;
        let hide = hide_rules();
        let mut block = format!(
            r#"
Listen 127.0.0.1:{port}
<VirtualHost 127.0.0.1:{port}>
    ServerName localhost
    DocumentRoot {root}
    DirectoryIndex index.php index.html
    ErrorLog {log}
    <Directory {pattern}>
        Options FollowSymLinks
        AllowOverride All
        Require all granted
    </Directory>
    <FilesMatch "\.php$">
        SetHandler application/x-httpd-php
    </FilesMatch>
    <FilesMatch "^\.">
        Require all denied
    </FilesMatch>
    <DirectoryMatch "(?i)/\.git(/|$)">
        Require all denied
    </DirectoryMatch>
{hide}
    <IfModule setenvif_module>
        SetEnvIf X-Forwarded-Proto "^https$" HTTPS=on
    </IfModule>
    <IfModule remoteip_module>
        RemoteIPHeader X-Forwarded-For
        RemoteIPInternalProxy 127.0.0.1
    </IfModule>"#
        );
        // 주의: sites::Site 의 vars 가 BTreeMap 이라 이름 순서로 나옴. Python 은 sites.json 에 적힌 순서(PORTING.md 에 남길 것)
        for (k, v) in s.vars.iter().flatten() {
            block.push_str(&format!("\n    SetEnv {k} {}", env_value(v)?));
        }
        block.push_str("\n</VirtualHost>");
        out.push(block);
    }
    Ok(out.join("\n") + "\n")
}

/// 켜 둔 PHP 사이트만 Apache 가 열게 함. 바뀐 것이 없으면 Apache 를 부르지 않음. manager 가 부름
pub fn apply_sites(sites: &[Site]) -> Result<()> {
    let conf = sites_conf();
    if sites.is_empty() && !exists(&conf) {
        return Ok(());
    }
    let text = sites_text(sites)?;
    if exists(&conf) && read(&conf)? == text {
        return Ok(());
    }
    if !sites.is_empty() && php_module()?.is_none() {
        crate::bail!("Apache 에 PHP 가 연결되어 있지 않음. 「Apache · PHP 설정」의 「PHP 설정」에서 연결함");
    }
    let _g = lock();
    let main = conf_file()?;
    let included = with_include(&read(&main)?);
    commit_locked(vec![(main, included), (conf, text)])
}

/// 5MB 를 넘은 PHP 사이트의 로그를 app.log.1 로 넘기고, Apache 가 새 파일에 쓰게 함. manager 가 가끔 부름
pub fn rotate_logs(sites: &[Site]) -> Result<()> {
    let big: Vec<String> = sites.iter().map(|s| app_log(&s.id)).filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > 5 * 1024 * 1024)).collect();
    if big.is_empty() {
        return Ok(());
    }
    let _g = lock();
    let up = running().unwrap_or(false);
    if up {
        check_conf("설정에 문제가 있어 Apache 를 다시 읽히지 않음")?;
    }
    for log in &big {
        std::fs::rename(log, format!("{log}.1"))?;
    }
    if up { reread() } else { Ok(()) }
}

/// 숨김 규칙이 없던 판에서 만든 가상 호스트에 규칙을 한 번 넣음. 사용자의 설정 파일에 있는 가상 호스트는 두고, manager 가 켜질 때 부름
pub fn hide_in_vhosts() -> Result<()> {
    let _g = lock();
    let path = vhosts_conf();
    if !exists(&path) {
        return Ok(());
    }
    let mut c = Conf::new(&read(&path)?);
    if c.lines.iter().any(|l| l.trim_end() == HIDE_MARK) {
        return Ok(());
    }
    for n in c.find("VirtualHost", None).into_iter().rev() {
        if !is_default(&c, n) && !c.block(n)?.contains(HIDE_RULE) {
            c.insert(n, &hide_rules())?;
        }
    }
    c.append(HIDE_MARK);
    commit_locked(vec![(path, c.text())])
}

/// PHP 사이트의 상태와 문제 글. manager 의 목록이 부름
pub fn site_state(s: &Site) -> (State, Option<String>) {
    if s.inner_port.is_some_and(port_open) {
        return (State::Running, None);
    }
    let why = (|| -> Result<&'static str> {
        if !running()? {
            return Ok("Apache 가 꺼져 있음. 「Apache · PHP 설정」에서 시작함");
        }
        if php_module()?.is_none() {
            return Ok("Apache 에 PHP 가 연결되어 있지 않음");
        }
        Ok("Apache 가 이 사이트를 열지 못함. 재시작해도 같으면 로그를 확인")
    })();
    (State::Error, Some(why.map(str::to_string).unwrap_or_else(|e| e.0)))
}

// ---- 가상 호스트

/// 끝의 :숫자 (re.search(r":(\d+)$", ..))
fn trailing_port(s: &str) -> Option<u64> {
    let digits = s.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    let at = s.len() - digits;
    (digits > 0 && s[..at].ends_with(':')).then(|| s[at..].parse().unwrap_or(u64::MAX))
}

/// re.sub(r":\d+$", "", s)
fn strip_port(s: &str) -> String {
    let digits = s.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    let at = s.len() - digits;
    if digits > 0 && s[..at].ends_with(':') { s[..at - 1].to_string() } else { s.to_string() }
}

/// re.sub(r"^https?://|:\d+$", "", s)
fn bare_name(s: &str) -> String {
    let s = s.strip_prefix("http://").or_else(|| s.strip_prefix("https://")).unwrap_or(s);
    strip_port(s)
}

/// <VirtualHost> 의 첫 주소의 포트. 목록에 보이는 것
fn port_of(args: &str) -> u64 {
    words(args).first().map_or(80, |w| address_port(w))
}

fn address_port(address: &str) -> u64 {
    trailing_port(address).unwrap_or(80)
}

/// 첫 주소와 포트가 같은 주소의 포트만 바꾸고, 다른 포트의 주소는 그대로 둠
fn with_port(args: &str, port: u64) -> String {
    let old = port_of(args);
    words(args).iter().map(|w| if address_port(w) == old { format!("{}:{port}", strip_port(w)) } else { w.clone() }).collect::<Vec<_>>().join(" ")
}

/// 도메인 이름 검사(_HOST)
pub(crate) fn host_ok(h: &str) -> bool {
    let h = h.strip_prefix("*.").unwrap_or(h);
    !h.is_empty()
        && h.split('.').all(|l| {
            let b = l.as_bytes();
            !b.is_empty() && b[0].is_ascii_alphanumeric() && b[b.len() - 1].is_ascii_alphanumeric() && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
        })
}

/// 문서 폴더의 <Directory> 구역
fn docdir(c: &Conf, scope: Option<usize>, root: Option<&str>) -> Option<usize> {
    let root = root.filter(|r| !r.is_empty())?;
    let pattern = dir_pattern(root);
    c.find("Directory", scope).into_iter().find(|&n| words(&c.items[n].args).first().is_some_and(|w| *w == root || *w == pattern))
}

fn access(c: &Conf, scope: Option<usize>, root: Option<&str>) -> (bool, bool) {
    let Some(d) = docdir(c, scope, root) else { return (false, false) };
    let allow = c.get("AllowOverride", Some(d)).unwrap_or_default();
    let options = c.get("Options", Some(d)).unwrap_or_default();
    (
        !allow.is_empty() && allow[0].to_lowercase() != "none",
        options.iter().any(|o| matches!(o.to_lowercase().as_str(), "indexes" | "+indexes" | "all")),
    )
}

/// htaccess·indexes 인자와 지금 값이 다른지(Python 의 `v != bool`: 1 과 True 는 같음)
fn differs(v: &Value, now: bool) -> bool {
    match v {
        Value::Bool(b) => *b != now,
        Value::Number(n) => n.as_f64() != Some(if now { 1.0 } else { 0.0 }),
        _ => true,
    }
}

fn set_access(c: &mut Conf, scope: Option<usize>, old: Option<&str>, root: &str, htaccess: Option<&Value>, indexes: Option<&Value>) -> Result<()> {
    let pattern = dir_pattern(root);
    let mut d = docdir(c, scope, old).or_else(|| docdir(c, scope, Some(root)));
    if d.is_none() {
        let text = format!("<Directory {}>\n    Options FollowSymLinks\n    AllowOverride None\n    Require all granted\n</Directory>", quote(&pattern)?);
        match scope {
            None => c.append(&text),
            Some(s) => c.insert(s, &text.split('\n').map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n"))?,
        }
        d = docdir(c, scope, Some(root));
    }
    let Some(d) = d else { crate::bail!("문서 폴더 구역을 만들지 못함") };
    if words(&c.items[d].args).first() != Some(&pattern) {
        c.rename(d, &quote(&pattern)?);
    }
    if let Some(h) = htaccess.filter(|h| differs(h, access(c, scope, Some(root)).0)) {
        c.set("AllowOverride", Some(if truthy(h) { "All" } else { "None" }), Some(d))?;
    }
    if let Some(i) = indexes.filter(|i| differs(i, access(c, scope, Some(root)).1)) {
        let options: Vec<String> = c
            .get("Options", Some(d))
            .filter(|o| !o.is_empty())
            .unwrap_or(vec!["FollowSymLinks".into()])
            .into_iter()
            .filter(|o| !matches!(o.to_lowercase().trim_start_matches(['+', '-']), "indexes" | "all" | "none"))
            .collect();
        let signed = !options.is_empty() && options.iter().all(|o| o.starts_with(['+', '-']));
        let mut all: Vec<String> = if truthy(i) { vec![if signed { "+Indexes" } else { "Indexes" }.into()] } else { vec![] };
        all.extend(options);
        let joined = all.join(" ");
        c.set("Options", Some(if joined.is_empty() { "None" } else { &joined }), Some(d))?;
    }
    Ok(())
}

fn default_line(port: u64) -> String {
    format!("# hsm: 포트 {port} 의 기본 사이트(이름이 맞는 가상 호스트가 없을 때 열림)")
}

fn is_default(c: &Conf, n: usize) -> bool {
    let at = c.items[n].start;
    at > 0 && c.lines[at - 1].starts_with("# hsm: 포트 ")
}

/// (id, 파일, Conf, 구역 차례). 파일을 새로 읽음
fn blocks(paths: &[String]) -> Result<Vec<(String, String, Conf, usize)>> {
    let mut out = Vec::new();
    let sites = sites_conf();
    for p in paths {
        if same(p, &sites) || !exists(p) {
            continue;
        }
        let c = Conf::new(&read(p)?);
        for (k, n) in c.find("VirtualHost", None).into_iter().enumerate() {
            if !is_default(&c, n) {
                let raw = format!("{p}\0{k}\0{}", c.block(n)?);
                out.push((util::sha256_hex(replace_escapes(&raw).as_bytes())[..12].to_string(), p.clone(), c.clone(), n));
            }
        }
    }
    Ok(out)
}

pub(crate) fn vhosts(paths: &[String]) -> Result<Vec<Value>> {
    let managed_conf = vhosts_conf();
    let mut out = Vec::new();
    for (vid, p, c, n) in blocks(paths)? {
        let root = c.first("DocumentRoot", Some(n));
        let names = c.get("ServerName", Some(n)).filter(|w| !w.is_empty()).unwrap_or(vec![String::new()]);
        let name = bare_name(&names[0]);
        let ssl = c.first("SSLEngine", Some(n)).unwrap_or("off".into()).to_lowercase() == "on";
        let port = port_of(&c.items[n].args);
        let aliases: Vec<String> = c.find("ServerAlias", Some(n)).into_iter().flat_map(|i| words(&c.items[i].args)).collect();
        let (htaccess, indexes) = access(&c, Some(n), root.as_deref());
        let shown = if name.is_empty() { "localhost" } else { &name };
        let suffix = if port == if ssl { 443 } else { 80 } { String::new() } else { format!(":{port}") };
        out.push(json!({
            "id": vid, "file": p, "managed": same(&p, &managed_conf), "name": name, "aliases": aliases, "port": port, "root": root,
            "cert": if ssl { c.first("SSLCertificateFile", Some(n)) } else { None },
            "key": if ssl { c.first("SSLCertificateKeyFile", Some(n)) } else { None },
            "htaccess": htaccess, "indexes": indexes,
            "url": format!("{}://{shown}{suffix}/", if ssl { "https" } else { "http" }),
        }));
    }
    Ok(out)
}

struct Seen {
    at: Option<Instant>,
    stamp: Vec<(String, u128)>,
    paths: Vec<String>,
    vhosts: Vec<Value>,
    pid: String,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen { at: None, stamp: Vec::new(), paths: Vec::new(), vhosts: Vec::new(), pid: String::new() });

fn stamp(paths: &[String]) -> Vec<(String, u128)> {
    paths
        .iter()
        .filter_map(|p| {
            let m = std::fs::metadata(p).ok()?;
            let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            Some((p.clone(), t))
        })
        .collect()
}

/// 관리 창이 2초마다 묻는 가상 호스트 목록. Apache 가 없으면 None. 설정 파일이 바뀌거나 30초가 지났을 때만 다시 읽음. manager 의 list 가 부름
pub fn listing() -> Option<Value> {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let result = (|| -> Result<Value> {
        let conf = conf_file()?;
        if seen.at.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) || seen.stamp != stamp(&seen.paths) {
            // 설정에 문제가 있는 동안에도 목록이 비지 않게 전에 알던 파일을 씀
            let mut paths = includes()?;
            if paths.is_empty() {
                paths = if seen.paths.is_empty() { vec![conf, vhosts_conf()] } else { seen.paths.clone() };
            }
            let now = stamp(&paths); // 읽는 사이에 바뀌면 다음에 다시 읽게 먼저 적어 둠
            let list = vhosts(&paths)?;
            let pid = pid_file()??;
            *seen = Seen { at: Some(Instant::now()), stamp: now, paths, vhosts: list, pid };
        }
        Ok(json!({"running": running_at(&seen.pid), "vhosts": seen.vhosts}))
    })();
    result.ok()
}

type Texts = Vec<(String, Conf)>;

fn index_of(texts: &Texts, p: &str) -> Option<usize> {
    texts.iter().position(|(q, _)| same(q, p))
}

fn setdefault(texts: &mut Texts, p: &str, make: impl FnOnce() -> Conf) -> usize {
    index_of(texts, p).unwrap_or_else(|| {
        texts.push((p.to_string(), make()));
        texts.len() - 1
    })
}

fn listens<'a>(confs: impl Iterator<Item = &'a Conf>) -> BTreeSet<u64> {
    let mut out = BTreeSet::new();
    for c in confs {
        for x in &c.items {
            if x.name == "listen" {
                let w = words(&x.args);
                let first = w.first().map(String::as_str).unwrap_or("");
                let digits = first.chars().rev().take_while(|c| c.is_ascii_digit()).count();
                if digits > 0 {
                    out.insert(first[first.len() - digits..].parse().unwrap_or(u64::MAX));
                }
            }
        }
    }
    out
}

fn vhost_ports(c: &Conf) -> BTreeSet<u64> {
    c.find("VirtualHost", None).into_iter().flat_map(|n| words(&c.items[n].args)).map(|w| address_port(&w)).collect()
}

fn listen_number(c: &Conf, n: usize) -> Result<u64> {
    let w = words(&c.items[n].args);
    let first = w.first().cloned().unwrap_or_default();
    first.parse().map_err(|_| HsmError(format!("invalid literal for int() with base 10: {}", py_repr(&first))))
}

/// 가상 호스트가 쓰는 포트를 열고, 안 쓰게 된 우리 포트를 닫음. 이미 열던 기본 사이트가 가려지지 않게 함
fn tidy_ports(texts: &mut Texts, before: &BTreeSet<u64>) -> Result<()> {
    let vconf = vhosts_conf();
    let oi = setdefault(texts, &vconf, || Conf::new(&vhosts_header()));
    let conf = conf_file()?;
    let Some(mi) = index_of(texts, &conf) else { crate::bail!("{conf}") };
    {
        let ours = &mut texts[oi].1;
        let defaults: Vec<usize> = ours.find("VirtualHost", None).into_iter().filter(|&n| is_default(ours, n)).collect();
        for &n in defaults.iter().rev() {
            let at = ours.items[n].start;
            ours.remove(n)?;
            ours.drain_lines(at - 1, at);
        }
    }
    let used: BTreeSet<u64> = texts.iter().flat_map(|(_, c)| vhost_ports(c)).collect();
    let foreign = listens(texts.iter().enumerate().filter(|(i, _)| *i != oi).map(|(_, (_, c))| c));
    {
        let ours = &mut texts[oi].1;
        for n in ours.find("Listen", None).into_iter().rev() {
            let port = listen_number(ours, n)?;
            if !used.contains(&port) || foreign.contains(&port) {
                let (s, e) = (ours.items[n].start, ours.items[n].end);
                ours.drain_lines(s, e);
            }
        }
    }
    let all = listens(texts.iter().map(|(_, c)| c));
    {
        let ours = &mut texts[oi].1;
        for port in used.difference(&all) {
            if !before.contains(port) && !u16::try_from(*port).is_ok_and(util::is_port_free) {
                crate::bail!("포트 {port} 를 다른 프로그램이 쓰고 있음");
            }
            ours.append(&format!("Listen {port}"));
        }
    }
    // 어떤 포트에 가상 호스트가 하나라도 생기면 Apache 는 그 포트의 원래 사이트를 열지 않음. 원래 사이트도 맨 앞의 가상 호스트로 둠
    let theirs: BTreeSet<u64> = texts.iter().enumerate().filter(|(i, _)| *i != oi).flat_map(|(_, (_, c))| vhost_ports(c)).collect();
    let mine = vhost_ports(&texts[oi].1);
    let main = &texts[mi].1;
    let root = main.first("DocumentRoot", None).filter(|r| !r.is_empty());
    let main_listens = listens(std::iter::once(main));
    let name = strip_port(&main.first("ServerName", None).unwrap_or("localhost".into()));
    let Some(root) = root else { return Ok(()) };
    let ports: Vec<u64> = mine.difference(&theirs).filter(|p| main_listens.contains(p)).copied().collect();
    let ours = &mut texts[oi].1;
    for port in ports {
        let block = format!("{}\n<VirtualHost *:{port}>\n    ServerName {}\n    DocumentRoot {}\n</VirtualHost>", default_line(port), quote(&name)?, quote(&root)?);
        let first = ours.items[ours.find("VirtualHost", None)[0]].start;
        ours.splice_lines(first, first, block.split('\n').map(str::to_string).collect());
    }
    Ok(())
}

fn load() -> Result<(Texts, BTreeSet<u64>)> {
    let sites = sites_conf();
    let mut texts: Texts = Vec::new();
    for p in files()? {
        if !same(&p, &sites) && exists(&p) && index_of(&texts, &p).is_none() {
            let c = Conf::new(&read(&p)?);
            texts.push((p, c));
        }
    }
    let vconf = vhosts_conf();
    if exists(&vconf) && index_of(&texts, &vconf).is_none() {
        let c = Conf::new(&read(&vconf)?);
        texts.push((vconf, c));
    }
    let conf = conf_file()?;
    if index_of(&texts, &conf).is_none() {
        let c = Conf::new(&read(&conf)?);
        texts.push((conf, c));
    }
    let before = listens(texts.iter().map(|(_, c)| c));
    Ok((texts, before))
}

fn save(texts: &Texts) -> Result<()> {
    let mut new: Vec<(String, String)> = texts.iter().map(|(p, c)| (p.clone(), c.text())).collect();
    let conf = conf_file()?;
    if let Some((_, text)) = new.iter_mut().find(|(p, _)| same(p, &conf)) {
        *text = with_include(text);
    }
    commit_locked(new)
}

fn locate(texts: &Texts, vid: &str) -> Result<(usize, usize)> {
    let paths: Vec<String> = texts.iter().map(|(p, _)| p.clone()).collect();
    for (found, p, _, n) in blocks(&paths)? {
        if found == vid {
            if let Some(i) = index_of(texts, &p) {
                return Ok((i, n));
            }
        }
    }
    crate::bail!("가상 호스트를 찾지 못함. 그 사이 설정이 바뀌었으면 목록을 새로 고침")
}

fn paths_of(texts: &Texts) -> Vec<String> {
    texts.iter().map(|(p, _)| p.clone()).collect()
}

/// id 가 없으면 새로 만듦
fn op_vhost(args: &Map<String, Value>) -> Result<Value> {
    bind(
        "op_vhost",
        args,
        &[("name", true), ("root", true), ("id", false), ("port", false), ("aliases", false), ("htaccess", false), ("indexes", false), ("cert", false), ("key", false)],
    )?;
    let name = &args["name"];
    let root = &args["root"];
    let id = arg(args, "id").filter(|v| truthy(v)).map(py_str);
    let port = match args.get("port") {
        None => Some(80),
        Some(v) => v.as_i64(),
    };
    let alias_values: Vec<Value> = match arg(args, "aliases").filter(|v| truthy(v)) {
        None => vec![],
        Some(Value::Array(a)) => a.clone(),
        Some(other) => vec![other.clone()],
    };
    for h in std::iter::once(name).chain(alias_values.iter()) {
        if !h.as_str().is_some_and(host_ok) {
            crate::bail!("도메인으로 쓸 수 없는 이름: {}", py_str(h));
        }
    }
    let name = name.as_str().unwrap_or_default().to_string();
    let aliases: Vec<String> = alias_values.iter().map(py_str).collect();
    let Some(port) = port.filter(|p| (1..=65535).contains(p)).map(|p| p as u64) else { crate::bail!("포트는 1~65535") };
    let root_ok = root.as_str().is_some_and(|r| Path::new(r).is_absolute() && is_dir(r));
    if !root_ok {
        crate::bail!("문서 폴더가 없음(절대 경로로 적음): {}", py_str(root));
    }
    let (cert, key) = (arg(args, "cert").filter(|v| truthy(v)), arg(args, "key").filter(|v| truthy(v)));
    if cert.is_some() != key.is_some() {
        crate::bail!("HTTPS 는 인증서와 키가 모두 필요함");
    }
    let htaccess = match args.get("htaccess") {
        None => Some(Value::Bool(true)),
        Some(Value::Null) => None,
        Some(v) => Some(v.clone()),
    };
    let indexes = match args.get("indexes") {
        None => Some(Value::Bool(false)),
        Some(Value::Null) => None,
        Some(v) => Some(v.clone()),
    };
    let root = slash(root.as_str().unwrap_or_default());
    let _g = lock();
    let tls = cert.zip(key).map(|(c, k)| (py_str(c), py_str(k)));
    if let Some((cert, key)) = &tls {
        crate::tls::check_tls(cert, key)?; // 짝이 맞지 않으면 Apache 가 검사는 통과시키고 켤 때 죽음
        if !httpd(&["-t", "-D", "DUMP_MODULES"])?.1.contains("ssl_module") {
            crate::bail!("HTTPS 를 쓰려면 「모듈」에서 ssl_module 을 켬");
        }
    }
    let (mut texts, before) = load()?;
    let mut mine: BTreeSet<String> = aliases.iter().cloned().collect();
    mine.insert(name.clone());
    for other in vhosts(&paths_of(&texts))? {
        let theirs: BTreeSet<String> = std::iter::once(other["name"].as_str().unwrap_or_default().to_string())
            .chain(other["aliases"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)))
            .collect();
        if other["id"].as_str() != id.as_deref() && other["port"].as_u64() == Some(port) && !mine.is_disjoint(&theirs) {
            crate::bail!("포트 {port} 에 같은 이름의 가상 호스트가 있음: {name}");
        }
    }
    let (ci, n, old) = if let Some(id) = &id {
        let (ci, n) = locate(&texts, id)?;
        let c = &mut texts[ci].1;
        if port_of(&c.items[n].args) != port {
            let args = with_port(&c.items[n].args, port);
            c.rename(n, &args);
        }
        let old = c.first("DocumentRoot", Some(n));
        (ci, n, old)
    } else {
        let ci = setdefault(&mut texts, &vhosts_conf(), || Conf::new(&vhosts_header()));
        let c = &mut texts[ci].1;
        c.append(&format!("\n<VirtualHost *:{port}>\n{}\n</VirtualHost>", hide_rules()));
        let n = *c.find("VirtualHost", None).last().unwrap_or(&0);
        (ci, n, None)
    };
    let c = &mut texts[ci].1;
    let now = c.first("ServerName", Some(n)).unwrap_or_default();
    if bare_name(&now) != name {
        c.set("ServerName", Some(&name), Some(n))?;
    }
    let have: Vec<String> = c.find("ServerAlias", Some(n)).into_iter().flat_map(|i| words(&c.items[i].args)).collect();
    if have != aliases {
        let joined = aliases.join(" ");
        c.set("ServerAlias", if joined.is_empty() { None } else { Some(&joined) }, Some(n))?;
    }
    if old.as_deref() != Some(root.as_str()) {
        c.set("DocumentRoot", Some(&quote(&root)?), Some(n))?;
    }
    set_access(c, Some(n), old.as_deref(), &root, htaccess.as_ref(), indexes.as_ref())?;
    if let Some((cert, key)) = &tls {
        for (k, v) in [("SSLEngine", "on".to_string()), ("SSLCertificateFile", quote(&slash(cert))?), ("SSLCertificateKeyFile", quote(&slash(key))?)] {
            if c.get(k, Some(n)) != Some(words(&v)) {
                c.set(k, Some(&v), Some(n))?;
            }
        }
    } else if c.get("SSLEngine", Some(n)).is_some_and(|w| !w.is_empty()) {
        for k in ["SSLEngine", "SSLCertificateFile", "SSLCertificateKeyFile", "SSLCertificateChainFile"] {
            c.set(k, None, Some(n))?;
        }
    }
    tidy_ports(&mut texts, &before)?;
    save(&texts)?;
    Ok(json!({"vhosts": vhosts(&paths_of(&texts))?}))
}

fn op_vhost_remove(args: &Map<String, Value>) -> Result<Value> {
    bind("op_vhost_remove", args, &[("id", true)])?;
    let _g = lock();
    let (mut texts, before) = load()?;
    let (ci, n) = locate(&texts, &py_str(&args["id"]))?;
    texts[ci].1.remove(n)?;
    tidy_ports(&mut texts, &before)?;
    save(&texts)?;
    Ok(json!({"vhosts": vhosts(&paths_of(&texts))?}))
}

// ---- 서버 설정, 모듈

fn settings(c: &Conf) -> Value {
    let root = c.first("DocumentRoot", None);
    let (htaccess, indexes) = access(c, None, root.as_deref());
    json!({
        "listen": c.find("Listen", None).into_iter().map(|n| words(&c.items[n].args).first().cloned().unwrap_or_default()).collect::<Vec<_>>(),
        "serverName": c.first("ServerName", None).unwrap_or_default(),
        "serverAdmin": c.first("ServerAdmin", None).unwrap_or_default(),
        "documentRoot": root,
        "directoryIndex": c.get("DirectoryIndex", None).unwrap_or_default().join(" "),
        "htaccess": htaccess, "indexes": indexes,
    })
}

fn listen_ok(x: &str) -> bool {
    Regex::new(r"^(?:(?:[0-9.]+|\[[0-9a-fA-F:]+\]):)?[0-9]{1,5}$").unwrap().is_match(x)
}

fn op_apache_settings(args: &Map<String, Value>) -> Result<Value> {
    bind(
        "op_apache_settings",
        args,
        &[("listen", false), ("serverName", false), ("serverAdmin", false), ("documentRoot", false), ("directoryIndex", false), ("htaccess", false), ("indexes", false)],
    )?;
    let _g = lock();
    let (mut texts, before) = load()?;
    let conf = conf_file()?;
    let Some(mi) = index_of(&texts, &conf) else { crate::bail!("{conf}") };
    let c = &mut texts[mi].1;
    let old = settings(c);
    if let Some(listen) = arg(args, "listen") {
        let list = listen.as_array().filter(|l| !l.is_empty()).map(|l| l.iter().map(py_str).collect::<Vec<_>>());
        let Some(list) = list.filter(|l| l.iter().all(|x| listen_ok(x))) else { crate::bail!("포트는 80 또는 127.0.0.1:8080 형식") };
        let mut uniq: Vec<String> = Vec::new();
        for x in list {
            if !uniq.contains(&x) {
                uniq.push(x);
            }
        }
        let old_listen: Vec<String> = old["listen"].as_array().into_iter().flatten().map(py_str).collect();
        for x in &uniq {
            let port: u64 = x.rsplit(':').next().unwrap_or("").parse().unwrap_or(u64::MAX);
            if !old_listen.contains(x) && !before.contains(&port) && !u16::try_from(port).is_ok_and(util::is_port_free) {
                crate::bail!("포트 {port} 를 다른 프로그램이 쓰고 있음");
            }
        }
        if uniq != old_listen {
            c.set("Listen", Some(&uniq[0]), None)?;
            let at = c.items[c.find("Listen", None)[0]].end;
            c.splice_lines(at, at, uniq[1..].iter().map(|x| format!("Listen {x}")).collect());
        }
    }
    for (k, key, check) in [
        ("ServerName", "serverName", (|v: &str| server_name_ok(v)) as fn(&str) -> bool),
        ("ServerAdmin", "serverAdmin", |v: &str| !v.chars().any(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c'))),
        ("DirectoryIndex", "directoryIndex", |v: &str| v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | ' ' | '-'))),
    ] {
        let Some(v) = arg(args, key) else { continue };
        if *v == old[key] {
            continue;
        }
        if !truthy(v) {
            c.set(k, None, None)?;
            continue;
        }
        match v.as_str() {
            Some(s) if check(s) => c.set(k, Some(s), None)?,
            _ => crate::bail!("{k} 에 쓸 수 없는 값: {}", py_str(v)),
        }
    }
    let document_root = arg(args, "documentRoot");
    if let Some(d) = document_root.filter(|d| **d != old["documentRoot"]) {
        match d.as_str() {
            Some(s) if Path::new(s).is_absolute() && is_dir(s) => c.set("DocumentRoot", Some(&quote(&slash(s))?), None)?,
            _ => crate::bail!("문서 폴더가 없음(절대 경로로 적음): {}", py_str(d)),
        }
    }
    let (htaccess, indexes) = (arg(args, "htaccess"), arg(args, "indexes"));
    if let Some(root) = c.first("DocumentRoot", None).filter(|r| !r.is_empty()) {
        if document_root.is_some() || htaccess.is_some() || indexes.is_some() {
            set_access(c, None, old["documentRoot"].as_str(), &root, htaccess, indexes)?;
        }
    }
    if index_of(&texts, &vhosts_conf()).is_some() {
        tidy_ports(&mut texts, &before)?;
        save(&texts)?;
    } else {
        commit_locked(texts.iter().map(|(p, c)| (p.clone(), c.text())).collect())?;
    }
    Ok(json!({"settings": settings(&texts[mi].1)}))
}

/// [\w.-]+(:\d+)? (ASCII)
fn server_name_ok(v: &str) -> bool {
    let name_ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    match v.split_once(':') {
        Some((a, b)) => name_ok(a) && !b.is_empty() && b.chars().all(|c| c.is_ascii_digit()),
        None => name_ok(v),
    }
}

fn module_re() -> Regex {
    Regex::new(r"(?m)^(\s*)(#?)\s*(LoadModule\s+(\w+_module)\s+.+?)\s*$").unwrap()
}

fn modules(text: &str) -> Vec<Value> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for m in module_re().captures_iter(text) {
        let name = m[4].to_string();
        let on = m[2].is_empty();
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = on || e.1,
            None => out.push((name, on)),
        }
    }
    out.into_iter().map(|(name, on)| json!({"name": name, "on": on})).collect()
}

fn op_apache_module(args: &Map<String, Value>) -> Result<Value> {
    bind("op_apache_module", args, &[("name", true), ("on", true)])?;
    let (name, on) = (&args["name"], truthy(&args["on"]));
    let _g = lock();
    let conf = conf_file()?;
    let text = read(&conf)?;
    let Some(name) = name.as_str().filter(|n| modules(&text).iter().any(|m| m["name"] == *n)) else {
        crate::bail!("httpd.conf 에 없는 모듈: {}", py_str(name))
    };
    let mut done = false;
    let new = module_re().replace_all(&text, |m: &regex_lite::Captures| {
        if &m[4] != name || (on && done) {
            return m[0].to_string();
        }
        done = true;
        format!("{}{}{}", &m[1], if on { "" } else { "#" }, &m[3])
    });
    commit_locked(vec![(conf.clone(), new.into_owned())])?;
    Ok(json!({"modules": modules(&read(&conf)?)}))
}

fn op_apache_control(args: &Map<String, Value>) -> Result<Value> {
    bind("op_apache_control", args, &[("action", true)])?;
    let action = args["action"].as_str().filter(|a| matches!(*a, "start" | "stop" | "restart"));
    let Some(action) = action else { crate::bail!("action 은 start, stop, restart 중 하나") };
    let _g = lock();
    if action == "stop" {
        if running()? {
            command("stop")?;
            if !wait(false)? {
                crate::bail!("Apache 가 10초 안에 꺼지지 않음");
            }
        }
    } else if action == "restart" && running()? {
        check_conf("설정에 문제가 있어 다시 시작하지 않음")?;
        reread()?;
    } else if !running()? {
        check_conf("설정에 문제가 있어 시작하지 않음")?;
        command("start")?;
        if !wait(true)? {
            crate::bail!("Apache 가 10초 안에 켜지지 않음. 포트를 다른 프로그램이 쓰는지 확인");
        }
    }
    Ok(json!({"running": running()?}))
}

fn op_apache(args: &Map<String, Value>) -> Result<Value> {
    bind("op_apache", args, &[])?;
    let found = (|| -> Result<(String, String, String)> {
        let (exe, conf) = (binary()?, conf_file()?);
        let text = read(&conf)?;
        Ok((exe, conf, text))
    })();
    let (exe, conf, text) = match found {
        Ok(x) => x,
        Err(e) => return Ok(json!({"found": false, "problem": e.0})),
    };
    let (code, out) = httpd(&["-t"])?;
    let paths = if code == 0 {
        files()?
    } else {
        let mut p = vec![conf.clone()];
        if exists(&vhosts_conf()) {
            p.push(vhosts_conf());
        }
        p
    };
    let v = run(&[&exe, "-v"], 30.0).1;
    let version = v.find("Apache/").map(|at| v[at + 7..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>()).filter(|s| !s.is_empty());
    Ok(json!({
        "found": true, "binary": exe, "conf": conf, "version": version.unwrap_or_default(), "running": running()?,
        "problem": if code != 0 { Some(tail(out.trim_matches(py_space), 600)) } else { None },
        "settings": settings(&Conf::new(&text)), "modules": modules(&text),
        "vhosts": vhosts(&paths)?, "php": crate::php::info(), "backup": join(&here(), "backup"),
    }))
}

// ---- hosts 파일. 관리 창이 host_check·host_add 로 부름(관리자 권한을 묻는 창이 떠야 함)

/// 이 컴퓨터에서 이름이 주소로 바뀌는지
pub fn opens_here(name: &str) -> bool {
    if name.ends_with(".localhost") {
        // 브라우저가 스스로 이 컴퓨터로 봄
        return true;
    }
    use std::net::ToSocketAddrs;
    // socket.gethostbyname 과 같이 IPv4 주소만 봄
    (name, 0).to_socket_addrs().is_ok_and(|mut a| a.any(|x| x.is_ipv4()))
}

/// hosts 파일에 이름을 더함. 맥이 관리자 비밀번호를 묻고, 비밀번호는 우리에게 오지 않음
pub fn add_hosts(names: &[String]) -> Result<()> {
    if WIN {
        crate::bail!("윈도우에서는 hosts 파일에 직접 적어야 함");
    }
    if let Some(bad) = names.iter().find(|n| !host_ok(n) || n.starts_with('*')) {
        crate::bail!("hosts 에 쓸 수 없는 이름: {bad}");
    }
    let script = add_host_script(&names.join(" "));
    let (code, out) = util::run(&["osascript", "-e", &script], None, &[], 180.0, None);
    if code != 0 {
        if out.contains("-128") {
            crate::bail!("hosts 파일에 더하지 않음");
        }
        crate::bail!("hosts 파일에 더하지 못함: {}", head(out.trim_matches(py_space), 200));
    }
    Ok(())
}

fn add_host_script(names: &str) -> String {
    format!(r#"do shell script "printf '\\n127.0.0.1 {names}\\n' >> /etc/hosts" with administrator privileges"#)
}

fn host_name(args: &Map<String, Value>) -> Result<String> {
    match args.get("name").and_then(Value::as_str) {
        Some(n) => Ok(n.to_string()),
        None => crate::bail!("name 이 필요함"),
    }
}

/// 관리자 HTTP 의 명령 중 이 모듈이 맡는 것. 맡지 않는 이름이면 None(manager::call 이 다음 모듈에 물음).
/// 이름과 인자·답은 PORTING.md 「관리자 HTTP 규격」을 따름
pub fn call(name: &str, args: &Map<String, Value>) -> Option<Result<Value>> {
    Some(match name {
        "apache" => op_apache(args),
        "apache_control" => op_apache_control(args),
        "apache_settings" => op_apache_settings(args),
        "apache_module" => op_apache_module(args),
        "vhost" => op_vhost(args),
        "vhost_remove" => op_vhost_remove(args),
        "host_check" => host_name(args).map(|n| json!({"opens": opens_here(&n)})),
        "host_add" => match args.get("names").and_then(Value::as_array) {
            Some(a) if !a.is_empty() => Ok(a.iter().map(|n| n.as_str().unwrap_or("").to_string()).collect()),
            _ => host_name(args).map(|n| vec![n]),
        }
        .and_then(|n: Vec<String>| add_hosts(&n))
        .map(|_| json!({})),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_text_like_python() {
        if WIN {
            return;
        }
        assert_eq!(pyp("/a//b/./c/"), "/a/b/c");
        assert_eq!(pyp(""), ".");
        assert_eq!(normpath("/a/b/../c/."), "/a/c");
        assert_eq!(join("/x", "/abs"), "/abs");
        assert_eq!(parent("/opt/homebrew/bin/brew"), "/opt/homebrew/bin");
    }

    #[test]
    fn names_and_ports() {
        assert!(host_ok("shop.localhost") && host_ok("*.a.test") && host_ok("A1"));
        assert!(!host_ok("-a.test") && !host_ok("a..b") && !host_ok("") && !host_ok("a_b"));
        assert_eq!(port_of("*:8080"), 8080);
        assert_eq!(port_of("[::1]:81"), 81);
        assert_eq!(port_of("*"), 80);
        assert_eq!(bare_name("https://a.test:8443"), "a.test");
        assert!(listen_ok("80") && listen_ok("127.0.0.1:8080") && listen_ok("[::1]:80") && !listen_ok("abc") && !listen_ok("123456"));
        assert!(server_name_ok("localhost:80") && !server_name_ok("a b") && !server_name_ok("a:"));
    }

    /// S18
    #[test]
    fn port_change_keeps_other_addresses() {
        assert_eq!(with_port("127.0.0.1:8611 127.0.0.1:8617", 8620), "127.0.0.1:8620 127.0.0.1:8617");
        assert_eq!(with_port("*:80 [::1]:80", 8080), "*:8080 [::1]:8080");
        assert_eq!(with_port("*", 81), "*:81");
        let c = Conf::new("<VirtualHost 127.0.0.1:8611 127.0.0.1:8617>\n</VirtualHost>\n");
        assert_eq!(vhost_ports(&c), [8611, 8617].into());
    }

    /// S19
    #[test]
    fn same_named_files_are_all_kept() {
        assert_eq!(backup_names(["/a/default.conf", "/b/Default.conf", "/b/x.conf"].into_iter()), ["default.conf", "Default.conf.2", "x.conf"]);
    }

    /// 손으로 적은 문서 폴더 구역을 못 알아봐 둘로 만들지 않고, 무늬로 읽히던 이름만 고침(S16)
    #[test]
    fn folder_with_brackets_gets_one_section() {
        let mut c = Conf::new("<VirtualHost *:80>\n    <Directory \"/x/[01] a\">\n        # 손으로 적음\n        Require all granted\n    </Directory>\n</VirtualHost>\n");
        for _ in 0..2 {
            set_access(&mut c, Some(0), Some("/x/[01] a"), "/x/[01] a", Some(&json!(true)), None).unwrap();
        }
        let text = c.text();
        assert!(text.matches("<Directory").count() == 1 && text.contains("<Directory \"/x/[[]01] a\">") && text.contains("# 손으로 적음") && text.contains("AllowOverride All"), "{text}");
    }

    /// 링크, 권한을 지키고 임시 파일을 남기지 않음
    #[cfg(unix)]
    #[test]
    fn write_keeps_link_and_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hsm-write-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("real")).unwrap();
        let (real, link) = (dir.join("real/a.conf"), dir.join("a.conf"));
        std::fs::write(&real, "old").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink("real/a.conf", &link).unwrap();
        write(&link.to_string_lossy(), "new").unwrap();
        assert!(link.is_symlink());
        assert_eq!((std::fs::read_to_string(&real).unwrap().as_str(), std::fs::metadata(&real).unwrap().permissions().mode() & 0o777), ("new", 0o640));
        // 파일만 고칠 수 있는 폴더
        std::fs::set_permissions(dir.join("real"), std::fs::Permissions::from_mode(0o555)).unwrap();
        write(&link.to_string_lossy(), "again").unwrap();
        std::fs::set_permissions(dir.join("real"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "again");
        assert_eq!(std::fs::read_dir(dir.join("real")).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 가득 찬 디스크에 저장하면 실패하되 원본은 그대로임(Q2)
    #[cfg(target_os = "macos")]
    #[test]
    fn full_disk_keeps_the_original() {
        let dir = std::env::temp_dir().join(format!("hsm-full-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (image, disk) = (dir.join("d.dmg").to_string_lossy().into_owned(), dir.join("disk").to_string_lossy().into_owned());
        let hdiutil = |args: &[&str]| {
            let (code, out) = run(&[&["/usr/bin/hdiutil"], args].concat(), 60.0);
            assert_eq!(code, 0, "{out}");
        };
        hdiutil(&["create", "-size", "4m", "-fs", "HFS+", "-volname", "hsm-full", &image]);
        hdiutil(&["attach", "-nobrowse", "-mountpoint", &disk, &image]);
        let conf = join(&disk, "httpd.conf");
        let old = "# 원본\n".repeat(1000);
        std::fs::write(&conf, &old).unwrap();
        let mut chunk = 1 << 20;
        let mut fill = std::fs::File::create(join(&disk, "fill")).unwrap();
        while chunk > 0 {
            if std::io::Write::write_all(&mut fill, &vec![0; chunk]).is_err() {
                chunk /= 2;
            }
        }
        drop(fill);
        let failed = write(&conf, &(old.clone() + "# 새 줄\n"));
        let now = std::fs::read_to_string(&conf).unwrap();
        hdiutil(&["detach", "-force", &disk]);
        std::fs::remove_dir_all(dir).unwrap();
        assert!(failed.is_err() && now == old, "{failed:?} {}", now.len());
    }

    #[test]
    fn python_type_errors() {
        let m = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(bind("op_vhost", &m(json!({"x": 1})), &[("name", true)]).unwrap_err().0, "인자가 맞지 않음: op_vhost() got an unexpected keyword argument 'x'");
        assert_eq!(
            bind("op_vhost", &m(json!({})), &[("name", true), ("root", true)]).unwrap_err().0,
            "인자가 맞지 않음: op_vhost() missing 2 required positional arguments: 'name' and 'root'"
        );
    }

    #[test]
    fn service_programs_from_reg_query() {
        let out = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\Apache24\r\n    ImagePath    REG_EXPAND_SZ    \"C:\\My Apps\\bin\\httpd.exe\" -k runservice\r\n\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\b\r\n    ImagePath    REG_SZ    C:\\b\\httpd.exe -k runservice\r\n";
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(service_programs(out), [pair("Apache24", r"C:\My Apps\bin\httpd.exe"), pair("b", r"C:\b\httpd.exe")]);
    }

    #[test]
    fn module_toggle_keeps_text() {
        let text = "LoadModule a_module x.so\n#LoadModule rewrite_module mod_rewrite.so   \n\nListen 80\n";
        let names: Vec<_> = modules(text).into_iter().map(|m| (m["name"].as_str().unwrap().to_string(), m["on"].as_bool().unwrap())).collect();
        assert_eq!(names, vec![("a_module".into(), true), ("rewrite_module".into(), false)]);
    }

    #[test]
    fn host_script() {
        assert_eq!(add_host_script("a.test"), "do shell script \"printf '\\\\n127.0.0.1 a.test\\\\n' >> /etc/hosts\" with administrator privileges");
    }

    /// Python 판과 결과를 맞춰 보는 장치가 부름(평소에는 돌지 않음). HSM_CMP_SITES 의 사이트로 apply_sites·site_state·listing 을 불러 HSM_CMP_OUT 에 적음
    #[test]
    #[ignore]
    fn compare_dump() {
        let Ok(out) = std::env::var("HSM_CMP_OUT") else { return };
        let sites: Vec<Site> = serde_json::from_str(&std::env::var("HSM_CMP_SITES").unwrap()).unwrap();
        let applied = apply_sites(&sites).err().map(|e| e.0);
        let states: Vec<Value> = sites.iter().map(|s| { let (st, m) = site_state(s); json!([st, m]) }).collect();
        let dump = json!({"apply": applied, "states": states, "listing": listing()});
        std::fs::write(out, serde_json::to_string_pretty(&dump).unwrap()).unwrap();
    }
}
