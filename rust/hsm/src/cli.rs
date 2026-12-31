//! 명령줄 시작점. 인자가 없으면 관리 창을 엶. hsm/cli.py 대응.
//!
//! 도움말과 출력 글은 Python 판과 글자까지 같게 함.

use std::path::{Component, PathBuf};

use serde_json::{Map, Value};

use crate::util::{HsmError, Result};
use crate::{client, legacy, tools};

/// println 과 같으나, 받는 쪽(head, less)이 먼저 닫아도 오류로 끝나지 않음
macro_rules! say {
    ($($t:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}

fn help() -> String {
    let line = |t: &Value| {
        let need: Vec<String> = tools::required(t).iter().map(|r| if *r == "id" { "<이름>".to_string() } else { format!("{r}=…") }).collect();
        format!("mallang-site-manager {} {}\n    {}", t["name"].as_str().unwrap_or(""), need.join(" "), t["description"].as_str().unwrap_or(""))
    };
    let lines: Vec<String> = tools::all().iter().map(line).collect();
    let items: Vec<&str> = tools::properties(tools::get("update").expect("update 도구")).keys().skip(1).map(String::as_str).collect();
    format!(
        "mallang-site-manager
    관리 창을 엶(관리자가 꺼져 있으면 켬)
mallang-site-manager autostart on | off
    로그인할 때 자동 시작을 켬 | 끔
mallang-site-manager manager start | stop
    관리자를 켬 | 관리자와 모든 사이트를 끔
mallang-site-manager mcp
    Claude Code·Codex 가 연결하는 MCP 서버

사이트 명령(결과는 JSON)
{}

항목은 이름=값으로 씀. 예: mallang-site-manager add blog kind=static dir=. port=8080 lan=true
객체는 JSON 으로 씀.   예: mallang-site-manager update blog 'tls={{\"cert\":\"/경로/cert.pem\",\"key\":\"/경로/key.pem\"}}'
배열도 JSON 으로 씀.   예: mallang-site-manager cert_issue ca=/경로/ca.crt name=local dir=certs 'hosts=[\"localhost\",\"192.168.0.1~254\"]' site=blog
윈도우 PowerShell 5 는 JSON 의 큰따옴표를 지우므로 앞에 \\ 를 붙임. 예: 'hosts=[\\\"localhost\\\"]'
바꿀 수 있는 항목: {}",
        lines.join("\n"),
        items.join(", ")
    )
}

/// Python 의 os.path.abspath: 지금 폴더에 붙이고 . 과 .. 을 글자로만 정리함(링크를 따라가지 않음)
fn abspath(value: &str) -> String {
    let joined = std::env::current_dir().unwrap_or_default().join(value);
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            other => out.push(other),
        }
    }
    out.to_string_lossy().into_owned()
}

/// 이름=값 → 객체. 숫자·true·null·객체는 JSON 으로 읽고 나머지는 글자로 둠
fn parse(args: &[String], props: &Map<String, Value>) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    for (i, a) in args.iter().enumerate() {
        let Some((k, v)) = a.split_once('=') else {
            if i == 0 && props.contains_key("id") {
                out.insert("id".into(), Value::String(a.clone()));
                continue;
            }
            crate::bail!("알 수 없는 항목: {a}");
        };
        let Some(prop) = props.get(k) else { crate::bail!("알 수 없는 항목: {a}") };
        let value = if prop["type"] == "string" {
            Value::String(if k == "dir" { abspath(v) } else { v.to_string() })
        } else {
            serde_json::from_str(v).unwrap_or_else(|_| Value::String(v.to_string()))
        };
        out.insert(k.to_string(), value);
    }
    Ok(out)
}

fn site_command(name: &str, args: &[String]) -> Result<i32> {
    let tool = tools::get(name).expect("부르는 쪽이 이름을 확인함");
    let parsed = parse(args, tools::properties(tool))?;
    let missing: Vec<&str> = tools::required(tool).into_iter().filter(|r| !parsed.contains_key(*r)).collect();
    if !missing.is_empty() {
        crate::bail!("필요한 항목: {}", missing.join(", "));
    }
    let r = client::call(name, &parsed)?;
    if name == "logs" {
        say!("{}", r.get("text").and_then(Value::as_str).unwrap_or(""));
    } else {
        say!("{}", tools::py_pretty(&r));
    }
    if name == "php_extension" && r.get("job").is_some() {
        return follow_job();
    }
    Ok(i32::from(r.get("state").and_then(Value::as_str) == Some("error")))
}

