//! Windows 트레이: Shell_NotifyIconW + 보이지 않는 메시지 창 + TrackPopupMenu.
//! 이 컴퓨터(맥)에서는 cargo check --target x86_64-pc-windows-msvc 로 컴파일만 확인함.

use std::sync::{Arc, OnceLock};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, ShellExecuteW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{After, Badge, Host, Item};

const WM_TRAY: u32 = WM_APP + 1;
const TIMER: usize = 1;

struct State {
    host: Arc<dyn Host>,
    icon: HICON,
    shown: std::sync::Mutex<Option<Badge>>,
}

// HICON 은 프로세스 안 어느 스레드에서나 쓸 수 있는 핸들임
unsafe impl Send for State {}
unsafe impl Sync for State {}

static STATE: OnceLock<State> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// icon.ico 안의 PNG 중 알림 영역 크기(보통 16, 고해상도 화면은 더 큼)에 가장 가까운 것
fn load_icon() -> HICON {
    let ico = super::ICON_ICO;
    let want = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut best: Option<(u32, &[u8])> = None;
    for i in 0..count {
        let e = &ico[6 + 16 * i..22 + 16 * i];
        let w = if e[0] == 0 { 256 } else { e[0] as u32 };
        let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let off = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        let fits = |c: u32| if c >= want { c - want } else { 1000 + want - c };
        if best.is_none_or(|(bw, _)| fits(w) < fits(bw)) {
            best = Some((w, &ico[off..off + size]));
        }
    }
    let (w, bytes) = best.expect("icon.ico 가 비어 있음");
    unsafe { CreateIconFromResourceEx(bytes.as_ptr(), bytes.len() as u32, 1, 0x0003_0000, w as i32, w as i32, LR_DEFAULTCOLOR) }
}

fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid
}

fn set_badge(hwnd: HWND, add: bool) {
    let st = STATE.get().unwrap();
    let badge = st.host.badge();
    let mut shown = st.shown.lock().unwrap();
    if !add && shown.as_ref() == Some(&badge) {
        return;
    }
    let mut nid = notify_data(hwnd);
    nid.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE;
    nid.uCallbackMessage = WM_TRAY;
    // 빨간 점 아이콘은 아직 없음. 묶음 B 가 GDI 로 그림(PORTING.md 「트레이」)
    nid.hIcon = st.icon;
    for (dst, src) in nid.szTip.iter_mut().zip(badge.tooltip.encode_utf16().take(127)) {
        *dst = src;
    }
    unsafe { Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &nid) };
    *shown = Some(badge);
}

fn build(menu: HMENU, items: Vec<Item>) {
    for it in items {
        unsafe {
            match it {
                Item::Separator => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                }
                Item::Action { id, title, enabled, checked } => {
                    let mut flags = MF_STRING;
                    if !enabled {
                        flags |= MF_GRAYED;
                    }
                    if checked == Some(true) {
                        flags |= MF_CHECKED;
                    }
                    AppendMenuW(menu, flags, id as usize, wide(&title).as_ptr());
                }
                Item::Submenu { title, items } => {
                    let sub = CreatePopupMenu();
                    build(sub, items);
                    AppendMenuW(menu, MF_POPUP | MF_STRING, sub as usize, wide(&title).as_ptr());
                }
            }
        }
    }
}

fn show_menu(hwnd: HWND) {
    let st = STATE.get().unwrap();
    unsafe {
        let menu = CreatePopupMenu();
        build(menu, st.host.items());
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        // 메뉴 밖을 누르면 닫히게 하려면 먼저 이 창을 앞으로 둬야 함
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        if id > 0 && st.host.clicked(id as u32) == After::HideIcon {
            Shell_NotifyIconW(NIM_DELETE, &notify_data(hwnd));
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            match lparam as u32 {
                // 왼쪽 단추는 관리 창, 오른쪽 단추는 메뉴(Python 판과 같음)
                WM_LBUTTONUP => {
                    STATE.get().unwrap().host.clicked(1);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                _ => {}
            }
            0
        }
        WM_TIMER => {
            set_badge(hwnd, false);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run(host: Arc<dyn Host>) {
    unsafe {
        let _ = STATE.set(State { host, icon: load_icon(), shown: std::sync::Mutex::new(None) });
        let instance = GetModuleHandleW(std::ptr::null());
        let class = wide("HsmTray");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        // 메시지만 받는 창. 화면에도 작업 표시줄에도 나오지 않음
        let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), instance, std::ptr::null());
        set_badge(hwnd, true);
        SetTimer(hwnd, TIMER, 2000, None);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Shell_NotifyIconW(NIM_DELETE, &notify_data(hwnd));
    }
}

pub fn confirm(title: &str, text: &str) -> bool {
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide(title).as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND) == IDYES }
}

pub fn open_url(url: &str) {
    unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}
