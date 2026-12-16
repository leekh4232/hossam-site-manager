//! 로그인하면 관리자(트레이 포함)가 저절로 켜지게 등록함. 관리자는 죽으면 다시 뜸. hsm/autostart.py 대응.
//!
//! 맥은 LaunchAgent, Windows 는 작업 스케줄러. 트레이가 관리자 안에 들어와, Python 판이 따로 만들던 트레이 등록
//! (맥 <LABEL>.tray.plist, Windows Run 키)은 새로 만들지 않고 남아 있으면 지움.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::client;
use crate::util::{self, HsmError, Result, WIN, paths};

/// 데이터 폴더를 따로 준 경우(시험) 실제 등록과 이름이 겹치지 않게 붙이는 꼬리
fn suffix() -> String {
    match std::env::var_os("HSM_DATA_DIR") {
        Some(v) if !v.is_empty() => format!("-{}", util::data_hash(8)),
        _ => String::new(),
    }
}

fn testing() -> bool {
    !suffix().is_empty()
}

pub fn label() -> String {
    format!("io.github.leekh4232.hossam-site-manager{}", suffix())
}

fn task() -> String {
    format!("\\hossam-site-manager\\manager{}", suffix())
}

fn launch_agents() -> PathBuf {
    util::home().join("Library").join("LaunchAgents")
}

fn file() -> PathBuf {
    if WIN { paths::run().join("task.xml") } else { launch_agents().join(format!("{}.plist", label())) }
}

fn tray_file() -> PathBuf {
    launch_agents().join(format!("{}.tray.plist", label()))
}

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

pub fn enabled() -> bool {
    file().exists()
}

fn must(what: &str, cmd: &[&str]) -> Result<()> {
    let (code, out) = util::run(cmd, None, &[], 30.0, None);
    if code != 0 {
        crate::bail!("{what} 실패({code}): {}", out.trim());
    }
    Ok(())
}

#[cfg(unix)]
pub fn uid() -> u32 {
    unsafe extern "C" {
        fn getuid() -> u32;
    }
    unsafe { getuid() }
}

#[cfg(not(unix))]
pub fn uid() -> u32 {
    0
}

fn loaded() -> bool {
    util::run(&["launchctl", "print", &format!("gui/{}/{}", uid(), label())], None, &[], 30.0, None).0 == 0
}

/// 화면 세션의 자동 시작이 관리자를 띄우려고 기다리는지. 맥은 gui 영역에 올라가 있는지 보고,
/// Windows 는 작업 스케줄러가 1분마다 다시 부르므로 등록만 되어 있으면 됨
pub fn waiting_in_gui() -> bool {
    WIN || loaded()
}

/// 등록된 자동 시작을 지금 켬
pub fn boot() -> Result<()> {
    if WIN {
        let task = task();
        must("작업 켜기", &["schtasks", "/Change", "/TN", &task, "/ENABLE"])?;
        must("작업 실행", &["schtasks", "/Run", "/TN", &task])?;
    } else if !loaded() {
        must("자동 시작 등록", &["launchctl", "bootstrap", &format!("gui/{}", uid()), &file().to_string_lossy()])?;
    }
    Ok(())
}

