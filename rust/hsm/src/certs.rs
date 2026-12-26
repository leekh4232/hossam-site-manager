//! CA 와 발급한 인증서의 목록, 파일 저장, 이 컴퓨터의 CA 신뢰 등록. 관리 창과 MCP·명령줄 도구가 함께 부름.
//! 키는 경로만 돌려주고 내용은 답과 로그에 넣지 않음.
//!
//! 목록은 certs.json 에 파일 경로만 적음. 사이트는 지금처럼 sites.json 에 경로를 가지므로 이 목록이 없어도 그대로 뜸.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::issue::{self, Made};
use crate::manager;
use crate::sites::normpath;
use crate::tls::{self, hash, load_cert, parse_cert};
use crate::util::{self, HsmError, Result, WIN, paths};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
struct Entry {
    cert: String,
    key: String,
    /// 발급한 인증서만: 서명한 CA 인증서의 경로
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ca: Option<String>,
}

impl Entry {
    /// 이 항목의 인증서나 키 파일인지
    fn has(&self, file: &str) -> bool {
        same_file(file, &self.cert) || same_file(file, &self.key)
    }
}

#[derive(Serialize, Deserialize, Default, PartialEq)]
struct Store {
    cas: Vec<Entry>,
    certs: Vec<Entry>,
}

/// 목록을 바꾸는 일은 한 번에 하나씩만 함
static LOCK: Mutex<()> = Mutex::new(());

fn read() -> Result<Store> {
    let count = |s: &Store| format!("CA 와 인증서 {}개", s.cas.len() + s.certs.len());
    util::load_kept(&paths::certs(), "인증서 목록", "인증서 파일과 HTTPS 사이트는 그대로 있으니 CA 를 다시 가져오거나 남겨 둔 원본을 고쳐 씀", count).map_err(|e| HsmError(format!("{} 를 읽지 못함: {e}", paths::certs().display())))
}

fn write(store: &Store) -> Result<()> {
    let value = serde_json::to_value(store)?;
    util::write_json(&paths::certs(), &value)?;
    util::keep_backup(&paths::certs(), &value);
    Ok(())
}

/// 1970년부터 초 → 2027-03-28
pub fn date(t: f64) -> String {
    util::utc_iso(t)[..10].to_string()
}

/// 발급한 인증서의 (인증서 경로, 키 경로, CA 인증서 경로)
pub fn find_issued(cert: &str) -> Result<(String, String, String)> {
    let found = read()?.certs.into_iter().find(|e| same_file(&e.cert, cert));
    found.and_then(|e| Some((e.cert, e.key, e.ca?))).ok_or_else(|| HsmError(format!("발급한 목록에 없는 인증서: {cert}")))
}

// ---- 보기

/// 이어지는 IP 셋 이상을 192.168.0.1~254 처럼 줄임
fn compact(hosts: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < hosts.len() {
        let mut end = i;
        if let Ok(first) = hosts[i].parse::<Ipv4Addr>() {
            let [a, b, c, d] = first.octets();
            while let Some(last) = d.checked_add((end - i + 1) as u8) {
                if hosts.get(end + 1) != Some(&Ipv4Addr::new(a, b, c, last).to_string()) {
                    break;
                }
                end += 1;
            }
        }
        if end - i >= 2 {
            out.push(format!("{}~{}", hosts[i], hosts[end].rsplit('.').next().unwrap_or("")));
            i = end + 1;
        } else {
            out.push(hosts[i].clone());
            i += 1;
        }
    }
    out
}

