//! 자동 업데이트: GitHub 릴리스에서 새 버전을 찾아 받고, 프로그램이 끝난 뒤 바꿔 다시 엶. hsm/update.py 대응.
//!
//! 실행 중인 프로그램은 스스로를 바꿀 수 없어 따로 띄운 보조 스크립트가 바꿈. 실패하면 원래 것을 되돌리고
//! 오류를 파일에 적어 두며, 다시 열린 창이 update_error 로 읽어 알려 줌.
//! HTTPS 는 운영체제의 curl 로 받음(TLS 크레이트를 넣지 않음, 운영체제 인증서 사용). 보조 스크립트는 관리자와 창이 둘 다 끝나길 기다림.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::util::{self, HsmError, Result, WIN, paths};

pub const REPO: &str = "leekh4232/mallang-site-manager";
// .github/workflows/build.yml 이 릴리스에 붙이는 파일 이름과 같아야 함
pub const ASSET: &str = if WIN { "mallang-site-manager-windows-x64.zip" } else { "mallang-site-manager-macos-arm64.zip" };
// zip 맨 위의 폴더와 그 안의 실행 파일
pub const BUNDLE: &str = if WIN { "mallang-site-manager" } else { "mallang-site-manager.app" };
const BINARY: &str = if WIN { crate::client::WINDOW } else { "Contents/MacOS/mallang-site-manager" };
/// 보조 스크립트가 부르는 숨은 명령의 이름
pub const SWAP: &str = "__swap";
const CURL: &str = if WIN { "curl.exe" } else { "/usr/bin/curl" };
const AGENT: &str = util::NAME;

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    /// 이 운영체제용 첨부 파일. 없으면 빈 글자
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let t = text.trim();
    let t = t.strip_prefix('v').unwrap_or(t);
    let parts: Vec<&str> = t.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    Some((parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?))
}

/// 릴리스에 함께 올라가는 목록 파일(window/tools/release_manifest.py 가 만듦). 버전이 X.Y.Z 꼴이 아니면 None
pub fn parse_release(data: &Value) -> Option<Release> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let (a, b, c) = parse_version(&text(data, "version"))?;
    let version = format!("{a}.{b}.{c}");
    let file = data.get("files").and_then(Value::as_array).and_then(|f| f.iter().find(|f| text(f, "name") == ASSET));
    // 주소는 목록에서 읽지 않고 이 저장소의 릴리스 첨부 파일로만 만듦
    let url = file.map(|_| format!("https://github.com/{REPO}/releases/download/v{version}/{ASSET}")).unwrap_or_default();
    let file = file.unwrap_or(&Value::Null);
    Some(Release { version, notes: text(data, "notes"), url, size: file.get("size").and_then(Value::as_u64).unwrap_or(0), sha256: text(file, "sha256") })
}

/// 주소를 받아 (HTTP 상태, 본문). curl 을 실행하지 못하거나 연결하지 못하면 Err(까닭)
fn fetch(url: &str) -> std::result::Result<(u16, Vec<u8>), String> {
    let dir = temp_dir().map_err(|e| e.0)?;
    let out = dir.join("body");
    let (code, text) = util::run(
        &[CURL, "-sS", "-L", "--connect-timeout", "15", "--max-time", "30", "-A", AGENT, "-o", &out.to_string_lossy(), "-w", "%{http_code}", url],
        None,
        &[],
        40.0,
        None,
    );
    let body = std::fs::read(&out).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    if code != 0 {
        return Err(text.lines().find(|l| l.starts_with("curl:")).unwrap_or(text.trim()).trim().to_string());
    }
    let status = text.trim().parse().map_err(|_| format!("curl 의 답을 읽지 못함: {}", text.trim()))?;
    Ok((status, body))
}

/// 최근에 찾은 릴리스. update_download 가 받을 파일을 여기서 찾음
static FOUND: Mutex<Option<Release>> = Mutex::new(None);

