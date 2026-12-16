//! 트레이 아이콘. gui.py 의 트레이 부분 대응. 창 도구 없이 OS 기본 기능으로 띄움(맥 AppKit, Windows Shell_NotifyIcon).
//!
//! 플랫폼 코드(mac.rs, windows.rs)는 그리기만 하고, 무엇을 보일지는 menu.rs 의 Host 가 정함.
//! 메뉴는 열 때마다 Host::items 로 새로 만들고, 아이콘(빨간 점)과 툴팁은 2초마다 Host::badge 로 맞춤.

pub mod menu;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

pub const TITLE: &str = "Hossam Site Manager";
/// 문제 있음 표시의 빨간 점(gui.py 의 RED, #e5534b)
#[cfg(target_os = "macos")]
pub const RED: (f64, f64, f64) = (0xe5 as f64 / 255.0, 0x53 as f64 / 255.0, 0x4b as f64 / 255.0);
#[cfg(target_os = "macos")]
pub const ICON_PNG: &[u8] = include_bytes!("../../../../hsm/assets/icon.png");
#[cfg(windows)]
pub const ICON_ICO: &[u8] = include_bytes!("../../../../hsm/assets/icon.ico");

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
    #[cfg(target_os = "macos")]
    mac::run(host);
    #[cfg(windows)]
    windows::run(host);
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = host;
    }
}

/// 묻는 창. 예를 누르면 true. 아무 스레드에서나 부를 수 있음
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
