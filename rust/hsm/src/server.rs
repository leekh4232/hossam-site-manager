//! 관리자 프로세스. 창·명령·AI 가 이 API(127.0.0.1)로 사이트를 다룸. hsm/server.py 대응.
//!
//! 규격: POST /<명령>, 본문은 JSON 객체, 머리글 `Authorization: Bearer <데이터 폴더의 token>`.
//! 답: 200 + 결과 JSON, 400 {"error"} 사용자 오류, 401 토큰 틀림, 413 1MB 넘음, 500 관리자 오류.
//! POST /shutdown 은 {} 로 답한 뒤 사이트를 모두 끄고 프로세스를 끝냄.
//! 외부 크레이트 없이 std 스레드로 연결 하나에 스레드 하나를 씀(요청이 드물고 작음).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::manager;
use crate::util::{self, HsmError, paths};

const MAX_BODY: usize = 1_000_000;

static DONE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// 관리자를 끝내 달라고 알림(HTTP /shutdown, 트레이 「모두 끄고 종료」, 신호)
pub fn request_shutdown() {
    *DONE.0.lock().unwrap() = true;
    DONE.1.notify_all();
}

fn wait_shutdown() {
    let mut done = DONE.0.lock().unwrap();
    while !*done {
        done = DONE.1.wait(done).unwrap();
    }
}

fn token() -> util::Result<String> {
    let path = paths::token();
    if !path.exists() {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| HsmError(format!("난수를 만들지 못함: {e}")))?;
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        util::write_private(&path, &hex)?;
    }
    Ok(format!("Bearer {}", std::fs::read_to_string(path)?))
}

/// `hsm run`. 포트를 먼저 잡아, 관리자가 둘 떠서 같은 사이트를 건드리는 일을 막음
pub fn serve() -> util::Result<()> {
    util::ensure_data_dir()?;
    let token = token()?;
    let port = util::config().port;
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| HsmError(format!("포트 {port} 를 열지 못함: {e}")))?;
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let token = token.clone();
            std::thread::spawn(move || {
                let _ = handle(stream, &token);
            });
        }
    });
    on_signal();
    remove_old_tray();
    std::thread::spawn(manager::start);
    // 끝내라는 요청을 받으면 사이트를 끄고 프로세스를 끝냄. 맥은 주 스레드가 트레이의 실행 고리에 있어 따로 기다림
    std::thread::spawn(|| {
        wait_shutdown();
        manager::stop();
        let _ = std::io::stdout().flush();
        std::process::exit(0);
    });
    if std::env::var_os("HSM_NO_TRAY").is_some() || !has_screen() {
        wait_shutdown();
        std::thread::sleep(Duration::from_secs(60)); // 위 스레드가 끝낼 때까지 둠
        return Ok(());
    }
    crate::tray::run(std::sync::Arc::new(crate::tray::menu::Menu::default()));
    Ok(())
}

fn reply(stream: &mut TcpStream, status: u16, value: &Value) -> std::io::Result<()> {
    let body = serde_json::to_vec(value).unwrap_or_default();
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        413 => "Request Entity Too Large",
        501 => "Not Implemented",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(&body)?;
    stream.flush()
}

fn handle(mut stream: TcpStream, token: &str) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/").to_string());
    let (mut auth, mut size) = (String::new(), 0usize);
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 || h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "authorization" => auth = v.trim().to_string(),
                "content-length" => size = v.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    if method != "POST" {
        return reply(&mut stream, 501, &json!({"error": format!("받지 않는 방식: {method}")}));
    }
    // 본문을 먼저 다 읽음. 읽지 않은 채 401 로 답하고 닫으면 상대가 답 대신 연결 끊김(RST)을 받음
    let mut body = vec![0u8; if size > MAX_BODY { 0 } else { size }];
    reader.read_exact(&mut body)?;
    // 토큰은 현재 사용자만 읽는 파일에 있어, 웹 페이지나 다른 사용자는 부르지 못함. 길이가 달라도 끝까지 비교함
    if !same(auth.as_bytes(), token.as_bytes()) {
        return reply(&mut stream, 401, &json!({"error": "접속 확인이 필요함"}));
    }
    if size > MAX_BODY {
        return reply(&mut stream, 413, &json!({"error": "요청이 너무 큼"}));
    }
    let args: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => return reply(&mut stream, 400, &json!({"error": e.to_string()})),
        }
    };
    let Value::Object(args) = args else {
        return reply(&mut stream, 400, &json!({"error": "요청은 JSON 객체여야 함"}));
    };
    let name = path.trim_start_matches('/');
    if name == "shutdown" {
        reply(&mut stream, 200, &json!({}))?;
        request_shutdown();
        return Ok(());
    }
    match std::panic::catch_unwind(|| manager::call(name, &args)) {
        Ok(Ok(v)) => reply(&mut stream, 200, &v),
        Ok(Err(e)) => reply(&mut stream, 400, &json!({"error": e.0})),
        Err(p) => {
            let why = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            eprintln!("관리자 오류: {name}: {why}");
            reply(&mut stream, 500, &json!({"error": format!("관리자 오류: {why}")}))
        }
    }
}

