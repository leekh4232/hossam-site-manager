//! 트레이 메뉴의 내용과 동작. gui.py 의 Window._fill_menu·_badge·_alert 대응.
//!
//! 같은 프로세스의 manager::call("list") 로 상태를 읽으므로 HTTP 를 거치지 않음.
//! 관리자와 트레이가 한 프로세스라 「관리자가 꺼져 있음 · 다시 켜기」 항목과 「관리자가 꺼졌습니다」 알림은 없어짐.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::{After, Badge, Item, TITLE};
use crate::editor::{self, DesktopApp};
use crate::{autostart, client, manager, single};

const OPEN: u32 = 1;
const AUTOSTART: u32 = 2;
const UPDATE: u32 = 3;
const HIDE: u32 = 4;
const SHUT_DOWN: u32 = 5;
/// 사이트·가상 호스트의 항목은 이 번호부터 차례로 붙이고, 무엇을 할지는 actions 에 적어 둠
const FIRST_DYNAMIC: u32 = 100;

enum Act {
    Site(&'static str, String),
    Browse(String),
    StartApache,
    VsCode(String),
    OpenApp(DesktopApp, String),
    FixWithClaude { dir: String, id: String },
}

#[derive(Default)]
pub struct Menu {
    actions: Mutex<Vec<Act>>,
    /// 지난번에 본 문제 있는 사이트. 새로 생긴 것만 알림
    errors: Mutex<Vec<String>>,
}

/// 마지막으로 읽은 값과 지금 읽는 중인지. 읽기가 느려도(Apache 설정 검사) 트레이의 주 스레드가 멈추지 않게 따로 읽고 잠깐만 기다림
struct Recent {
    state: Mutex<(Value, bool)>,
    done: Condvar,
}

impl Recent {
    const fn new() -> Recent {
        Recent { state: Mutex::new((Value::Null, false)), done: Condvar::new() }
    }

    fn get(&'static self, read: impl FnOnce() -> Value + Send + 'static) -> Value {
        let mut state = self.state.lock().unwrap();
        if !state.1 {
            state.1 = true;
            std::thread::spawn(move || {
                let new = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).unwrap_or(Value::Null);
                *self.state.lock().unwrap() = (new, false);
                self.done.notify_all();
            });
        }
        let (state, _) = self.done.wait_timeout_while(state, Duration::from_millis(300), |s| s.1).unwrap();
        state.0.clone()
    }
}

fn list() -> Value {
    static LIST: Recent = Recent::new();
    LIST.get(|| manager::call("list", &Map::new()).unwrap_or(Value::Null))
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn state_label(state: &str) -> &'static str {
    match state {
        "running" => "실행 중",
        "stopped" => "중지됨",
        "starting" => "시작 중",
        "installing" => "패키지 설치 중",
        "error" => "문제 있음",
        _ => "알 수 없음",
    }
}

/// 메뉴를 막지 않게 따로 돌리고, 실패하면 알림으로 보임(창은 트레이에서 한 일의 실패를 모름)
fn in_background(work: impl FnOnce() -> crate::util::Result<()> + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(e) = work() {
            super::notify(TITLE, &e.0);
        }
    });
}

fn manager_call(name: &'static str, args: Value) -> crate::util::Result<()> {
    manager::call(name, args.as_object().expect("인자는 객체")).map(|_| ())
}

impl Menu {
    fn push(&self, actions: &mut Vec<Act>, title: &str, act: Act, enabled: bool) -> Item {
        actions.push(act);
        Item::Action { id: FIRST_DYNAMIC + actions.len() as u32 - 1, title: title.into(), enabled, checked: None }
    }

    fn editors(&self, actions: &mut Vec<Act>, items: &mut Vec<Item>, dir: &str) {
        items.push(self.push(actions, "VS Code로 열기", Act::VsCode(dir.into()), true));
        for (app, title) in [(DesktopApp::Claude, "Claude Desktop으로 열기"), (DesktopApp::ChatGpt, "ChatGPT로 열기")] {
            let installed = app.installed();
            let title = if installed { title.to_string() } else { format!("{title} (설치되어 있지 않음)") };
            items.push(self.push(actions, &title, Act::OpenApp(app, dir.into()), installed));
        }
    }

