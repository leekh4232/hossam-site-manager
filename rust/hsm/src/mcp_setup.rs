//! 이 컴퓨터의 Claude Code·Codex 를 찾아 hsm 의 MCP 서버(hsm mcp)를 사용자 범위에 등록함. hsm/mcp_setup.py 대응.
//!
//! 설정 파일은 직접 고치지 않고 각 클라이언트의 명령(claude mcp add, codex mcp add)으로 등록함.
//! 창 앱은 셸의 PATH 를 물려받지 않으므로(특히 맥) 로그인 셸의 PATH 와 흔한 설치 위치를 함께 살핌.

use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::editor::{env_path, which};
use crate::util::{self, Result, WIN};

const NAME: &str = "hsm";
const KEYS: [&str; 2] = ["claude", "codex"];
const MARK: &str = "__HSM_PATH__";

fn label(key: &str) -> &'static str {
    if key == "claude" { "Claude Code" } else { "Codex" }
}

pub struct Target {
    pub key: &'static str,
    /// 없으면 설치되어 있지 않음
    pub exe: Option<PathBuf>,
    /// 이미 등록된 명령(명령 + 인자). 없으면 None
    pub current: Option<Vec<String>>,
    /// 등록 상태를 읽지 못한 까닭
    pub error: String,
}

/// 등록할 명령. 설치한 앱 안의 hsm 이 아니면 None(개발 중인 빌드는 등록하지 않음)
pub fn server_command() -> Option<Vec<String>> {
    crate::client::bundled().then(|| crate::client::command(&["mcp"]))
}

/// claude·codex 의 위치를 .zshrc 등에서 PATH 에 넣는 경우가 많아 대화형 로그인 셸에서 PATH 를 읽음
fn login_shell_path() -> Vec<String> {
    if WIN {
        return Vec::new();
    }
    let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
    let (_, out) = util::run(&[&shell, "-ilc", &format!("printf \"{MARK}%s{MARK}\" \"$PATH\"")], None, &[], 8.0, None);
    let Some(start) = out.find(MARK) else { return Vec::new() };
    let rest = &out[start + MARK.len()..];
    let Some(end) = rest.find(MARK) else { return Vec::new() };
    rest[..end].split(':').map(str::to_string).collect()
}

