//! 트레이 아이콘. gui.py 의 트레이 부분 대응. 창 도구 없이 OS 기본 기능으로 띄움(맥 AppKit, Windows Shell_NotifyIcon).
//!
//! 플랫폼 코드(mac.rs, windows.rs)는 그리기만 하고, 무엇을 보일지는 menu.rs 의 Host 가 정함.
//! 메뉴는 열 때마다 Host::items 로 새로 만들고, 아이콘(빨간 점)과 툴팁은 2초마다 Host::badge 로 맞춤.
//! 화면 세션이 없으면(맥 Aqua 밖, Windows 세션 0) 트레이를 띄우지 않음.

pub mod menu;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const TITLE: &str = "Hossam Site Manager";
/// 문제 있음 표시의 빨간 점(gui.py 의 RED, #e5534b)
pub const RED: (u8, u8, u8) = (0xe5, 0x53, 0x4b);
#[cfg(target_os = "macos")]
pub const ICON_PNG: &[u8] = include_bytes!("../../../../hsm/assets/icon.png");
#[cfg(windows)]
pub const ICON_ICO: &[u8] = include_bytes!("../../../../hsm/assets/icon.ico");

/// 트레이가 떠 있음(화면 세션이 있고 HSM_NO_TRAY 가 아님)
static RUNNING: AtomicBool = AtomicBool::new(false);
/// 「앱 종료」로 아이콘을 내림. 창이 다시 뜨면(tray_show) 올림. 내린 동안은 알림도 보내지 않음(Python 판은 앱이 끝났음)
static HIDDEN: AtomicBool = AtomicBool::new(false);

/// 메뉴 항목
pub enum Item {
    /// id 는 눌렀을 때 Host::clicked 로 돌아옴. checked 가 Some 이면 체크 표시가 있는 항목
    Action { id: u32, title: String, enabled: bool, checked: Option<bool> },
    Separator,
    Submenu { title: String, items: Vec<Item> },
}

impl Item {
    pub fn action(id: u32, title: impl Into<String>) -> Item {
        Item::Action { id, title: title.into(), enabled: true, checked: None }
    }

    pub fn disabled(title: impl Into<String>) -> Item {
        Item::Action { id: 0, title: title.into(), enabled: false, checked: None }
    }
}

/// 아이콘 모양과 툴팁
#[derive(Clone, PartialEq, Default)]
pub struct Badge {
    pub alert: bool,
    pub tooltip: String,
}

/// 눌린 뒤 트레이가 할 일
#[derive(PartialEq)]
pub enum After {
    Nothing,
    /// 아이콘만 내림(관리자는 계속 돎)
    HideIcon,
}

pub trait Host: Send + Sync + 'static {
    fn items(&self) -> Vec<Item>;
    fn clicked(&self, id: u32) -> After;
    fn badge(&self) -> Badge;
}

/// 트레이를 띄우고 돌아오지 않음. 맥은 주 스레드에서 불러야 함
pub fn run(host: std::sync::Arc<dyn Host>) {
    if !has_display() {
        eprintln!("화면 세션이 아니라 트레이 아이콘을 띄우지 않음");
        headless();
    }
    RUNNING.store(true, Ordering::SeqCst);
    #[cfg(target_os = "macos")]
    mac::run(host);
    #[cfg(windows)]
    windows::run(host);
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = host;
        headless();
    }
}

/// 트레이 없이 둠. 이 프로세스는 끝내라는 요청(server::request_shutdown)으로 끝남.
/// 화면 세션 밖에서 먼저 뜬 관리자가 있으면, 로그인할 때 자동 시작의 관리자가 포트를 잡지 못해 트레이 없이 남음.
/// 그래서 자동 시작이 화면 세션에서 이 관리자를 기다리는 것이 보이면 끝내고 넘김(사이트는 새 관리자가 다시 켬)
fn headless() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(5));
        if crate::autostart::enabled() && console_is_ours() && crate::autostart::waiting_in_gui() {
            eprintln!("화면에 로그인해 자동 시작의 관리자(트레이 포함)에게 넘김");
            crate::server::hand_off();
            return_forever();
        }
    }
}

fn return_forever() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// 이 프로세스가 화면에 그릴 수 있는 세션에 있는지. 맥은 Aqua 세션, Windows 는 세션 0(서비스) 밖
pub fn has_display() -> bool {
    #[cfg(target_os = "macos")]
    return mac::has_display();
    #[cfg(windows)]
    return windows::has_display();
    #[cfg(not(any(target_os = "macos", windows)))]
    false
}

/// 화면 앞(콘솔)에 로그인한 사용자가 이 사용자인지
fn console_is_ours() -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::MetadataExt;
        return std::fs::metadata("/dev/console").is_ok_and(|m| m.uid() == crate::autostart::uid());
    }
    #[cfg(windows)]
    return windows::console_is_ours();
    #[cfg(not(any(target_os = "macos", windows)))]
    false
}

/// 창이 뜰 때(tray_show) 부름. 내린 아이콘을 다시 올림. 트레이가 없는 관리자면 false
pub fn show() -> bool {
    if !RUNNING.load(Ordering::SeqCst) {
        return false;
    }
    if HIDDEN.swap(false, Ordering::SeqCst) {
        #[cfg(target_os = "macos")]
        mac::show();
        #[cfg(windows)]
        windows::show();
    }
    true
}

pub(crate) fn set_hidden() {
    HIDDEN.store(true, Ordering::SeqCst);
}

#[cfg(windows)]
pub(crate) fn hidden() -> bool {
    HIDDEN.load(Ordering::SeqCst)
}

/// 알림 센터(맥)·풍선 알림(Windows)으로 알림. 누르면 관리 창을 엶. 아무 스레드에서나 부를 수 있음
pub fn notify(title: &str, body: &str) {
    if !RUNNING.load(Ordering::SeqCst) || HIDDEN.load(Ordering::SeqCst) {
        eprintln!("{title}: {body}");
        return;
    }
    #[cfg(target_os = "macos")]
    mac::notify(title, body);
    #[cfg(windows)]
    windows::notify(title, body);
}

/// 관리 창이 맨 앞에 있는지(그때는 창에 나오므로 알리지 않음)
pub fn window_active() -> bool {
    #[cfg(target_os = "macos")]
    return mac::window_active();
    #[cfg(windows)]
    return windows::window_active();
    #[cfg(not(any(target_os = "macos", windows)))]
    false
}

/// 묻는 창. 예를 누르면 true. 메뉴 동작(주 스레드)에서 부름
pub fn confirm(title: &str, text: &str) -> bool {
    #[cfg(target_os = "macos")]
    return mac::confirm(title, text);
    #[cfg(windows)]
    return windows::confirm(title, text);
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (title, text);
        false
    }
}

/// 기본 브라우저로 주소를 엶
pub fn open_url(url: &str) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(windows)]
    windows::open_url(url);
    #[cfg(not(any(target_os = "macos", windows)))]
    let _ = url;
}