fn view(e: &Entry, host: Option<&str>) -> Value {
    let mut out = json!({"cert": e.cert, "key": e.key, "ca": e.ca, "name": e.cert});
    let der = match load_cert(&e.cert).and_then(|d| tls::need("키", &e.key).map(|_| d)) {
        Ok(d) => d,
        Err(why) => {
            out["problem"] = json!(why.0);
            return out;
        }
    };
    let cert = parse_cert(&der).expect("load_cert 가 확인함");
    let hosts = tls::hosts(&cert);
    if let Some(name) = issue::name_of(&cert) {
        out["name"] = json!(name);
    }
    out["expires"] = json!(date(cert.not_after));
    let left = ((cert.not_after - util::now_secs()) / 86400.0).floor() as i64;
    out["daysLeft"] = json!(left);
    if left < 0 {
        out["problem"] = json!("만료됨");
    }
    if e.ca.is_some() {
        out["hosts"] = json!(compact(&hosts));
        out["missing"] = json!(host.filter(|h| !hosts.iter().any(|x| x == h)));
    } else {
        out["trust"] = json!(trust_state(&fingerprint(&der)));
    }
    out
}

fn op_certs() -> Result<Value> {
    let store = read()?;
    let host = util::lan_host();
    let mut hosts = vec!["localhost".to_string(), "127.0.0.1".into()];
    hosts.extend(host.clone());
    let range = host.as_ref().and_then(|h| h.parse::<Ipv4Addr>().ok()).map(|ip| {
        let [a, b, c, _] = ip.octets();
        format!("{a}.{b}.{c}.1~254")
    });
    Ok(json!({
        "cas": store.cas.iter().map(|e| view(e, None)).collect::<Vec<_>>(),
        "certs": store.certs.iter().map(|e| view(e, host.as_deref())).collect::<Vec<_>>(),
        "hosts": hosts, "range": range, "maxDays": issue::MAX_DAYS,
    }))
}

// ---- 쓰는 곳

/// 링크나 대소문자가 달라도 같은 파일인지
fn same_file(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        matches!((std::fs::metadata(a), std::fs::metadata(b)), (Ok(x), Ok(y)) if (x.dev(), x.ino()) == (y.dev(), y.ino()))
    }
    #[cfg(not(unix))]
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// 사이트와 가상 호스트의 보기에 적힌 인증서·키·CA 경로
fn refs(v: &Value) -> impl Iterator<Item = &str> {
    [&v["tls"]["cert"], &v["tls"]["key"], &v["ca"]["cert"], &v["cert"], &v["key"]].into_iter().filter_map(Value::as_str)
}

/// (사이트, Apache 가상 호스트) 중 wanted 인 것. sites.json 을 읽지 못한 상태면 오류
fn users(wanted: impl Fn(&Value) -> bool) -> Result<(Vec<Value>, Vec<Value>)> {
    let list = manager::call("list", &Map::new())?;
    let pick = |v: &Value| v.as_array().into_iter().flatten().filter(|x| wanted(x)).cloned().collect();
    Ok((pick(&list["sites"]), pick(&list["apache"]["vhosts"])))
}

fn manage(name: &str, args: Value) -> Result<Value> {
    manager::call(name, args.as_object().expect("부르는 쪽이 객체를 줌"))
}

/// 이 항목의 파일이나, 이 CA 가 서명한 인증서를 쓰는지
fn uses(v: &Value, e: &Entry, store: &Store) -> bool {
    let signed = |cert: &str| {
        let recorded = store.certs.iter().any(|c| c.ca.as_deref() == Some(&e.cert) && same_file(&c.cert, cert));
        recorded || matches!((load_cert(cert), load_cert(&e.cert)), (Ok(c), Ok(ca)) if tls::signed_by(&parse_cert(&c).unwrap(), &parse_cert(&ca).unwrap()))
    };
    refs(v).any(|r| e.has(r))
        || (e.ca.is_none() && [&v["tls"]["cert"], &v["cert"]].into_iter().filter_map(Value::as_str).any(signed))
}

