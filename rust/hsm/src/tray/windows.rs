//! Windows 트레이: Shell_NotifyIconW + 보이지 않는 메시지 창 + TrackPopupMenu. 알림은 같은 아이콘의 풍선(NIF_INFO).
//! 이 컴퓨터(맥)에서는 cargo check --target x86_64-pc-windows-msvc 로 컴파일만 확인함.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDIBits, GetObjectW, HBITMAP,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, ShellExecuteW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::{After, Badge, Host, Item, RED};

const WM_TRAY: u32 = WM_APP + 1;
/// 다른 스레드가 「아이콘 다시 올리기」를 부탁하는 메시지
const WM_SHOW: u32 = WM_APP + 2;
/// 풍선 알림을 누름
const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;
const TIMER: usize = 1;

struct State {
    host: Arc<dyn Host>,
    /// 보통 아이콘과 오른쪽 아래에 빨간 점을 찍은 아이콘
    icons: (HICON, HICON),
    shown: std::sync::Mutex<Option<Badge>>,
}

// HICON 은 프로세스 안 어느 스레드에서나 쓸 수 있는 핸들임
unsafe impl Send for State {}
unsafe impl Sync for State {}

static STATE: OnceLock<State> = OnceLock::new();
/// 탐색기가 (다시) 켜졌다고 알리는 메시지의 번호. 이때 알림 영역이 비워지므로 아이콘을 다시 넣음
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// 메시지 창. 다른 스레드에서 알림·다시 보이기를 보낼 때 씀
static WINDOW: AtomicUsize = AtomicUsize::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_into(dst: &mut [u16], src: &str) {
    let room = dst.len() - 1;
    for (d, s) in dst.iter_mut().zip(src.encode_utf16().take(room)) {
        *d = s;
    }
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

/// 32비트 BGRA 픽셀(위에서 아래로)
fn bitmap_info(w: i32, h: i32) -> BITMAPINFO {
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..unsafe { std::mem::zeroed() }
    };
    bi
}

