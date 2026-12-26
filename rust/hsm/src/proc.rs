//! 프로그램을 띄우고, 죽으면 다시 띄우고, 자식까지 종료함. hsm/proc.py 대응.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::util::{self, WIN};

/// 5분 안에 5번 죽으면 다시 띄우지 않음. 다시 띄우는 간격은 1초부터 두 배씩 최대 60초
const CRASH_WINDOW: Duration = Duration::from_secs(300);
const CRASH_LIMIT: usize = 5;

pub fn run_dir() -> PathBuf {
    util::paths::run()
}

#[derive(Clone, Debug, Default)]
pub struct Spec {
    pub command: Vec<String>,
    pub cwd: String,
    pub env: Vec<(String, String)>,
    /// 남은 프로세스를 정리할 때 명령줄에 이 글자가 있어야 같은 프로세스로 봄
    pub matcher: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcState {
    Stopped,
    Running,
    Backoff,
    Crashed,
}

pub fn is_alive(pid: u32) -> bool {
    if WIN {
        return util::run(&["tasklist", "/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"], None, &[], 30.0, None).1.contains(&format!("\"{pid}\""));
    }
    #[cfg(unix)]
    unsafe {
        if libc::kill(pid as i32, 0) == 0 {
            return true;
        }
        return std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
    }
    #[allow(unreachable_code)]
    false
}

/// 프로세스의 실행 파일 경로. 다른 사용자(서비스 등)의 것은 권한이 없어 None 일 수 있음
#[cfg(windows)]
pub fn image(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut name = vec![0u16; 32768];
        let mut size = name.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut size) != 0;
        CloseHandle(process);
        ok.then(|| String::from_utf16_lossy(&name[..size as usize]))
    }
}

/// 프로세스의 실행 파일 경로. 도는 동안 파일이 지워졌으면(Homebrew 업그레이드) ps 가 아는 처음 경로
#[cfg(unix)]
pub fn image(pid: u32) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let mut name = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let n = unsafe { libc::proc_pidpath(pid as i32, name.as_mut_ptr().cast(), name.len() as u32) };
        if n > 0 {
            return Some(String::from_utf8_lossy(&name[..n as usize]).into_owned());
        }
    }
    let (code, out) = util::run(&["/bin/ps", "-o", "comm=", "-p", &pid.to_string()], None, &[("LC_ALL", "en_US.UTF-8")], 30.0, None);
    (code == 0).then(|| out.trim().to_string()).filter(|p| !p.is_empty())
}

/// 다른 프로세스가 기다리는 이름 있는 이벤트를 켬
#[cfg(windows)]
pub fn set_event(name: &str) -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, wide.as_ptr());
        if event.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let result = if SetEvent(event) == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) };
        CloseHandle(event);
        result
    }
}

fn wait_while(mut left: impl FnMut() -> bool, seconds: f64) -> bool {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    while left() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// grace 초 동안 기다린 뒤 자식까지 강제로 끔. Windows 는 부르기 전에 종료를 요청해 둠
pub fn kill_tree(pid: u32, grace: f64) {
    if WIN {
        if !wait_while(|| is_alive(pid), grace) {
            util::run(&["taskkill", "/PID", &pid.to_string(), "/T", "/F"], None, &[], 5.0, None);
        }
        return;
    }
    #[cfg(unix)]
    {
        // 새 프로세스 그룹으로 띄워 그룹 번호가 pid 와 같음
        // 좀비만 남은 그룹에는 macOS 가 EPERM 을 줌. 포트를 잡고 있지 않아 끝난 것으로 봄
        let send = |sig: i32| unsafe { libc::killpg(pid as i32, sig) == 0 };
        send(libc::SIGTERM);
        if !wait_while(|| send(0), grace) {
            send(libc::SIGKILL);
            wait_while(|| send(0), 2.0);
        }
    }
}

/// 오래 걸리는 명령(패키지 설치)을 돌려 (종료 코드, 나온 글)을 돌려줌. util::run 과 달리 cancelled 가 참이 되거나
/// 시간이 지나면 명령이 띄운 자식까지 끔. npm·pip 은 자식을 여럿 띄워 본체만 끄면 설치가 계속됨
pub fn run_tree(cmd: &[&str], cwd: Option<&Path>, env: &[(&str, &str)], timeout: Duration, cancelled: &dyn Fn() -> bool) -> (i32, String) {
    let mut c = Command::new(cmd[0]);
    c.args(&cmd[1..]).stdin(Stdio::null());
    if let Some(dir) = cwd {
        c.current_dir(dir);
    }
    util::child_env(&mut c, env);
    util::no_window(&mut c);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    let spawned = std::io::pipe().and_then(|(reader, writer)| {
        c.stdout(writer.try_clone()?).stderr(writer);
        Ok((reader, c.spawn()?))
    });
    drop(c); // 부모 쪽 쓰기 끝을 닫아야 자식이 끝날 때 읽기가 끝남
    let (mut reader, mut child) = match spawned {
        Ok(v) => v,
        Err(e) => return (127, e.to_string()),
    };
    let out = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut reader, &mut buf);
        buf
    });
    let end = Instant::now() + timeout;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break exit_code(status).unwrap_or(1),
            Ok(None) if !cancelled() && Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let why = if cancelled() { "멈춤".to_string() } else { format!("{}초 안에 끝나지 않음: {}", timeout.as_secs(), cmd[0]) };
                // 끝난 본체를 거두지 않으면 그룹에 좀비가 남아 kill_tree 가 끝까지 기다림
                let pid = child.id();
                let reap = std::thread::spawn(move || child.wait());
                kill_tree(pid, if WIN { 0.0 } else { 2.0 });
                let _ = reap.join();
                return (124, why);
            }
        }
    };
    (code, util::decode_output(&out.join().unwrap_or_default()))
}

