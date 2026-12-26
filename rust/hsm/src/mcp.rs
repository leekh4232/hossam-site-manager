//! Claude Code·Codex 가 표준 입출력으로 부르는 MCP 서버. 한 줄에 JSON-RPC 메시지 하나. hsm/mcp.py 대응.
//!
//! 답의 글은 Python 판과 글자까지 같게 씀(json.dumps(ensure_ascii=False) 꼴).

use std::io::{BufRead, Write};

use serde_json::{Map, Value, json};

use crate::util::Result;
use crate::{client, tools};

const INSTRUCTIONS: &str = "이 컴퓨터에서 정적·Flask·Express·Hono·PHP 사이트를 띄우고, 사용자가 설치한 Apache 의 설정과 가상 호스트, PHP 확장, HTTPS 인증서(CA 만들기, 발급, 사이트 적용, 신뢰 등록)를 관리함. 개인 개발·시험용임. 먼저 list 로 상태를 보고, error 면 logs 로 까닭을 확인함";

fn use_tool(name: &str, args: &Map<String, Value>) -> Result<String> {
    let Some(tool) = tools::get(name) else { crate::bail!("없는 도구: {name}") };
    let props = tools::properties(tool);
    let mut unknown: Vec<&str> = args.keys().filter(|k| !props.contains_key(*k)).map(String::as_str).collect();
    if !unknown.is_empty() {
        unknown.sort();
        crate::bail!("받지 않는 항목: {}", unknown.join(", "));
    }
    let r = client::call(name, args)?;
    if name == "logs" {
        let text = r.get("text").and_then(Value::as_str).unwrap_or("");
        return Ok(if text.is_empty() { "(로그 없음)".into() } else { text.into() });
    }
    Ok(tools::py_pretty(&r))
}

fn object(v: Option<&Value>) -> Map<String, Value> {
    // Python 의 `x or {}`: 없거나 null 이면 빈 객체
    v.and_then(Value::as_object).cloned().unwrap_or_default()
}

fn answer(method: &str, params: &Map<String, Value>) -> Option<Value> {
    match method {
        "initialize" => Some(json!({
            "protocolVersion": params.get("protocolVersion").cloned().unwrap_or_else(|| json!("2025-06-18")),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "hossam-site-manager", "version": crate::VERSION},
            "instructions": INSTRUCTIONS,
        })),
        "ping" => Some(json!({})),
        "tools/list" => Some(json!({"tools": tools::all()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            Some(match use_tool(name, &object(params.get("arguments"))) {
                Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
                Err(e) => json!({"isError": true, "content": [{"type": "text", "text": e.0}]}),
            })
        }
        _ => None,
    }
}

/// 한 줄을 받아 답할 줄을 돌려줌. 알림(id 없음)이면 None
fn handle(line: &str) -> Option<String> {
    let mut out = Map::new();
    out.insert("jsonrpc".into(), json!("2.0"));
    out.insert("id".into(), Value::Null);
    match serde_json::from_str::<Value>(line) {
        Err(_) => {
            out.insert("error".into(), json!({"code": -32700, "message": "JSON 이 아님"}));
        }
        Ok(Value::Object(m)) => {
            let id = m.get("id")?.clone();
            out.insert("id".into(), id);
            let method = m.get("method").and_then(Value::as_str).unwrap_or("");
            match answer(method, &object(m.get("params"))) {
                Some(result) => out.insert("result".into(), result),
                None => {
                    let shown = match m.get("method") {
                        Some(Value::String(s)) => s.clone(),
                        None => "None".into(),
                        Some(other) => other.to_string(),
                    };
                    out.insert("error".into(), json!({"code": -32601, "message": format!("없는 메서드: {shown}")}))
                }
            };
        }
        Ok(_) => return None,
    }
    Some(tools::py_compact(&Value::Object(out)))
}

/// 사용자가 운영체제의 창에 답할 때까지 기다리는 요청인지
fn waits_for_user(line: &str) -> bool {
    serde_json::from_str::<Value>(line).is_ok_and(|m| m["method"] == "tools/call" && m["params"]["name"] == "ca_trust")
}

fn reply(line: &str) {
    if let Some(text) = handle(line) {
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{text}");
        let _ = stdout.flush();
    }
}

pub fn serve() {
    // 요청은 온 차례대로 처리함. 사용자를 기다리는 것만 따로 돌려 그동안 다른 도구를 막지 않음
    std::thread::scope(|s| {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if waits_for_user(&line) {
                s.spawn(move || reply(&line));
            } else {
                reply(&line);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_like_python() {
        assert_eq!(handle("{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}"), None);
        assert_eq!(handle("nope").unwrap(), r#"{"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "JSON 이 아님"}}"#);
        assert_eq!(handle(r#"{"id":1,"method":"x"}"#).unwrap(), r#"{"jsonrpc": "2.0", "id": 1, "error": {"code": -32601, "message": "없는 메서드: x"}}"#);
        assert_eq!(handle(r#"{"id":2,"method":"ping"}"#).unwrap(), r#"{"jsonrpc": "2.0", "id": 2, "result": {}}"#);
        let bad = handle(r#"{"id":3,"method":"tools/call","params":{"name":"list","arguments":{"b":1,"a":2}}}"#).unwrap();
        assert!(bad.contains(r#""isError": true"#) && bad.contains("받지 않는 항목: a, b"), "{bad}");
    }
}
