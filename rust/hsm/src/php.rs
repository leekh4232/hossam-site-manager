//! Apache 에 연결된 PHP 의 설정(php.ini)과 확장. hsm/php.py 대응.
//!
//! 우리가 바꾼 값은 추가 설정 폴더의 zz-hsm.ini 에 두어 원래 php.ini 를 그대로 둠.

use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::Mutex;

use regex_lite::Regex;
use serde_json::{Map, Value, json};

use crate::apache::{self, bind, exists, file_name, head, is_dir, join, parent, py_str, pyp, resolve, slash};
use crate::httpdconf::{Conf, py_space, py_word, quote, words};
use crate::util::{self, Result, WIN};

const SIZE: &str = r"-1|\d{1,9}[KMG]?";
const COUNT: &str = r"\d{1,9}";
const FLAG: &str = r"On|Off";
const ZONE: &str = r"[A-Za-z][A-Za-z0-9_]*(/[A-Za-z0-9_+-]+)*|";

/// (이름, 설명, 기본값, 형식). 화면과 AI 도구가 함께 씀
const SETTINGS: &[(&str, &str, &str, &str)] = &[
    ("memory_limit", "메모리 한도", "128M", SIZE),
    ("upload_max_filesize", "올릴 파일 하나의 크기 한도", "2M", SIZE),
    ("post_max_size", "한 번에 보내는 양의 한도", "8M", SIZE),
    ("max_execution_time", "실행 시간 한도(초)", "30", COUNT),
    ("max_file_uploads", "한 번에 올릴 파일 수", "20", COUNT),
    ("max_input_vars", "입력 항목 수 한도", "1000", COUNT),
    ("session.gc_maxlifetime", "세션 유지 시간(초)", "1440", COUNT),
    ("date.timezone", "시간대", "", ZONE),
    ("display_errors", "화면에 오류 보이기", "On", FLAG),
    ("log_errors", "오류를 로그에 남기기", "On", FLAG),
];

/// PHP 에게 자기 정보를 물음. php.py 의 _ASK 와 글자까지 같음
const ASK: &str = r#"$r = ["version" => PHP_VERSION, "ini" => php_ini_loaded_file() ?: null, "scan" => getenv("PHP_INI_SCAN_DIR") ?: PHP_CONFIG_FILE_SCAN_DIR, "path" => PHP_CONFIG_FILE_PATH,
"scanned" => array_values(array_filter(array_map("trim", explode(",", php_ini_scanned_files() ?: "")))), "ext" => ini_get("extension_dir"),
"loaded" => array_values(array_unique(array_merge(get_loaded_extensions(), get_loaded_extensions(true))))]; $v = [];
foreach (array_merge($r["ini"] ? [$r["ini"]] : [], $r["scanned"]) as $f) foreach (@parse_ini_file($f, false, INI_SCANNER_RAW) ?: [] as $k => $x) if (is_string($x)) $v[$k] = $x;
$r["values"] = (object)$v; echo "\n@@", json_encode($r, JSON_INVALID_UTF8_SUBSTITUTE);"#;

const ZEND: &[&str] = &["xdebug", "opcache"];

/// 확장을 켜는 줄: 들여쓰기, 꺼 둔 표시(;), 지시어, 값(따옴표 안이면 빈칸도 됨), 줄 끝의 주석
fn line_re() -> Regex {
    Regex::new(r#"(?m)^([ \t]*)(;?)[ \t]*((?:zend_)?extension)[ \t]*=[ \t]*(?:"([^"\r\n]+)"|([^"\s;]+))([ \t]*(?:;[^\r\n]*)?\r?)$"#).unwrap()
}

fn ext_value<'a>(m: &regex_lite::Captures<'a>) -> &'a str {
    m.get(4).or(m.get(5)).map_or("", |v| v.as_str())
}

/// [HOST=…]·[PATH=…] 절이 시작하는 자리. 그 뒤의 값은 그 주소나 폴더에만 쓰이고 extension 은 무시됨
fn common_end(text: &str) -> usize {
    Regex::new(r"(?mi)^[ \t]*\[(?:HOST|PATH)[ \t]*=").unwrap().find(text).map_or(text.len(), |m| m.start())
}

/// 모든 요청에 쓰이는 부분의 끝에 한 줄을 더함
fn add_line(text: &str, line: &str) -> String {
    let (common, rest) = text.split_at(common_end(text));
    let gap = if rest.is_empty() { "" } else { "\n" };
    format!("{}\n{line}\n{gap}{rest}", common.trim_end_matches(py_space)).trim_start_matches(py_space).to_string()
}