/// Windows: 2초쯤 뒤 자동 시작 작업을 실행하는 떨어진 프로세스를 띄움. 이 프로세스가 끝나 포트를 놓은 뒤 새 관리자가 뜨게 함.
/// 늦어져 새 관리자가 포트를 못 잡아도 작업의 1분 반복이 다시 부름. 맥은 launchd 가 곧바로 다시 띄우므로 할 일이 없음
pub fn run_task_soon() {
    if !WIN {
        return;
    }
    let line = format!("ping -n 3 127.0.0.1 >nul & schtasks /Run /TN \"{}\"", task());
    let mut cmd = std::process::Command::new("cmd");
    cmd.args(["/d", "/c", &line]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP: 창 없이, 이 프로세스가 끝나도 남게
        cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    let _ = cmd.spawn();
}

/// 관리자를 꺼도 다시 띄우지 않게 함. 맥은 이때 관리자도 꺼지고 다음 로그인 때 다시 켜짐
pub fn pause() -> Result<()> {
    if !enabled() {
        return Ok(());
    }
    if WIN {
        util::run(&["schtasks", "/Change", "/TN", &task(), "/DISABLE"], None, &[], 30.0, None);
        return Ok(());
    }
    util::run(&["launchctl", "bootout", &format!("gui/{}/{}", uid(), label())], None, &[], 30.0, None);
    // 완전히 내려가기 전에 다시 등록하면 실패함
    let end = Instant::now() + Duration::from_secs(30);
    while loaded() {
        if Instant::now() > end {
            crate::bail!("관리자가 30초 안에 끝나지 않음");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// 등록하거나 풀고 관리자를 다시 켬. 그동안 사이트가 몇 초 끊김
pub fn set_enabled(on: bool) -> Result<()> {
    client::shut_down()?;
    remove_old_tray();
    if on {
        std::fs::create_dir_all(paths::logs())?;
        if let Some(dir) = file().parent() {
            std::fs::create_dir_all(dir)?;
        }
        register()?;
    } else {
        if WIN {
            util::run(&["schtasks", "/Delete", "/TN", &task(), "/F"], None, &[], 30.0, None);
        }
        let _ = std::fs::remove_file(file());
    }
    client::start_up()
}

/// Python 판이 만든 트레이 자동 시작 등록을 지움(같은 이름표의 것만). `hsm run` 이 뜰 때와 켜고 끌 때 부름.
/// 맥은 파일만 지움(bootout 하면 그 등록으로 떠 있는 옛 트레이 앱이 꺼지는데, 다음 로그인부터 안 뜨면 충분함)
pub fn remove_old_tray() {
    if WIN {
        let value = format!("hossam-site-manager{}", suffix());
        if util::run(&["reg", "query", RUN_KEY, "/v", &value], None, &[], 30.0, None).0 == 0 {
            util::run(&["reg", "delete", RUN_KEY, "/v", &value, "/f"], None, &[], 30.0, None);
        }
        return;
    }
    let _ = std::fs::remove_file(tray_file());
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// plistlib.dumps 와 같은 꼴(키는 이름 순, 탭 들여쓰기)
fn plist(entries: &mut [(&str, Value)]) -> String {
    fn value(v: &Value, depth: usize, out: &mut String) {
        let pad = "\t".repeat(depth);
        match v {
            Value::Bool(b) => out.push_str(&format!("{pad}<{}/>\n", if *b { "true" } else { "false" })),
            Value::Number(n) => out.push_str(&format!("{pad}<integer>{n}</integer>\n")),
            Value::String(s) => out.push_str(&format!("{pad}<string>{}</string>\n", xml_escape(s))),
            Value::Array(a) => {
                out.push_str(&format!("{pad}<array>\n"));
                for x in a {
                    value(x, depth + 1, out);
                }
                out.push_str(&format!("{pad}</array>\n"));
            }
            Value::Object(m) => {
                out.push_str(&format!("{pad}<dict>\n"));
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                for k in keys {
                    out.push_str(&format!("{pad}\t<key>{}</key>\n", xml_escape(k)));
                    value(&m[k], depth + 1, out);
                }
                out.push_str(&format!("{pad}</dict>\n"));
            }
            Value::Null => {}
        }
    }
    let map: Map<String, Value> = entries.iter_mut().map(|(k, v)| (k.to_string(), std::mem::take(v))).collect();
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n",
    );
    value(&Value::Object(map), 0, &mut out);
    out.push_str("</plist>\n");
    out
}

/// Python 의 subprocess.list2cmdline(Windows 명령줄 따옴표 규칙)
pub fn list2cmdline(args: &[String]) -> String {
    let mut out = Vec::new();
    for a in args {
        let needs = a.is_empty() || a.contains([' ', '\t']);
        let mut s = String::new();
        if needs {
            s.push('"');
        }
        let mut slashes = 0;
        for c in a.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    s.push_str(&"\\".repeat(slashes * 2 + 1));
                    s.push('"');
                    slashes = 0;
                }
                _ => {
                    s.push_str(&"\\".repeat(slashes));
                    slashes = 0;
                    s.push(c);
                }
            }
        }
        s.push_str(&"\\".repeat(if needs { slashes * 2 } else { slashes }));
        if needs {
            s.push('"');
        }
        out.push(s);
    }
    out.join(" ")
}

/// 지금 지역 시각 "YYYY-MM-DDTHH:MM:00"(작업 스케줄러의 시작 시각)
#[cfg(windows)]
fn local_minute() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        ms: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(t: *mut SystemTime);
    }
    let mut t = SystemTime::default();
    unsafe { GetLocalTime(&mut t) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:00", t.year, t.month, t.day, t.hour, t.minute)
}

#[cfg(not(windows))]
fn local_minute() -> String {
    util::utc_now_iso()[..16].to_string() + ":00"
}