/// 사이트와 가상 호스트의 HTTPS 를 끔. 포트는 그대로 둠
fn unset_https(sites: &[Value], vhosts: &[Value], used: impl Fn(&Value) -> bool) -> Result<()> {
    for s in sites {
        manage("cert_apply", json!({"id": s["id"], "cert": null}))?;
    }
    for _ in vhosts {
        // 하나를 바꾸면 다른 가상 호스트의 id 도 달라질 수 있어 다시 찾음
        let Some(v) = users(&used)?.1.into_iter().next() else { break };
        let kept: Map<String, Value> = ["id", "name", "root", "port", "aliases", "htaccess", "indexes"].into_iter().map(|k| (k.to_string(), v[k].clone())).collect();
        manager::call("vhost", &kept)?;
    }
    Ok(())
}

// ---- 만들기

fn text<'a>(args: &'a Map<String, Value>, k: &str, what: &str) -> Result<&'a str> {
    let t = args.get(k).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
    t.ok_or_else(|| HsmError(format!("{what} 적어 주세요")))
}

/// true·false 항목. 글자 등을 잘못 주면 반대로 움직이지 않게 오류로 알림
fn flag(args: &Map<String, Value>, k: &str) -> Result<Option<bool>> {
    match args.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => crate::bail!("{k} 는 true 또는 false"),
    }
}

fn abs_path(args: &Map<String, Value>, k: &str, what: &str) -> Result<PathBuf> {
    let p = Path::new(text(args, k, what)?);
    if !p.is_absolute() {
        crate::bail!("절대 경로로 적어야 함: {}", p.display());
    }
    Ok(normpath(p))
}

/// 인증서의 이름이자 파일 이름
fn file_name(args: &Map<String, Value>) -> Result<&str> {
    let name = text(args, "name", "이름을")?;
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    // Windows 에서 파일이 아니라 장치를 가리키는 이름
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if name.chars().count() > 64 || name.starts_with('.') || device || name.chars().any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c)) {
        crate::bail!("파일 이름으로 쓸 수 없는 이름: {name}");
    }
    Ok(name)
}

/// 없는 폴더를 본인만 쓰는 권한으로 만듦. 이미 있는 폴더는 그대로 둠
fn make_dir(dir: &Path) -> Result<()> {
    let Some(first) = dir.ancestors().take_while(|p| !p.exists()).last() else { return Ok(()) };
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    if WIN {
        util::only_me(first, "(OI)(CI)F")?;
    }
    Ok(())
}

/// 이미 있는 파일은 덮어쓰지 않음. 키는 내용을 쓰기 전에 본인만 읽는 권한으로 만듦
fn write_new(path: &Path, text: &str, private: bool) -> Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, if private { 0o600 } else { 0o644 });
    let mut file = opts.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => HsmError(format!("같은 이름의 파일이 이미 있어 저장하지 않음: {}", path.display())),
        _ => HsmError(format!("{} 를 만들지 못함: {e}", path.display())),
    })?;
    let filled = (|| {
        if WIN && private {
            util::only_me(path, "F")?;
        }
        Ok(file.write_all(text.as_bytes())?)
    })();
    if filled.is_err() {
        drop(file);
        let _ = std::fs::remove_file(path); // 방금 만든 파일
    }
    filled
}

/// 파일을 운영체제 휴지통으로 옮김. 이미 없는 파일은 넘어감
fn trash_files(files: &[&str]) -> Result<Vec<String>> {
    let mut moved: Vec<String> = Vec::new();
    for f in files {
        match std::fs::symlink_metadata(f) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(m) if !m.is_dir() => crate::trash::trash(Path::new(f))?,
            _ => crate::bail!("파일이 아니라 옮기지 않음: {f}"),
        }
        moved.push(f.to_string());
    }
    Ok(moved)
}

fn pair(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    (dir.join(format!("{name}.crt")), dir.join(format!("{name}.key")))
}