/// 확장 설치가 끝날 때까지 기다리며 나온 글을 보여 줌
fn follow_job() -> Result<i32> {
    loop {
        let job = client::post("php_job", &Map::new())?;
        if job.get("running").and_then(Value::as_bool).unwrap_or(false) {
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        }
        say!("{}", job.get("log").and_then(Value::as_str).unwrap_or(""));
        return Ok(if job.get("ok").and_then(Value::as_bool).unwrap_or(false) { 0 } else { 1 });
    }
}

fn run(args: &[String]) -> Result<i32> {
    if let Some(first) = args.first()
        && tools::get(first).is_some()
    {
        return site_command(first, &args[1..]);
    }
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => client::spawn_window(&[])?,
        // 옛 트레이 자동 시작 등록이 부르던 길. 트레이는 이제 관리자에 있어 관리자만 켬
        ["--tray"] => client::start_up()?,
        ["run"] => {
            crate::autostart::remove_old_tray();
            crate::server::serve()?;
        }
        ["mcp"] => crate::mcp::serve(),
        [crate::update::SWAP, a, b] => crate::update::swap(a, b)?,
        // 창이 뜰 때 부름. 자료는 main 이 이미 옮겼음
        [MIGRATE] => {}
        [RELOCATE, pid] => return legacy::relocate_command(pid),
        [legacy::RELEASE] => legacy::release_command()?,
        ["manager", "start"] => {
            client::start_up()?;
            say!("관리자가 켜져 있음");
            if let Some(text) = crate::util::notice() {
                say!("{text}");
            }
        }
        ["manager", "stop"] => {
            client::shut_down()?;
            say!("관리자와 모든 사이트를 끔");
        }
        ["autostart", value @ ("on" | "off")] => {
            let on = *value == "on";
            crate::autostart::set_enabled(on)?;
            say!("{}", if on { "로그인할 때 자동으로 시작함" } else { "자동 시작을 끔. 관리자는 지금 켜져 있음" });
        }
        ["help" | "-h" | "--help"] => say!("{}", help()),
        _ => crate::bail!("알 수 없는 명령: {}\n\n{}", args.join(" "), help()),
    }
    Ok(0)
}

/// 창이 부르는 숨은 명령
const MIGRATE: &str = "__migrate";
const RELOCATE: &str = "__relocate";

pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // 관리자를 켤 수 있는 명령은 자료부터 옮김. mcp 는 열려 있는 동안 사이트를 끊지 않게 관리자가 뜰 때 맡김
    match args.first().map(String::as_str) {
        Some("mcp" | "help" | "-h" | "--help" | RELOCATE | crate::update::SWAP) => {}
        first => legacy::migrate(first == Some("run")),
    }
    // run(관리자)은 창에도 알림
    if args.first().is_none_or(|a| a != "run")
        && let Some(why) = crate::util::config_problem()
    {
        eprintln!("{why}");
    }
    match run(&args) {
        Ok(code) => code,
        Err(HsmError(e)) => {
            eprintln!("{e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_like_python() {
        let props = tools::properties(tools::get("update").unwrap());
        let args: Vec<String> = ["blog", "port=8080", "lan=true", "entry=app:main", "vars={\"A\":\"1\"}", "dataDir=data", "dir=/a/./b/../c"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let p = parse(&args, props).unwrap();
        // Windows 에서 /a/c 는 드라이브가 없어 지금 드라이브 기준 절대 경로가 됨(Python 의 os.path.abspath 와 같음)
        let dir = if cfg!(windows) { format!("{}\\a\\c", &std::env::current_dir().unwrap().to_string_lossy()[..2]) } else { "/a/c".into() };
        assert_eq!(Value::Object(p), serde_json::json!({"id": "blog", "port": 8080, "lan": true, "entry": "app:main", "vars": {"A": "1"}, "dataDir": "data", "dir": dir}));
        assert_eq!(parse(&["a".into(), "b".into()], props).unwrap_err().0, "알 수 없는 항목: b");
        assert_eq!(parse(&["x".into()], tools::properties(tools::get("certs").unwrap())).unwrap_err().0, "알 수 없는 항목: x");
        assert_eq!(parse(&["nope=1".into()], props).unwrap_err().0, "알 수 없는 항목: nope=1");
    }

    #[test]
    fn help_lists_every_tool() {
        let h = help();
        assert!(h.contains("mallang-site-manager list \n    등록된 사이트와 상태"));
        assert!(h.contains("mallang-site-manager add <이름> kind=… dir=…\n"));
        assert!(h.ends_with("바꿀 수 있는 항목: dir, port, lan, root, entry, dataDir, vars, reload, maxBodyMB, maxConcurrent, tls, ca"));
        assert!(std::path::Path::new(&abspath("x")).is_absolute());
    }
}