#[derive(Clone)]
struct Job {
    running: bool,
    name: String,
    ok: Option<bool>,
    log: String,
}

static JOB: Mutex<Job> = Mutex::new(Job { running: false, name: String::new(), ok: None, log: String::new() });

fn job() -> std::sync::MutexGuard<'static, Job> {
    JOB.lock().unwrap_or_else(|e| e.into_inner())
}

fn job_value() -> Value {
    let j = job().clone();
    json!({"running": j.running, "name": j.name, "ok": j.ok, "log": j.log})
}

/// 로그 뒤에 덧붙이고 끝의 60,000 글자만 남김
fn job_log(text: &str) {
    let mut j = job();
    j.log.push_str(text);
    let n = j.log.chars().count();
    if n > 60_000 {
        j.log = j.log.chars().skip(n - 60_000).collect();
    }
}

/// PHP 가 알려 준 정보(_ask 의 답)
type Ask = Map<String, Value>;

fn text(a: &Ask, k: &str) -> Option<String> {
    a.get(k).filter(|v| apache::truthy(v)).map(py_str)
}

fn binary(module: Option<&str>) -> Result<String> {
    if let Some(chosen) = util::config().text("php") {
        return Ok(chosen.to_string());
    }
    if let Some(m) = module {
        let candidates: Vec<String> = if WIN {
            vec![join(&parent(m), "php.exe")]
        } else {
            // Python: m.parents[3] / "bin/php" (parents 가 넷보다 많을 때)
            let ancestors: Vec<String> = Path::new(m).ancestors().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
            if ancestors.len() > 3 { vec![join(&join(&ancestors[3], "bin"), "php")] } else { vec![] }
        };
        if let Some(p) = candidates.into_iter().find(|p| exists(p)) {
            return Ok(p);
        }
    }
    let places: &[&str] = if WIN {
        &["C:/php/php.exe", "C:/xampp/php/php.exe"]
    } else {
        &["/opt/homebrew/opt/php/bin/php", "/usr/local/opt/php/bin/php", "/opt/homebrew/bin/php", "/usr/local/bin/php"]
    };
    if let Some(p) = places.iter().find(|p| exists(p)) {
        return Ok(p.to_string());
    }
    crate::bail!("PHP 를 찾지 못함.{}", if WIN { "" } else { " 맥에서는 brew install php 로 설치함" })
}

/// Apache 의 PHPIniDir. 터미널의 php 와 다른 php.ini 를 쓰게 함
fn ini_dir() -> Result<Option<String>> {
    for p in apache::files()? {
        if exists(&p) {
            if let Some(v) = Conf::new(&apache::read(&p)?).get("PHPIniDir", None) {
                return Ok(v.into_iter().next());
            }
        }
    }
    Ok(None)
}

fn with_ini(exe: &str, folder: Option<&str>, rest: &[&str]) -> (i32, String) {
    let mut cmd = vec![exe];
    if let Some(f) = folder {
        cmd.extend(["-c", f]);
    }
    cmd.extend_from_slice(rest);
    apache::run(&cmd, 30.0)
}

fn ask() -> Result<Ask> {
    let exe = binary(apache::php_module()?.as_deref())?;
    let folder = ini_dir()?;
    let out = with_ini(&exe, folder.as_deref(), &["-r", ASK]).1;
    let json_part = out.rsplit_once("@@").map(|(_, b)| b).unwrap_or(&out);
    match serde_json::from_str::<Value>(json_part) {
        Ok(Value::Object(mut m)) => {
            if WIN && !text(&m, "ext").is_some_and(|d| full_dir(&d)) {
                m.insert("ext".into(), json!(join(&parent(&exe), "ext")));
            }
            m.insert("binary".into(), json!(exe));
            m.insert("iniDir".into(), json!(folder));
            Ok(m)
        }
        _ => crate::bail!("PHP 정보를 읽지 못함: {}", head(out.trim_matches(py_space), 400)),
    }
}

/// 폴더 안에서 이름이 맞는 것(pathlib 의 glob 처럼 . 으로 시작하는 이름도 봄)
fn glob(dir: &str, ok: impl Fn(&str) -> bool) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten().filter(|e| ok(&e.file_name().to_string_lossy())).map(|e| pyp(&e.path().to_string_lossy())).collect()
}