/// 아이콘 오른쪽 아래 1/4 에 빨간 점을 찍은 새 아이콘(gui.py 의 alert_icon 과 같은 자리). 실패하면 원래 아이콘
fn alert_icon(icon: HICON) -> HICON {
    unsafe {
        let mut info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(icon, &mut info) == 0 || info.hbmColor.is_null() {
            return icon;
        }
        let mut bm: BITMAP = std::mem::zeroed();
        GetObjectW(info.hbmColor, std::mem::size_of::<BITMAP>() as i32, (&raw mut bm).cast());
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        let mut pixels = vec![0u32; (w * h) as usize];
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let mut bi = bitmap_info(w, h);
        let got = GetDIBits(dc, info.hbmColor, 0, h as u32, pixels.as_mut_ptr().cast(), &mut bi, DIB_RGB_COLORS);
        DeleteObject(info.hbmColor);
        DeleteObject(info.hbmMask);
        if got == 0 {
            DeleteDC(dc);
            return icon;
        }
        // 알파가 없는 아이콘이면 모두 불투명으로 봄
        if pixels.iter().all(|p| p >> 24 == 0) {
            for p in &mut pixels {
                *p |= 0xFF00_0000;
            }
        }
        paint_dot(&mut pixels, w as usize, h as usize);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let color: HBITMAP = CreateDIBSection(dc, &bitmap_info(w, h), DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        DeleteDC(dc);
        if color.is_null() || bits.is_null() {
            return icon;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
        // 32비트 아이콘은 알파로 투명을 정하므로 가림판은 비워 둠
        let mask_bytes = vec![0u8; (((w + 15) / 16) * 2 * h) as usize];
        let mask = CreateBitmap(w, h, 1, 1, mask_bytes.as_ptr().cast());
        let made = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let out = CreateIconIndirect(&made);
        DeleteObject(color);
        DeleteObject(mask);
        if out.is_null() { icon } else { out }
    }
}

/// 원(가로 w/2, 왼쪽 위 (w/2, h/2))을 가장자리만 부드럽게 칠함. 픽셀은 0xAARRGGBB
fn paint_dot(pixels: &mut [u32], w: usize, h: usize) {
    let (r, g, b) = RED;
    let radius = w as f64 / 4.0;
    let (cx, cy) = (w as f64 * 0.75, h as f64 * 0.75);
    for y in h / 2..h {
        for x in w / 2..w {
            let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
            let cover = (radius + 0.5 - d).clamp(0.0, 1.0);
            if cover == 0.0 {
                continue;
            }
            let p = &mut pixels[y * w + x];
            let mix = |src: u8, shift: u32| ((src as f64) * cover + (((*p >> shift) & 0xFF) as f64) * (1.0 - cover)).round() as u32;
            let a = mix(0xFF, 24);
            *p = a << 24 | mix(r, 16) << 16 | mix(g, 8) << 8 | mix(b, 0);
        }
    }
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
    nid.hIcon = if badge.alert { st.icons.1 } else { st.icons.0 };
    copy_into(&mut nid.szTip, &badge.tooltip);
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
                // 왼쪽 단추는 관리 창, 오른쪽 단추는 메뉴(Python 판과 같음). 알림을 눌러도 창을 엶
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => {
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
        WM_SHOW => {
            set_badge(hwnd, true);
            0
        }
        // 로그오프·컴퓨터 끄기. 돌려주면 곧 강제로 끝나므로 사이트와 Apache 를 정리하는 동안 기다림(끝나면 프로세스가 끝남)
        WM_ENDSESSION if wparam != 0 => {
            crate::server::request_shutdown();
            std::thread::sleep(std::time::Duration::from_secs(30));
            0
        }
        _ if msg == TASKBAR_CREATED.load(Ordering::SeqCst) => {
            if !super::hidden() {
                set_badge(hwnd, true);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run(host: Arc<dyn Host>) {
    unsafe {
        let plain = load_icon();
        let _ = STATE.set(State { host, icons: (plain, alert_icon(plain)), shown: std::sync::Mutex::new(None) });
        let instance = GetModuleHandleW(std::ptr::null());
        let class = wide("HsmTray");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::SeqCst);
        // 보이지 않게 두는 창. 메시지 전용 창(HWND_MESSAGE)은 탐색기와 로그오프의 알림을 받지 못함
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), class.as_ptr(), WS_POPUP, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), instance, std::ptr::null());
        WINDOW.store(hwnd as usize, Ordering::SeqCst);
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

fn hwnd() -> HWND {
    WINDOW.load(Ordering::SeqCst) as HWND
}

/// 「앱 종료」로 지운 아이콘을 다시 올림. 아이콘은 메시지 창의 스레드에서 다룸
pub fn show() {
    let h = hwnd();
    if !h.is_null() {
        unsafe { PostMessageW(h, WM_SHOW, 0, 0) };
    }
}

/// 같은 아이콘의 풍선 알림. 자리를 비운 사이에 떠도 알림 센터에 남음
pub fn notify(title: &str, body: &str) {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    let mut nid = notify_data(h);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_WARNING;
    copy_into(&mut nid.szInfoTitle, title);
    copy_into(&mut nid.szInfo, if body.is_empty() { " " } else { body });
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
    fn WTSGetActiveConsoleSessionId() -> u32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, name: *mut u16, size: *mut u32) -> i32;
}

#[link(name = "wtsapi32")]
unsafe extern "system" {
    fn WTSQuerySessionInformationW(server: *mut c_void, session: u32, class: i32, buffer: *mut *mut u16, bytes: *mut u32) -> i32;
    fn WTSFreeMemory(memory: *mut c_void);
}

fn own_session() -> Option<u32> {
    let mut s = 0u32;
    (unsafe { ProcessIdToSessionId(std::process::id(), &mut s) } != 0).then_some(s)
}

/// 세션 0 은 서비스용이라 화면이 없음(ssh 로 띄운 프로그램도 여기에 있음)
pub fn has_display() -> bool {
    own_session().is_some_and(|s| s != 0)
}

/// 화면 앞(콘솔) 세션에 로그인한 사용자가 이 프로그램의 사용자인지
pub fn console_is_ours() -> bool {
    const WTS_USER_NAME: i32 = 5;
    let session = unsafe { WTSGetActiveConsoleSessionId() };
    if session == u32::MAX {
        return false;
    }
    let (mut buf, mut bytes) = (std::ptr::null_mut::<u16>(), 0u32);
    if unsafe { WTSQuerySessionInformationW(std::ptr::null_mut(), session, WTS_USER_NAME, &mut buf, &mut bytes) } == 0 || buf.is_null() {
        return false;
    }
    let len = (0..(bytes as usize / 2)).take_while(|i| unsafe { *buf.add(*i) } != 0).count();
    let user = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(buf, len) });
    unsafe { WTSFreeMemory(buf.cast()) };
    !user.is_empty() && user.eq_ignore_ascii_case(&std::env::var("USERNAME").unwrap_or_default())
}

/// 맨 앞 창이 관리 창 프로세스(Hossam Site Manager.exe)의 것인지
pub fn window_active() -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let mut name = vec![0u16; 1024];
        let mut size = name.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut size) != 0;
        CloseHandle(process);
        ok && String::from_utf16_lossy(&name[..size as usize]).rsplit('\\').next().is_some_and(|n| n.eq_ignore_ascii_case("Hossam Site Manager.exe"))
    }
}

pub fn confirm(title: &str, text: &str) -> bool {
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide(title).as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND) == IDYES }
}

pub fn open_url(url: &str) {
    unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}