/// current 보다 새 릴리스. 「이 버전 건너뛰기」로 넘긴 버전은 직접 확인했을 때(manual)만 알림
pub fn find_update(current: &str, manual: bool) -> Result<Option<Release>> {
    // api.github.com 은 로그인 없이 인터넷 주소마다 한 시간에 60번뿐이라, 같은 공유기의 다른 앱이 다 쓰면 막힘(S48)
    let (status, body) = fetch(&format!("https://github.com/{REPO}/releases/latest/download/latest.json")).map_err(|e| HsmError(format!("GitHub 에 연결하지 못함: {e}")))?;
    if status >= 400 {
        crate::bail!("새 버전의 목록 파일을 받지 못함(HTTP {status})");
    }
    let Some(release) = serde_json::from_slice(&body).ok().and_then(|v| parse_release(&v)) else { crate::bail!("새 버전의 목록 파일을 읽지 못함") };
    if parse_version(&release.version) <= parse_version(current) {
        return Ok(None);
    }
    let skipped = util::read_json(&paths::update_skip(), json!({})).ok().and_then(|v| v.get("skipped").cloned());
    if !manual && skipped.as_ref().and_then(Value::as_str) == Some(release.version.as_str()) {
        return Ok(None);
    }
    *FOUND.lock().unwrap() = Some(release.clone());
    Ok(Some(release))
}

pub fn skip(version: &str) -> Result<()> {
    util::write_json(&paths::update_skip(), &json!({"skipped": version}))
}