/// 컴퓨터에 설치된 PHP 의 Apache 모듈
fn modules() -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if WIN {
        let chosen = util::config().text("php").map(|p| parent(&pyp(p)));
        for d in ["C:/php", "C:/xampp/php"].into_iter().map(str::to_string).chain(chosen) {
            found.extend(glob(&d, |n| {
                let n = n.to_lowercase();
                n.starts_with("php") && n.ends_with("apache2_4.dll")
            }));
        }
    } else {
        for d in ["/opt/homebrew/opt", "/usr/local/opt"] {
            let mut here: Vec<String> =
                glob(d, |n| n.starts_with("php")).into_iter().map(|p| join(&p, "lib/httpd/modules/libphp.so")).filter(|p| exists(p)).collect();
            here.sort();
            found.extend(here);
        }
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for p in found {
        let real = resolve(&p);
        if !out.iter().any(|(r, _)| *r == real) {
            out.push((real, p));
        }
    }
    out.into_iter().map(|(_, p)| p).collect()
}

fn ini_target(a: &Ask) -> String {
    if let Some(scan) = text(a, "scan").filter(|s| is_dir(s)) {
        return join(&scan, "zz-hsm.ini");
    }
    match text(a, "ini") {
        Some(ini) => pyp(&ini),
        None => {
            // Windows 의 PHP 는 path 가 비어 있음. php.exe 는 자기 폴더의 php.ini 를 읽음
            let home = || text(a, "binary").filter(|_| WIN).map(|b| parent(&b));
            join(&text(a, "iniDir").or_else(|| text(a, "path")).or_else(home).unwrap_or_default(), "php.ini")
        }
    }
}

/// 확장을 켜고 끄는 줄이 있을 수 있는 파일. 우리가 꺼 둔 것까지 봄
fn ini_files(a: &Ask) -> Vec<String> {
    let mut out: Vec<String> = text(a, "ini").map(|i| pyp(&i)).into_iter().collect();
    if let Some(scan) = text(a, "scan").filter(|s| is_dir(s)) {
        let mut found = glob(&scan, |n| n.ends_with(".ini"));
        found.sort();
        out.extend(found);
    }
    out
}

fn ext_name(value: &str) -> String {
    let name = value.rsplit(['\\', '/']).next().unwrap_or(value);
    let name = name.strip_prefix("php_").unwrap_or(name);
    let name = name.strip_suffix(".so").or_else(|| name.strip_suffix(".dll")).unwrap_or(name);
    name.to_lowercase()
}

/// pecl 이 확장을 설치하는 폴더. Homebrew 에서는 PHP 가 확장을 찾는 폴더(extension_dir)와 다를 수 있음
fn build_dir(a: &Ask) -> String {
    let ext = text(a, "ext").unwrap_or_default();
    let tool = join(&parent(&text(a, "binary").unwrap_or_default()), "php-config");
    if WIN || !exists(&tool) {
        return pyp(&ext);
    }
    let out = apache::run(&[&tool, "--extension-dir"], 30.0).1;
    let got = out.trim_matches(py_space);
    resolve(if got.is_empty() { &ext } else { got })
}

fn ext_dirs(a: &Ask) -> Result<Vec<String>> {
    let mut all = vec![pyp(&text(a, "ext").unwrap_or_default()), build_dir(a)];
    for f in ini_files(a) {
        for m in line_re().captures_iter(&apache::read(&f)?) {
            let value = ext_value(&m);
            if Path::new(value).is_absolute() {
                all.push(parent(&pyp(value)));
            }
        }
    }
    let mut out: Vec<String> = Vec::new();
    for p in all {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    Ok(out.into_iter().filter(|p| is_dir(p)).collect())
}

fn extensions(a: &Ask) -> Result<Vec<Value>> {
    let loaded: std::collections::BTreeSet<String> = a
        .get("loaded")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(py_str)
        .map(|n| if n == "Zend OPcache" { "opcache".into() } else { n.to_lowercase() })
        .collect();
    let mut files: Vec<(String, String)> = Vec::new();
    for d in ext_dirs(a)? {
        let found = glob(&d, |n| if WIN { n.to_lowercase().starts_with("php_") && n.to_lowercase().ends_with(".dll") } else { n.ends_with(".so") });
        for p in found {
            let n = ext_name(&file_name(&p));
            match files.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = p,
                None => files.push((n, p)),
            }
        }
    }
    let mut names: std::collections::BTreeSet<String> = loaded.clone();
    names.extend(files.iter().map(|(k, _)| k.clone()));
    Ok(names
        .into_iter()
        .map(|n| {
            let file = files.iter().find(|(k, _)| *k == n).map(|(_, p)| p.clone());
            json!({"name": n, "on": loaded.contains(&n), "builtin": file.is_none(), "file": file})
        })
        .collect())
}