fn common_dirs() -> Vec<PathBuf> {
    let home = util::home();
    if WIN {
        let mut dirs = Vec::new();
        if let Some(a) = std::env::var_os("APPDATA") {
            dirs.push(PathBuf::from(a).join("npm"));
        }
        if let Some(l) = std::env::var_os("LOCALAPPDATA") {
            let local = PathBuf::from(l);
            dirs.extend([local.join("Microsoft").join("WinGet").join("Links"), local.join("Programs").join("claude"), local.join("pnpm")]);
        }
        dirs.extend([home.join(".local").join("bin"), home.join(".bun").join("bin"), home.join("scoop").join("shims")]);
        return dirs;
    }
    let mut dirs = vec![
        home.join(".local/bin"),
        home.join(".claude/local"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
        home.join(".npm-global/bin"),
        home.join(".bun/bin"),
        home.join(".volta/bin"),
        home.join("Library/pnpm"),
    ];
    // Python 의 sorted(glob("*/bin"), reverse=True)
    let mut nvm: Vec<PathBuf> = std::fs::read_dir(home.join(".nvm/versions/node"))
        .map(|rd| rd.flatten().map(|e| e.path().join("bin")).filter(|p| p.exists()).collect())
        .unwrap_or_default();
    nvm.sort();
    nvm.reverse();
    dirs.extend(nvm);
    dirs
}

/// 찾을 폴더. 지금 PATH, 로그인 셸 PATH, 흔한 설치 위치 순서이며 겹치면 앞의 것만 남김
pub fn search_path(login: Option<Vec<String>>) -> Vec<String> {
    let login = login.unwrap_or_else(login_shell_path);
    let mut out: Vec<String> = Vec::new();
    for d in env_path().into_iter().chain(login).chain(common_dirs().into_iter().map(|p| p.to_string_lossy().into_owned())) {
        if !d.is_empty() && !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

fn join_path(path: &[String]) -> String {
    path.join(if WIN { ";" } else { ":" })
}

/// npm 으로 설치한 클라이언트는 node 를 PATH 에서 찾으므로 넓힌 PATH 를 넘김
fn tool_env(path: &[String]) -> Vec<(String, String)> {
    vec![("PATH".into(), join_path(path)), ("NO_COLOR".into(), "1".into())]
}

fn run_tool(cmd: &[String], path: &[String]) -> (i32, String) {
    let env = tool_env(path);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let cmd: Vec<&str> = cmd.iter().map(String::as_str).collect();
    util::run(&cmd, None, &env, 30.0, None)
}

fn claude_config() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(base) if !base.is_empty() => PathBuf::from(base).join(".claude.json"),
        _ => util::home().join(".claude.json"),
    }
}

fn command_of(s: &Value) -> Vec<String> {
    let first = s.get("command").and_then(Value::as_str).filter(|c| !c.is_empty()).or_else(|| s.get("url").and_then(Value::as_str)).unwrap_or("");
    let args = s.get("args").and_then(Value::as_array).cloned().unwrap_or_default();
    std::iter::once(first.to_string()).chain(args.iter().map(|a| a.as_str().map(str::to_string).unwrap_or_else(|| a.to_string()))).collect()
}

/// Claude Code 설정에 적힌 hsm 등록 원문
fn claude_entry() -> std::result::Result<Option<Value>, String> {
    let text = match std::fs::read_to_string(claude_config()) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let data: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(data.get("mcpServers").and_then(|m| m.get(NAME)).filter(|s| s.as_object().is_some_and(|o| !o.is_empty())).cloned())
}

/// 사용자 범위에 이미 등록된 hsm 의 명령. 읽기만 함
fn registered(t: &Target, path: &[String]) -> std::result::Result<Option<Vec<String>>, String> {
    if t.key == "claude" {
        // claude mcp get 은 서버를 띄워 확인하느라 느려서 설정 파일을 읽음
        return Ok(claude_entry()?.as_ref().map(command_of));
    }
    let exe = t.exe.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let (code, out) = run_tool(&[exe, "mcp".into(), "get".into(), NAME.into(), "--json".into()], path);
    if code != 0 {
        if out.contains("No MCP server") {
            return Ok(None);
        }
        return Err(first_line(&out));
    }
    let start = out.find('{').ok_or("substring not found")?;
    let v: Value = serde_json::from_str(&out[start..]).map_err(|e| e.to_string())?;
    let transport = v.get("transport").ok_or("'transport'")?;
    Ok(Some(command_of(transport)))
}

pub fn detect(login: Option<Vec<String>>) -> (Vec<Target>, Vec<String>) {
    let path = search_path(login);
    let targets = KEYS
        .iter()
        .map(|key| {
            let mut t = Target { key, exe: which(key, &path), current: None, error: String::new() };
            if t.exe.is_some() {
                match registered(&t, &path) {
                    Ok(c) => t.current = c,
                    Err(e) => t.error = if e.is_empty() { "Exception".into() } else { e },
                }
            }
            t
        })
        .collect();
    (targets, path)
}

/// 등록에 쓸 명령들. 경로에 빈칸이 있어도 깨지지 않게 셸을 거치지 않는 인자 배열로 넘김
pub fn add_commands(t: &Target, command: &[String], replace: bool) -> Vec<Vec<String>> {
    let exe = t.exe.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<String>>();
    if t.key == "claude" {
        let mut out = Vec::new();
        if replace {
            out.push(s(&[&exe, "mcp", "remove", "--scope", "user", NAME]));
        }
        out.push([s(&[&exe, "mcp", "add", "--scope", "user", NAME, "--"]), command.to_vec()].concat());
        return out;
    }
    // codex mcp add 는 같은 이름이 있으면 바꿔 씀
    vec![[s(&[&exe, "mcp", "add", NAME, "--"]), command.to_vec()].concat()]
}

pub fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("알 수 없는 오류").to_string()
}

/// 성공하면 빈 글, 실패하면 오류 원문 한 줄.
/// claude 는 옛 등록을 지운 뒤에야 새로 넣을 수 있어, 넣지 못하면 지운 등록을 원문대로 되돌림
pub fn register(t: &Target, command: &[String], path: &[String]) -> String {
    if t.current.as_deref() == Some(command) {
        return String::new();
    }
    let old = if t.key == "claude" { claude_entry().ok().flatten() } else { None };
    for (i, cmd) in add_commands(t, command, t.current.is_some()).iter().enumerate() {
        let (code, out) = run_tool(cmd, path);
        if code == 0 {
            continue;
        }
        let why = first_line(&out);
        let Some(old) = old.filter(|_| i > 0) else { return why };
        let back = [&cmd[0], "mcp", "add-json", "--scope", "user", NAME, &old.to_string()].map(str::to_string);
        return match run_tool(&back, path).0 {
            0 => format!("{why} (기존 등록은 그대로 둠)"),
            _ => format!("{why} (기존 등록도 지워짐. 이전 명령: {})", command_of(&old).join(" ")),
        };
    }
    String::new()
}