/// 새 임시 폴더(hsm-update-…). 현재 사용자만 읽음
pub fn temp_dir() -> Result<PathBuf> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let dir = std::env::temp_dir().join(format!("hsm-update-{}-{nanos}", std::process::id()));
    std::fs::create_dir(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

fn file_sha256(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    // 80MB 를 한 번에 읽으면 상주 메모리가 그만큼 늘어나므로 나눠 읽음
    let mut f = std::fs::File::open(path)?;
    let (mut hash, mut buf) = (Sha256::new(), vec![0u8; 1 << 16]);
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn zip_names(path: &Path) -> Option<Vec<String>> {
    let p = path.to_string_lossy();
    let (code, out) = if WIN { util::run(&["tar.exe", "-tf", &p], None, &[], 120.0, None) } else { util::run(&["/usr/bin/unzip", "-Z1", &p], None, &[], 120.0, None) };
    (code == 0).then(|| out.lines().map(|l| l.trim_end_matches('\r').to_string()).collect())
}

/// 새 임시 폴더에 받고 크기·해시·내용을 확인함. progress(받은 비율 0~100)
pub fn download(release: &Release, progress: impl Fn(u8), cancelled: impl Fn() -> bool) -> Result<PathBuf> {
    let dir = temp_dir().map_err(|e| HsmError(format!("업데이트 파일을 받지 못함: {}", e.0)))?;
    let path = dir.join(ASSET);
    let r = fetch_into(release, &path, progress, cancelled);
    if r.is_err() {
        // 받다 만 파일(80MB 가까이)이 임시 폴더에 남지 않게 지움
        let _ = std::fs::remove_dir_all(&dir);
    }
    r.map(|_| path)
}

fn fetch_into(release: &Release, path: &Path, progress: impl Fn(u8), cancelled: impl Fn() -> bool) -> Result<()> {
    let failed = |e: String| HsmError(format!("업데이트 파일을 받지 못함: {e}"));
    let mut child = Command::new(CURL)
        .args(["-sS", "-L", "--fail", "--connect-timeout", "30", "--speed-limit", "1", "--speed-time", "30", "-A", AGENT, "-o"])
        .arg(path)
        .arg(&release.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    let status = loop {
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            crate::bail!("받기를 취소함");
        }
        if let Some(s) = child.try_wait().map_err(|e| failed(e.to_string()))? {
            break s;
        }
        let done = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        progress((done * 100 / release.size.max(1)).min(100) as u8);
        std::thread::sleep(Duration::from_millis(200));
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        return Err(failed(err.trim().to_string()));
    }
    let done = std::fs::metadata(path).map(|m| m.len()).map_err(|e| failed(e.to_string()))?;
    progress((done * 100 / release.size.max(1)).min(100) as u8);
    if done != release.size || file_sha256(path).map_err(|e| failed(e.to_string()))? != release.sha256.to_lowercase() {
        crate::bail!("받은 파일이 릴리스에 올라간 파일과 다름");
    }
    let wanted = format!("{BUNDLE}/{BINARY}");
    if !zip_names(path).is_some_and(|names| names.contains(&wanted)) {
        crate::bail!("받은 파일에 이 프로그램이 들어 있지 않음");
    }
    Ok(())
}

#[cfg(unix)]
fn writable(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn access(path: *const std::ffi::c_char, mode: i32) -> i32;
    }
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    unsafe { access(c.as_ptr(), 2) == 0 }
}

#[cfg(not(unix))]
fn writable(dir: &Path) -> bool {
    std::fs::metadata(dir).is_ok_and(|m| !m.permissions().readonly())
}

/// Scoop 이 설치한 폴더(…\scoop\apps\<이름>\current)인지. window/src/gui.cpp 의 UpdateDialog::how 와 같은 기준
fn by_scoop(target: &Path) -> bool {
    target.to_string_lossy().to_lowercase().replace('\\', "/").contains("/scoop/apps/")
}

/// 지난 업데이트가 지우지 못하고 남긴 옛 프로그램을 지움. 방금 끝난 프로그램의 파일이 잠겨 남기도 함. 관리자가 뜰 때 부름
pub fn remove_leftovers() {
    let Some(target) = install_target() else { return };
    remove_leftovers_of(&target);
}

fn remove_leftovers_of(target: &Path) {
    for tail in [".old", ".new"] {
        let left = util::with_tail(target, tail);
        // 이 프로그램이 든 폴더만 지움
        if left.join(BINARY).is_file() {
            let _ = std::fs::remove_dir_all(&left);
        }
    }
}

/// 두 앱을 한 번에 맞바꿈(보조 스크립트가 부르는 숨은 명령)
#[cfg(target_os = "macos")]
pub fn swap(a: &str, b: &str) -> Result<()> {
    let c = |s: &str| std::ffi::CString::new(s).map_err(|e| HsmError(e.to_string()));
    let (a, b) = (c(a)?, c(b)?);
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn swap(_: &str, _: &str) -> Result<()> {
    crate::bail!("맥에서만 씀")
}

/// 바꿀 대상(맥은 .app, Windows 는 프로그램 폴더). 설치한 앱이 아니거나 쓸 수 없는 위치면 None
pub fn install_target() -> Option<PathBuf> {
    if !crate::client::bundled() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let target = if WIN { exe.parent()?.to_path_buf() } else { exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app"))?.to_path_buf() };
    // Scoop 은 설치한 폴더와 버전을 따로 적어 두므로 scoop update 로만 바꿈
    if by_scoop(&target) {
        return None;
    }
    // 내려받은 자리에서 바로 열면 맥이 읽기 전용 임시 위치(App Translocation)에서 실행함
    if crate::autostart::translocated() || !writable(target.parent()?) {
        return None;
    }
    Some(target)
}

/// 지난 업데이트가 실패해 남은 오류. 읽고 나면 지움
pub fn take_error() -> String {
    let path = paths::update_error();
    let Ok(text) = std::fs::read_to_string(&path) else { return String::new() };
    let _ = std::fs::remove_file(&path);
    text.trim_start_matches('\u{feff}').trim().to_string()
}

pub fn sh(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn ps(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

pub fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// 프로그램이 하나라도 떠 있는지 보는 셸(Windows 는 PowerShell) 조건
pub fn alive(pids: &[u32]) -> String {
    if WIN {
        let ids = pids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        return format!("(Get-Process -Id {ids} -ErrorAction SilentlyContinue)");
    }
    pids.iter().map(|p| format!("kill -0 {p} 2>/dev/null")).collect::<Vec<_>>().join(" || ")
}

pub fn mac_script(app: &Path, archive: &Path, pids: &[u32], relaunch: bool) -> String {
    format!(
        r#"#!/bin/sh
APP={app}
ZIP={zip}
WORK={work}
NEW="$WORK/new/{BUNDLE}"
OLD="$APP.old"
finish() {{
    {restart}
    {open}
    rm -rf "$WORK"
    exit "$1"
}}
fail() {{
    printf '%s\n' "$1" > {error}
    finish 1
}}
i=0
while {alive}; do
    i=$((i + 1))
    [ "$i" -gt 120 ] && fail "프로그램이 끝나지 않아 업데이트하지 못함"
    sleep 0.5
done
/usr/bin/ditto -x -k "$ZIP" "$WORK/new" || fail "받은 파일의 압축을 풀지 못함"
[ -x "$NEW/{BINARY}" ] || fail "받은 파일 안에 실행할 수 있는 프로그램이 없음"
/usr/bin/xattr -dr com.apple.quarantine "$NEW" 2>/dev/null
rm -rf "$OLD"
# 같은 디스크로 먼저 옮긴 뒤 두 앱을 한 번에 맞바꿈. 바꾸는 중에 전원이 끊겨도 앱이 없는 순간이 없음
NEXT="$APP.new"
rm -rf "$NEXT"
mv "$NEW" "$NEXT" || {{ rm -rf "$NEXT"; fail "새 프로그램을 옮기지 못함. 프로그램이 있는 폴더에 쓸 권한과 디스크의 빈 자리를 확인"; }}
if "$APP/{BINARY}" {SWAP} "$NEXT" "$APP" 2>/dev/null; then
    rm -rf "$NEXT"
    finish 0
fi
# 맞바꾸기를 지원하지 않는 디스크
mv "$APP" "$OLD" || {{ rm -rf "$NEXT"; fail "지금 프로그램을 옮기지 못함. 프로그램이 있는 폴더에 쓸 권한이 있는지 확인"; }}
if ! mv "$NEXT" "$APP"; then
    rm -rf "$APP"
    mv "$OLD" "$APP"
    fail "새 프로그램을 제자리에 놓지 못해 원래 것으로 되돌림"
fi
rm -rf "$OLD"
finish 0
"#,
        alive = alive(pids),
        app = sh(&s(app)),
        zip = sh(&s(archive)),
        work = sh(&s(archive.parent().unwrap_or(Path::new(".")))),
        // 창이 아직 떠 있으면 open 은 그 창을 앞으로 올리기만 하므로, 실패했을 때 꺼진 관리자는 따로 켬
        restart = if relaunch { format!("[ \"$1\" = 0 ] || \"$APP/{BINARY}\" manager start >/dev/null 2>&1") } else { ":".into() },
        open = if relaunch { "open \"$APP\"" } else { ":" },
        error = sh(&s(&paths::update_error())),
    )
}

pub fn windows_script(folder: &Path, archive: &Path, pids: &[u32]) -> String {
    format!(
        r#"$app = {app}
$work = {work}
$old = "$app.old"
try {{
    for ($i = 0; $i -lt 120 -and {alive}; $i++) {{ Start-Sleep -Milliseconds 500 }}
    Expand-Archive -LiteralPath {zip} -DestinationPath "$work\new" -Force -ErrorAction Stop
    $new = "$work\new\{BUNDLE}"
    if (-not (Test-Path -LiteralPath "$new\{BINARY}")) {{ throw '받은 파일 안에 프로그램이 없음' }}
    # AI 연결(mallang-site-manager.exe mcp)이 이 폴더의 파일을 잡고 있으면 폴더를 옮길 수 없음
    Get-Process | Where-Object {{ $_.Path -and $_.Path.StartsWith("$app\", 'OrdinalIgnoreCase') }} | Stop-Process -Force
    Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue
    $moved = $false
    for ($i = 0; $i -lt 60 -and -not $moved; $i++) {{
        try {{ Move-Item -LiteralPath $app -Destination $old -ErrorAction Stop; $moved = $true }} catch {{ Start-Sleep -Milliseconds 500 }}
    }}
    if (-not $moved) {{ throw '프로그램이 끝나지 않아 바꾸지 못함' }}
    try {{ Move-Item -LiteralPath $new -Destination $app -ErrorAction Stop }} catch {{
        Remove-Item -LiteralPath $app -Recurse -Force -ErrorAction SilentlyContinue
        Move-Item -LiteralPath $old -Destination $app
        throw '새 프로그램을 제자리에 놓지 못해 원래 것으로 되돌림'
    }}
    $done = $true
    # 바로 가기, 앱 관리자, MCP 등록이 옛 이름의 실행 파일을 가리키면 그 이름으로도 켜지게 함
    foreach ($n in @('Hossam Site Manager.exe', '{BINARY}'), @('hsm.exe', '{CLI}'), @('hsm-background.exe', '{BACKGROUND}')) {{
        if (Test-Path -LiteralPath "$old\$($n[0])") {{ Copy-Item -LiteralPath "$app\$($n[1])" -Destination "$app\$($n[0])" -Force }}
    }}
}} catch {{
    Set-Content -LiteralPath {error} -Value $_.Exception.Message -Encoding UTF8
    # 창이 아직 떠 있으면 아래 줄은 그 창을 앞으로 올리기만 하므로, 꺼진 관리자는 따로 켬
    if (Test-Path -LiteralPath "$app\{CLI}") {{ & "$app\{CLI}" manager start *> $null }}
}}
Start-Process -FilePath "$app\{BINARY}"
# 방금 끝난 프로그램 파일은 몇 초 동안 지워지지 않기도 하므로 다시 해 봄. 바꾸지 못했으면 남은 것이 원래 프로그램일 수 있어 두고 감
for ($i = 0; $done -and $i -lt 60 -and (Test-Path -LiteralPath $old); $i++) {{
    if ($i) {{ Start-Sleep -Milliseconds 500 }}
    Remove-Item -LiteralPath $old -Recurse -Force -ErrorAction SilentlyContinue
}}
Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
"#,
        CLI = crate::client::CLI,
        BACKGROUND = crate::client::BACKGROUND,
        alive = alive(pids),
        app = ps(&s(folder)),
        work = ps(&s(archive.parent().unwrap_or(Path::new(".")))),
        zip = ps(&s(archive)),
        error = ps(&s(&paths::update_error())),
    )
}

/// 보조 스크립트를 따로 띄움. pids 가 모두 끝나길 기다려 바꿈. 부른 쪽들은 곧바로 끝나야 함
pub fn start_install(target: &Path, archive: &Path, pids: &[u32], relaunch: bool) -> Result<()> {
    let script = if WIN { windows_script(target, archive, pids) } else { mac_script(target, archive, pids, relaunch) };
    launch(archive.parent().unwrap_or(Path::new(".")), &script)
}

/// PowerShell 7 에서 켠 앱은 7 의 PSModulePath 를 물려받아, 5 가 맞지 않는 모듈을 불러와 Expand-Archive 가 실패함
fn powershell(file: &Path) -> Command {
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(file).env_remove("PSModulePath");
    c
}

/// 스크립트를 work 폴더에 적고 이 프로그램과 떨어진 프로세스로 띄움
pub fn launch(work: &Path, script: &str) -> Result<()> {
    let mut c = if WIN {
        let file = work.join("update.ps1");
        // Python 의 "utf-8-sig": PowerShell 5 가 한글을 바르게 읽도록 BOM 을 붙임
        std::fs::write(&file, format!("\u{feff}{script}"))?;
        powershell(&file)
    } else {
        let file = work.join("update.sh");
        std::fs::write(&file, script)?;
        let mut c = Command::new("/bin/sh");
        c.arg(file);
        c
    };
    c.current_dir(std::env::temp_dir()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    util::child_env(&mut c, &[]);
    crate::client::detach(&mut c);
    c.spawn()?;
    Ok(())
}

/// 받기 진행. update_download 가 시작하고 update_job 이 읽음
#[derive(Default)]
struct Job {
    running: bool,
    percent: u8,
    ok: Option<bool>,
    error: String,
    path: Option<PathBuf>,
}

static JOB: Mutex<Job> = Mutex::new(Job { running: false, percent: 0, ok: None, error: String::new(), path: None });
static CANCEL: AtomicBool = AtomicBool::new(false);

fn release_view(r: &Release) -> Value {
    json!({"version": r.version, "notes": r.notes, "url": r.url, "size": r.size, "sha256": r.sha256})
}

fn start_download(version: &str) -> Result<()> {
    let cached = FOUND.lock().unwrap().clone().filter(|r| r.version == version);
    let release = match cached {
        Some(r) => r,
        None => match find_update(crate::VERSION, true)? {
            Some(r) if r.version == version => r,
            _ => crate::bail!("받을 수 있는 {version} 릴리스가 없음"),
        },
    };
    if release.url.is_empty() {
        crate::bail!("이 운영체제용 파일이 릴리스에 없음");
    }
    {
        let mut job = JOB.lock().unwrap();
        if job.running {
            crate::bail!("이미 받는 중임");
        }
        *job = Job { running: true, ..Job::default() };
    }
    CANCEL.store(false, Ordering::SeqCst);
    std::thread::spawn(move || {
        let r = download(&release, |p| JOB.lock().unwrap().percent = p, || CANCEL.load(Ordering::SeqCst));
        let mut job = JOB.lock().unwrap();
        job.running = false;
        match r {
            Ok(path) => {
                job.ok = Some(true);
                job.percent = 100;
                job.path = Some(path);
            }
            Err(e) => {
                job.ok = Some(false);
                job.error = e.0;
            }
        }
    });
    Ok(())
}

fn install(args: &Map<String, Value>) -> Result<Value> {
    let Some(target) = install_target() else { crate::bail!("이 위치의 프로그램은 바꿀 수 없음. 릴리스 페이지에서 받아 설치해 주세요") };
    let path = PathBuf::from(args.get("path").and_then(Value::as_str).unwrap_or(""));
    // 창이 넘긴 경로가 이 관리자가 받아 확인한 파일인지 봄(아무 파일이나 풀어 놓지 않게)
    if JOB.lock().unwrap().path.as_deref() != Some(path.as_path()) || !path.is_file() {
        crate::bail!("받아서 확인한 업데이트 파일이 아님");
    }
    let mut pids = vec![std::process::id()];
    if let Some(pid) = args.get("pid").and_then(Value::as_u64).and_then(|p| u32::try_from(p).ok()) {
        pids.push(pid);
    }
    start_install(&target, &path, &pids, true)?;
    // {} 로 답한 뒤 끝나도록 잠시 둠. 자동 시작이 곧바로 다시 띄우지 않게 멈춘 뒤 끝냄
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(300));
        crate::autostart::pause_and_exit();
    });
    Ok(json!({}))
}

/// 관리자 HTTP 의 명령 중 이 모듈이 맡는 것(PORTING.md 「창이 hsm 에 요구할 규격」의 update_*)
pub fn call(name: &str, args: &Map<String, Value>) -> Option<Result<Value>> {
    let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    Some(match name {
        "update_check" => {
            let manual = args.get("manual").and_then(Value::as_bool).unwrap_or(false);
            find_update(crate::VERSION, manual).map(|r| {
                json!({"release": r.as_ref().map(release_view), "target": install_target().map(|p| p.to_string_lossy().into_owned())})
            })
        }
        "update_skip" => skip(&text("version")).map(|_| json!({})),
        "update_error" => Ok(json!({"error": take_error()})),
        "update_download" => start_download(&text("version")).map(|_| json!({})),
        "update_job" => {
            let job = JOB.lock().unwrap();
            Ok(json!({"running": job.running, "percent": job.percent, "ok": job.ok, "error": job.error, "path": job.path.as_ref().map(|p| p.to_string_lossy().into_owned())}))
        }
        "update_cancel" => {
            CANCEL.store(true, Ordering::SeqCst);
            Ok(json!({}))
        }
        "update_install" => install(args),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_release() {
        let data = |version: &str, name: &str| json!({"version": version, "notes": " 새 기능 \n", "files": [
            {"name": "other.zip", "size": 1, "sha256": "x"},
            {"name": name, "size": 42, "sha256": "ABC", "url": "https://evil.example/x.zip"}]});
        let own = format!("https://github.com/{REPO}/releases/download/v1.2.3/{ASSET}");
        let r = parse_release(&data("1.2.3", ASSET)).unwrap();
        assert_eq!(r, Release { version: "1.2.3".into(), notes: "새 기능".into(), url: own, size: 42, sha256: "ABC".into() });
        assert_eq!(parse_release(&data("1.2.3", "x.zip")).unwrap().url, "");
        for bad in ["1.2", "1.2.3/../../x", ""] {
            assert!(parse_release(&data(bad, ASSET)).is_none());
        }
        assert!(parse_version("v0.10.0") > parse_version("0.9.9"));
        assert_eq!(parse_version(" v1.2.3 "), Some((1, 2, 3)));
        assert_eq!(parse_version("v1.2.3-rc1"), None);
    }

    /// 실제 최신 릴리스를 받아 크기·해시·내용을 확인함. 네트워크가 필요해 따로 돌림(cargo test -- --ignored)
    #[test]
    #[ignore]
    fn downloads_latest_release() {
        let release = find_update("0.0.0", true).unwrap().expect("릴리스가 있어야 함");
        let seen = std::sync::Mutex::new(Vec::new());
        let path = download(&release, |p| seen.lock().unwrap().push(p), || false).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), release.size);
        assert_eq!(seen.lock().unwrap().last(), Some(&100));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
        let cancelled = download(&release, |_| {}, || true).unwrap_err();
        assert_eq!(cancelled.0, "받기를 취소함");
    }

    #[test]
    fn knows_scoop_folder() {
        assert!(by_scoop(Path::new(r"C:\Users\a\scoop\apps\mallang-site-manager\current")));
        assert!(!by_scoop(Path::new(r"C:\Users\a\scoop-notes\mallang-site-manager")));
    }

    #[test]
    fn removes_only_own_leftovers() {
        let root = std::env::temp_dir().join(format!("hsm-left-test-{}", std::process::id()));
        let own = root.join("App.old").join(BINARY);
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, "").unwrap();
        std::fs::create_dir_all(root.join("App.new")).unwrap();
        std::fs::write(root.join("App.new/사진.txt"), "").unwrap();
        remove_leftovers_of(&root.join("App"));
        assert!(!root.join("App.old").exists() && root.join("App.new/사진.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn swaps_in_one_step() {
        let root = std::env::temp_dir().join(format!("hsm-swap1-test-{}", std::process::id()));
        for (d, t) in [("a", "1"), ("b", "2")] {
            std::fs::create_dir_all(root.join(d)).unwrap();
            std::fs::write(root.join(d).join("f"), t).unwrap();
        }
        swap(&s(&root.join("a")), &s(&root.join("b"))).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("a/f")).unwrap() + &std::fs::read_to_string(root.join("b/f")).unwrap(), "21");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Python 의 test_mac_swap 과 같음: 가짜 앱을 zip 으로 묶어 바꾸고, 기다리는 프로세스가 끝난 뒤 바뀌는지 봄
    #[cfg(target_os = "macos")]
    #[test]
    fn mac_swap() {
        // 맞바꾸기를 못 하는 옛 앱: 이름 바꾸기 두 번으로 바꿈
        mac_update("two", "old", None);
        // 맞바꾸기: 옛 앱의 hsm 이 부르는 대로 바꿈
        mac_update("one", "#!/bin/sh\n[ \"$1\" = __swap ] || exit 1\nmv \"$3\" \"$3.x\" && mv \"$2\" \"$3\" && mv \"$3.x\" \"$2\" && touch \"$3/../swapped\"\n", Some("swapped"));
    }

    #[cfg(target_os = "macos")]
    fn mac_update(name: &str, old: &str, marker: Option<&str>) {
        let root = std::env::temp_dir().join(format!("hsm-swap-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let src = root.join("src").join(BUNDLE).join("Contents/MacOS");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("mallang-site-manager"), "#!/bin/sh\necho new\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(src.join("mallang-site-manager"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let zip = work.join(ASSET);
        let ok = Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(root.join("src").join(BUNDLE)).arg(&zip).status().unwrap();
        assert!(ok.success());
        let app = root.join("Installed.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join(BINARY), old).unwrap();
        std::fs::set_permissions(app.join(BINARY), std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut waiter = Command::new("sleep").arg("1").spawn().unwrap();
        let waiter_id = waiter.id();
        // 끝난 프로세스가 좀비로 남으면 kill -0 이 성공하므로 바로 거둠(실제로는 launchd 가 거둠)
        let reaper = std::thread::spawn(move || waiter.wait());
        let script = mac_script(&app, &zip, &[waiter_id, std::process::id() + 1_000_000], false).replace(&sh(&s(&paths::update_error())), &sh(&s(&root.join("err.txt"))));
        let status = Command::new("/bin/sh").arg("-c").arg(script).status().unwrap();
        reaper.join().unwrap().unwrap();
        assert!(status.success());
        assert_eq!(std::fs::read_to_string(app.join(BINARY)).unwrap(), "#!/bin/sh\necho new\n");
        assert_eq!(marker.is_some_and(|m| root.join(m).exists()), marker.is_some());
        assert!(!root.join("Installed.app.new").exists());
        assert!(!work.exists() && !root.join("Installed.app.old").exists() && !root.join("err.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 0.12.5 부터 쓰던 폴더는 업데이트한 뒤에도 옛 이름의 실행 파일로 켜짐
    #[cfg(windows)]
    #[test]
    fn windows_update_keeps_old_names() {
        use crate::client::{BACKGROUND, CLI};
        let root = std::env::temp_dir().join(format!("hsm-swap-test-{}", std::process::id()));
        let (new, app, work) = (root.join("src").join(BUNDLE), root.join("Hossam Site Manager"), root.join("work"));
        for dir in [&new, &app, &work] {
            std::fs::create_dir_all(dir).unwrap();
        }
        // 마지막에 창을 띄우므로 바로 끝나는 프로그램으로 채움
        for name in [BINARY, CLI, BACKGROUND] {
            std::fs::copy(r"C:\Windows\System32\hostname.exe", new.join(name)).unwrap();
        }
        for name in ["Hossam Site Manager.exe", "hsm.exe", "hsm-background.exe"] {
            std::fs::write(app.join(name), "old").unwrap();
        }
        let zip = work.join(ASSET);
        assert!(Command::new("tar").args(["-a", "-cf"]).arg(&zip).arg("-C").arg(root.join("src")).arg(BUNDLE).status().unwrap().success());
        // 없는 프로세스 번호. PowerShell 의 -Id 가 받는 가장 큰 값
        let script = windows_script(&app, &zip, &[i32::MAX as u32]).replace(&ps(&s(&paths::update_error())), &ps(&s(&root.join("err.txt"))));
        let file = root.join("run.ps1");
        std::fs::write(&file, format!("\u{feff}{script}")).unwrap();
        assert!(powershell(&file).status().unwrap().success());
        assert!(!root.join("err.txt").exists(), "{}", std::fs::read_to_string(root.join("err.txt")).unwrap_or_default());
        let want = std::fs::read(app.join(BINARY)).unwrap();
        for name in ["Hossam Site Manager.exe", "hsm.exe", "hsm-background.exe"] {
            assert_eq!(std::fs::read(app.join(name)).unwrap(), want, "{name}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