/// apache 의 답에 들어가는 PHP 정보
pub fn info() -> Value {
    let got = (|| -> Result<Value> {
        let module = apache::php_module()?;
        let a = ask()?;
        let values_in = a.get("values").and_then(Value::as_object).cloned().unwrap_or_default();
        let mut values = Map::new();
        for (k, _, d, kind) in SETTINGS {
            let mut v = values_in.get(*k).map(py_str).filter(|v| !v.is_empty()).unwrap_or(d.to_string());
            if *kind == FLAG {
                v = if matches!(v.to_lowercase().as_str(), "0" | "off" | "no" | "false" | "") { "Off".into() } else { "On".into() };
            }
            values.insert(k.to_string(), json!(v));
        }
        Ok(json!({
            "found": true, "module": module, "modules": modules(), "version": a.get("version").cloned().unwrap_or(Value::Null),
            "binary": a.get("binary").cloned().unwrap_or(Value::Null), "ini": a.get("ini").cloned().unwrap_or(Value::Null),
            "writes": ini_target(&a), "settings": values, "extensions": extensions(&a)?, "job": job_value(),
        }))
    })();
    got.unwrap_or_else(|e| json!({"found": false, "problem": e.0, "module": null, "modules": modules(), "job": job_value()}))
}

/// 새 설정으로 PHP 가 남기는 경고
fn check_php(a: &Ask) -> String {
    let exe = text(a, "binary").unwrap_or_default();
    let out = with_ini(&exe, text(a, "iniDir").as_deref(), &["-r", "echo 1;"]).1;
    out.lines().filter(|l| l.contains("Warning") || l.contains("Error") || l.contains("error")).collect::<Vec<_>>().join("\n")
}

/// 부르는 쪽이 apache::lock() 을 잡고 있어야 함
fn change(a: &Ask, new: Vec<(String, String)>) -> Result<()> {
    let before = check_php(a);
    let mut old: Vec<(String, Option<String>)> = Vec::new();
    for (p, _) in &new {
        old.push((p.clone(), if exists(p) { Some(apache::read(p)?) } else { None }));
    }
    apache::commit_locked(new)?;
    let bad = check_php(a);
    if !bad.is_empty() && bad != before {
        for (p, t) in &old {
            match t {
                None => {
                    let _ = std::fs::remove_file(p);
                }
                Some(t) => apache::write(p, t)?,
            }
        }
        apache::reload()?;
        crate::bail!("PHP 가 새 설정을 받지 않아 되돌림: {}", head(&bad, 500));
    }
    Ok(())
}

