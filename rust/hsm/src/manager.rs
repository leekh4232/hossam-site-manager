//! 사이트 목록을 들고 Caddy 와 앱을 그에 맞춰 돌리는 부분. 바깥에서는 call 만 부름. hsm/manager.py 대응.
//!
//! 지금은 server 가 부르는 입구(call, start, stop)만 있음. 채울 묶음: A (PORTING.md 「모듈 묶음」)
#![allow(dead_code)]

use serde_json::{Map, Value, json};

use crate::util::{HsmError, Result};

/// 명령 하나를 처리함. 이름과 인자는 tools.rs 와 HTTP 규격(PORTING.md)을 따름.
/// 사이트 명령은 여기서, 나머지는 각 모듈의 call 이 맡음. 모듈을 나눠 채우는 동안 이 함수를 고치지 않게 미리 이어 둠
pub fn call(name: &str, args: &Map<String, Value>) -> Result<Value> {
    if let Some(r) = site_call(name, args) {
        return r;
    }
    let modules: [fn(&str, &Map<String, Value>) -> Option<Result<Value>>; 7] = [
        crate::apache::call,
        crate::php::call,
        crate::detect::call,
        crate::editor::call,
        crate::autostart::call,
        crate::update::call,
        crate::mcp_setup::call,
    ];
    modules.iter().find_map(|f| f(name, args)).unwrap_or_else(|| Err(HsmError(format!("없는 명령: {name}"))))
}

/// 사이트 명령(list, get, add, update, remove, start, stop, restart, logs, share). 맡지 않는 이름이면 None
fn site_call(name: &str, args: &Map<String, Value>) -> Option<Result<Value>> {
    let _ = args;
    match name {
        "list" => Some(Ok(json!({"version": crate::VERSION, "sites": [], "apache": null}))),
        _ => None,
    }
}

/// 관리자를 켤 때 한 번 부름. sites.json 을 읽고 Caddy 와 앱을 띄움. 오래 걸릴 수 있어 별도 스레드에서 부름
pub fn start() {}

/// 모든 앱과 Caddy 를 끔
pub fn stop() {}
