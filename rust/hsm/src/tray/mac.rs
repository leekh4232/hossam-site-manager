//! 맥 트레이: NSStatusItem + NSMenu. NSApplication 을 Accessory 로 두어 Dock 에 나오지 않음.
//! 알림은 UNUserNotificationCenter. 묶음(.app) 안에서 돌 때만 쓸 수 있어, 개발 중 빌드에서는 표준 오류에 적기만 함.

use std::cell::{OnceCell, RefCell};
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSApplicationActivationPolicy, NSBezierPath, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSImage, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{NSData, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimer};

use super::{After, Badge, Host, Item, RED};

struct Ivars {
    host: Arc<dyn Host>,
    item: OnceCell<Retained<NSStatusItem>>,
    icons: OnceCell<(Retained<NSImage>, Retained<NSImage>)>,
    shown: RefCell<Option<Badge>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HsmTray"]
    #[ivars = Ivars]
    struct Tray;

    unsafe impl NSObjectProtocol for Tray {}

    unsafe impl NSMenuDelegate for Tray {
        /// 메뉴를 열 때마다 지금 상태로 새로 만듦
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            menu.removeAllItems();
            self.fill(menu, self.ivars().host.items());
        }
    }

    impl Tray {
        #[unsafe(method(clicked:))]
        fn clicked(&self, item: &NSMenuItem) {
            if self.ivars().host.clicked(item.tag() as u32) == After::HideIcon {
                if let Some(it) = self.ivars().item.get() {
                    it.setVisible(false);
                }
            }
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &AnyObject) {
            self.refresh_badge();
        }
    }
);

thread_local! {
    /// 주 스레드의 트레이. 다른 스레드의 요청(tray_show)을 주 스레드로 넘겨 여기서 찾음
    static TRAY: OnceCell<Retained<Tray>> = const { OnceCell::new() };
}

impl Tray {
    fn new(mtm: MainThreadMarker, host: Arc<dyn Host>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars { host, item: OnceCell::new(), icons: OnceCell::new(), shown: RefCell::new(None) });
        unsafe { msg_send![super(this), init] }
    }

    fn fill(&self, menu: &NSMenu, items: Vec<Item>) {
        let mtm = self.mtm();
        for it in items {
            match it {
                Item::Separator => menu.addItem(&NSMenuItem::separatorItem(mtm)),
                Item::Action { id, title, enabled, checked } => {
                    let mi = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            NSMenuItem::alloc(mtm),
                            &NSString::from_str(&title),
                            Some(sel!(clicked:)),
                            &NSString::new(),
                        )
                    };
                    unsafe { mi.setTarget(Some(self)) };
                    mi.setTag(id as isize);
                    mi.setEnabled(enabled);
                    if let Some(on) = checked {
                        mi.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
                    }
                    menu.addItem(&mi);
                }
                Item::Submenu { title, items } => {
                    let title = NSString::from_str(&title);
                    let mi = NSMenuItem::new(mtm);
                    mi.setTitle(&title);
                    let sub = NSMenu::initWithTitle(NSMenu::alloc(mtm), &title);
                    sub.setAutoenablesItems(false);
                    self.fill(&sub, items);
                    mi.setSubmenu(Some(&sub));
                    menu.addItem(&mi);
                }
            }
        }
    }

    fn refresh_badge(&self) {
        let badge = self.ivars().host.badge();
        if self.ivars().shown.borrow().as_ref() == Some(&badge) {
            return;
        }
        let (Some(item), Some((plain, alert))) = (self.ivars().item.get(), self.ivars().icons.get()) else { return };
        if let Some(button) = item.button(self.mtm()) {
            button.setImage(Some(if badge.alert { alert } else { plain }));
            button.setToolTip(Some(&NSString::from_str(&badge.tooltip)));
        }
        *self.ivars().shown.borrow_mut() = Some(badge);
    }
}

/// 메뉴 막대 크기(18pt)의 아이콘과, 오른쪽 아래에 빨간 점을 찍은 아이콘
fn icons() -> (Retained<NSImage>, Retained<NSImage>) {
    let size = NSSize::new(18.0, 18.0);
    let data = NSData::with_bytes(super::ICON_PNG);
    let plain = NSImage::initWithData(NSImage::alloc(), &data).expect("icon.png 를 읽지 못함");
    plain.setSize(size);
    let alert = NSImage::initWithSize(NSImage::alloc(), size);
    #[allow(deprecated)] // lockFocus 는 오래됐지만 이 정도 그림에는 가장 짧음
    {
        alert.lockFocus();
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), size);
        plain.drawInRect(rect);
        let (r, g, b) = RED;
        NSColor::colorWithSRGBRed_green_blue_alpha(r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, 1.0).setFill();
        // 아래쪽이 원점이라 오른쪽 아래는 (w/2, 0)
        NSBezierPath::bezierPathWithOvalInRect(NSRect::new(NSPoint::new(9.0, 0.0), NSSize::new(9.0, 9.0))).fill();
        alert.unlockFocus();
    }
    (plain, alert)
}