/// <폴더>/<이름>.crt 와 .key 로 저장하고 목록에 더함. 중간에 실패하면 방금 만든 파일을 지움
fn save(dir: &Path, name: &str, made: &Made, ca: Option<String>, mut store: Store) -> Result<Value> {
    make_dir(dir)?;
    let (cert, key) = pair(dir, name);
    write_new(&key, &made.key, true)?;
    if let Err(e) = write_new(&cert, &made.cert, false) {
        let _ = std::fs::remove_file(&key);
        return Err(e);
    }
    let entry = Entry { cert: cert.to_string_lossy().into_owned(), key: key.to_string_lossy().into_owned(), ca };
    let out = json!({"cert": entry.cert, "key": entry.key});
    if entry.ca.is_some() { &mut store.certs } else { &mut store.cas }.push(entry);
    if let Err(e) = write(&store) {
        let _ = std::fs::remove_file(&cert);
        let _ = std::fs::remove_file(&key);
        return Err(e);
    }
    Ok(out)
}

fn op_ca_create(args: &Map<String, Value>) -> Result<Value> {
    let name = file_name(args)?;
    let dir = abs_path(args, "dir", "저장 폴더를")?;
    let store = read()?;
    save(&dir, name, &issue::new_ca(name)?, None, store)
}

/// 이미 있는 CA 를 경로만 등록함. 파일은 복사하거나 고치지 않음
fn op_ca_add(args: &Map<String, Value>) -> Result<Value> {
    let cert = abs_path(args, "cert", "CA 인증서 파일을")?.to_string_lossy().into_owned();
    let key = abs_path(args, "key", "CA 키 파일을")?.to_string_lossy().into_owned();
    let mut store = read()?;
    if store.cas.iter().any(|e| same_file(&e.cert, &cert)) {
        crate::bail!("이미 등록한 CA: {cert}");
    }
    issue::load_ca(&cert, &key)?;
    store.cas.push(Entry { cert: cert.clone(), key, ca: None });
    write(&store)?;
    Ok(json!({"cert": cert}))
}

/// 192.168.0.1~254 를 IP 하나씩으로 풀고, 이름과 IP 의 모양을 확인함
fn expand(given: &[Value]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for h in given.iter().filter_map(Value::as_str).map(str::trim).filter(|h| !h.is_empty()) {
        let bad = || HsmError(format!("이름이나 IP 가 아님: {h}"));
        let mut found = Vec::new();
        if let Some((first, last)) = h.split_once('~') {
            let [a, b, c, d] = first.trim().parse::<Ipv4Addr>().map_err(|_| bad())?.octets();
            let last: u8 = last.trim().parse().map_err(|_| bad())?;
            if last < d {
                return Err(bad());
            }
            found.extend((d..=last).map(|n| Ipv4Addr::new(a, b, c, n).to_string()));
        } else if let Ok(ip) = h.parse::<std::net::IpAddr>() {
            found.push(ip.to_string());
        } else {
            let name = h.strip_prefix("*.").unwrap_or(h);
            let part = |p: &str| (1..=63).contains(&p.len()) && !p.starts_with('-') && !p.ends_with('-') && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
            // 숫자와 점뿐이면 잘못 적은 IP 임
            if h.len() > 253 || !name.split('.').all(part) || h.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
                return Err(bad());
            }
            found.push(h.to_ascii_lowercase());
        }
        for f in found {
            if !out.contains(&f) {
                out.push(f);
            }
        }
    }
    if out.is_empty() {
        crate::bail!("접속할 이름이나 IP 를 하나 이상 적어 주세요");
    }
    if out.len() > 1024 {
        crate::bail!("이름과 IP 는 1024개까지만 넣음");
    }
    Ok(out)
}