struct Inner {
    wanted: bool,
    state: ProcState,
    pid: Option<u32>,
    child_pid: Option<u32>,
    /// Windows 는 표준 입력을 닫는 것으로 종료를 알림
    stdin: Option<std::process::ChildStdin>,
    thread: Option<JoinHandle<()>>,
    /// 다시 띄우기를 기다리는 중에 stop 이 깨움. 시작마다 새로 만듦
    wake: Arc<(Mutex<bool>, Condvar)>,
}

/// 프로세스 하나를 맡음. 여러 스레드가 함께 씀(Arc<Proc>)
pub struct Proc {
    name: String,
    log: Arc<dyn Fn(&str) + Send + Sync>,
    /// 거듭 죽어도 계속 다시 띄움(모든 사이트가 기대는 Caddy)
    forever: bool,
    inner: Mutex<Inner>,
    starts: AtomicU32,
}

impl Proc {
    pub fn new(name: &str, log: impl Fn(&str) + Send + Sync + 'static, forever: bool) -> Arc<Proc> {
        Arc::new(Proc {
            name: name.into(),
            log: Arc::new(log),
            forever,
            inner: Mutex::new(Inner {
                wanted: false,
                state: ProcState::Stopped,
                pid: None,
                child_pid: None,
                stdin: None,
                thread: None,
                wake: Arc::new((Mutex::new(false), Condvar::new())),
            }),
            starts: AtomicU32::new(0),
        })
    }

    pub fn log(&self, text: &str) {
        (self.log)(text);
    }

    pub fn state(&self) -> ProcState {
        self.inner.lock().unwrap().state
    }

    pub fn pid(&self) -> Option<u32> {
        self.inner.lock().unwrap().pid
    }

    /// on_start(pid) 는 띄울 때마다 따로 떨어진 스레드에서 불림
    pub fn start(self: &Arc<Self>, spec: Spec, on_start: Arc<dyn Fn(u32) + Send + Sync>) {
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        let mut inner = self.inner.lock().unwrap();
        inner.wanted = true;
        inner.wake = wake.clone();
        let me = self.clone();
        inner.thread = Some(std::thread::spawn(move || me.run_loop(spec, on_start, wake)));
    }