    /// 문제가 새로 생긴 사이트를 한 번만 알림. 관리 창을 보고 있으면 거기에 나오므로 아이콘만 바꿈
    fn alert(&self, sites: &[Value]) {
        let errors: Vec<(&str, &str)> = sites.iter().filter(|s| text(s, "state") == "error").map(|s| (text(s, "id"), text(s, "message"))).collect();
        let mut seen = self.errors.lock().unwrap();
        let new: Vec<&(&str, &str)> = errors.iter().filter(|(id, _)| !seen.iter().any(|s| s == id)).collect();
        *seen = errors.iter().map(|(id, _)| id.to_string()).collect();
        drop(seen);
        if new.is_empty() || super::window_active() {
            return;
        }
        let ids: Vec<&str> = new.iter().map(|(id, _)| *id).collect();
        let body = if new.len() == 1 { new[0].1.to_string() } else { format!("사이트 {}개가 열리지 않습니다.", new.len()) };
        super::notify(&format!("사이트 문제: {}", ids.join(", ")), &body);
    }
}

impl super::Host for Menu {
    fn items(&self) -> Vec<Item> {
        let data = list();
        let mut actions = self.actions.lock().unwrap();
        actions.clear();
        let mut m = vec![Item::action(OPEN, "관리 창 열기"), Item::Separator];
        let sites = data.get("sites").and_then(Value::as_array).cloned().unwrap_or_default();
        for s in &sites {
            let (id, state, dir) = (text(s, "id"), text(s, "state"), text(s, "dir"));
            let mut sub = Vec::new();
            if state == "stopped" {
                sub.push(self.push(&mut actions, "시작", Act::Site("start", id.into()), true));
            } else {
                sub.push(self.push(&mut actions, "브라우저로 열기", Act::Browse(text(s, "url").into()), state == "running"));
                sub.push(self.push(&mut actions, "재시작", Act::Site("restart", id.into()), true));
                sub.push(self.push(&mut actions, "중지", Act::Site("stop", id.into()), true));
            }
            sub.push(Item::Separator);
            self.editors(&mut actions, &mut sub, dir);
            if state == "error" {
                sub.push(self.push(&mut actions, "Claude에게 맡기기", Act::FixWithClaude { dir: dir.into(), id: id.into() }, true));
            }
            m.push(Item::Submenu { title: format!("{id} · {}", state_label(state)), items: sub });
        }
        let apache = data.get("apache").filter(|a| a.is_object());
        let vhosts = apache.and_then(|a| a.get("vhosts")).and_then(Value::as_array).cloned().unwrap_or_default();
        let running = apache.and_then(|a| a.get("running")).and_then(Value::as_bool).unwrap_or(false);
        for v in &vhosts {
            let name = if text(v, "name").is_empty() { "(이름 없음)" } else { text(v, "name") };
            let mut sub = Vec::new();
            if running {
                sub.push(self.push(&mut actions, "브라우저로 열기", Act::Browse(text(v, "url").into()), true));
            } else {
                sub.push(self.push(&mut actions, "Apache 시작", Act::StartApache, true));
            }
            if !text(v, "root").is_empty() {
                self.editors(&mut actions, &mut sub, text(v, "root"));
            }
            m.push(Item::Submenu { title: format!("{name} · {}", if running { "실행 중" } else { "중지됨" }), items: sub });
        }
        if sites.is_empty() && vhosts.is_empty() {
            // 관리자가 같은 프로세스라 메뉴를 열 수 있으면 이미 켜져 있음. 사이트를 읽는 중이면 null
            m.push(Item::disabled(if data.is_null() { "관리자를 켜는 중" } else { "등록한 사이트 없음" }));
        }
        m.push(Item::Separator);
        m.push(Item::Action { id: AUTOSTART, title: "로그인할 때 자동 시작".into(), enabled: true, checked: Some(autostart::enabled()) });
        m.push(Item::action(UPDATE, "업데이트 확인"));
        m.push(Item::Separator);
        // 트레이가 관리자 프로세스에 있어 이 항목은 아이콘을 내리고 떠 있는 관리 창을 닫음. 관리자와 사이트는 계속 돎
        m.push(Item::action(HIDE, "앱 종료 (사이트는 계속 열림)"));
        m.push(Item::action(SHUT_DOWN, "모두 끄고 종료"));
        m
    }