/// replace 면 같은 이름의 옛 파일을 휴지통으로 옮기고 새로 만들며, 그 인증서를 쓰던 곳은 새 파일을 읽게 함.
/// site 를 주면 발급한 뒤 그 사이트에 적용함
fn op_cert_issue(args: &Map<String, Value>) -> Result<Value> {
    let name = file_name(args)?;
    let dir = abs_path(args, "dir", "저장 폴더를")?;
    // 명령줄에서는 배열 대신 hosts=localhost,192.168.0.5 처럼 글자로 적기 쉬움
    let hosts = match args.get("hosts") {
        Some(Value::String(s)) => expand(&s.split([',', ' ']).map(Value::from).collect::<Vec<_>>()),
        v => expand(v.and_then(Value::as_array).map_or(&[], Vec::as_slice)),
    }?;
    let days = match args.get("days") {
        None | Some(Value::Null) => issue::MAX_DAYS,
        Some(v) => v.as_i64().filter(|d| (1..=issue::MAX_DAYS).contains(d)).ok_or_else(|| HsmError(format!("유효 기간은 1~{}일(macOS 가 더 긴 인증서를 거부함)", issue::MAX_DAYS)))?,
    };
    let site = args.get("site").filter(|v| !v.is_null());
    let lan = flag(args, "lan")?;
    match site {
        Some(id) => drop(manage("get", json!({"id": id}))?), // 없는 사이트면 발급하기 전에 멈춤
        None if lan.is_some() => crate::bail!("lan 은 site 와 함께 씀"),
        None => {}
    }
    let mut store = read()?;
    let ca = find_ca(&store, args)?;
    let made = issue::new_cert(&issue::load_ca(&ca.cert, &ca.key)?, name, &hosts, days)?;
    let (mut trashed, mut using) = (Vec::new(), (Vec::new(), Vec::new()));
    if flag(args, "replace")? == Some(true) {
        let (cert, key) = pair(&dir, name);
        let (cert, key) = (cert.to_string_lossy().into_owned(), key.to_string_lossy().into_owned());
        // 등록할 때와 대소문자나 링크가 다르게 적은 경로일 수 있어 파일로 견줌. 옮긴 뒤에는 견줄 수 없어 먼저 골라 둠
        let (old, others): (Vec<Entry>, Vec<Entry>) = store.certs.iter().cloned().partition(|e| same_file(&e.cert, &cert));
        for e in store.cas.iter().chain(&others) {
            if e.has(&cert) || e.has(&key) {
                crate::bail!("목록의 다른 CA 나 인증서({})가 쓰는 파일이라 바꾸지 않음. 다른 이름이나 폴더를 씀", e.cert);
            }
        }
        using = users(|v| refs(v).any(|r| same_file(r, &cert)))?;
        trashed = trash_files(&[&cert, &key])?;
        store.certs.retain(|e| !old.iter().any(|o| o.cert == e.cert));
    }
    let mut out = save(&dir, name, &made, Some(ca.cert.clone()), store)?;
    let applied = (|| {
        for s in &using.0 {
            let mut changes = json!({"id": s["id"], "tls": s["tls"]});
            if s["ca"].is_object() {
                changes["ca"] = json!({"cert": ca.cert, "port": s["ca"]["port"]});
            }
            manage("update", changes)?;
        }
        if !using.1.is_empty() {
            crate::apache::reload()?;
        }
        site.map(|id| manage("cert_apply", json!({"id": id, "cert": out["cert"], "lan": lan}))).transpose()
    })();
    match applied {
        Ok(view) => out["site"] = json!(view),
        Err(e) => crate::bail!("인증서는 발급했지만({}) 사이트에 적용하지 못함: {e}", out["cert"].as_str().unwrap_or("")),
    }
    out["trashed"] = json!(trashed);
    Ok(out)
}

fn find_ca(store: &Store, args: &Map<String, Value>) -> Result<Entry> {
    let cert = text(args, "ca", "CA 를")?;
    store.cas.iter().find(|e| same_file(&e.cert, cert)).cloned().ok_or_else(|| HsmError(format!("등록하지 않은 CA: {cert}")))
}

