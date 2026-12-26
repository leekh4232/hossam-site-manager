//! 사이트 설정의 항목과 검사. hsm/sites.py 대응.
//!
//! 사이트 하나는 sites.json 의 객체 하나이며 Python 판이 쓴 파일을 그대로 읽고 씀.
//! 모르는 항목은 `extra` 에 담아 두었다가 그대로 다시 씀(이후 버전이 더한 항목을 지우지 않게).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::tls::{check_tls, read_ca};
use crate::util::{HsmError, Result};

/// 환경 변수. sites.json 에 적힌 차례를 지킴(Apache 의 SetEnv 줄 차례와 get 답의 vars 차례가 Python 판과 같아야 함)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Vars(pub Vec<(String, String)>);

impl Vars {
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.iter().map(|(k, _)| k)
    }
}

impl<'a> IntoIterator for &'a Vars {
    type Item = &'a (String, String);
    type IntoIter = std::slice::Iter<'a, (String, String)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl IntoIterator for Vars {
    type Item = (String, String);
    type IntoIter = std::vec::IntoIter<(String, String)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl Serialize for Vars {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = ser.serialize_map(Some(self.0.len()))?;
        for (k, v) in &self.0 {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

impl<'de> Deserialize<'de> for Vars {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        // 같은 이름이 두 번 오면 Python 의 dict 처럼 뒤의 값이 앞 자리에 들어감
        let m = Map::<String, Value>::deserialize(de)?;
        m.into_iter()
            .map(|(k, v)| match v {
                Value::String(t) => Ok((k, t)),
                other => Err(serde::de::Error::custom(format!("vars 의 값은 글자여야 함: {k}={other}"))),
            })
            .collect::<std::result::Result<Vec<_>, _>>()
            .map(Vars)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Static,
    Flask,
    Express,
    Hono,
    Php,
}

/// 목록(list)이 알려 주는 사이트 상태
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Stopped,
    Installing,
    Starting,
    Running,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Auth {
    pub user: String,
    /// bcrypt 해시(Caddy 의 hash-password 가 만든 것)
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tls {
    pub cert: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ca {
    pub cert: String,
    pub port: u16,
}

/// sites.json 의 사이트 하나. 항목 이름은 JSON 그대로(camelCase)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Site {
    pub id: String,
    pub kind: Kind,
    /// 사이트 폴더의 절대 경로
    pub dir: String,
    pub port: u16,
    pub stopped: bool,
    /// true 면 같은 네트워크의 다른 기기도 접속함(0.0.0.0)
    #[serde(default)]
    pub lan: bool,
    #[serde(rename = "maxBodyMB", default = "default_max_body")]
    pub max_body_mb: u64,
    /// static·php: dir 안의 공개 폴더
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// flask 는 모듈:속성, express 는 dir 안의 js 파일, hono 는 js 나 ts 파일
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// 앱이 파일을 저장할 dir 안의 폴더. DATA_DIR 로 넘김
    #[serde(rename = "dataDir", default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
    /// 앱에 넘길 환경 변수
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vars: Option<Vars>,
    /// true 면 코드 파일이 바뀔 때 앱을 다시 시작함(flask·express·hono)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload: Option<bool>,
    #[serde(rename = "maxConcurrent", default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<Auth>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca: Option<Ca>,
    /// 앱이나 Apache 가 실제로 듣는 포트. 관리자가 정함
    #[serde(rename = "innerPort", default, skip_serializing_if = "Option::is_none")]
    pub inner_port: Option<u16>,
    /// 이 판이 모르는 항목. 그대로 보존함
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn default_max_body() -> u64 {
    5
}

/// 창·명령·AI 가 바꿀 수 있는 항목
pub const EDITABLE: &[&str] =
    &["dir", "port", "lan", "maxBodyMB", "root", "entry", "dataDir", "vars", "reload", "maxConcurrent", "auth", "tls", "ca"];

impl Site {
    pub fn is_static(&self) -> bool {
        self.kind == Kind::Static
    }

    /// 관리자가 직접 띄우는 프로그램이 있음. PHP 는 사용자의 Apache 가 엶
    pub fn has_app(&self) -> bool {
        matches!(self.kind, Kind::Flask | Kind::Express | Kind::Hono)
    }

    /// dir 과 root 를 합친 공개 폴더(Python 의 os.path.normpath 처럼 . 과 .. 를 정리함)
    pub fn site_root(&self) -> PathBuf {
        normpath(&Path::new(&self.dir).join(self.root.as_deref().unwrap_or(".")))
    }

    /// JSON 객체로(sites.json 에 쓰는 꼴)
    pub fn to_map(&self) -> Map<String, Value> {
        match serde_json::to_value(self) {
            Ok(Value::Object(m)) => m,
            _ => Map::new(),
        }
    }

    /// check_site 를 통과한 객체만 넘김. 형이 맞지 않으면 오류
    pub fn from_map(m: Map<String, Value>) -> Result<Site> {
        serde_json::from_value(Value::Object(m)).map_err(|e| HsmError(format!("사이트 설정을 읽지 못함: {e}")))
    }

    /// 바깥에 여는 포트(사이트 포트, CA 내려받기 포트)
    pub fn outer_ports(&self) -> Vec<u16> {
        let mut v = vec![self.port];
        v.extend(self.ca.as_ref().map(|c| c.port));
        v
    }

    /// 이 사이트가 쓰는 모든 포트
    pub fn ports(&self) -> Vec<u16> {
        let mut v = self.outer_ports();
        v.extend(self.inner_port);
        v
    }
}

/// Python 의 os.path.normpath: 빈 칸·. 을 지우고 .. 는 앞 이름과 함께 지움(파일 시스템은 보지 않음)
pub fn normpath(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut out: Vec<Component> = Vec::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.last() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(c),
            },
            _ => out.push(c),
        }
    }
    if out.is_empty() {
        return PathBuf::from(".");
    }
    out.iter().collect()
}

/// Python 의 \w(유니코드)
fn word(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// re.A 를 준 \w(ASCII 만)
fn ascii_word(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

fn is_int(v: Option<&Value>, low: i64, high: i64) -> bool {
    // JSON 의 정수만(true·5.0 은 아님). Python 의 type(v) is int
    v.and_then(Value::as_i64).is_some_and(|n| (low..=high).contains(&n)) && v.is_some_and(|v| v.is_i64() || v.is_u64())
}

/// 사이트 폴더 안의 상대 경로
fn inside(v: Option<&Value>) -> bool {
    let Some(rel) = v.and_then(Value::as_str) else { return false };
    let drive = rel.len() >= 2 && rel.as_bytes()[1] == b':' && rel.as_bytes()[0].is_ascii_alphabetic();
    !Path::new(rel).is_absolute() && !rel.starts_with('/') && !rel.starts_with('\\') && !drive && !rel.split(['\\', '/']).any(|p| p == "..")
}

fn abs(v: Option<&Value>) -> bool {
    v.and_then(Value::as_str).is_some_and(|p| Path::new(p).is_absolute())
}

fn text<'a>(m: &'a Map<String, Value>, k: &str) -> &'a str {
    m.get(k).and_then(Value::as_str).unwrap_or("")
}

/// 앱에 넘기는 이름이라 vars 로 덮을 수 없음
fn reserved(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    ["PORT", "HOST", "APP_ENV", "SITE_ID", "SITE_UNIT", "SECRETS_DIR", "DATA_DIR", "NODE_ENV"].contains(&up.as_str()) || up.starts_with("HSM_")
}

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    (2..=32).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b[1..].iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// 모듈:속성, 예: wsgi:app. [A-Za-z_][\w.]*:[A-Za-z_]\w*
fn valid_flask_entry(e: &str) -> bool {
    let Some((module, attr)) = e.split_once(':') else { return false };
    let first = |s: &str| s.chars().next().is_some_and(|c| c == '_' || c.is_ascii_alphabetic());
    first(module) && module.chars().all(|c| word(c) || c == '.') && first(attr) && attr.chars().all(word)
}

/// .js·.mjs·.cjs(ts 면 .ts 도)와, express-generator 의 bin/www 처럼 확장자가 없는 파일.
/// 셸을 거치지 않고 넘기므로 파일 이름에 빈칸이나 괄호가 있어도 됨
pub fn valid_js_entry(e: &str, ts: bool) -> bool {
    let name = e.rsplit('/').next().unwrap_or("");
    let ok_ext = match name.rsplit_once('.') {
        Some((stem, ext)) => !stem.is_empty() && (["js", "mjs", "cjs"].contains(&ext) || (ts && ext == "ts")),
        None => !name.is_empty(),
    };
    ok_ext && e.chars().next().is_some_and(|c| word(c) || c == '@') && !e.chars().any(char::is_control)
}

/// 사이트 설정 검사. 문구는 Python 판과 글자까지 같음
pub fn check_site(s: &Map<String, Value>) -> Result<()> {
    fn must(ok: bool, message: impl Into<String>) -> Result<()> {
        if ok { Ok(()) } else { Err(HsmError(message.into())) }
    }
    let id = s.get("id").and_then(Value::as_str);
    must(id.is_some_and(valid_id), "이름은 영문 소문자·숫자·- 로 2~32자")?;
    let kind = text(s, "kind");
    must(["static", "flask", "express", "hono", "php"].contains(&kind), "종류는 static, flask, express, hono, php 중 하나")?;
    let dir_shown = match s.get("dir") {
        Some(Value::String(d)) => d.clone(),
        Some(Value::Null) | None => "None".into(),
        Some(v) => v.to_string(),
    };
    must(abs(s.get("dir")) && Path::new(text(s, "dir")).is_dir(), format!("사이트 폴더가 없음(절대 경로로 적음): {dir_shown}"))?;
    must(is_int(s.get("port"), 1024, 65535), "포트는 1024~65535")?;
    must(s.get("lan").is_some_and(Value::is_boolean), "lan 은 true 또는 false")?;
    must(is_int(s.get("maxBodyMB"), 1, 1_000_000_000), "요청 크기 제한은 1 이상의 정수(MB)")?;
    let has_app = matches!(kind, "flask" | "express" | "hono");
    let dir = text(s, "dir");
    if !has_app {
        must(inside(s.get("root")), "공개 폴더는 사이트 폴더 안의 상대 경로")?;
        let root = normpath(&Path::new(dir).join(text(s, "root")));
        must(root.is_dir(), format!("공개 폴더가 없음: {}", root.display()))?;
    } else {
        let entry = s.get("entry").and_then(Value::as_str);
        if kind == "flask" {
            must(entry.is_some_and(valid_flask_entry), "진입점은 모듈:속성 형식, 예: wsgi:app")?;
        } else {
            let hono = kind == "hono";
            let hint = if hono { "진입점은 사이트 폴더 안의 js 나 ts 파일, 예: dist/index.js" } else { "진입점은 사이트 폴더 안의 js 파일, 예: server.js" };
            must(inside(s.get("entry")) && entry.is_some_and(|e| valid_js_entry(e, hono)), hint)?;
            let file = Path::new(dir).join(entry.unwrap_or(""));
            must(file.is_file(), format!("진입점 파일이 없음: {}", file.display()))?;
        }
        must(s.get("reload").is_none_or(Value::is_boolean), "reload 는 true 또는 false")?;
        must(!s.contains_key("dataDir") || inside(s.get("dataDir")), "데이터 폴더는 사이트 폴더 안의 상대 경로")?;
    }
    if kind != "static" {
        must(is_int(s.get("maxConcurrent"), 1, 1_000_000_000), "동시 요청 제한은 1 이상의 정수")?;
        if let Some(Value::Object(vars)) = s.get("vars") {
            for (k, v) in vars {
                let name_ok = k.chars().next().is_some_and(|c| c == '_' || c.is_ascii_alphabetic()) && k.chars().all(ascii_word);
                must(name_ok && !reserved(k), format!("환경 변수로 쓸 수 없는 이름: {k}"))?;
                must(v.as_str().is_some_and(|t| !t.contains(['\0', '\r', '\n'])), format!("환경 변수 값은 줄바꿈 없는 글자: {k}"))?;
            }
        }
    }
    // Python 의 참·거짓: 없음·null·빈 객체는 거짓
    let truthy = |v: Option<&Value>| match v {
        None | Some(Value::Null) => false,
        Some(Value::Object(m)) => !m.is_empty(),
        Some(Value::String(t)) => !t.is_empty(),
        Some(Value::Bool(b)) => *b,
        Some(_) => true,
    };
    let (tls, ca) = (s.get("tls"), s.get("ca"));
    must(truthy(tls) || !truthy(ca), "CA 공유는 HTTPS 를 켠 사이트에만 씀")?;
    if truthy(tls) {
        let t = tls.and_then(Value::as_object);
        must(t.is_some_and(|t| abs(t.get("cert")) && abs(t.get("key"))), "인증서와 키는 절대 경로")?;
        let t = t.unwrap();
        check_tls(text(t, "cert"), text(t, "key"))?;
    }
    if truthy(ca) {
        let c = ca.and_then(Value::as_object);
        let port = s.get("port").and_then(Value::as_i64);
        must(
            c.is_some_and(|c| is_int(c.get("port"), 1024, 65535) && c.get("port").and_then(Value::as_i64) != port),
            "CA 공유 포트는 사이트 포트와 다른 1024~65535",
        )?;
        let c = c.unwrap();
        must(abs(c.get("cert")), "CA 인증서는 절대 경로")?;
        let t = tls.and_then(Value::as_object).unwrap();
        read_ca(text(c, "cert"), text(t, "cert"), text(t, "key"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_unknown_fields_and_reads_python_file() {
        let text = r#"{"lan": false, "maxBodyMB": 5, "root": "public", "id": "web", "kind": "static", "stopped": false,
            "dir": "/sites/web", "port": 8080, "future": {"x": 1}}"#;
        let s: Site = serde_json::from_str(text).unwrap();
        assert_eq!(s.kind, Kind::Static);
        assert_eq!(s.outer_ports(), vec![8080]);
        let back = serde_json::to_value(&s).unwrap();
        assert_eq!(back["future"]["x"], 1);
        assert_eq!(back["maxBodyMB"], 5);
        assert!(back.get("innerPort").is_none());
    }

    #[test]
    fn name_and_entry_rules() {
        assert!(valid_id("web") && valid_id("a-1") && !valid_id("../x") && !valid_id("A1") && !valid_id("x"));
        assert!(valid_flask_entry("wsgi:app") && valid_flask_entry("pkg.mod:create") && !valid_flask_entry("wsgi") && !valid_flask_entry("1:a"));
        assert!(valid_js_entry("server.js", false) && valid_js_entry("src/app.mjs", false) && !valid_js_entry("server.ts", false) && !valid_js_entry(".js", false));
        assert!(valid_js_entry("my server (1).js", false) && valid_js_entry("bin/www", false) && !valid_js_entry("bin/", false) && !valid_js_entry("a\n.js", false) && !valid_js_entry("-e.js", false));
        assert!(valid_js_entry("dist/index.js", true) && valid_js_entry("src/index.ts", true) && !valid_js_entry("src/index.tsx", true) && !valid_js_entry(".ts", true));
        assert!(inside(Some(&Value::from("public"))) && !inside(Some(&Value::from("../x"))) && !inside(Some(&Value::from("/abs"))));
        assert!(reserved("port") && reserved("HSM_X") && !reserved("GREETING"));
        assert_eq!(normpath(Path::new("/a/b/../c/./d")), PathBuf::from("/a/c/d"));
    }

    #[test]
    fn checks_in_python_order() {
        let mut m = serde_json::json!({"id": "../x", "kind": "static"}).as_object().unwrap().clone();
        assert_eq!(check_site(&m).unwrap_err().0, "이름은 영문 소문자·숫자·- 로 2~32자");
        m.insert("id".into(), "web".into());
        m.insert("kind".into(), "ruby".into());
        assert_eq!(check_site(&m).unwrap_err().0, "종류는 static, flask, express, hono, php 중 하나");
        m.insert("kind".into(), "static".into());
        // Windows 에서 / 는 절대 경로가 아니어서 있는 절대 경로를 씀
        m.insert("dir".into(), if cfg!(windows) { "C:\\" } else { "/" }.into());
        m.insert("port".into(), Value::from(5.0));
        assert_eq!(check_site(&m).unwrap_err().0, "포트는 1024~65535");
    }
}
