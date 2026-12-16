//! 사이트 폴더를 VS Code 나 터미널의 Claude Code 로 엶. hsm/editor.py 대응.
//!
//! 아직 빈 뼈대. 채울 묶음: B (PORTING.md 「모듈 묶음」)
#![allow(dead_code)]

use serde_json::{Map, Value};

/// 관리자 HTTP 의 명령 중 이 모듈이 맡는 것. 맡지 않는 이름이면 None(manager::call 이 다음 모듈에 물음).
/// 이름과 인자·답은 PORTING.md 「관리자 HTTP 규격」을 따름
pub fn call(name: &str, args: &Map<String, Value>) -> Option<crate::util::Result<Value>> {
    let _ = (name, args);
    None
}