/// 목록에서 뺌. trash 면 파일도 휴지통으로 옮김. 쓰는 곳이 있으면 멈추고, force 면 그곳의 HTTPS 를 끄고 옮김.
/// trash 가 없으면 파일과 사이트 설정을 그대로 둠. 신뢰 등록은 어느 쪽이든 그대로임
fn op_cert_forget(args: &Map<String, Value>) -> Result<Value> {
    let cert = text(args, "cert", "인증서를")?;
    let mut store = read()?;
    let (trash, force) = (flag(args, "trash")? == Some(true), flag(args, "force")? == Some(true));
    let Some(entry) = store.cas.iter().chain(&store.certs).find(|e| same_file(&e.cert, cert)).cloned() else {
        crate::bail!("목록에 없는 인증서: {cert}");
    };
    let cert = entry.cert.as_str();
    let (mut trashed, mut unset) = (Vec::new(), Vec::new());
    if trash {
        let used = |v: &Value| uses(v, &entry, &store);
        let (sites, vhosts) = users(used)?;
        unset.extend(sites.iter().map(|s| format!("사이트 {}", s["id"].as_str().unwrap_or(""))));
        unset.extend(vhosts.iter().map(|v| format!("가상 호스트 {}:{}", v["name"].as_str().unwrap_or(""), v["port"])));
        if !force {
            if !unset.is_empty() {
                crate::bail!("쓰는 곳이 있어 치우지 않음: {}. force=true 를 주면 그곳의 HTTPS 를 끄고 치움", unset.join(", "));
            }
            if entry.ca.is_none() && load_cert(cert).is_ok_and(|der| trust_state(&fingerprint(&der)) != "no") {
                crate::bail!("이 컴퓨터가 신뢰하는 CA 라 치우지 않음. 먼저 ca_trust on=false 로 신뢰를 풂. force=true 를 주면 신뢰 등록을 남긴 채 치움");
            }
        }
        unset_https(&sites, &vhosts, used)?;
        // 목록의 다른 항목도 쓰는 파일은 남김
        let shared = |f: &str| store.cas.iter().chain(&store.certs).any(|e| e.cert != cert && e.has(f));
        let files: Vec<&str> = [entry.key.as_str(), entry.cert.as_str()].into_iter().filter(|f| !shared(f)).collect();
        trashed = trash_files(&files)?;
    }
    store.cas.retain(|e| e.cert != cert);
    store.certs.retain(|e| e.cert != cert);
    write(&store)?;
    Ok(json!({"trashed": trashed, "httpsOff": unset}))
}

// ---- 이 컴퓨터의 신뢰 등록. 현재 사용자 범위만 바꾸고, 운영체제가 띄우는 암호·확인 창은 그대로 거침

/// 운영체제가 인증서를 구별하는 SHA-1 지문
fn fingerprint(der: &[u8]) -> String {
    hash::<sha1::Sha1>(der).iter().map(|b| format!("{b:02X}")).collect()
}

/// user: 이 사용자가 신뢰함, all: 이 컴퓨터 전체에 등록됨(여기서 풀지 못함), no: 신뢰하지 않음
fn trust_state(sha1: &str) -> &'static str {
    let found = if WIN {
        // 사용자 저장소 조회에는 컴퓨터 전체 저장소의 것도 나오므로 전체를 먼저 봄
        let stored = |scope: &[&str]| util::run(&[&["certutil"], scope, &["-store", "Root", sha1]].concat(), None, &[], 15.0, None).0 == 0;
        (stored(&[]), stored(&["-user"]))
    } else {
        (mac_trusts(sha1, &["-d"]), mac_trusts(sha1, &[]))
    };
    match found {
        (true, _) => "all",
        (_, true) => "user",
        _ => "no",
    }
}