fn view(t: &Target) -> Value {
    json!({
        "key": t.key, "label": label(t.key),
        "exe": t.exe.as_ref().map(|p| p.to_string_lossy().into_owned()),
        "current": t.current, "error": t.error,
    })
}

/// 관리자 HTTP 의 명령 중 이 모듈이 맡는 것.
/// mcp_targets {} → {command, targets}, mcp_register {keys} → {errors: ["Claude Code: 오류 한 줄", …]}
pub fn call(name: &str, args: &Map<String, Value>) -> Option<Result<Value>> {
    match name {
        "mcp_targets" => {
            let (targets, _) = detect(None);
            Some(Ok(json!({"command": server_command(), "targets": targets.iter().map(view).collect::<Vec<_>>()})))
        }
        "mcp_register" => Some((|| {
            let Some(command) = server_command() else { crate::bail!("소스로 실행 중이라 등록하지 않습니다. 설치한 앱에서 등록해 주세요.") };
            let keys: Vec<&str> = args.get("keys").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let (targets, path) = detect(None);
            let mut errors = Vec::new();
            for t in targets.iter().filter(|t| keys.contains(&t.key)) {
                let why = if t.exe.is_none() { "설치되어 있지 않음".to_string() } else { register(t, &command, &path) };
                if !why.is_empty() {
                    errors.push(format!("{}: {why}", label(t.key)));
                }
            }
            Ok(json!({"errors": errors}))
        })()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 새 등록이 실패하면 지운 등록을 원문(env 포함)대로 되돌림(S31)
    #[cfg(unix)]
    #[test]
    fn failed_register_restores_old() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("hsm-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".claude.json"), r#"{"mcpServers":{"hsm":{"type":"stdio","command":"/old/hsm","args":["mcp"],"env":{"A":"1"}}}}"#).unwrap();
        let exe = dir.join("claude");
        std::fs::write(&exe, format!("#!/bin/sh\nprintf '%s|' \"$@\" >> '{0}/calls'\necho >> '{0}/calls'\n[ \"$2\" = add ] && {{ echo 네트워크 오류; exit 1; }}\nexit 0\n", dir.display())).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        // 이 시험만 이 환경 변수를 씀
        unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", &dir) };
        let t = Target { key: "claude", exe: Some(exe), current: Some(vec!["/old/hsm".into(), "mcp".into()]), error: String::new() };
        assert_eq!(register(&t, &["/new/hsm".into(), "mcp".into()], &["/usr/bin".into(), "/bin".into()]), "네트워크 오류 (기존 등록은 그대로 둠)");
        unsafe { std::env::remove_var("CLAUDE_CONFIG_DIR") };
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
        assert!(calls.ends_with("mcp|add-json|--scope|user|hsm|{\"type\":\"stdio\",\"command\":\"/old/hsm\",\"args\":[\"mcp\"],\"env\":{\"A\":\"1\"}}|\n"), "{calls}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_commands_keep_spaced_path_as_one_argument() {
        let cmd = vec!["/Applications/Hossam Site Manager.app/Contents/MacOS/hsm".to_string(), "mcp".to_string()];
        let claude = Target { key: "claude", exe: Some("/bin/claude".into()), current: Some(vec![]), error: String::new() };
        let got = add_commands(&claude, &cmd, true);
        assert_eq!(got[0], ["/bin/claude", "mcp", "remove", "--scope", "user", "hsm"]);
        assert_eq!(got[1][6..], ["--", "/Applications/Hossam Site Manager.app/Contents/MacOS/hsm", "mcp"]);
        let codex = Target { key: "codex", exe: Some("/bin/codex".into()), current: None, error: String::new() };
        assert_eq!(add_commands(&codex, &cmd, false), [["/bin/codex", "mcp", "add", "hsm", "--", &cmd[0], "mcp"]]);
        assert_eq!(first_line("\n  첫 줄 \n둘"), "첫 줄");
        assert_eq!(first_line(""), "알 수 없는 오류");
    }

    #[test]
    fn search_path_keeps_order_and_drops_duplicates() {
        let p = search_path(Some(vec!["/login/bin".into(), "/login/bin".into(), String::new()]));
        assert_eq!(p.iter().filter(|d| *d == "/login/bin").count(), 1);
        assert!(!p.contains(&String::new()));
        // 지금 PATH 가 먼저, 흔한 설치 위치는 뒤
        let first = env_path().into_iter().find(|d| !d.is_empty());
        assert_eq!(p.first(), first.as_ref());
    }
}
