//! 관리자를 부르고, 꺼져 있으면 켬. 관리 창(창 프로세스)을 띄움. hsm/client.py 대응.
//!
//! HTTP 클라이언트 크레이트 없이 std 로 직접 씀(127.0.0.1 의 작은 POST 뿐임).

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use crate::util::{self, HsmError, Result, WIN, paths};

/// 실행 파일의 이름. 관리자(이 파일), 관리 창, Windows 자동 시작용
pub const CLI: &str = if WIN { "mallang-site-manager.exe" } else { "mallang-site-manager" };
pub const WINDOW: &str = if WIN { "mallang-site-manager-window.exe" } else { "mallang-site-manager-window" };
pub const BACKGROUND: &str = "mallang-site-manager-background.exe";

/// 사이트를 켜는 명령. 뜨거나 실패할 때까지 기다림
const CHANGES: [&str; 4] = ["add", "update", "start", "restart"];

/// 관리자를 부르지 못한 까닭. Down 은 Python 의 ConnectionError(관리자가 꺼져 있음)
#[derive(Debug)]
pub enum Fail {
    Down(String),
    Error(HsmError),
}

impl From<Fail> for HsmError {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Down(m) => HsmError(m),
            Fail::Error(e) => e,
        }
    }
}

impl From<HsmError> for Fail {
    fn from(e: HsmError) -> Self {
        Fail::Error(e)
    }
}

/// 이 프로그램(hsm)을 다시 부르는 명령
pub fn command(args: &[&str]) -> Vec<String> {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| CLI.into());
    std::iter::once(exe).chain(args.iter().map(|a| a.to_string())).collect()
}

/// 관리자 HTTP 를 부름. 꺼져 있으면 Fail::Down
pub fn post(name: &str, args: &Map<String, Value>) -> std::result::Result<Value, Fail> {
    post_wait(name, args, Duration::from_secs(120))
}

pub fn post_wait(name: &str, args: &Map<String, Value>, wait: Duration) -> std::result::Result<Value, Fail> {
    let mut answer = post_once(name, args, wait)?;
    if answer.0 == 401 {
        // 토큰 파일이 깨져 있었으면 관리자가 되돌려 두므로 한 번 더 부름
        answer = post_once(name, args, wait)?;
    }
    match answer {
        (200, value) => Ok(value),
        (401, _) => {
            let port = util::config().port;
            Err(Fail::Error(HsmError(format!(
                "포트 {port} 를 다른 사용자나 다른 데이터 폴더의 관리자가 쓰고 있음. {} 에 다른 포트를 적고 다시 열어 주세요. 예: {{\"port\": {}}}",
                paths::config().display(),
                // 윈도우는 관리자 포트의 다음 번호도 씀
                if port < 65000 { port + 10 } else { util::DEFAULT_PORT }
            ))))
        }
        (_, value) => Err(Fail::Error(HsmError(value.get("error").and_then(Value::as_str).unwrap_or("").to_string()))),
    }
}

fn post_once(name: &str, args: &Map<String, Value>, wait: Duration) -> std::result::Result<(u16, Value), Fail> {
    let port = util::config().port;
    let token = std::fs::read_to_string(paths::token()).unwrap_or_default();
    let token = token.lines().next().unwrap_or_default(); // 깨진 토큰의 줄바꿈이 머리글을 끊지 않게 함
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    // 방화벽 설정에 따라 닫힌 포트가 거절 대신 시간 초과로 끝나기도 함. 둘 다 꺼진 것으로 봄
    let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_secs(5)) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => return Err(Fail::Down("관리자가 응답하지 않음".into())),
        Err(e) => return Err(Fail::Down(e.to_string())),
    };
    let body = serde_json::to_vec(args).map_err(HsmError::from)?;
    let head = format!(
        "POST /{name} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    // 연결 뒤 끊기면 꺼진 것으로, 답을 기다리다 시간이 지나면 오류로 봄(Python 의 ConnectionError 와 TimeoutError)
    let io = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => Fail::Error(HsmError(format!("관리자가 {}초 안에 답하지 않음. 하던 일은 계속되고 있을 수 있으니 잠시 뒤 상태를 다시 확인", wait.as_secs()))),
        _ => Fail::Down(e.to_string()),
    };
    stream.set_read_timeout(Some(wait)).map_err(io)?;
    stream.set_write_timeout(Some(wait)).map_err(io)?;
    stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(&body)).map_err(io)?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(io)?;
    // 상태 줄과 머리글을 떼어 냄. 답이 HTTP 가 아니면 Python 의 http.client 처럼 꺼진 것으로 봄
    let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err(Fail::Down(if raw.is_empty() { "Remote end closed connection without response".into() } else { "응답이 HTTP 가 아님".into() }));
    };
    let head = String::from_utf8_lossy(&raw[..split]);
    let status: u16 = match head.split_whitespace().nth(1).and_then(|s| s.parse().ok()) {
        Some(s) if head.starts_with("HTTP/") => s,
        _ => return Err(Fail::Down(format!("잘못된 상태 줄: {}", head.lines().next().unwrap_or("")))),
    };
    let mut body = &raw[split + 4..];
    let length = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse::<usize>().ok()));
    if let Some(n) = length {
        // 관리자가 끝나면서 답이 도중에 끊김
        body = body.get(..n).ok_or_else(|| Fail::Down("관리자의 답이 도중에 끊김".into()))?;
    }
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return Err(Fail::Error(HsmError(format!("포트 {port} 를 다른 프로그램이 쓰고 있음"))));
    };
    Ok((status, value))
}

