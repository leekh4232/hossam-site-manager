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

/// 끝낸 뒤 자동 시작 작업을 곧바로 실행함(화면 세션 밖 관리자의 넘김)
static HAND_OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 화면 세션 밖에서 뜬 관리자가 자동 시작의 관리자(트레이 포함)에게 넘길 때 부름. 사이트를 끈 뒤 끝냄.
/// Windows 는 작업 스케줄러의 1분 반복을 기다리지 않게 끝내기 직전에 작업을 실행시킴
pub fn hand_off() {
    HAND_OFF.store(true, std::sync::atomic::Ordering::SeqCst);
    request_shutdown();
}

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

/// 토큰 파일이 없거나 깨졌으면(64자 16진수가 아님) 새로 만듦
fn token() -> util::Result<String> {
    let saved = std::fs::read(paths::token()).ok().and_then(|b| String::from_utf8(b).ok());
    if let Some(t) = saved.filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Ok(t);
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| HsmError(format!("난수를 만들지 못함: {e}")))?;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    save_token(&hex)?;
    Ok(hex)
}

/// 깨진 파일은 이름을 바꿔 남기고 token 을 씀. 빈 파일은 남길 것이 없음
fn save_token(token: &str) -> util::Result<()> {
    let path = paths::token();
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 0) {
        util::set_aside(&path)?;
    }
    util::write_private(&path, token)
}

/// 관리자가 떠 있는 동안 토큰 파일이 깨지거나 사라지면 창과 명령이 관리자를 끌 수도 없으므로, 틀린 요청이 오면 되돌려 둠
fn restore_token(token: &str) {
    static ONE: Mutex<()> = Mutex::new(());
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if std::fs::read(paths::token()).ok().as_deref() != Some(token.as_bytes())
        && let Err(e) = save_token(token)
    {
        eprintln!("토큰 파일을 되돌리지 못함: {e}");
    }
}

/// `hsm run`. 포트를 먼저 잡아, 관리자가 둘 떠서 같은 사이트를 건드리는 일을 막음
pub fn serve() -> util::Result<()> {
    util::ensure_data_dir()?;
    let port = util::config().port;
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| HsmError(format!("포트 {port} 를 열지 못함: {e}")))?;
    let token = token()?;
    if let Some(why) = util::config_problem() {
        util::notify(&why);
    }
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            no_inherit(&stream);
            let token = token.clone();
            std::thread::spawn(move || {
                let _ = handle(stream, &token);
            });
        }
    });
    on_signal();
    std::thread::spawn(crate::update::remove_leftovers);
    std::thread::spawn(manager::start);
    // 끝내라는 요청을 받으면 사이트를 끄고 프로세스를 끝냄. 맥은 주 스레드가 트레이의 실행 고리에 있어 따로 기다림
    std::thread::spawn(|| {
        wait_shutdown();
        manager::stop();
        if HAND_OFF.load(std::sync::atomic::Ordering::SeqCst) {
            crate::autostart::run_task_soon();
        }
        let _ = std::io::stdout().flush();
        std::process::exit(0);
    });
    // 화면 세션이 없으면 tray::run 이 트레이 없이 기다림
    if std::env::var_os("HSM_NO_TRAY").is_some() {
        wait_shutdown();
        std::thread::sleep(Duration::from_secs(60)); // 위 스레드가 끝낼 때까지 둠
        return Ok(());
    }
    crate::tray::run(std::sync::Arc::new(crate::tray::menu::Menu::default()));
    Ok(())
}

/// Windows 에서 받은 연결이 요청 처리 중에 띄운 Caddy·앱에 물려지지 않게 함. 물려지면 관리자가 연결을 닫아도
/// 상대가 답의 끝을 받지 못함(첫 사이트를 더할 때 add 가 120초 뒤 timed out 으로 끝났음)
#[cfg(windows)]
fn no_inherit(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    unsafe { SetHandleInformation(stream.as_raw_socket() as _, HANDLE_FLAG_INHERIT, 0) };
}

#[cfg(not(windows))]
fn no_inherit(_: &TcpStream) {}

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
    let clone = stream.try_clone()?;
    no_inherit(&clone);
    let mut reader = BufReader::new(clone);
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
    if !same(auth.as_bytes(), format!("Bearer {token}").as_bytes()) {
        restore_token(token);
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
    if name == "ping" {
        // 떠 있는지만 봄. 사이트 목록을 읽지 못해도 답함
        return reply(&mut stream, 200, &json!({}));
    }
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