fn set_value(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key} = {}", if value.is_empty() { "\"\"" } else { value });
    // 값 뒤에 사용자가 적은 주석과, 특정 주소·폴더에만 쓰는 절의 값은 그대로 둠
    let found = Regex::new(&format!(r#"(?m)^[ \t]*{}[ \t]*=[ \t]*(?:"[^"\r\n]*"|[^;"\r\n]*)([ \t]*;[^\r\n]*)?.*$"#, regex_lite::escape(key))).unwrap();
    let (common, rest) = text.split_at(common_end(text));
    if found.is_match(common) {
        let common = found.replace_all(common, |m: &regex_lite::Captures| {
            let note = m.get(1).map_or("", |c| c.as_str().trim());
            if note.is_empty() { line.clone() } else { format!("{line} {note}") }
        });
        return format!("{common}{rest}");
    }
    add_line(text, &line)
}

fn full_dir(p: &str) -> bool {
    Path::new(p).is_absolute() && is_dir(p)
}

/// Windows 의 php.ini 예시처럼 extension_dir 이 "ext" 이거나 없으면, php.exe 와 달리 Apache 의 PHP 는 확장을 찾지 못함
fn with_ext_dir(text: &str, home: &str) -> String {
    let now = Regex::new(r#"(?m)^[ \t]*extension_dir[ \t]*=[ \t]*"?([^"\r\n]*)"#).unwrap();
    let dir = join(home, "ext");
    if now.captures_iter(text).last().is_some_and(|m| full_dir(&m[1])) || !is_dir(&dir) {
        return text.to_string();
    }
    set_value(text, "extension_dir", &format!("\"{}\"", slash(&dir)))
}

fn fullmatch(pattern: &str, v: &str) -> bool {
    Regex::new(&format!("^(?:{pattern})$")).unwrap().is_match(v)
}

fn op_php_settings(values: &Map<String, Value>) -> Result<Value> {
    for (k, v) in values {
        let Some((_, label, _, pattern)) = SETTINGS.iter().find(|s| s.0 == k) else { crate::bail!("바꿀 수 없는 PHP 설정: {k}") };
        if !fullmatch(pattern, &py_str(v)) {
            crate::bail!("{label}({k})에 쓸 수 없는 값: {}", py_str(v));
        }
    }
    let _g = apache::lock();
    let a = ask()?;
    let path = ini_target(&a);
    let mut text = if exists(&path) { apache::read(&path)? } else { "; Hossam Site Manager 에서 바꾼 PHP 설정\n".into() };
    for (k, v) in values {
        text = set_value(&text, k, &py_str(v));
    }
    change(&a, vec![(path, text)])?;
    match info().get("settings") {
        Some(s) => Ok(json!({"settings": s})),
        None => crate::bail!("'settings'"),
    }
}

/// Apache 에 PHP 를 연결하거나 다른 버전으로 바꿈
fn op_php_connect(args: &Map<String, Value>) -> Result<Value> {
    bind("op_php_connect", args, &[("module", true)])?;
    let module_v = &args["module"];
    let Some(module) = module_v.as_str().filter(|m| modules().iter().any(|x| x == m)) else {
        crate::bail!("설치된 PHP 모듈이 아님: {}", py_str(module_v))
    };
    let _g = apache::lock();
    let conf = apache::conf_file()?;
    let mut c = Conf::new(&apache::read(&conf)?);
    let is_php = |w: &str| w.strip_prefix("php").and_then(|r| r.strip_suffix("_module")).is_some_and(|d| d.chars().all(|c| c.is_ascii_digit()));
    let loads: Vec<usize> = c.find("LoadModule", None).into_iter().filter(|&n| words(&c.items[n].args).first().is_some_and(|w| is_php(w))).collect();
    let name = if module.contains("libphp7") || module.contains("php7apache") { "php7_module" } else { "php_module" };
    let line = format!("LoadModule {name} {}", quote(&slash(module))?);
    if let Some(&first) = loads.first() {
        let (s, e) = (c.items[first].start, c.items[first].end);
        c.lines.splice(s..e, [line]);
    } else {
        let all = c.find("LoadModule", None);
        let at = all.last().map(|&n| c.items[n].end).unwrap_or(0);
        c.lines.insert(at, line);
    }
    c.parse();
    if loads.is_empty() {
        c.append("<FilesMatch \"\\.php$\">\n    SetHandler application/x-httpd-php\n</FilesMatch>");
        // Python 과 같게 맨 위와 <IfModule> 의 차례를 봄. <IfModule> 은 구역으로 치지 않아 실제로는 맨 위만 바뀜
        let scopes: Vec<Option<usize>> = std::iter::once(None).chain(c.find("IfModule", None).into_iter().map(Some)).collect();
        for n in scopes {
            if let Some(now) = c.get("DirectoryIndex", n).filter(|w| !w.is_empty() && !w.iter().any(|x| x == "index.php")) {
                let mut all = vec!["index.php".to_string()];
                all.extend(now);
                c.set("DirectoryIndex", Some(&all.join(" ")), n)?;
            }
        }
    }
    let mut new = Vec::new();
    if WIN {
        // PHPIniDir 이 없으면 Apache 의 PHP 는 php.exe 옆의 php.ini 를 읽지 않음. 직접 정해 둔 다른 폴더는 그대로 둠
        let home = parent(module);
        let old = apache::php_module()?.map(|m| parent(&m));
        if ini_dir()?.is_none_or(|d| old.is_some_and(|o| resolve(&o) == resolve(&d))) {
            c.set("PHPIniDir", Some(&quote(&slash(&home))?), None)?;
        }
        let ini = join(&home, "php.ini");
        if exists(&ini) {
            let text = with_ext_dir(&apache::read(&ini)?, &home);
            new.push((ini, text));
        }
    }
    new.push((conf, c.text()));
    apache::commit_locked(new)?;
    Ok(json!({"module": apache::php_module()?}))
}

fn toggle(a: &Ask, name: &str, on: bool) -> Result<Vec<(String, String)>> {
    let file = ext_dirs(a)?.into_iter().map(|d| join(&d, &format!("{name}.so"))).find(|p| exists(p));
    let mut new: Vec<(String, String)> = Vec::new();
    let mut done = false;
    let re = line_re();
    for f in ini_files(a) {
        let text = apache::read(&f)?;
        let (common, rest) = text.split_at(common_end(&text));
        let changed = re.replace_all(common, |m: &regex_lite::Captures| {
            let value = ext_value(m);
            if ext_name(value) != name || (on && done) {
                return m[0].to_string();
            }
            done = true;
            let plain = value.chars().all(|c| py_word(c) || matches!(c, '.' | '/' | '@' | ':' | '\\' | '-'));
            let value = if plain { value.to_string() } else { format!("\"{value}\"") };
            format!("{}{}{}={value}{}", &m[1], if on { "" } else { ";" }, &m[3], &m[6])
        });
        if changed != common {
            new.push((f, format!("{changed}{rest}")));
        }
    }
    if on && !done {
        let kind = if ZEND.contains(&name) { "zend_extension" } else { "extension" };
        let line = format!("{kind}={}\n", match &file {
            Some(f) => quote(f)?,
            None => name.to_string(),
        });
        let (path, text) = match text(a, "scan").filter(|s| is_dir(s)) {
            Some(scan) => (join(&scan, &format!("ext-{name}.ini")), line),
            None => {
                let path = ini_target(a);
                let before = if exists(&path) { apache::read(&path)? } else { String::new() };
                let text = add_line(&before, line.trim_end());
                (path, text)
            }
        };
        match new.iter_mut().find(|(p, _)| *p == path) {
            Some(e) => e.1 = text,
            None => new.push((path, text)),
        }
    }
    if on && WIN {
        let home = parent(&text(a, "binary").unwrap_or_default());
        for (_, text) in &mut new {
            *text = with_ext_dir(text, &home);
        }
    }
    Ok(new)
}

fn name_ok(name: &str) -> bool {
    Regex::new(r"^[A-Za-z0-9_]{1,40}(-[A-Za-z0-9.]{1,20})?$").unwrap().is_match(name)
}

fn op_php_extension(args: &Map<String, Value>) -> Result<Value> {
    bind("op_php_extension", args, &[("name", true), ("action", true)])?;
    let (name_v, action_v) = (&args["name"], &args["action"]);
    let Some(name) = name_v.as_str().filter(|n| name_ok(n)) else { crate::bail!("확장 이름으로 쓸 수 없음: {}", py_str(name_v)) };
    let Some(action) = action_v.as_str().filter(|a| matches!(*a, "install" | "enable" | "disable" | "uninstall")) else {
        crate::bail!("action 은 install, enable, disable, uninstall 중 하나")
    };
    let _g = apache::lock();
    let a = ask()?;
    if matches!(action, "enable" | "disable") {
        let lower = name.to_lowercase();
        let x = extensions(&a)?.into_iter().find(|x| x["name"] == lower.as_str());
        let Some(x) = x else { crate::bail!("설치되지 않은 확장: {name}") };
        if x["builtin"] != false {
            crate::bail!("PHP 에 들어 있어 켜고 끌 수 없는 확장: {name}");
        }
        if x["on"].as_bool() != Some(action == "enable") {
            change(&a, toggle(&a, &lower, action == "enable")?)?;
        }
        return Ok(json!({"extensions": extensions(&ask()?)?}));
    }
    if WIN {
        crate::bail!("윈도우에서는 확장의 dll 을 PHP 의 ext 폴더에 넣은 뒤 목록에서 켬");
    }
    {
        let j = job();
        if j.running {
            crate::bail!("{} 작업이 끝난 뒤에 할 수 있음", j.name);
        }
    }
    let exe = text(&a, "binary").unwrap_or_default();
    let pecl = [join(&parent(&exe), "pecl"), join(&parent(&resolve(&exe)), "pecl")].into_iter().find(|p| exists(p));
    let Some(pecl) = pecl else { crate::bail!("pecl 을 찾지 못함. PHP 를 Homebrew 로 설치하면 함께 들어 있음") };
    *job() = Job { running: true, name: name.to_string(), ok: None, log: String::new() };
    let (name, action) = (name.to_string(), action.to_string());
    std::thread::spawn(move || {
        // 뜻밖의 오류로 끝나도 「설치 중」으로 남지 않게 함
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(a, pecl, name, action))).is_err() {
            job_log("\n관리자 오류로 멈춤. manager.log 를 확인\n");
        }
        let mut j = job();
        j.ok = Some(j.ok == Some(true));
        j.running = false;
    });
    drop(_g);
    Ok(json!({"job": job_value()}))
}

