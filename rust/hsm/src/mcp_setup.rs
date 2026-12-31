//! 이 컴퓨터의 Claude Code·Codex 를 찾아 hsm 의 MCP 서버(hsm mcp)를 사용자 범위에 등록함. hsm/mcp_setup.py 대응.
//!
//! 설정 파일은 직접 고치지 않고 각 클라이언트의 명령(claude mcp add, codex mcp add)으로 등록함.
//! 창 앱은 셸의 PATH 를 물려받지 않으므로(특히 맥) 로그인 셸의 PATH 와 흔한 설치 위치를 함께 살핌.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::editor::{env_path, which};
use crate::util::{self, HsmError, Result, WIN};

const NAME: &str = util::NAME;
/// 0.12.5 까지의 등록 이름
const OLD: &str = "hsm";
const KEYS: [&str; 2] = ["claude", "codex"];
const MARK: &str = "__HSM_PATH__";

fn label(key: &str) -> &'static str {
    if key == "claude" { "Claude Code" } else { "Codex" }
}

pub struct Target {
    pub key: &'static str,
    /// 기본 자리가 아닌 설정 폴더(CLAUDE_CONFIG_DIR, CODEX_HOME)
    pub home: Option<PathBuf>,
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

impl Target {
    fn run(&self, args: &[&str], path: &[String]) -> (i32, String) {
        let exe = self.exe.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let cmd: Vec<String> = std::iter::once(exe.as_str()).chain(args.iter().copied()).map(str::to_string).collect();
        self.run_tool(&cmd, path)
    }

    fn run_tool(&self, cmd: &[String], path: &[String]) -> (i32, String) {
        let mut env = tool_env(path);
        if let Some(home) = &self.home {
            env.push((if self.key == "claude" { "CLAUDE_CONFIG_DIR" } else { "CODEX_HOME" }.into(), home.to_string_lossy().into_owned()));
        }
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let cmd: Vec<&str> = cmd.iter().map(String::as_str).collect();
        util::run(&cmd, None, &env, 30.0, None)
    }
}

fn claude_config(home: Option<&Path>) -> PathBuf {
    match home.map(|h| h.as_os_str().to_owned()).or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR")) {
        Some(base) if !base.is_empty() => PathBuf::from(base).join(".claude.json"),
        _ => util::home().join(".claude.json"),
    }
}

/// Codex 의 설정에 옛 이름이 있는지. 등록하지 않은 컴퓨터에서 codex 를 부르지 않게 먼저 봄
fn codex_mentions_old(home: Option<&Path>) -> bool {
    let base = home.map(Path::to_path_buf).or_else(|| std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)).unwrap_or_else(|| util::home().join(".codex"));
    std::fs::read_to_string(base.join("config.toml")).is_ok_and(|t| t.contains(OLD))
}

fn command_of(s: &Value) -> Vec<String> {
    let first = s.get("command").and_then(Value::as_str).filter(|c| !c.is_empty()).or_else(|| s.get("url").and_then(Value::as_str)).unwrap_or("");
    let args = s.get("args").and_then(Value::as_array).cloned().unwrap_or_default();
    std::iter::once(first.to_string()).chain(args.iter().map(|a| a.as_str().map(str::to_string).unwrap_or_else(|| a.to_string()))).collect()
}

/// Claude Code 설정에 name 으로 적힌 등록 원문
fn claude_entry(home: Option<&Path>, name: &str) -> std::result::Result<Option<Value>, String> {
    let text = match std::fs::read_to_string(claude_config(home)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let data: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(data.get("mcpServers").and_then(|m| m.get(name)).filter(|s| s.as_object().is_some_and(|o| !o.is_empty())).cloned())
}

/// 사용자 범위에 name 으로 등록된 원문(command, args, env). 읽기만 함
fn entry(t: &Target, name: &str, path: &[String]) -> std::result::Result<Option<Value>, String> {
    if t.key == "claude" {
        // claude mcp get 은 서버를 띄워 확인하느라 느려서 설정 파일을 읽음
        return claude_entry(t.home.as_deref(), name);
    }
    let (code, out) = t.run(&["mcp", "get", name, "--json"], path);
    if code != 0 {
        if out.contains("No MCP server") {
            return Ok(None);
        }
        return Err(first_line(&out));
    }
    let start = out.find('{').ok_or("substring not found")?;
    let v: Value = serde_json::from_str(&out[start..]).map_err(|e| e.to_string())?;
    Ok(Some(v.get("transport").ok_or("'transport'")?.clone()))
}

/// Orca 가 계정마다 따로 두는 설정 폴더
fn orca_homes(key: &str) -> Vec<PathBuf> {
    let (accounts, file) = if key == "claude" { ("claude-profiles", ".claude.json") } else { ("codex-accounts", "config.toml") };
    let dir = util::default_data_dir().with_file_name("orca").join(accounts);
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path().join("home")).filter(|h| h.join(file).exists()).collect()
}