fn register() -> Result<()> {
    let data = util::data().to_string_lossy().into_owned();
    let log = paths::manager_log().to_string_lossy().into_owned();
    let run = client::command(&["run"]);
    if !WIN {
        let mut entries = vec![
            ("Label", json!(label())),
            ("ProgramArguments", json!(run)),
            ("WorkingDirectory", json!(data)),
            ("RunAtLoad", json!(true)),
            ("KeepAlive", json!(true)),
            ("ThrottleInterval", json!(5)),
            ("ExitTimeOut", json!(30)),
            ("StandardOutPath", json!(log)),
            ("StandardErrorPath", json!(log)),
        ];
        if testing() {
            entries.push(("EnvironmentVariables", json!({"HSM_DATA_DIR": data})));
        }
        util::write_private(&file(), &plist(&mut entries))?;
        #[cfg(unix)]
        {
            // plistlib 판과 같은 권한(launchd 는 다른 사용자가 쓸 수 있는 파일을 받지 않음)
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(file(), std::fs::Permissions::from_mode(0o644))?;
        }
        return Ok(());
    }
    let user = xml_escape(&util::windows_user());
    let now = local_minute();
    // 작업 스케줄러는 죽은 프로그램을 되살리지 않아 1분마다 다시 부름. 이미 돌고 있으면 무시됨(IgnoreNew)
    let repeat = "<Repetition><Interval>PT1M</Interval><StopAtDurationEnd>false</StopAtDurationEnd></Repetition>";
    let line = list2cmdline(&run);
    let args = if testing() {
        format!("/d /s /c \"set \"HSM_DATA_DIR={data}\" && {line} >> \"{log}\" 2>&1\"")
    } else {
        format!("/d /s /c \"{line} >> \"{log}\" 2>&1\"")
    };
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><Enabled>true</Enabled>{repeat}<UserId>{user}</UserId></LogonTrigger><TimeTrigger><Enabled>true</Enabled><StartBoundary>{now}</StartBoundary>{repeat}</TimeTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Hidden>true</Hidden></Settings>
  <Actions Context="Author"><Exec><Command>cmd.exe</Command><Arguments>{}</Arguments><WorkingDirectory>{}</WorkingDirectory></Exec></Actions>
</Task>"#,
        xml_escape(&args),
        xml_escape(&data)
    );
    // Python 의 write_text(..., "utf-16"): BOM 을 붙인 UTF-16 LE, 줄 끝은 CRLF
    let mut bytes = vec![0xFF, 0xFE];
    for u in xml.replace('\n', "\r\n").encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    if let Some(dir) = file().parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file(), bytes)?;
    must("작업 등록", &["schtasks", "/Create", "/TN", &task(), "/XML", &file().to_string_lossy(), "/F"])
}

/// 관리자가 스스로 끝날 때(업데이트) 자동 시작이 곧바로 다시 띄우지 않게 하고 끝냄.
/// 맥에서 bootout 하면 launchd 가 이 프로세스에 SIGTERM 을 보내므로 관리자를 끄는 길은 신호 처리(묶음 A)가 맡음
pub fn pause_and_exit() {
    if enabled() && !WIN && loaded() {
        util::run(&["launchctl", "bootout", &format!("gui/{}/{}", uid(), label())], None, &[], 30.0, None);
    } else if enabled() && WIN {
        util::run(&["schtasks", "/Change", "/TN", &task(), "/DISABLE"], None, &[], 30.0, None);
    }
    crate::server::request_shutdown();
}

/// 관리자 HTTP 의 명령 중 이 모듈이 맡는 것: autostart_state {} → {enabled}, tray_show {} → {tray}.
/// 자동 시작을 바꾸는 일은 관리자를 끄고 켜야 해서 `hsm autostart on|off` 명령이 맡음
pub fn call(name: &str, args: &Map<String, Value>) -> Option<Result<Value>> {
    let _ = args;
    match name {
        "autostart_state" => Some(Ok(json!({"enabled": enabled()}))),
        // 창이 뜰 때 부름. 「앱 종료」로 내린 트레이 아이콘을 다시 올림. 화면 세션 밖에서 뜬 관리자라 트레이가 없으면 tray: false
        "tray_show" => Some(Ok(json!({"tray": crate::tray::show()}))),
        _ => None,
    }
}

/// 트레이 「로그인할 때 자동 시작」. 관리자를 끄고 다시 켜야 하므로 떨어진 프로세스(hsm autostart on|off)에 맡김
pub fn toggle_detached() -> Result<()> {
    let cmd = client::command(&["autostart", if enabled() { "off" } else { "on" }]);
    let mut c = std::process::Command::new(&cmd[0]);
    c.args(&cmd[1..]).stdin(std::process::Stdio::null());
    std::fs::create_dir_all(paths::logs())?;
    let log = std::fs::OpenOptions::new().create(true).append(true).open(paths::manager_log())?;
    c.stdout(log.try_clone()?).stderr(log);
    util::child_env(&mut c, &[]);
    client::detach(&mut c);
    c.spawn().map_err(|e| HsmError(format!("자동 시작을 바꾸지 못함: {e}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_like_plistlib() {
        let text = plist(&mut [("Label", json!("a&b")), ("KeepAlive", json!(true)), ("ProgramArguments", json!(["/x y/hsm", "run"])), ("ThrottleInterval", json!(5))]);
        assert_eq!(
            text,
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n\t<key>KeepAlive</key>\n\t<true/>\n\t<key>Label</key>\n\t<string>a&amp;b</string>\n\t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>/x y/hsm</string>\n\t\t<string>run</string>\n\t</array>\n\t<key>ThrottleInterval</key>\n\t<integer>5</integer>\n</dict>\n</plist>\n"
        );
    }

    #[test]
    fn cmdline_like_python() {
        let s = |v: &[&str]| list2cmdline(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        assert_eq!(s(&["C:\\Program Files\\hsm.exe", "run"]), "\"C:\\Program Files\\hsm.exe\" run");
        assert_eq!(s(&["a\"b", "", "c\\"]), "a\\\"b \"\" c\\");
        assert_eq!(s(&["x y\\"]), "\"x y\\\\\"");
    }
}
