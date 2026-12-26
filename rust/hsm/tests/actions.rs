//! 컴퓨터에 프로그램을 설치하거나 서비스를 등록해야 볼 수 있는 것. GitHub Actions 에서 브랜치를 빌드할 때만 돎.
//! 릴리스(태그)에서는 Homebrew 의 사정으로 배포가 막히지 않게 건너뜀.

mod common;

use std::process::Command;

use common::*;

fn on_actions() -> bool {
    let is = |k: &str, v: &str| std::env::var(k).is_ok_and(|x| x == v);
    is("GITHUB_ACTIONS", "true") && is("GITHUB_REF_TYPE", "branch")
}

fn ok(cmd: &str, args: &[&str]) -> String {
    let out = Command::new(cmd).args(args).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{cmd} {args:?}: {text}");
    text
}

/// 실제 Homebrew 의 Apache 와 PHP
#[cfg(target_os = "macos")]
#[test]
fn homebrew_apache_and_php() {
    if !on_actions() {
        return;
    }
    use serde_json::json;
    ok("brew", &["install", "--quiet", "httpd", "php"]);
    let e = Env::new("brew", true, json!({}));
    e.put("data/config.json", &json!({"port": port()}).to_string());
    e.hsm(&["manager", "start"]);
    let control = |action: &str| e.hsm(&["apache_control", &format!("action={action}")])["running"].clone();
    assert_eq!(control("start"), true);
    assert_eq!(control("stop"), false);
    // brew 를 거치지 않고 켠 것도 꺼짐(Q12)
    let prefix = ok("brew", &["--prefix", "httpd"]);
    ok(&format!("{}/bin/apachectl", prefix.trim()), &["start"]);
    until("apachectl 로 켜짐", || e.hsm(&["apache"])["running"] == true);
    assert_eq!(control("stop"), false);
    assert_eq!(get(8080, "/").0, 0);
    assert_eq!(control("start"), true);

    let module = e.hsm(&["apache"])["php"]["modules"][0].as_str().unwrap().to_string();
    e.hsm(&["php_connect", &format!("module={module}")]);
    let php = port();
    e.put("[01] php/index.php", "<?php echo 'APCU=', extension_loaded('apcu') ? 'ON' : 'OFF', ' MEMORY=', ini_get('memory_limit'), ' SHARE=', getenv('SHARE'), '.';");
    e.put("[01] php/.env", "HSM-SECRET");
    e.put("[01] php/.git/config", "HSM-SECRET");
    let vars = json!({"SHARE": r"\\server\share"});
    e.hsm(&["add", "php", "kind=php", &format!("dir={}", e.path("[01] php")), &format!("port={php}"), &format!("vars={vars}")]);
    until("PHP 사이트", || get(php, "/").1.contains(r"APCU=OFF MEMORY=128M SHARE=\\server\share."));
    // 맨 앞에서 접속을 받는 80 포트의 가상 호스트(S17)
    e.hsm(&["vhost", "name=v.localhost", &format!("root={}", e.path("[01] php"))]);
    until("80 포트의 가상 호스트", || get(80, "/").1.contains("APCU=OFF"));
    for p in ["/.env", "/.ENV", "/.git/config", "/.GIT/config", "/%2egit/config"] {
        assert!([php, 80].iter().all(|port| matches!(get(*port, p).0, 403 | 404)), "{p}");
    }

    // 바꾼 PHP 설정과 확장이 접속을 끊지 않는 다시 읽기만으로 적용되는지(Q13)
    e.hsm(&["php_settings", "memory_limit=200M"]);
    until("메모리 제한", || get(php, "/").1.contains("MEMORY=200M"));
    e.hsm(&["php_extension", "name=apcu", "action=install"]);
    let mut job = json!(null);
    for _ in 0..180 {
        job = e.hsm(&["php_job"]);
        if job["running"] == false {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    assert_eq!(job["ok"], true, "{job}");
    until("설치한 확장", || get(php, "/").1.contains("APCU=ON"));
    e.hsm(&["php_extension", "name=apcu", "action=disable"]);
    until("끈 확장", || get(php, "/").1.contains("APCU=OFF"));
    e.hsm(&["php_extension", "name=apcu", "action=enable"]);
    until("다시 켠 확장", || get(php, "/").1.contains("APCU=ON"));
}

/// 서비스로 등록한 Apache 를 관리자 권한이 있을 때와 없을 때 다룸(Q11)
#[cfg(windows)]
#[test]
fn apache_service() {
    if !on_actions() {
        return;
    }
    let _one = alone();
    const NAME: &str = "hsm-test-apache";
    let (e, main) = with_apache("service", false);
    let httpd = e.path("Apache24/bin/httpd.exe");
    println!("{}", ok(&httpd, &["-k", "install", "-n", NAME, "-f", &e.path("httpd.conf")]));
    e.hsm(&["manager", "start"]);
    for (action, on) in [("start", true), ("restart", true), ("stop", false), ("start", true)] {
        assert_eq!(e.hsm(&["apache_control", &format!("action={action}")])["running"], on, "{action}");
        assert_eq!(get(main, "/").0 == 200, on, "{action}");
    }
    e.hsm(&["manager", "stop"]);

    // 보통 권한으로 켠 관리자. runas 는 환경 변수를 넘긴다는 약속이 없어 파일에 적음
    let exe = env!("CARGO_BIN_EXE_hsm");
    e.put("limited.cmd", &format!("@set HSM_DATA_DIR={}\r\n@set HSM_NO_TRAY=1\r\n@set https_proxy=http://127.0.0.1:9\r\n@\"{exe}\" run > \"{}\" 2>&1\r\n", e.path("data").replace('/', "\\"), e.path("limited.log").replace('/', "\\")));
    println!("{}", ok("runas", &["/trustlevel:0x20000", &e.path("limited.cmd").replace('/', "\\")]));
    until("보통 권한의 관리자", || up(&e));
    let why = e.fails(&["apache_control", "action=stop"]);
    assert!(why.contains("관리자 권한") && why.contains(NAME), "{why}");
    assert_eq!(get(main, "/").0, 200);
    // 다시 읽기는 보통 권한으로도 되므로 설정은 바꿀 수 있음
    let moved = port();
    e.hsm(&["apache_settings", &format!("listen=[\"127.0.0.1:{moved}\"]")]);
    until("바꾼 포트로 열림", || get(moved, "/").0 == 200);
    e.hsm(&["manager", "stop"]);
    ok(&httpd, &["-k", "stop", "-n", NAME]);
    ok(&httpd, &["-k", "uninstall", "-n", NAME]);
}

/// 실제 작업 스케줄러와 트레이(S6 S37 Q6 Q17). 마우스 대신 트레이의 창에 같은 메시지를 보냄
#[cfg(windows)]
#[test]
fn tray_and_logon_task() {
    if !on_actions() {
        return;
    }
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    let _one = alone();
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let find = |class: &str, title: &str| {
        let title = wide(title);
        unsafe { FindWindowW(wide(class).as_ptr(), if title.len() == 1 { std::ptr::null() } else { title.as_ptr() }) }
    };
    let tray = || find("HsmTray", "");
    let send = |to: HWND, msg: u32, w: usize, l: isize| assert_ne!(unsafe { PostMessageW(to, msg, w, l) }, 0);
    let icon = || unsafe {
        let mut id: NOTIFYICONIDENTIFIER = std::mem::zeroed();
        id.cbSize = std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32;
        (id.hWnd, id.uID) = (tray(), 1);
        Shell_NotifyIconGetRect(&id, &mut std::mem::zeroed()) == 0
    };
    unsafe extern "system" fn console(hwnd: HWND, out: LPARAM) -> i32 {
        let mut name = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), 64) } as usize;
        let name = String::from_utf16_lossy(&name[..len]);
        if unsafe { IsWindowVisible(hwnd) } != 0 && ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"].contains(&name.as_str()) {
            let mut title = [0u16; 200];
            let len = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), 200) } as usize;
            unsafe { (*(out as *mut Vec<(usize, String)>)).push((hwnd as usize, String::from_utf16_lossy(&title[..len]))) };
        }
        1
    }
    let consoles = || {
        let mut found: Vec<(usize, String)> = Vec::new();
        unsafe { EnumWindows(Some(console), &raw mut found as LPARAM) };
        found
    };
    // 1분마다 도는 작업이 한 번은 돌 때까지 봄
    let watch = |what: &str, ok: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(75);
        while Instant::now() < end {
            assert!(ok(), "{what}");
            std::thread::sleep(Duration::from_millis(50));
        }
    };

    let e = Env::new("tray", true, serde_json::json!({}));
    let before = consoles();
    e.hsm(&["autostart", "on"]);
    until("작업이 관리자를 띄움", || up(&e) && !tray().is_null());
    watch("콘솔 창이 뜸", &|| {
        let new: Vec<_> = consoles().into_iter().filter(|c| before.iter().all(|b| b.0 != c.0)).collect();
        assert!(new.is_empty(), "{new:?}");
        true
    });

    let _ = Command::new("taskkill").args(["/F", "/IM", "explorer.exe"]).output();
    until("탐색기가 꺼짐", || !icon());
    Command::new("explorer.exe").spawn().unwrap();
    until("다시 켠 탐색기에 아이콘이 돌아옴", icon);

    send(tray(), WM_APP + 1, 0, WM_RBUTTONUP as isize);
    until("메뉴가 열림", || !find("#32768", "").is_null());
    // 위쪽 화살표는 맨 아래 항목 「모두 끄고 종료」를 고름
    send(tray(), WM_KEYDOWN, 0x26, 0);
    send(tray(), WM_KEYDOWN, 0x0D, 0);
    until("물어봄", || !find("#32770", "모두 끄기").is_null());
    send(find("#32770", "모두 끄기"), WM_COMMAND, IDYES as usize, 0);
    until("꺼짐", || !up(&e) && tray().is_null());
    watch("관리자가 다시 뜸", &|| !up(&e));

    let start = e.command(&["manager", "start"]).env_remove("HSM_NO_TRAY").status().unwrap();
    assert!(start.success());
    until("다시 켬", || up(&e) && !tray().is_null());
    send(tray(), WM_ENDSESSION, 1, 0);
    until("로그오프 알림에 정리하고 끝남", || tray().is_null());
    e.run(&["autostart", "off"]);
}
