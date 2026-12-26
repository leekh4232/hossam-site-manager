//! 창에 끌어다 놓은 폴더를 보고 사이트 설정을 짐작함. hsm/detect.py 대응.
//!
//! 사용자가 저장 전에 확인하므로 모르는 항목은 비워 둠.

use std::path::Path;

use regex_lite::Regex;
use serde_json::{Map, Value, json};

use crate::apache::{bind, file_name, join, py_str, pyp};
use crate::httpdconf::{py_space, py_word};
use crate::util::{self, Result};

/// Python 의 read_text("utf-8", "replace"): 줄 끝을 \n 으로 맞춤. 못 읽으면 빈 글
fn text(path: &str) -> String {
    match std::fs::read(path) {
        Ok(b) => String::from_utf8_lossy(&b).replace("\r\n", "\n").replace('\r', "\n"),
        Err(_) => String::new(),
    }
}

fn is_file(p: &str) -> bool {
    Path::new(p).is_file()
}

fn name(folder: &str, taken: &[String]) -> String {
    let lower = file_name(folder).to_lowercase();
    let mut base = String::new();
    let mut gap = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap {
                base.push('-');
            }
            gap = false;
            base.push(c);
        } else {
            gap = true;
        }
    }
    if gap {
        base.push('-');
    }
    let base: String = base.trim_matches('-').chars().take(28).collect();
    let mut base = base.trim_matches('-').to_string();
    if base.chars().count() < 2 {
        // 한글로만 된 이름 등
        base = "site".into();
    }
    let (mut out, mut n) = (base.clone(), 2);
    while taken.contains(&out) {
        out = format!("{base}-{n}");
        n += 1;
    }
    out
}

fn identifier(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_') && chars.all(py_word)
}

/// 폴더 안의 이름들(pathlib 의 glob 처럼 . 으로 시작하는 이름도 봄)
fn entries(dir: &str) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
}

fn flask_entry(folder: &str) -> Option<String> {
    let first = ["wsgi.py", "app.py", "main.py", "run.py", "server.py"];
    let mut files: Vec<String> = entries(folder).into_iter().filter(|n| n.ends_with(".py")).collect();
    files.sort_by_key(|n| (first.iter().position(|f| f == n).unwrap_or(first.len()), n.clone()));
    let mut packages: Vec<String> = entries(folder).into_iter().filter(|n| Path::new(folder).join(n).join("__init__.py").exists()).collect();
    packages.sort();
    let app = Regex::new(r"(?m)^([A-Za-z_]\w*)\s*(?::[^=\n]+)?=\s*(?:flask\.)?(?:Flask|create_app|make_app)\(").unwrap();
    let candidates = files
        .iter()
        .map(|f| (join(folder, f), f.strip_suffix(".py").unwrap_or(f).to_string()))
        .chain(packages.iter().map(|p| (join(&join(folder, p), "__init__.py"), p.clone())));
    for (path, module) in candidates {
        if identifier(&module) {
            if let Some(m) = app.captures(&text(&path)) {
                return Some(format!("{module}:{}", &m[1]));
            }
        }
    }
    None
}

/// hono 면 빌드 결과(dist/index.js)도 찾고, start 나 main 이 가리키는 .ts 도 받음.
/// src/index.ts 를 스스로 고르지는 않음: 공식 템플릿처럼 ./app.js 를 import 하면 Node 가 바로 실행하지 못함
fn node_entry(folder: &str, package: &Map<String, Value>, hono: bool) -> Option<String> {
    let start = package.get("scripts").and_then(Value::as_object).and_then(|s| {
        let cmd = s.get("start").map(py_str).unwrap_or_default();
        Regex::new(r"\bnode\s+(?:--\S+\s+)*([\w./-]+)").unwrap().captures(&cmd).map(|m| m[1].to_string())
    });
    // express-generator 의 "node ./bin/www" 처럼 확장자가 없는 파일
    if let Some(name) = start.as_deref().map(|n| n.strip_prefix("./").unwrap_or(n))
        && is_file(&join(folder, name))
        && crate::sites::valid_js_entry(name, hono)
    {
        return Some(name.to_string());
    }
    let main = package.get("main").and_then(Value::as_str).map(str::to_string);
    let fixed = ["server.js", "app.js", "index.js", "src/server.js", "src/app.js", "src/index.js"].map(String::from);
    let js = Regex::new(if hono { r"\.(m?js|cjs|ts)\n?$" } else { r"\.(m?js|cjs)\n?$" }).unwrap();
    for name in start.into_iter().chain(main).chain(hono.then(|| "dist/index.js".to_string())).chain(fixed) {
        let name = name.strip_prefix("./").unwrap_or(&name).to_string();
        for full in [name.clone(), format!("{name}.js")] {
            if js.is_match(&full) && is_file(&join(folder, &full)) {
                return Some(full);
            }
        }
    }
    None
}