pub fn run(host: Arc<dyn Host>) {
    let mtm = MainThreadMarker::new().expect("트레이는 주 스레드에서 띄워야 함");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let tray = Tray::new(mtm, host);
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*tray)));
    item.setMenu(Some(&menu));
    let _ = tray.ivars().icons.set(icons());
    let _ = tray.ivars().item.set(item);
    notifications_setup();
    tray.refresh_badge();
    // 화면이 없어 상태를 2초마다 물어 아이콘과 툴팁을 맞춤(Python 판의 창 타이머와 같은 간격)
    let _timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(2.0, &tray, sel!(tick:), None, true) };
    TRAY.with(|t| {
        let _ = t.set(tray);
    });
    app.run();
}

// ---- 다른 스레드에서 주 스레드로 넘기기(libdispatch)

unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, context: *mut c_void, work: extern "C" fn(*mut c_void));
}

extern "C" fn show_on_main(_: *mut c_void) {
    TRAY.with(|t| {
        if let Some(it) = t.get().and_then(|t| t.ivars().item.get()) {
            it.setVisible(true);
        }
    });
}

/// 「앱 종료」로 내린 아이콘을 다시 올림. 아무 스레드에서나 부를 수 있음
pub fn show() {
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), show_on_main) };
}

// ---- 화면 세션

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SessionGetInfo(session: u32, id: *mut u32, attributes: *mut u32) -> i32;
}

/// Aqua(화면) 세션인지. ssh 로 띄우면 화면에 그릴 수 없어 메뉴 막대 항목을 만들지 못함
pub fn has_display() -> bool {
    const CALLER_SESSION: u32 = u32::MAX; // callerSecuritySession
    const HAS_GRAPHIC_ACCESS: u32 = 0x0010; // sessionHasGraphicAccess
    let (mut id, mut attrs) = (0u32, 0u32);
    unsafe { SessionGetInfo(CALLER_SESSION, &mut id, &mut attrs) == 0 && attrs & HAS_GRAPHIC_ACCESS != 0 }
}

// ---- 알림(UNUserNotificationCenter)

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

unsafe extern "C" {
    static _NSConcreteGlobalBlock: u8;
}

/// Objective-C 블록의 앞부분. 받은 블록을 부를 때와 전역 블록을 만들 때 씀
#[repr(C)]
struct BlockHeader {
    isa: *const u8,
    flags: i32,
    reserved: i32,
    invoke: *const c_void,
}

#[repr(C)]
struct BlockDescriptor {
    reserved: usize,
    size: usize,
}

#[repr(C)]
struct GlobalBlock {
    header: BlockHeader,
    descriptor: *const BlockDescriptor,
}

const BLOCK_IS_GLOBAL: i32 = 1 << 28;

/// 붙잡는 값이 없는 전역 블록. 프로그램이 끝날 때까지 둠
fn global_block(invoke: *const c_void) -> *mut AnyObject {
    let descriptor = Box::leak(Box::new(BlockDescriptor { reserved: 0, size: std::mem::size_of::<GlobalBlock>() }));
    let block = Box::leak(Box::new(GlobalBlock {
        header: BlockHeader { isa: &raw const _NSConcreteGlobalBlock, flags: BLOCK_IS_GLOBAL, reserved: 0, invoke },
        descriptor,
    }));
    (block as *mut GlobalBlock).cast()
}

extern "C" fn authorized(_block: *mut c_void, _granted: Bool, _error: *mut AnyObject) {}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "HsmNotifyDelegate"]
    struct NotifyDelegate;

    impl NotifyDelegate {
        /// 알림을 누르면 관리 창을 엶
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: *mut AnyObject, _response: *mut AnyObject, done: *mut AnyObject) {
            std::thread::spawn(crate::client::open_window);
            call_block(done, None);
        }

        /// 이 앱이 앞에 있을 때도 알림을 보임(확인 창을 띄운 뒤 등)
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _center: *mut AnyObject, _notification: *mut AnyObject, done: *mut AnyObject) {
            const LIST: usize = 1 << 3;
            const BANNER: usize = 1 << 4;
            call_block(done, Some(LIST | BANNER));
        }
    }
);

