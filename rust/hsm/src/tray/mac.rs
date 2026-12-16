//! 맥 트레이: NSStatusItem + NSMenu. NSApplication 을 Accessory 로 두어 Dock 에 나오지 않음.

use std::cell::{OnceCell, RefCell};
use std::sync::Arc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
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
        NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0).setFill();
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
    tray.refresh_badge();
    // 화면이 없어 상태를 2초마다 물어 아이콘과 툴팁을 맞춤(Python 판의 창 타이머와 같은 간격)
    let _timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(2.0, &tray, sel!(tick:), None, true) };
    app.run();
}

/// NSAlert 는 주 스레드에서만 띄울 수 있어, 다른 스레드에서 부르면 주 스레드로 넘겨 기다림
pub fn confirm(title: &str, text: &str) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        // 메뉴 동작은 주 스레드에서 오므로 지금은 이 길을 쓰지 않음. 다른 스레드용은 묶음 B 가 dispatch 로 붙임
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