/// 신뢰 설정을 파일로 내보내 지문이 있는지 봄. 설정이 하나도 없으면 명령이 실패함
fn mac_trusts(sha1: &str, scope: &[&str]) -> bool {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let out = std::env::temp_dir().join(format!("hsm-trust-{}-{}.plist", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    util::run(&[&["/usr/bin/security", "trust-settings-export"], scope, &[&out.to_string_lossy()]].concat(), None, &[], 15.0, None);
    let text = std::fs::read(&out).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let _ = std::fs::remove_file(&out);
    text.contains(&format!("<key>{sha1}</key>"))
}

fn op_ca_trust(args: &Map<String, Value>) -> Result<Value> {
    const WAIT: f64 = 180.0; // 사용자가 암호·확인 창에 답할 시간
    let on = flag(args, "on")?.ok_or_else(|| HsmError("on 에 true(등록)나 false(해제)를 적어 주세요".into()))?;
    let ca = find_ca(&read()?, args)?;
    let der = load_cert(&ca.cert)?;
    if !parse_cert(&der).is_some_and(|c| c.is_ca) {
        crate::bail!("CA 인증서가 아님: {}", ca.cert);
    }
    let sha1 = fingerprint(&der);
    let keychain = util::home().join("Library/Keychains/login.keychain-db").to_string_lossy().into_owned();
    let cmd: Vec<&str> = match (WIN, on) {
        (true, true) => vec!["certutil", "-user", "-addstore", "Root", &ca.cert],
        (true, false) => vec!["certutil", "-user", "-delstore", "Root", &sha1],
        // 웹 접속에 쓰는 용도(ssl, basic)로만 신뢰함
        (false, true) => vec!["/usr/bin/security", "add-trusted-cert", "-r", "trustRoot", "-p", "ssl", "-p", "basic", "-k", &keychain, &ca.cert],
        (false, false) => vec!["/usr/bin/security", "remove-trusted-cert", &ca.cert],
    };
    let (code, out) = util::run(&cmd, None, &[], WAIT, None);
    let state = trust_state(&sha1);
    if code != 0 || (state == "no") == on {
        let what = if on { "신뢰 등록을" } else { "신뢰 해제를" };
        crate::bail!("{what} 마치지 못함: {}", out.trim());
    }
    if !WIN && !on {
        // 신뢰를 푼 뒤 키체인에 남은 공개 인증서도 지움
        util::run(&["/usr/bin/security", "delete-certificate", "-Z", &sha1, &keychain], None, &[], 15.0, None);
    }
    Ok(json!({"trust": state}))
}

pub fn call(name: &str, args: &Map<String, Value>) -> Option<Result<Value>> {
    type Op = fn(&Map<String, Value>) -> Result<Value>;
    let change: Op = match name {
        "certs" => return Some(op_certs()),
        // 암호 창을 기다리는 동안 다른 일을 막지 않게 잠그지 않음(목록은 바꾸지 않음)
        "ca_trust" => return Some(op_ca_trust(args)),
        "ca_create" => op_ca_create,
        "ca_add" => op_ca_add,
        "cert_issue" => op_cert_issue,
        "cert_forget" => op_cert_forget,
        _ => return None,
    };
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    Some(change(args))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 대소문자를 가리지 않는 디스크에서 다르게 적은 경로도 같은 파일로 봄(S26)
    #[test]
    fn same_file_by_content_place() {
        let dir = std::env::temp_dir().join(format!("hsm-same-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        std::fs::write(p("Site.crt"), "x").unwrap();
        std::fs::write(p("other.crt"), "x").unwrap();
        assert_eq!(same_file(&p("Site.crt"), &p("site.crt")), std::fs::metadata(p("site.crt")).is_ok());
        assert!(!same_file(&p("Site.crt"), &p("other.crt")) && !same_file(&p("no1"), &p("no2")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn expands_and_compacts_ranges() {
        let out = expand(&[json!("localhost"), json!("192.168.128.1~254"), json!("192.168.128.7")]).unwrap();
        assert_eq!(out.len(), 255);
        assert_eq!(compact(&out), ["localhost", "192.168.128.1~254"]);
        for bad in ["192.168.0.300", "a b", "192.168.0.9~3", "http://x"] {
            assert!(expand(&[json!(bad)]).is_err(), "{bad}");
        }
    }
}
