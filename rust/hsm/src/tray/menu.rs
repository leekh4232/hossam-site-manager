//! 트레이 메뉴의 내용과 동작. gui.py 의 Window._fill_menu·_badge 대응.
//!
//! 같은 프로세스의 manager::call("list") 로 상태를 읽으므로 HTTP 를 거치지 않음.
//! 관리자와 트레이가 한 프로세스라 「관리자가 꺼져 있음 · 다시 켜기」 항목은 없어짐.

use std::sync::Mutex;

use serde_json::{Map, Value, json};

use super::{After, Badge, Item, TITLE};
use crate::{client, manager, server};

const OPEN: u32 = 1;
const AUTOSTART: u32 = 2;
const UPDATE: u32 = 3;
const HIDE: u32 = 4;
const SHUT_DOWN: u32 = 5;
/// 사이트·가상 호스트의 항목은 이 번호부터 차례로 붙이고, 무엇을 할지는 actions 에 적어 둠
const FIRST_DYNAMIC: u32 = 100;

#[allow(dead_code)] // 편집기 열기의 값은 editor 모듈(묶음 B)이 채워지면 씀
enum Act {
    Site(&'static str, String),
    Browse(String),
    StartApache,
    VsCode(String),
    Claude { dir: String, id: String, fix: bool },
}

#[derive(Default)]
pub struct Menu {
    actions: Mutex<Vec<Act>>,
}

fn list() -> Value {
    manager::call("list", &Map::new()).unwrap_or(Value::Null)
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

impl Menu {
    fn push(&self, actions: &mut Vec<Act>, title: &str, act: Act, enabled: bool) -> Item {
        actions.push(act);
        Item::Action { id: FIRST_DYNAMIC + actions.len() as u32 - 1, title: title.into(), enabled, checked: None }
    }

    fn editors(&self, actions: &mut Vec<Act>, items: &mut Vec<Item>, dir: &str, id: &str) {
        items.push(self.push(actions, "VS Code로 열기", Act::VsCode(dir.into()), true));
        items.push(self.push(actions, "Claude Code로 열기", Act::Claude { dir: dir.into(), id: id.into(), fix: false }, true));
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
            self.editors(&mut actions, &mut sub, dir, id);
            if state == "error" {
                sub.push(self.push(&mut actions, "Claude에게 맡기기", Act::Claude { dir: dir.into(), id: id.into(), fix: true }, true));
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
                self.editors(&mut actions, &mut sub, text(v, "root"), text(v, "id"));
            }
            m.push(Item::Submenu { title: format!("{name} · {}", if running { "실행 중" } else { "중지됨" }), items: sub });
        }
        if sites.is_empty() && vhosts.is_empty() {
            // 관리자가 같은 프로세스라 메뉴를 열 수 있으면 이미 켜져 있음. 사이트를 읽는 중이면 null
            m.push(Item::disabled(if data.is_null() { "관리자를 켜는 중" } else { "등록한 사이트 없음" }));
        }
        m.push(Item::Separator);
        // 자동 시작 상태는 autostart 모듈(묶음 B)이 채워지면 autostart::enabled() 로 읽음
        m.push(Item::Action { id: AUTOSTART, title: "로그인할 때 자동 시작".into(), enabled: true, checked: Some(false) });
        m.push(Item::action(UPDATE, "업데이트 확인"));
        m.push(Item::Separator);
        // 트레이가 관리자 프로세스에 있어 이 항목은 아이콘만 내림. 이름과 동작은 정할 것(PORTING.md 「정할 것」)
        m.push(Item::action(HIDE, "앱 종료 (사이트는 계속 열림)"));
        m.push(Item::action(SHUT_DOWN, "모두 끄고 종료"));
        m
    }

    fn clicked(&self, id: u32) -> After {
        match id {
            OPEN => client::open_window(),
            // 창이 업데이트 확인 화면을 띄움(창 쪽 규격은 PORTING.md 「창이 hsm 에 요구할 규격」)
            UPDATE => client::open_window(),
            AUTOSTART => eprintln!("자동 시작 바꾸기는 autostart 모듈(묶음 B)이 채움"),
            HIDE => return After::HideIcon,
            SHUT_DOWN => {
                if super::confirm("모두 끄기", "관리자와 모든 사이트를 끌까요?") {
                    server::request_shutdown();
                }
            }
            _ => {
                let actions = self.actions.lock().unwrap();
                let Some(act) = actions.get((id - FIRST_DYNAMIC) as usize) else { return After::Nothing };
                match act {
                    Act::Site(name, site) => {
                        let (name, site) = (*name, site.clone());
                        // 사이트를 켜는 일은 설치로 오래 걸릴 수 있어 메뉴를 막지 않게 따로 함
                        std::thread::spawn(move || {
                            let args = json!({"id": site});
                            if let Err(e) = manager::call(name, args.as_object().unwrap()) {
                                eprintln!("{e}");
                            }
                        });
                    }
                    Act::Browse(url) => super::open_url(url),
                    Act::StartApache => {
                        std::thread::spawn(|| manager::call("apache_control", json!({"action": "start"}).as_object().unwrap()));
                    }
                    Act::VsCode(_) | Act::Claude { .. } => eprintln!("편집기 열기는 editor 모듈(묶음 B)이 채움"),
                }
            }
        }
        After::Nothing
    }

    fn badge(&self) -> Badge {
        let data = list();
        let errors: Vec<&str> = data
            .get("sites")
            .and_then(Value::as_array)
            .map(|v| v.iter().filter(|s| text(s, "state") == "error").map(|s| text(s, "id")).collect())
            .unwrap_or_default();
        let tooltip = if errors.is_empty() { TITLE.to_string() } else { format!("{TITLE}\n문제 있음: {}", errors.join(", ")) };
        Badge { alert: !errors.is_empty(), tooltip }
    }
}