/// 꺼져 있으면 false. 포트를 다른 프로그램이 쓰면 오류
pub fn is_up() -> Result<bool> {
    match post("ping", &Map::new()) {
        Ok(_) => Ok(true),
        // ping 을 모르는 0.12.2 까지의 관리자가 떠 있음(업데이트 직후)
        Err(Fail::Error(e)) if e.0.starts_with("없는 명령") => Ok(true),
        Err(Fail::Down(_)) => Ok(false),
        Err(Fail::Error(e)) => Err(e),
    }
}

fn until(mut ok: impl FnMut() -> Result<bool>, seconds: f64, message: &str) -> Result<()> {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    while !ok()? {
        if Instant::now() > end {
            return Err(HsmError(message.to_string()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// 부모와 떨어진 프로세스로 띄움(맥은 새 세션, Windows 는 창 없이 새 프로세스 그룹).
/// 부모가 끝나거나 launchd 가 부모의 프로세스 그룹을 정리해도 함께 끝나지 않게 함
pub fn detach(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe extern "C" {
            fn setsid() -> i32;
        }
        // fork 와 exec 사이에서 setsid 만 부름(신호 안전 함수)
        unsafe {
            cmd.pre_exec(|| {
                setsid();
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    }
}

/// 떨어진 프로세스를 띄움. Windows 는 띄우는 동안만 이 프로세스의 표준 입출력 핸들을 물려주지 않음.
/// Rust 는 물려줄 수 있는 핸들을 모두 넘겨, 부른 쪽(Python subprocess, AI 도구)의 출력 파이프가 관리자에 남아
/// 부른 쪽이 출력 끝을 받지 못하고 관리자가 끝날 때까지 기다림(Python 판은 close_fds 로 막혀 있었음)
pub fn spawn_detached(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    detach(cmd);
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT, SetHandleInformation};
        use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
        let mut saved = Vec::new();
        for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let h = unsafe { GetStdHandle(which) };
            let mut flags = 0u32;
            if !h.is_null() && unsafe { GetHandleInformation(h, &mut flags) } != 0 && flags & HANDLE_FLAG_INHERIT != 0 {
                unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0) };
                saved.push(h);
            }
        }
        let child = cmd.spawn();
        for h in saved {
            unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
        }
        child
    }
    #[cfg(not(windows))]
    cmd.spawn()
}

pub fn start_up() -> Result<()> {
    if is_up()? {
        return Ok(());
    }
    if crate::autostart::enabled() {
        crate::autostart::boot()?;
    } else {
        std::fs::create_dir_all(paths::logs()).map_err(util::cannot_write)?;
        let log = std::fs::OpenOptions::new().create(true).append(true).open(paths::manager_log()).map_err(util::cannot_write)?;
        let cmd = command(&["run"]);
        let mut c = Command::new(&cmd[0]);
        c.args(&cmd[1..]).current_dir(util::data()).stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
        util::child_env(&mut c, &[]);
        spawn_detached(&mut c)?;
    }
    // 첫 실행이면 토큰을 아직 만드는 중이라 오류가 날 수 있어 뜰 때까지 다시 물음
    until(|| Ok(is_up().unwrap_or(false)), 20.0, &format!("관리자가 뜨지 않음. {} 를 확인", paths::manager_log().display()))
}

pub fn shut_down() -> Result<()> {
    crate::autostart::pause()?;
    stop_manager()
}

/// 떠 있는 관리자를 끄고 끝나길 기다림
pub fn stop_manager() -> Result<()> {
    if is_up()? {
        post("shutdown", &Map::new())?;
        until(|| is_up().map(|up| !up), 25.0, "관리자가 25초 안에 끝나지 않음")?;
    }
    Ok(())
}

/// 사이트를 켜는 명령은 뜨거나 실패할 때까지 기다려 결과를 알려 줌. 설치가 길면 45초 뒤 지금 상태를 돌려줌
pub fn call(name: &str, args: &Map<String, Value>) -> Result<Value> {
    start_up()?;
    // ca_trust 는 사용자가 운영체제의 창에 답할 때까지(최대 180초) 기다림
    let wait = Duration::from_secs(if name == "ca_trust" { 240 } else { 120 });
    let mut site = post_wait(name, args, wait)?;
    let end = Instant::now() + Duration::from_secs(45);
    while CHANGES.contains(&name) && Instant::now() < end {
        let list = post("list", &Map::new())?;
        let id = site.get("id").cloned().unwrap_or(Value::Null);
        let Some(now) = list.get("sites").and_then(Value::as_array).and_then(|s| s.iter().find(|s| s.get("id") == Some(&id))).cloned() else {
            break;
        };
        site = now;
        if !matches!(site.get("state").and_then(Value::as_str), Some("installing" | "starting")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(site)
}

/// 같은 폴더의 관리 창 실행 파일(맥은 Contents/MacOS)
pub fn window_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let window = exe.with_file_name(WINDOW);
    window.exists().then_some(window)
}

/// 설치한 앱 안의 hsm 인지(옆에 관리 창 실행 파일이 있음). Python 의 FROZEN 대신 씀
pub fn bundled() -> bool {
    window_exe().is_some()
}

/// 관리 창을 띄움. args 는 창 실행 인자(--check-update 등)
pub fn spawn_window(args: &[&str]) -> Result<()> {
    let Some(exe) = window_exe() else { crate::bail!("관리 창 실행 파일이 없음(이 실행 파일 옆에 있어야 함)") };
    let mut c = Command::new(exe);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    util::child_env(&mut c, &[]);
    spawn_detached(&mut c)?;
    Ok(())
}

/// 관리 창을 엶. 이미 떠 있으면 그 창에 알려 앞으로 올리고, 없으면 새로 띄움
pub fn open_window() {
    if crate::single::send(b"open", 0.0) {
        return;
    }
    if let Err(e) = spawn_window(&[]) {
        eprintln!("{e}");
    }
}