/// requirements.txt 에 flask 가 있는지(re.search(r"^\s*flask\b(?!-)", .., re.I | re.M))
fn needs_flask(requirements: &str) -> bool {
    requirements.split('\n').any(|line| {
        let rest = line.trim_start_matches(py_space);
        let Some(after) = rest.get(..5).filter(|w| w.eq_ignore_ascii_case("flask")).map(|_| &rest[5..]) else { return false };
        after.chars().next().is_none_or(|c| !py_word(c) && c != '-')
    })
}

/// 사이트 추가 화면에 미리 채울 값. taken: 이미 쓰는 이름
pub fn guess(path: &str, taken: &[String]) -> Value {
    let folder = pyp(path);
    let id = name(&folder, taken);
    let package_text = text(&join(&folder, "package.json"));
    let package = match serde_json::from_str::<Value>(if package_text.is_empty() { "{}" } else { &package_text }) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let depends = |name: &str| match package.get("dependencies") {
        Some(Value::Object(d)) => d.contains_key(name),
        Some(Value::Array(a)) => a.iter().any(|v| v == name),
        Some(Value::String(s)) => s.contains(name),
        _ => false,
    };
    if depends("express") {
        return json!({"id": id, "dir": folder, "kind": "express", "entry": node_entry(&folder, &package, false)});
    }
    let entry = flask_entry(&folder);
    if entry.is_some() || needs_flask(&text(&join(&folder, "requirements.txt"))) {
        return json!({"id": id, "dir": folder, "kind": "flask", "entry": entry});
    }
    let php = ["index.php", "public/index.php", "composer.json"].iter().any(|n| Path::new(&join(&folder, n)).exists())
        || entries(&folder).iter().any(|n| n.ends_with(".php"));
    if php {
        let root = if is_file(&join(&folder, "public/index.php")) { "public" } else { "." };
        return json!({"id": id, "dir": folder, "kind": "php", "root": root});
    }
    // 다른 종류로 알아보던 폴더의 판정이 바뀌지 않게 맨 뒤에 봄. hono 만 있으면 Workers·Bun 용일 수 있음
    if depends("@hono/node-server") {
        return json!({"id": id, "dir": folder, "kind": "hono", "entry": node_entry(&folder, &package, true)});
    }
    let mut out = json!({"id": id, "dir": folder, "kind": "static"});
    if is_file(&join(&folder, "index.html")) && !is_file(&join(&folder, "public/index.html")) {
        out["root"] = json!(".");
    }
    out
}

/// 이미 쓰는 사이트 이름(sites.json 의 id)
fn taken() -> Vec<String> {
    match util::read_json(&util::paths::sites(), Value::Array(vec![])) {
        Ok(Value::Array(list)) => list.iter().filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string)).collect(),
        _ => vec![],
    }
}