/// 옛 이름의 등록을 지금 이름으로 옮김. 새 등록이 설정에 들어간 것을 본 뒤에 옛것을 지움
pub fn move_old(command: &[String]) -> Result<()> {
    let path = search_path(None);
    let mut errors = Vec::new();
    for key in KEYS {
        let Some(exe) = which(key, &path) else { continue };
        for home in std::iter::once(None).chain(orca_homes(key).into_iter().map(Some)) {
            let t = Target { key, home, exe: Some(exe.clone()), current: None, error: String::new() };
            if let Err(e) = move_one(&t, command, &path) {
                errors.push(format!("{}: {e}", label(key)));
            }
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(HsmError(errors.join("\n"))) }
}

fn move_one(t: &Target, command: &[String], path: &[String]) -> std::result::Result<(), String> {
    if t.key == "codex" && !codex_mentions_old(t.home.as_deref()) {
        return Ok(());
    }
    let Some(mut old) = entry(t, OLD, path)? else { return Ok(()) };
    // 같은 이름을 다른 프로그램이 쓰고 있으면 두고 감
    if !command_of(&old)[0].contains(crate::legacy::OLD_BUNDLE) {
        return Ok(());
    }
    let same = || entry(t, NAME, path).map(|e| e.as_ref().map(command_of).as_deref() == Some(command));
    if !same()? {
        let (code, out) = if t.key == "claude" {
            old["command"] = json!(command[0]);
            old["args"] = json!(command[1..]);
            t.run(&["mcp", "add-json", "--scope", "user", NAME, &old.to_string()], path)
        } else {
            let env: Vec<String> = old["env"].as_object().into_iter().flatten().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or(""))).collect();
            let mut args = vec!["mcp", "add", NAME];
            args.extend(env.iter().flat_map(|e| ["--env", e]));
            args.push("--");
            args.extend(command.iter().map(String::as_str));
            t.run(&args, path)
        };
        if code != 0 || !same()? {
            return Err(first_line(&out));
        }
    }
    let remove: &[&str] = if t.key == "claude" { &["mcp", "remove", "--scope", "user", OLD] } else { &["mcp", "remove", OLD] };
    let (code, out) = t.run(remove, path);
    if code == 0 { Ok(()) } else { Err(first_line(&out)) }
}

pub fn detect(login: Option<Vec<String>>) -> (Vec<Target>, Vec<String>) {
    let path = search_path(login);
    let targets = KEYS
        .iter()
        .map(|key| {
            let mut t = Target { key, home: None, exe: which(key, &path), current: None, error: String::new() };
            if t.exe.is_some() {
                match entry(&t, NAME, &path) {
                    Ok(e) => t.current = e.as_ref().map(command_of),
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
    let old = if t.key == "claude" { claude_entry(t.home.as_deref(), NAME).ok().flatten() } else { None };
    for (i, cmd) in add_commands(t, command, t.current.is_some()).iter().enumerate() {
        let (code, out) = t.run_tool(cmd, path);
        if code == 0 {
            continue;
        }
        let why = first_line(&out);
        let Some(old) = old.filter(|_| i > 0) else { return why };
        let back = [&cmd[0], "mcp", "add-json", "--scope", "user", NAME, &old.to_string()].map(str::to_string);
        return match t.run_tool(&back, path).0 {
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
        std::fs::write(dir.join(".claude.json"), r#"{"mcpServers":{"mallang-site-manager":{"type":"stdio","command":"/old/hsm","args":["mcp"],"env":{"A":"1"}}}}"#).unwrap();
        let exe = dir.join("claude");
        std::fs::write(&exe, format!("#!/bin/sh\nprintf '%s|' \"$@\" >> '{0}/calls'\necho >> '{0}/calls'\n[ \"$2\" = add ] && {{ echo 네트워크 오류; exit 1; }}\nexit 0\n", dir.display())).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        // 이 시험만 이 환경 변수를 씀
        unsafe { std::env::set_var("CLAUDE_CONFIG_DIR", &dir) };
        let t = Target { key: "claude", home: None, exe: Some(exe), current: Some(vec!["/old/hsm".into(), "mcp".into()]), error: String::new() };
        assert_eq!(register(&t, &["/new/hsm".into(), "mcp".into()], &["/usr/bin".into(), "/bin".into()]), "네트워크 오류 (기존 등록은 그대로 둠)");
        unsafe { std::env::remove_var("CLAUDE_CONFIG_DIR") };
        let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
        assert!(calls.ends_with("mcp|add-json|--scope|user|mallang-site-manager|{\"type\":\"stdio\",\"command\":\"/old/hsm\",\"args\":[\"mcp\"],\"env\":{\"A\":\"1\"}}|\n"), "{calls}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_commands_keep_spaced_path_as_one_argument() {
        let cmd = vec!["/Applications/My Apps/mallang-site-manager".to_string(), "mcp".to_string()];
        let claude = Target { key: "claude", home: None, exe: Some("/bin/claude".into()), current: Some(vec![]), error: String::new() };
        let got = add_commands(&claude, &cmd, true);
        assert_eq!(got[0], ["/bin/claude", "mcp", "remove", "--scope", "user", NAME]);
        assert_eq!(got[1][6..], ["--", "/Applications/My Apps/mallang-site-manager", "mcp"]);
        let codex = Target { key: "codex", home: None, exe: Some("/bin/codex".into()), current: None, error: String::new() };
        assert_eq!(add_commands(&codex, &cmd, false), [["/bin/codex", "mcp", "add", NAME, "--", &cmd[0], "mcp"]]);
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