/// 시간 차로 토큰을 알아내지 못하게 모든 글자를 비교함(Python 의 hmac.compare_digest)
fn same(a: &[u8], b: &[u8]) -> bool {
    let mut diff = (a.len() ^ b.len()) as u8 | u8::from(a.len() != b.len());
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

/// SIGTERM·SIGINT(Windows 는 Ctrl+C·창 닫기)를 받으면 끝냄. 맥의 신호 처리기에서는 잠금을 못 쓰므로 파이프에 한 바이트만 씀
#[cfg(unix)]
fn on_signal() {
    use std::sync::atomic::{AtomicI32, Ordering};
    static PIPE: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn handler(_: libc::c_int) {
        let fd = PIPE.load(Ordering::Relaxed);
        unsafe { libc::write(fd, b"x".as_ptr().cast(), 1) };
    }
    let mut fds = [0; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return;
    }
    PIPE.store(fds[1], Ordering::Relaxed);
    let reader = fds[0];
    std::thread::spawn(move || {
        let mut b = [0u8; 1];
        if unsafe { libc::read(reader, b.as_mut_ptr().cast(), 1) } > 0 {
            request_shutdown();
        }
    });
    for sig in [libc::SIGTERM, libc::SIGINT] {
        unsafe { libc::signal(sig, handler as *const () as libc::sighandler_t) };
    }
}

#[cfg(windows)]
fn on_signal() {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    unsafe extern "system" fn handler(_: u32) -> windows_sys::core::BOOL {
        request_shutdown();
        // 끝낼 때까지 돌려주지 않으면 Windows 가 몇 초 뒤 프로세스를 끝냄. 끄는 스레드가 exit 를 부름
        std::thread::sleep(Duration::from_secs(30));
        1
    }
    unsafe { SetConsoleCtrlHandler(Some(handler), 1) };
}

/// 예전 판이 만든 트레이 자동 시작 등록을 지움. 이제 트레이는 이 프로세스가 띄움(PORTING.md 「정한 것」).
/// 맥은 bootout 하면 그 트레이 앱이 꺼질 뿐이라 파일만 지움
fn remove_old_tray() {
    let suffix = if std::env::var_os("HSM_DATA_DIR").is_some() { format!("-{}", util::data_hash(8)) } else { String::new() };
    if util::WIN {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let name = format!("hossam-site-manager{suffix}");
        let _ = util::run(&["reg", "delete", key, "/v", &name, "/f"], None, &[], 10.0, None);
    } else {
        let file = util::home().join("Library/LaunchAgents").join(format!("io.github.leekh4232.hossam-site-manager{suffix}.tray.plist"));
        let _ = std::fs::remove_file(file);
    }
}

/// 화면에 로그인한 사용자 세션이 있는지. 없으면(SSH 로만 접속, 서비스) 트레이를 띄우지 않음
#[cfg(target_os = "macos")]
fn has_screen() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> *const std::ffi::c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const std::ffi::c_void);
    }
    let d = unsafe { CGSessionCopyCurrentDictionary() };
    if d.is_null() {
        return false;
    }
    unsafe { CFRelease(d) };
    true
}

#[cfg(windows)]
fn has_screen() -> bool {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    let mut session = 0u32;
    let ok = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    ok == 0 || session != 0
}