/// 받은 완료 블록을 부름. arg 가 있으면 NSUInteger 인자 하나를 넘김
fn call_block(block: *mut AnyObject, arg: Option<usize>) {
    if block.is_null() {
        return;
    }
    let header = block as *const BlockHeader;
    unsafe {
        let invoke = (*header).invoke;
        match arg {
            None => std::mem::transmute::<*const c_void, extern "C" fn(*const BlockHeader)>(invoke)(header),
            Some(v) => std::mem::transmute::<*const c_void, extern "C" fn(*const BlockHeader, usize)>(invoke)(header, v),
        }
    }
}

/// 묶음(.app) 안에서 돌고 있는지. 묶음 밖에서 UNUserNotificationCenter 를 부르면 예외로 프로그램이 끝남
fn bundled() -> bool {
    let Some(cls) = AnyClass::get(c"NSBundle") else { return false };
    let id: *mut AnyObject = unsafe {
        let bundle: *mut AnyObject = msg_send![cls, mainBundle];
        msg_send![bundle, bundleIdentifier]
    };
    !id.is_null()
}

fn center() -> Option<*mut AnyObject> {
    if !bundled() {
        return None;
    }
    let cls = AnyClass::get(c"UNUserNotificationCenter")?;
    let c: *mut AnyObject = unsafe { msg_send![cls, currentNotificationCenter] };
    (!c.is_null()).then_some(c)
}

/// 알림 권한을 묻고(처음 한 번) 누를 때 창을 열도록 받는 쪽을 둠
fn notifications_setup() {
    let Some(center) = center() else { return };
    let delegate: Retained<NotifyDelegate> = unsafe { msg_send![NotifyDelegate::alloc(), init] };
    unsafe {
        let _: () = msg_send![center, setDelegate: &*delegate];
        const BADGE_SOUND_ALERT: usize = 1 | 2 | 4;
        let _: () = msg_send![center, requestAuthorizationWithOptions: BADGE_SOUND_ALERT, completionHandler: global_block(authorized as *const c_void)];
    }
    // 알림 센터는 받는 쪽을 약하게 잡으므로 프로그램이 끝날 때까지 둠
    std::mem::forget(delegate);
}

static SEQ: AtomicU64 = AtomicU64::new(0);

pub fn notify(title: &str, body: &str) {
    let Some(center) = center() else {
        eprintln!("알림(묶음 밖이라 알림 센터에 보내지 않음): {title}: {body}");
        return;
    };
    let (Some(content_cls), Some(request_cls)) = (AnyClass::get(c"UNMutableNotificationContent"), AnyClass::get(c"UNNotificationRequest")) else { return };
    let id = NSString::from_str(&format!("hsm-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst)));
    unsafe {
        let content: *mut AnyObject = msg_send![content_cls, new];
        let _: () = msg_send![content, setTitle: &*NSString::from_str(title)];
        let _: () = msg_send![content, setBody: &*NSString::from_str(body)];
        let request: *mut AnyObject = msg_send![request_cls, requestWithIdentifier: &*id, content: content, trigger: std::ptr::null_mut::<AnyObject>()];
        let _: () = msg_send![center, addNotificationRequest: request, withCompletionHandler: std::ptr::null_mut::<AnyObject>()];
        let _: () = msg_send![content, release];
    }
}

/// 맨 앞의 앱이 관리 창 프로세스인지(실행 파일 경로로 봄)
pub fn window_active() -> bool {
    let (Some(ws_cls), Some(window)) = (AnyClass::get(c"NSWorkspace"), crate::client::window_exe()) else { return false };
    unsafe {
        let ws: *mut AnyObject = msg_send![ws_cls, sharedWorkspace];
        let app: *mut AnyObject = msg_send![ws, frontmostApplication];
        if app.is_null() {
            return false;
        }
        let url: *mut AnyObject = msg_send![app, executableURL];
        if url.is_null() {
            return false;
        }
        let path: *mut NSString = msg_send![url, path];
        !path.is_null() && (*path).to_string() == window.to_string_lossy()
    }
}

/// NSAlert 는 주 스레드에서만 띄울 수 있음. 메뉴 동작은 주 스레드에서 옴
pub fn confirm(title: &str, text: &str) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("확인 창은 주 스레드에서만 띄움: {title}");
        return false;
    };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(text));
    alert.addButtonWithTitle(&NSString::from_str("예"));
    alert.addButtonWithTitle(&NSString::from_str("아니요"));
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    alert.runModal() == NSAlertFirstButtonReturn
}