/// pecl 에 넘길 명령(설치 전 정리용 uninstall 도 같은 앞부분을 씀)
fn pecl_command(pecl: &str, conf: &str, ini: &str, folder: &str, exe: &str) -> Vec<String> {
    vec![
        pecl.into(),
        "-c".into(),
        conf.into(),
        "-d".into(),
        format!("php_ini={ini}"),
        "-d".into(),
        format!("ext_dir={folder}"),
        "-d".into(),
        format!("php_bin={exe}"),
    ]
}

/// pecl 이 읽는 설정 파일. 설치한 뒤 이 빈 php.ini 를 고치게 함
fn pearrc(ini: &str) -> String {
    format!("#PEAR_Config 0.9\na:1:{{s:7:\"php_ini\";s:{}:\"{ini}\";}}", ini.len())
}

fn temp_dir() -> Result<std::path::PathBuf> {
    let mut b = [0u8; 6];
    let _ = getrandom::fill(&mut b);
    let name: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let dir = std::env::temp_dir().join(format!("tmp{name}"));
    std::fs::create_dir(&dir)?;
    Ok(dir)
}

/// 시간이 오래 걸려 따로 돌림. 나온 글은 php_job 으로 봄
fn work(a: Ask, pecl: String, name: String, action: String) {
    let short = name.split('-').next().unwrap_or("").to_lowercase();
    let result = (|| -> Result<()> {
        // Homebrew 는 확장 폴더를 링크로만 두고 실제 폴더는 만들지 않아 첫 설치가 실패함
        let folder = build_dir(&a);
        std::fs::create_dir_all(&folder)?;
        let exe = text(&a, "binary").unwrap_or_default();
        let tmp = temp_dir()?;
        let code = (|| -> Result<i32> {
            // pecl 은 설치한 뒤 php.ini 를 직접 고침. 명령줄의 -d php_ini 는 이때 쓰지 않아, 설정 파일로 빈 파일을 줌
            let ini = tmp.join("php.ini").to_string_lossy().into_owned();
            let conf = tmp.join("pearrc").to_string_lossy().into_owned();
            std::fs::write(&ini, "")?;
            std::fs::write(&conf, pearrc(&ini))?;
            // ext_dir: pecl 에 적힌 폴더가 다른 PHP 의 것일 수 있음
            let base = pecl_command(&pecl, &conf, &ini, &folder, &exe);
            if action == "install" && !exists(&join(&folder, &format!("{short}.so"))) {
                // 파일은 없고 기록만 남아 있으면 이미 설치했다며 멈춤
                let mut cmd: Vec<&str> = base.iter().map(String::as_str).collect();
                cmd.extend(["uninstall", &short]);
                apache::run(&cmd, 60.0);
            }
            let path = [parent(&exe), parent(&resolve(&exe)), apache::env_path()].join(":");
            // 확장의 C 코드가 Homebrew 로 설치한 라이브러리(pcre2 등)를 찾게 함
            let real = resolve(&exe);
            let brew = ["/opt/homebrew", "/usr/local"].into_iter().find(|b| exe.starts_with(b) || real.starts_with(b));
            let mut c = std::process::Command::new(&base[0]);
            c.args(&base[1..]).args([action.as_str(), name.as_str()]);
            let (inc, lib) = brew.map(|b| (format!("{b}/include"), format!("{b}/lib"))).unzip();
            let mut extra = vec![("PATH", path.as_str())];
            if let (Some(i), Some(l)) = (&inc, &lib) {
                extra.extend([("CPATH", i.as_str()), ("LIBRARY_PATH", l.as_str())]);
            }
            util::child_env(&mut c, &extra);
            util::no_window(&mut c);
            let (reader, writer) = std::io::pipe()?;
            c.stdout(writer.try_clone()?).stderr(writer).stdin(std::process::Stdio::piped());
            let mut child = c.spawn()?;
            drop(c);
            if let Some(mut stdin) = child.stdin.take() {
                // 설치할 때 묻는 것은 모두 기본값으로 답함
                let _ = stdin.write_all(&[b'\n'; 30]);
            }
            let mut reader = std::io::BufReader::new(reader);
            let mut line = Vec::new();
            while reader.read_until(b'\n', &mut line).unwrap_or(0) > 0 {
                job_log(&String::from_utf8_lossy(&line));
                line.clear();
            }
            Ok(child.wait()?.code().unwrap_or(1))
        })();
        let _ = std::fs::remove_dir_all(&tmp);
        let code = code?;
        let file = join(&folder, &format!("{short}.so"));
        let _g = apache::lock();
        if action == "uninstall" {
            if code != 0 && exists(&file) {
                crate::bail!("pecl 이 확장을 지우지 못함");
            }
            change(&a, toggle(&a, &short, false)?)?;
        } else if !exists(&file) {
            crate::bail!("설치하지 못함. 위 글에서 까닭을 확인. 필요한 라이브러리가 없으면 brew install 로 먼저 설치함");
        } else {
            change(&a, toggle(&a, &short, true)?)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            job().ok = Some(true);
            job_log(&format!("\n{name}: {}\n", if action == "install" { "설치하고 켬" } else { "지움" }));
        }
        Err(e) => {
            job().ok = Some(false);
            job_log(&format!("\n{e}\n"));
        }
    }
}

/// 창이 입력 검사와 이름표에 씀(Python 판의 창은 php.SETTINGS, php._FLAG 를 직접 읽었음)
fn php_schema() -> Value {
    let settings: Vec<Value> = SETTINGS.iter().map(|(k, label, d, p)| json!({"name": k, "label": label, "default": d, "pattern": p})).collect();
    json!({"settings": settings, "flag": FLAG})
}

/// 관리자 HTTP 의 명령 중 이 모듈이 맡는 것. 맡지 않는 이름이면 None(manager::call 이 다음 모듈에 물음).
/// 이름과 인자·답은 PORTING.md 「관리자 HTTP 규격」을 따름
pub fn call(name: &str, args: &Map<String, Value>) -> Option<Result<Value>> {
    Some(match name {
        "php_settings" => op_php_settings(args),
        "php_connect" => op_php_connect(args),
        "php_extension" => op_php_extension(args),
        "php_job" => bind("op_php_job", args, &[]).map(|_| job_value()),
        "php_schema" => Ok(php_schema()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 줄 끝 주석, 빈칸 든 경로, 주소별 절을 손으로 적은 그대로 두고 켜고 끔(S21 Q14)
    #[test]
    fn keeps_hand_written_lines() {
        let dir = std::env::temp_dir().join(format!("hsm-ini-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ini = dir.join("php.ini").to_string_lossy().into_owned();
        let mut a = Ask::new();
        a.insert("ini".into(), json!(ini));
        a.insert("ext".into(), json!(dir.to_string_lossy()));
        let go = |name: &str, on: bool, text: &str| {
            std::fs::write(&ini, text).unwrap();
            toggle(&a, name, on).unwrap().into_iter().find(|(p, _)| p.ends_with("php.ini")).map(|(_, t)| t).unwrap_or_else(|| text.to_string())
        };
        assert_eq!(go("mbstring", true, ";extension=mbstring ; 한글용\n\n\n; 끝\n"), "extension=mbstring ; 한글용\n\n\n; 끝\n");
        assert_eq!(go("mbstring", false, "a=1\r\nextension=mbstring ; 한글용\r\nb=2\r\n"), "a=1\r\n;extension=mbstring ; 한글용\r\nb=2\r\n");
        assert_eq!(go("x", false, "extension=\"C:/Program Files/php/ext/php_x.dll\"\n"), ";extension=\"C:/Program Files/php/ext/php_x.dll\"\n");
        assert_eq!(go("gd", true, "a=1\n[HOST=a.test]\nmemory_limit=1M\n"), "a=1\nextension=gd\n\n[HOST=a.test]\nmemory_limit=1M\n");
        assert_eq!(set_value("memory_limit = 1M ; 수업용\n[PATH=/w]\nmemory_limit=9M\n", "memory_limit", "2M"), "memory_limit = 2M ; 수업용\n[PATH=/w]\nmemory_limit=9M\n");
        assert_eq!(set_value("[HOST=a.test]\nmemory_limit=9M\n", "memory_limit", "2M"), "memory_limit = 2M\n\n[HOST=a.test]\nmemory_limit=9M\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn values_and_patterns() {
        assert!(fullmatch(SIZE, "256M") && fullmatch(SIZE, "-1") && !fullmatch(SIZE, "many") && !fullmatch(SIZE, "1T"));
        assert!(fullmatch(ZONE, "") && fullmatch(ZONE, "Asia/Seoul") && !fullmatch(ZONE, "Asia/") && fullmatch(ZONE, "Etc/GMT+9") && fullmatch(ZONE, "EST5EDT"));
        assert!(fullmatch(FLAG, "On") && !fullmatch(FLAG, "on"));
        assert_eq!(set_value("; x\nmemory_limit=1M\r\n", "memory_limit", "300M"), "; x\nmemory_limit = 300M\n");
        assert_eq!(set_value("; 처음\n\n", "date.timezone", ""), "; 처음\ndate.timezone = \"\"\n");
        assert_eq!(ext_name("/x/php_Redis.dll"), "redis");
        assert!(name_ok("redis") && name_ok("xdebug-3.3.0") && !name_ok("a b"));
        assert_eq!(pearrc("/t/php.ini"), "#PEAR_Config 0.9\na:1:{s:7:\"php_ini\";s:10:\"/t/php.ini\";}");
    }
}