/// 관리자 HTTP 의 명령 중 이 모듈이 맡는 것. 맡지 않는 이름이면 None(manager::call 이 다음 모듈에 물음).
/// 이름과 인자·답은 PORTING.md 「관리자 HTTP 규격」을 따름
pub fn call(name: &str, args: &Map<String, Value>) -> Option<Result<Value>> {
    match name {
        "detect" => Some(bind("detect", args, &[("path", true)]).map(|_| guess(&py_str(&args["path"]), &taken()))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(files: &[(&str, &str)]) -> (String, Option<String>) {
        let root = std::env::temp_dir().join(format!("hsm-detect-{}-{}", std::process::id(), rand_name()));
        for (n, t) in files {
            let p = root.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let got = guess(&root.to_string_lossy(), &[]);
        let _ = std::fs::remove_dir_all(&root);
        let second = got.get("entry").filter(|v| !v.is_null()).or(got.get("root")).and_then(Value::as_str).map(str::to_string);
        (got["kind"].as_str().unwrap().to_string(), second)
    }

    fn rand_name() -> String {
        let mut b = [0u8; 6];
        getrandom::fill(&mut b).unwrap();
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    // tests/test_detect.py 의 test_kind_and_entry 와 같은 경우들. Hono 는 Python 판에 없음
    #[test]
    fn kind_and_entry() {
        let express = r#"{"dependencies": {"express": "^5"}"#;
        let hono = r#"{"dependencies": {"hono": "^5", "@hono/node-server": "^2"}"#;
        let cases: Vec<(Vec<(&str, String)>, (&str, Option<&str>))> = vec![
            (vec![("index.html", "".into())], ("static", Some("."))),
            (vec![("public/index.html", "".into()), ("index.html", "".into())], ("static", None)),
            (vec![], ("static", None)),
            (vec![("wsgi.py", "from shop import create_app\napp = create_app()".into()), ("app.py", "app = Flask(__name__)".into())], ("flask", Some("wsgi:app"))),
            (vec![("blog/__init__.py", "import flask\nweb: flask.Flask = flask.Flask(__name__)".into())], ("flask", Some("blog:web"))),
            (vec![("requirements.txt", "Flask==3.1\n".into()), ("x.py", "def make():\n    app = Flask(__name__)".into())], ("flask", None)),
            (vec![("requirements.txt", "flask-login\n".into())], ("static", None)),
            (
                vec![("package.json", format!(r#"{express}, "scripts": {{"start": "node --watch ./src/main.mjs"}}}}"#)), ("src/main.mjs", "".into()), ("app.js", "".into())],
                ("express", Some("src/main.mjs")),
            ),
            (vec![("package.json", format!(r#"{express}, "main": "bin/www"}}"#)), ("bin/www.js", "".into())], ("express", Some("bin/www.js"))),
            (vec![("package.json", format!(r#"{express}, "scripts": {{"start": "node ./bin/www"}}}}"#)), ("bin/www", "".into()), ("app.js", "".into())], ("express", Some("bin/www"))),
            (vec![("package.json", format!("{express}}}"))], ("express", None)),
            (vec![("package.json", r#"{"devDependencies": {"tailwindcss": "4"}}"#.into()), ("app.py", "app = Flask(__name__)".into())], ("flask", Some("app:app"))),
            (vec![("package.json", "{broken".into()), ("index.html", "".into())], ("static", Some("."))),
            (vec![("package.json", "[]".into())], ("static", None)),
            (vec![("public/index.php", "".into())], ("php", Some("public"))),
            (
                vec![("package.json", format!(r#"{hono}, "scripts": {{"start": "node dist/index.js"}}}}"#)), ("dist/index.js", "".into()), ("src/index.ts", "".into())],
                ("hono", Some("dist/index.js")),
            ),
            (vec![("package.json", format!(r#"{hono}, "scripts": {{"start": "node src/index.ts"}}}}"#)), ("src/index.ts", "".into())], ("hono", Some("src/index.ts"))),
            (vec![("package.json", format!("{hono}}}")), ("src/index.ts", "".into())], ("hono", None)),
            (vec![("package.json", r#"{"dependencies": {"express": "^5", "@hono/node-server": "^2"}}"#.into()), ("app.js", "".into())], ("express", Some("app.js"))),
            (vec![("package.json", format!("{hono}}}")), ("app.py", "app = Flask(__name__)".into())], ("flask", Some("app:app"))),
            (vec![("package.json", r#"{"dependencies": {"hono": "^5"}}"#.into())], ("static", None)),
        ];
        for (files, (kind, second)) in cases {
            let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
            assert_eq!(made(&files), (kind.to_string(), second.map(str::to_string)), "{files:?}");
        }
    }

    #[test]
    fn names() {
        for (folder, taken, want) in [("My Shop_2", vec![], "my-shop-2"), ("한글", vec!["site"], "site-2"), ("[015] 실습", vec![], "015")] {
            let taken: Vec<String> = taken.into_iter().map(String::from).collect();
            assert_eq!(name(&format!("/x/{folder}"), &taken), want);
        }
        let long = "a".repeat(50);
        assert_eq!(name(&format!("/x/{long}"), &["a".repeat(28)]), format!("{}-2", "a".repeat(28)));
    }
}