    fn spawn(&self, spec: &Spec) -> std::io::Result<Child> {
        let (program, args) = spec.command.split_first().ok_or_else(|| std::io::Error::other("빈 명령"))?;
        let mut c = Command::new(program);
        c.args(args).current_dir(&spec.cwd);
        let env: Vec<(&str, &str)> = spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        util::child_env(&mut c, &env);
        util::no_window(&mut c);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            c.process_group(0);
        }
        // 표준 출력과 오류를 한 파이프로 받음
        let (reader, writer) = std::io::pipe()?;
        let writer2 = writer.try_clone()?;
        c.stdin(if WIN { Stdio::piped() } else { Stdio::null() }).stdout(writer).stderr(writer2);
        let child = c.spawn()?;
        drop(c);
        let log_to = self.log.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(reader);
            let mut buf = Vec::new();
            while r.read_until(b'\n', &mut buf).map(|n| n > 0).unwrap_or(false) {
                log_to(&String::from_utf8_lossy(&buf));
                buf.clear();
            }
        });
        Ok(child)
    }

    fn run_loop(self: Arc<Self>, spec: Spec, on_start: Arc<dyn Fn(u32) + Send + Sync>, wake: Arc<(Mutex<bool>, Condvar)>) {
        let mut crashes: VecDeque<Instant> = VecDeque::new();
        let pid_file = run_dir().join(format!("{}.pid", self.name));
        loop {
            let mut child = None;
            let mut why = String::new();
            {
                let mut inner = self.inner.lock().unwrap();
                if !inner.wanted {
                    return;
                }
                match self.spawn(&spec) {
                    Ok(mut ch) => {
                        let pid = ch.id();
                        inner.stdin = ch.stdin.take();
                        inner.pid = Some(pid);
                        inner.child_pid = Some(pid);
                        inner.state = ProcState::Running;
                        let matcher = if spec.matcher.is_empty() {
                            Path::new(&spec.command[0]).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                        } else {
                            spec.matcher.clone()
                        };
                        let _ = util::write_json(&pid_file, &json!({"pid": pid, "match": matcher}));
                        child = Some(ch);
                    }
                    Err(e) => why = format!("실행 실패: {e}"),
                }
            }
            if let Some(mut ch) = child {
                let pid = ch.id();
                self.starts.fetch_add(1, Ordering::Relaxed);
                let f = on_start.clone();
                std::thread::spawn(move || f(pid));
                let code = ch.wait().ok().and_then(|s| exit_code(s)).map_or("None".into(), |c| c.to_string());
                why = format!("종료됨(code={code})");
                let _ = std::fs::remove_file(&pid_file);
            }
            let delay;
            {
                let mut inner = self.inner.lock().unwrap();
                inner.pid = None;
                inner.child_pid = None;
                inner.stdin = None;
                if !inner.wanted {
                    inner.state = ProcState::Stopped;
                    return;
                }
                let now = Instant::now();
                crashes.retain(|t| now.duration_since(*t) < CRASH_WINDOW);
                crashes.push_back(now);
                if !self.forever && crashes.len() >= CRASH_LIMIT {
                    inner.wanted = false;
                    inner.state = ProcState::Crashed;
                    drop(inner);
                    self.log(&format!("[hsm] {why}. 5분 안에 {CRASH_LIMIT}번 종료돼 다시 띄우지 않음"));
                    return;
                }
                inner.state = ProcState::Backoff;
                delay = 2u64.pow((crashes.len() - 1).min(6) as u32).min(60);
            }
            self.log(&format!("[hsm] {why}. {delay}초 뒤 다시 띄움"));
            let (lock, cv) = &*wake;
            let woke = lock.lock().unwrap();
            let _ = cv.wait_timeout_while(woke, Duration::from_secs(delay), |w| !*w);
        }
    }

    /// request: Caddy 처럼 따로 종료를 요청할 수 있는 프로그램에 씀
    pub fn stop(&self, request: Option<&dyn Fn()>) {
        let (pid, stdin, wake, thread) = {
            let mut inner = self.inner.lock().unwrap();
            inner.wanted = false;
            (inner.child_pid, inner.stdin.take(), inner.wake.clone(), inner.thread.take())
        };
        {
            let (lock, cv) = &*wake;
            *lock.lock().unwrap() = true;
            cv.notify_all();
        }
        if let Some(pid) = pid {
            if let Some(req) = request {
                req();
            }
            drop(stdin);
            kill_tree(pid, 10.0);
        }
        if let Some(t) = thread {
            // Python 판처럼 3초까지만 기다림
            let end = Instant::now() + Duration::from_secs(3);
            while !t.is_finished() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        self.inner.lock().unwrap().state = ProcState::Stopped;
    }
}

/// 신호로 끝났으면 Python 처럼 음수(-15 등)
fn exit_code(s: std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = s.signal() {
            return Some(-sig);
        }
    }
    s.code()
}

/// 관리자가 갑자기 죽어 남은 프로세스를 정리함. 명령줄까지 맞춰 번호가 재사용된 다른 프로그램은 끄지 않음
pub fn cleanup_orphans() {
    let dir = run_dir();
    let _ = std::fs::create_dir_all(&dir);
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "pid") {
            continue;
        }
        let saved = util::read_json(&path, serde_json::Value::Null).unwrap_or_default();
        let pid = saved.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let matcher = saved.get("match").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if pid != 0 && !matcher.is_empty() && is_alive(pid) {
            let line = if WIN {
                util::powershell(&format!("(Get-CimInstance Win32_Process -Filter \"ProcessId={pid}\").CommandLine")).1
            } else {
                // 언어 설정이 없으면 ps 가 한글 경로를 \M-… 로 바꿔 적어 matcher 와 맞지 않음
                util::run(&["ps", "-ww", "-o", "command=", "-p", &pid.to_string()], None, &[("LC_ALL", "en_US.UTF-8")], 30.0, None).1
            };
            if line.contains(&matcher) {
                kill_tree(pid, if WIN { 0.0 } else { 5.0 });
            }
        }
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// 취소하면 명령이 띄운 자식까지 끝남(S5)
    #[test]
    fn cancel_stops_children() {
        let began = Instant::now();
        let mark = format!("6{}", std::process::id());
        let script = format!("sleep {mark} & sleep {mark}");
        let (code, why) = run_tree(&["/bin/sh", "-c", &script], None, &[], Duration::from_secs(60), &|| began.elapsed() > Duration::from_millis(300));
        assert_eq!((code, why.as_str()), (124, "멈춤"));
        assert!(!util::run(&["ps", "-axo", "command="], None, &[], 30.0, None).1.contains(&format!("sleep {mark}")));
        assert_eq!(run_tree(&["/bin/sh", "-c", "echo a; echo b >&2; exit 3"], None, &[], Duration::from_secs(60), &|| false), (3, "a\nb\n".into()));
        assert_eq!(run_tree(&["/bin/sleep", "9"], None, &[], Duration::from_millis(100), &|| false).0, 124);
    }
}