    fn clicked(&self, id: u32) -> After {
        match id {
            OPEN => client::open_window(),
            // 창을 열고 바로 직접 확인(manual)을 함. 창이 이미 떠 있으면 창 쪽 중복 실행 막기가 그 창에 넘김
            UPDATE => in_background(|| client::spawn_window(&["--check-update"])),
            // 관리자를 끄고 다시 켜야 하므로 떨어진 프로세스에 맡김. 그동안 이 프로세스도 끝나고 새 관리자가 뜸
            AUTOSTART => in_background(autostart::toggle_detached),
            HIDE => {
                super::set_hidden();
                std::thread::spawn(|| single::send(b"quit", 0.0));
                return After::HideIcon;
            }
            SHUT_DOWN => {
                if super::confirm("모두 끄기", "관리자와 모든 사이트를 끌까요?") {
                    // 떠 있는 관리 창도 닫음(Python 판은 창과 트레이가 한 프로세스라 함께 끝났음)
                    single::send(b"quit", 0.0);
                    // 자동 시작도 멈춰야 곧바로 다시 뜨지 않음. 메뉴를 막지 않게 따로 함
                    std::thread::spawn(autostart::pause_and_exit);
                }
            }
            _ => {
                let actions = self.actions.lock().unwrap();
                let Some(act) = actions.get((id - FIRST_DYNAMIC) as usize) else { return After::Nothing };
                match act {
                    Act::Site(name, site) => {
                        let (name, site) = (*name, site.clone());
                        // 사이트를 켜는 일은 설치로 오래 걸릴 수 있어 메뉴를 막지 않게 따로 함
                        in_background(move || manager_call(name, json!({"id": site})));
                    }
                    Act::Browse(url) => super::open_url(url),
                    Act::StartApache => in_background(|| manager_call("apache_control", json!({"action": "start"}))),
                    Act::VsCode(dir) => {
                        let dir = dir.clone();
                        in_background(move || editor::open_vscode(&dir));
                    }
                    Act::OpenApp(app, dir) => {
                        let (app, dir) = (*app, dir.clone());
                        in_background(move || editor::open_app(app, &dir));
                    }
                    Act::FixWithClaude { dir, id } => {
                        let args = json!({"dir": dir, "id": id});
                        in_background(move || editor::call("open_claude", args.as_object().unwrap()).expect("editor 가 맡는 이름").map(|_| ()));
                    }
                }
            }
        }
        After::Nothing
    }

    fn badge(&self) -> Badge {
        let data = list();
        let sites = data.get("sites").and_then(Value::as_array).cloned().unwrap_or_default();
        self.alert(&sites);
        let errors: Vec<&str> = sites.iter().filter(|s| text(s, "state") == "error").map(|s| text(s, "id")).collect();
        let tooltip = if errors.is_empty() { TITLE.to_string() } else { format!("{TITLE}\n문제 있음: {}", errors.join(", ")) };
        Badge { alert: !errors.is_empty(), tooltip }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Host;
    use super::*;

    #[test]
    fn slow_list_does_not_block() {
        static SLOW: Recent = Recent::new();
        assert_eq!(SLOW.get(|| json!(1)), json!(1));
        let start = std::time::Instant::now();
        let slow = || {
            std::thread::sleep(Duration::from_millis(1500));
            json!(2)
        };
        assert_eq!(SLOW.get(slow), json!(1));
        assert!(start.elapsed() < Duration::from_millis(1200));
        std::thread::sleep(Duration::from_millis(1600));
        assert_eq!(SLOW.get(|| panic!("읽기 실패")), Value::Null);
        assert_eq!(SLOW.get(|| json!(3)), json!(3));
    }

    #[test]
    fn alerts_each_new_problem_once() {
        let m = Menu::default();
        let site = |id: &str, state: &str| json!({"id": id, "state": state, "message": "포트를 쓰는 중"});
        m.alert(&[site("web", "error"), site("api", "running")]);
        assert_eq!(*m.errors.lock().unwrap(), ["web"]);
        m.alert(&[site("web", "error"), site("api", "error")]);
        assert_eq!(*m.errors.lock().unwrap(), ["web", "api"]);
        m.alert(&[]);
        assert!(m.errors.lock().unwrap().is_empty());
        // 목록을 아직 못 읽어도 메뉴는 만들어짐
        let titles: Vec<String> = m.items().iter().filter_map(|i| if let Item::Action { title, .. } = i { Some(title.clone()) } else { None }).collect();
        assert!(titles.contains(&"앱 종료 (사이트는 계속 열림)".to_string()) && titles.contains(&"모두 끄고 종료".to_string()));
    }
}
