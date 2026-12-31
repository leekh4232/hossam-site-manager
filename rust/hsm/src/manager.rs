//! 사이트 목록을 들고 Caddy 와 앱을 그에 맞춰 돌리는 부분. 바깥에서는 call 만 부름. hsm/manager.py 대응.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::proc::{Proc, ProcState, cleanup_orphans};
use crate::sites::{EDITABLE, Kind, Site, State, check_site};
use crate::tls::{self, check_tls, read_ca};
use crate::util::{self, HsmError, Result, WIN, paths};
use crate::{caddy, runtime, watch};

use crate::apache;

const READY_SECONDS: u64 = 30;
const AUTO_PORTS: std::ops::Range<u16> = 24000..25000;
const INNER_PORTS: std::ops::Range<u16> = 23000..24000;

struct AppState {
    state: State,
    message: Option<String>,
}

struct App {
    proc: Arc<Proc>,
    /// 시작·중지를 한 번에 하나씩(Python 의 app.lock)
    lock: Mutex<()>,
    /// 패키지 설치를 한 번에 하나씩. lock 을 쥔 채 이 잠금을 기다릴 수 있으므로, 이것을 쥔 채 lock 을 기다리면 안 됨
    install: Mutex<()>,
    st: Mutex<AppState>,
    /// 시작·중지할 때마다 늘림. 설치하는 사이 바뀌었으면 옛 작업은 그만둠
    epoch: AtomicU64,
}

impl App {
    fn new(site_id: &str) -> Arc<App> {
        let id = site_id.to_string();
        let proc = Proc::new(&format!("site-{site_id}"), move |text| { let _ = util::append_log(&paths::app_log(&id), text); }, false);
        Arc::new(App { proc, lock: Mutex::new(()), install: Mutex::new(()), st: Mutex::new(AppState { state: State::Stopped, message: None }), epoch: AtomicU64::new(0) })
    }

    fn set(&self, state: State, message: Option<String>) {
        *self.st.lock().unwrap() = AppState { state, message };
    }

    fn state(&self) -> State {
        self.st.lock().unwrap().state
    }

    fn fail(&self, why: &str) {
        self.set(State::Error, Some(why.into()));
        self.proc.log(&format!("[hsm] {why}"));
    }
}

#[derive(Default)]
struct Mgr {
    sites: Mutex<Vec<Site>>,
    /// sites.json 을 읽지 못했으면 그 까닭. 그동안은 사이트를 바꾸지 않아 파일을 덮어쓰지 않음
    broken: Mutex<Option<String>>,
    apps: Mutex<HashMap<String, Arc<App>>>,
    /// 켜 두었지만 지금 열 수 없는 사이트와 그 까닭(인증서가 사라짐, 포트를 다른 프로그램이 씀 등)
    problems: Mutex<HashMap<String, String>>,
    /// Caddy 가 지금 열고 있는 포트. 우리가 연 포트를 「사용 중」으로 잘못 보지 않게 함
    served: Mutex<HashSet<u16>>,
    caddy_ready: AtomicBool,
    caddy_error: Mutex<Option<String>>,
}

static M: LazyLock<Mgr> = LazyLock::new(Mgr::default);
static CADDY: LazyLock<Arc<Proc>> =
    LazyLock::new(|| Proc::new("caddy", |text| { let _ = util::append_log(&paths::caddy_log(), text); }, true));
/// 사이트를 바꾸는 일은 한 번에 하나씩만 함
static LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn sites() -> Vec<Site> {
    M.sites.lock().unwrap().clone()
}

fn find(id: &str) -> Result<Site> {
    sites().into_iter().find(|s| s.id == id).ok_or_else(|| HsmError(format!("그런 사이트가 없음: {id}")))
}

/// taken: 지금 만드는 사이트가 이미 쓰기로 한 포트
fn free_port(ports: std::ops::Range<u16>, sites: &[Site], taken: &[u16]) -> Result<u16> {
    let used: HashSet<u16> = sites.iter().flat_map(Site::ports).chain(taken.iter().copied()).collect();
    let (start, end) = (ports.start, ports.end - 1);
    ports.into_iter().find(|p| !used.contains(p) && util::is_port_free(*p)).ok_or_else(|| HsmError(format!("{start}~{end} 에 빈 포트가 없음")))
}

fn port_problem(s: &Site, sites: &[Site]) -> Option<String> {
    let own = util::config().port;
    let served = M.served.lock().unwrap().clone();
    for p in s.outer_ports() {
        for other in sites {
            if other.id != s.id && other.ports().contains(&p) {
                return Some(format!("포트 {p} 는 {} 사이트가 씀", other.id));
            }
        }
        if p == own || (WIN && p as u32 == own as u32 + 1) {
            return Some(format!("포트 {p} 는 관리자가 씀"));
        }
        if !served.contains(&p) && !util::is_port_free(p) {
            return Some(format!("포트 {p} 를 다른 프로그램이 쓰고 있음"));
        }
    }
    None
}

/// 검사를 통과하면 Site 로 바꿔 돌려줌
fn check_new(mut m: Map<String, Value>) -> Result<Site> {
    let all = sites();
    fill_ports(&mut m, &all)?;
    check_site(&m)?;
    let s = Site::from_map(m)?;
    if let Some(why) = port_problem(&s, &all) {
        return Err(HsmError(why));
    }
    Ok(s)
}

/// 열 수 있는 사이트만 골라 Caddy 와 Apache 에 넘김. 한 사이트의 문제로 나머지가 멈추지 않게 함. strict 면 Apache 의 문제를 오류로 올림
fn apply(sites: &[Site], strict: bool) -> Result<()> {
    let (mut good, mut bad) = (Vec::new(), HashMap::new());
    for s in sites {
        if s.stopped {
            continue;
        }
        let why = match check_site(&s.to_map()) {
            Err(e) => Some(e.0),
            Ok(()) => port_problem(s, sites),
        };
        match why {
            Some(w) => {
                bad.insert(s.id.clone(), w);
            }
            None => good.push(s.clone()),
        }
    }
    let php: Vec<Site> = good.iter().filter(|s| s.kind == Kind::Php).cloned().collect();
    if let Err(e) = apache::apply_sites(&php) {
        if strict {
            return Err(e);
        }
        eprintln!("Apache 에 PHP 사이트를 맞추지 못함: {e}");
    }
    if M.caddy_ready.load(Ordering::SeqCst) {
        caddy::apply(&good)?;
        *M.served.lock().unwrap() = good.iter().flat_map(Site::outer_ports).collect();
    }
    *M.problems.lock().unwrap() = bad;
    Ok(())
}

/// 새 목록을 적용하고 저장함. 저장할 수 있는지 먼저 확인하고, 어느 쪽이든 실패하면 이전 상태로 되돌림. strict 는 apply 와 같음
fn commit(new: Vec<Site>, strict: bool) -> Result<()> {
    let list = Value::Array(new.iter().map(|s| Value::Object(s.to_map())).collect());
    let file = util::stage_json(&paths::sites(), &list)?;
    if let Err(e) = apply(&new, strict).and_then(|_| file.place()) {
        let _ = apply(&sites(), false);
        return Err(e);
    }
    util::keep_backup(&paths::sites(), &list);
    *M.sites.lock().unwrap() = new;
    Ok(())
}

fn load_sites() -> Result<Vec<Site>> {
    util::load_kept(&paths::sites(), "사이트 목록", "사이트 폴더는 그대로 있으니 다시 추가하거나 남겨 둔 원본을 고쳐 씀", |list: &Vec<Site>| format!("사이트 {}개", list.len()))
}

/// Apache 의 문제는 PHP 사이트를 켤 때만 막음
fn replace(s: &Site) -> Result<()> {
    commit(sites().into_iter().map(|x| if x.id == s.id { s.clone() } else { x }).collect(), s.kind == Kind::Php && !s.stopped)
}

/// 앱이 응답하면 준비된 것으로 봄. /healthz 가 없는 앱(404)도 받고 5xx 만 준비 전으로 봄
fn responds(port: u16) -> bool {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut c) = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else { return false };
    let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
    matches!(util::http_request(&mut c, "GET", "/healthz", None), Ok((status, _)) if status < 500)
}

fn app_for(id: &str) -> Arc<App> {
    M.apps.lock().unwrap().entry(id.to_string()).or_insert_with(|| App::new(id)).clone()
}

fn start_app(s: &Site) {
    if !s.has_app() {
        return;
    }
    let app = app_for(&s.id);
    let epoch = {
        let _g = app.lock.lock().unwrap();
        app.set(State::Installing, None);
        app.epoch.fetch_add(1, Ordering::SeqCst) + 1
    };
    let s = s.clone();
    std::thread::spawn(move || {
        let stale = || app.epoch.load(Ordering::SeqCst) != epoch;
        let prepared = {
            let _g = app.install.lock().unwrap_or_else(|e| e.into_inner());
            if stale() {
                return;
            }
            runtime::prepare(&s, &|t| app.proc.log(t), &stale)
        };
        let spec = match prepared {
            Ok(spec) => spec,
            Err(e) => {
                if !stale() {
                    app.fail(&e.0);
                }
                return;
            }
        };
        let _g = app.lock.lock().unwrap();
        if stale() {
            return;
        }
        app.set(State::Starting, None);
        let (a, port) = (app.clone(), s.inner_port.unwrap_or(0));
        let on_start = Arc::new(move |pid: u32| {
            let current = || a.epoch.load(Ordering::SeqCst) == epoch && a.proc.pid() == Some(pid);
            a.st.lock().unwrap().state = State::Starting;
            let end = Instant::now() + Duration::from_secs(READY_SECONDS);
            while Instant::now() < end {
                if !current() {
                    return;
                }
                if responds(port) {
                    if current() {
                        a.set(State::Running, None);
                    }
                    return;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            if current() {
                a.fail(&format!("{READY_SECONDS}초 안에 앱이 응답하지 않아 멈춤"));
                a.proc.stop(None);
            }
        });
        app.proc.start(spec, on_start);
    });
}

fn stop_app(id: &str) {
    let Some(app) = M.apps.lock().unwrap().get(id).cloned() else { return };
    let _g = app.lock.lock().unwrap();
    app.epoch.fetch_add(1, Ordering::SeqCst);
    // 하던 설치가 취소돼 끝날 때까지 기다림. 그 전에 폴더를 지우거나 관리자가 끝나면 설치만 남음
    drop(app.install.lock().unwrap_or_else(|e| e.into_inner()));
    app.proc.stop(None);
    app.set(State::Stopped, None);
}

fn view(s: &Site) -> Value {
    let app = M.apps.lock().unwrap().get(&s.id).cloned();
    let (mut state, mut message) = (State::Stopped, None);
    if !s.stopped {
        (state, message) = if s.is_static() {
            (State::Running, None)
        } else if s.kind == Kind::Php {
            apache::site_state(s)
        } else if let Some(a) = &app {
            let st = a.st.lock().unwrap();
            (st.state, st.message.clone())
        } else {
            (State::Starting, None)
        };
        if let Some(a) = &app {
            match a.proc.state() {
                ProcState::Crashed => (state, message) = (State::Error, Some("앱이 5분 안에 5번 종료돼 멈춤. 로그를 확인".into())),
                ProcState::Backoff => (state, message) = (State::Starting, Some("앱이 종료돼 다시 띄우는 중. 로그를 확인".into())),
                _ => {}
            }
        }
        let ready = M.caddy_ready.load(Ordering::SeqCst);
        let why = M.problems.lock().unwrap().get(&s.id).cloned().or_else(|| if ready { None } else { M.caddy_error.lock().unwrap().clone() });
        if let Some(w) = why {
            (state, message) = (State::Error, Some(w));
        } else if !ready {
            (state, message) = (State::Starting, Some("웹 서버(Caddy)를 준비하는 중".into()));
        }
    }
    let mut warnings = Vec::new();
    if let Some(t) = &s.tls {
        // 문제는 message 에 나옴
        if let Ok(left) = check_tls(&t.cert, &t.key) {
            if left < 30 {
                warnings.push(format!("인증서가 {left}일 뒤 만료됨"));
            }
        }
    }
    let host = if s.lan { util::lan_host() } else { None };
    let site_cert = s.tls.as_ref().and_then(|t| tls::load_cert(&t.cert).ok());
    let site_cert = site_cert.as_deref().and_then(tls::parse_cert);
    if let (Some(c), Some(h)) = (&site_cert, &host) {
        if !tls::hosts(c).contains(h) {
            warnings.push(format!("지금 접속 주소 {h} 가 인증서에 없어 다른 기기의 브라우저가 경고함. 이 주소를 넣은 인증서를 새로 발급해 고름"));
        }
    }
    if s.auth.is_some() && s.lan && s.tls.is_none() {
        warnings.push("HTTPS 가 아니라 비밀번호가 암호화되지 않고 전송됨".to_string());
    }
    let scheme = if s.tls.is_some() { "https" } else { "http" };
    // 비밀번호 해시와 환경 변수 값은 목록에 넣지 않음
    let mut out: Map<String, Value> = s.to_map().into_iter().filter(|(k, _)| !["auth", "vars", "stopped", "innerPort"].contains(&k.as_str())).collect();
    out.insert("state".into(), json!(state));
    out.insert("message".into(), json!(message));
    out.insert("warnings".into(), json!(warnings));
    out.insert("url".into(), json!(format!("{scheme}://127.0.0.1:{}/", s.port)));
    out.insert("lanUrl".into(), json!(host.map(|h| format!("{scheme}://{h}:{}/", s.port))));
    out.insert("certExpires".into(), json!(site_cert.map(|c| crate::certs::date(c.not_after))));
    out.insert("authUser".into(), json!(s.auth.as_ref().map(|a| a.user.clone())));
    out.insert("varNames".into(), json!(s.vars.as_ref().map(|v| v.keys().cloned().collect::<Vec<_>>()).unwrap_or_default()));
    Value::Object(out)
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// 준 항목만 덮어씀. null 은 항목을 지우고, 기본값이 있는 항목은 기본값으로 돌아감
fn patched(s: &Map<String, Value>, args: &Map<String, Value>) -> Result<Map<String, Value>> {
    let mut out = s.clone();
    for (k, v) in args {
        if !EDITABLE.contains(&k.as_str()) {
            crate::bail!("바꿀 수 없는 항목: {k}");
        }
        if v.is_null() {
            out.remove(k);
        } else if k == "vars" {
            let Some(new) = v.as_object() else { crate::bail!("vars 는 {{\"이름\": \"값\"}} 형식") };
            let mut merged = out.get("vars").and_then(Value::as_object).cloned().unwrap_or_default();
            for (n, x) in new {
                merged.insert(n.clone(), x.clone());
            }
            merged.retain(|_, x| !x.is_null());
            out.insert("vars".into(), Value::Object(merged));
        } else if k == "auth" {
            let user = v.get("user").and_then(Value::as_str);
            let password = v.get("password").cloned().unwrap_or(Value::Null);
            let user_ok = user.is_some_and(|u| (1..=64).contains(&u.chars().count()) && u.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)));
            if !v.is_object() || !user_ok {
                crate::bail!("사용자 이름은 영문·숫자·. _ - 로 64자까지");
            }
            let old = s.get("auth").filter(|a| truthy(a));
            if !truthy(&password) && old.is_none() {
                crate::bail!("비밀번호가 필요함");
            }
            let hash = if truthy(&password) {
                let plain = match &password {
                    Value::String(p) => p.clone(),
                    other => other.to_string(),
                };
                Value::String(caddy::hash_password(&plain)?)
            } else {
                old.and_then(|a| a.get("hash")).cloned().unwrap_or(Value::Null)
            };
            out.insert("auth".into(), json!({"user": user, "hash": hash}));
        } else {
            out.insert(k.clone(), v.clone());
        }
    }
    let kind = s.get("kind").and_then(Value::as_str).unwrap_or("");
    let has_app = matches!(kind, "flask" | "express" | "hono");
    let mut merged = Map::new();
    merged.insert("lan".into(), json!(false));
    merged.insert("maxBodyMB".into(), json!(5));
    if !has_app {
        let dir = out.get("dir").map(|d| d.as_str().map(str::to_string).unwrap_or_else(|| d.to_string())).unwrap_or_else(|| "None".into());
        merged.insert("root".into(), json!(if Path::new(&dir).join("public").is_dir() { "public" } else { "." }));
    }
    if kind == "php" {
        merged.insert("maxConcurrent".into(), json!(50));
    }
    if has_app {
        merged.insert("entry".into(), json!(match kind { "flask" => "wsgi:app", "hono" => "dist/index.js", _ => "server.js" }));
        merged.insert("reload".into(), json!(false));
        merged.insert("maxConcurrent".into(), json!(50));
    }
    for (k, v) in out {
        merged.insert(k, v);
    }
    Ok(merged)
}

// ---- 명령. 모두 JSON 으로 바꿀 수 있는 값을 돌려줌

fn op_list() -> Result<Value> {
    // autostart: 트레이에서 바꾼 자동 시작을 창의 체크 상자가 따라가게 함(창의 NEEDS.md)
    // apps: 설치되어 있지 않은 앱의 「…로 열기」 단추를 창이 막게 함
    Ok(json!({"version": crate::VERSION, "sites": sites().iter().map(view).collect::<Vec<_>>(), "apache": apache::listing(), "autostart": crate::autostart::enabled(), "apps": crate::editor::apps_view(), "notice": util::notice()}))
}

/// 편집 화면용. 환경 변수 값까지 돌려줌
fn op_get(id: &str) -> Result<Value> {
    let s = find(id)?;
    let mut v = view(&s);
    v["vars"] = json!(s.vars.clone().unwrap_or_default());
    Ok(v)
}

fn op_add(id: &Value, kind: &Value, dir: &Value, rest: &Map<String, Value>) -> Result<Value> {
    let all = sites();
    if all.iter().any(|s| Value::from(s.id.as_str()) == *id) {
        crate::bail!("이미 있는 이름: {}", id.as_str().map(str::to_string).unwrap_or_else(|| id.to_string()));
    }
    if !kind.as_str().is_some_and(|k| ["static", "flask", "express", "hono", "php"].contains(&k)) {
        crate::bail!("종류는 static, flask, express, hono, php 중 하나");
    }
    let mut base = Map::new();
    base.insert("id".into(), id.clone());
    base.insert("kind".into(), kind.clone());
    base.insert("stopped".into(), json!(false));
    let mut args = Map::new();
    args.insert("dir".into(), dir.clone());
    args.extend(rest.clone());
    let mut m = patched(&base, &args)?;
    if m.get("port").is_none_or(Value::is_null) {
        m.insert("port".into(), json!(free_port(AUTO_PORTS, &all, &[port_in(m.get("ca"))])?));
    }
    let s = check_new(m)?;
    let mut new = all;
    new.push(s.clone());
    commit(new, s.kind == Kind::Php)?;
    start_app(&s);
    Ok(view(&s))
}

fn op_update(id: &str, changes: &Map<String, Value>) -> Result<Value> {
    let old = find(id)?;
    let s = check_new(patched(&old.to_map(), changes)?)?;
    replace(&s)?;
    let changed = old.dir != s.dir || old.entry != s.entry || old.data_dir != s.data_dir || old.vars != s.vars || old.inner_port != s.inner_port;
    if s.has_app() && !s.stopped && changed {
        stop_app(id);
        start_app(&s);
    }
    Ok(view(&s))
}

/// {"port": 숫자} 의 포트. 없거나 틀리면 0
fn port_in(v: Option<&Value>) -> u16 {
    v.and_then(|v| v.get("port")).and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()).unwrap_or(0)
}

/// CA 내려받기 포트를 비워 두면(null) 빈 포트를 고름. 앱의 안쪽 포트가 없거나 바깥 포트와 겹치면 새로 고름
fn fill_ports(m: &mut Map<String, Value>, sites: &[Site]) -> Result<()> {
    let port = m.get("port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()).unwrap_or(0);
    if m.get("ca").and_then(|c| c.get("port")).is_some_and(Value::is_null) {
        m["ca"]["port"] = json!(free_port(AUTO_PORTS, sites, &[port])?);
    }
    let outer = [port, port_in(m.get("ca"))];
    let inner = m.get("innerPort").and_then(Value::as_u64);
    if m.get("kind").is_some_and(|k| k != "static") && inner.is_none_or(|p| outer.iter().any(|o| u64::from(*o) == p)) {
        m.insert("innerPort".into(), json!(free_port(INNER_PORTS, sites, &outer)?));
    }
    Ok(())
}

/// 발급한 인증서와 그 공개 CA 를 사이트에 적용함. cert 가 null 이면 HTTPS 를 끔. 다른 기기 접속은 lan 을 줄 때만 바꿈
fn op_cert_apply(id: &str, cert: &Value, lan: Option<&Value>) -> Result<Value> {
    let mut changes = Map::new();
    if cert.is_null() {
        changes.insert("tls".into(), Value::Null);
        changes.insert("ca".into(), Value::Null);
    } else {
        let (cert, key, ca) = crate::certs::find_issued(&id_text(Some(cert)))?;
        let port = find(id)?.ca.map(|c| c.port);
        changes.insert("tls".into(), json!({"cert": cert, "key": key}));
        changes.insert("ca".into(), json!({"cert": ca, "port": port}));
    }
    if let Some(lan) = lan.filter(|v| !v.is_null()) {
        changes.insert("lan".into(), lan.clone());
    }
    op_update(id, &changes)
}

fn op_remove(id: &str) -> Result<Value> {
    let s = find(id)?;
    commit(sites().into_iter().filter(|x| x.id != s.id).collect(), false)?;
    stop_app(id);
    M.apps.lock().unwrap().remove(id);
    clear_logs(id);
    let _ = std::fs::remove_dir_all(paths::envs(id));
    Ok(json!({"removed": id}))
}

/// 지운 사이트의 로그를 없앰. Caddy 는 한 번 연 접속 기록을 끝날 때까지 쥐고 있어, 지우면 같은 이름으로 다시 추가한
/// 사이트의 기록이 사라지고 Windows 에서는 지워지지도 않음. 그래서 비우기만 하고 빈 폴더는 다음에 켤 때 지움
fn clear_logs(id: &str) {
    let access = paths::access_log(id);
    for f in std::fs::read_dir(paths::site_logs(id)).into_iter().flatten().flatten().map(|f| f.path()) {
        let _ = if f == access { std::fs::File::create(f).map(|_| ()) } else { std::fs::remove_file(f) };
    }
    let _ = std::fs::remove_dir(paths::site_logs(id));
}

/// 지운 사이트가 남긴 빈 로그 폴더를 지움. Caddy 를 켜기 전에 부름
fn remove_empty_logs() {
    for dir in std::fs::read_dir(paths::logs()).into_iter().flatten().flatten().map(|d| d.path()).filter(|d| d.is_dir()) {
        let access = dir.join("access.log");
        if access.metadata().is_ok_and(|m| m.len() == 0) {
            let _ = std::fs::remove_file(access);
        }
        let _ = std::fs::remove_dir(dir);
    }
}

/// 켤 사이트. 꺼져 있는 동안 다른 프로그램이 안쪽 포트를 가져갔으면 새로 고름
fn to_start(s: &Site) -> Result<Site> {
    let mut m = s.to_map();
    m.insert("stopped".into(), json!(false));
    let ours = !s.stopped
        && if s.kind == Kind::Php {
            apache::running().unwrap_or(true)
        } else {
            M.apps.lock().unwrap().get(&s.id).is_some_and(|a| a.proc.pid().is_some())
        };
    if !ours && s.inner_port.is_some_and(|p| !util::is_port_free(p)) {
        m.remove("innerPort");
    }
    check_new(m)
}

fn op_start(id: &str) -> Result<Value> {
    let old = find(id)?;
    let s = to_start(&old)?;
    replace(&s)?;
    if s.inner_port != old.inner_port {
        stop_app(id);
    }
    let app = M.apps.lock().unwrap().get(id).cloned();
    if app.is_none_or(|a| matches!(a.state(), State::Stopped | State::Error) || a.proc.state() == ProcState::Crashed) {
        start_app(&s);
    }
    Ok(view(&s))
}

fn op_stop(id: &str) -> Result<Value> {
    let mut s = find(id)?;
    s.stopped = true;
    replace(&s)?;
    stop_app(id);
    Ok(view(&s))
}

fn op_restart(id: &str) -> Result<Value> {
    let s = to_start(&find(id)?)?;
    replace(&s)?;
    stop_app(id);
    if s.kind == Kind::Php {
        apache::reload()?;
    }
    start_app(&s);
    Ok(view(&s))
}

fn op_logs(id: &str, kind: Option<&Value>, lines: Option<&Value>) -> Result<Value> {
    let s = find(id)?;
    let kind = match kind {
        Some(Value::String(k)) => k.clone(),
        Some(v) if truthy(v) => v.to_string(),
        _ => if s.is_static() { "access" } else { "app" }.to_string(),
    };
    let path = if kind == "access" { caddy::access_log(id) } else { paths::app_log(id) };
    let n = match lines {
        None => 200,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(200.0) as i64,
        Some(Value::String(t)) => t.trim().parse::<i64>().map_err(|_| HsmError(format!("invalid literal for int() with base 10: '{t}'")))?,
        Some(Value::Bool(b)) => *b as i64,
        Some(v) => crate::bail!("int() argument must be a string, a bytes-like object or a real number, not '{v}'"),
    };
    let keep = n.clamp(1, 2000) as usize;
    let text = tail(&path, keep);
    let rows: Vec<&str> = text.lines().collect();
    let rows = &rows[rows.len().saturating_sub(keep)..];
    let out: Vec<String> = if kind == "access" { rows.iter().map(|l| access_line(l)).collect() } else { rows.iter().map(|l| l.to_string()).collect() };
    Ok(json!({"id": id, "kind": kind, "path": path.to_string_lossy(), "text": out.join("\n")}))
}

/// 파일 끝의 줄 keep 개 남짓. 로그는 계속 커지므로 통째로 읽지 않고 끝에서부터 64KB 씩 읽음
fn tail(path: &Path, keep: usize) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let mut end = f.seek(SeekFrom::End(0)).unwrap_or(0);
    let mut buf: Vec<u8> = Vec::new();
    // 마지막 줄 끝의 줄바꿈 하나는 줄로 세지 않으므로 keep 개보다 하나 더 찾음
    while end > 0 && buf.iter().filter(|b| **b == b'\n').count() <= keep {
        let start = end.saturating_sub(64 * 1024);
        let mut chunk = vec![0u8; (end - start) as usize];
        if f.seek(SeekFrom::Start(start)).is_err() || f.read_exact(&mut chunk).is_err() {
            break;
        }
        chunk.extend_from_slice(&buf);
        buf = chunk;
        end = start;
    }
    if end > 0 {
        // 맨 앞은 잘린 줄일 수 있어 버림
        let cut = buf.iter().position(|b| *b == b'\n').map_or(0, |i| i + 1);
        buf.drain(..cut);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn access_line(line: &str) -> String {
    let f = || -> Option<String> {
        let j: Value = serde_json::from_str(line).ok()?;
        let r = j.get("request")?;
        let ts = util::utc_iso(j.get("ts")?.as_f64()?);
        let ms = j.get("duration")?.as_f64()? * 1000.0;
        let t = |v: &Value| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
        Some(format!("{ts} {} {} {} {} {:.0}ms", j.get("status")?, t(r.get("method")?), t(r.get("uri")?), t(r.get("remote_ip")?), ms))
    };
    f().unwrap_or_else(|| line.to_string())
}

fn op_share(id: &str) -> Result<Value> {
    let s = find(id)?;
    if !s.lan {
        crate::bail!("이 컴퓨터에서만 열리는 사이트임. 「다른 기기 접속」을 켜야 공유할 수 있음");
    }
    let Some(host) = util::lan_host() else { crate::bail!("이 컴퓨터의 네트워크 주소를 찾지 못함") };
    let mut ca = Value::Null;
    if let (Some(c), Some(t)) = (&s.ca, &s.tls) {
        ca = json!({"url": format!("http://{host}:{}{}", c.port, caddy::CA_PATH), "sha256": read_ca(&c.cert, &t.cert, &t.key)?.1});
    }
    Ok(json!({"url": view(&s)["lanUrl"], "ca": ca}))
}

/// Python 이 키워드 인자를 맞출 때 내는 TypeError 와 같은 글
fn take<'a>(name: &str, args: &'a Map<String, Value>, required: &[&str], optional: &[&str], rest: bool) -> Result<Vec<Option<&'a Value>>> {
    if !rest {
        if let Some(k) = args.keys().find(|k| !required.contains(&k.as_str()) && !optional.contains(&k.as_str())) {
            crate::bail!("인자가 맞지 않음: op_{name}() got an unexpected keyword argument '{k}'");
        }
    }
    let missing: Vec<String> = required.iter().filter(|r| !args.contains_key(**r)).map(|r| format!("'{r}'")).collect();
    if !missing.is_empty() {
        let list = match missing.len() {
            1 => missing[0].clone(),
            _ => format!("{} and {}", missing[..missing.len() - 1].join(", "), missing.last().unwrap()),
        };
        let s = if missing.len() == 1 { "" } else { "s" };
        crate::bail!("인자가 맞지 않음: op_{name}() missing {} required positional argument{s}: {list}", missing.len());
    }
    Ok(required.iter().chain(optional).map(|k| args.get(*k)).collect())
}

fn id_text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

/// 사이트 명령(list, get, add, update, remove, start, stop, restart, logs, share). 맡지 않는 이름이면 None
fn site_call(name: &str, args: &Map<String, Value>) -> Option<Result<Value>> {
    let only_id = |f: fn(&str) -> Result<Value>| -> Result<Value> { f(&id_text(take(name, args, &["id"], &[], false)?[0])) };
    Some(match name {
        "list" => take(name, args, &[], &[], false).and_then(|_| op_list()),
        "get" => only_id(op_get),
        "remove" => only_id(op_remove),
        "start" => only_id(op_start),
        "stop" => only_id(op_stop),
        "restart" => only_id(op_restart),
        "share" => only_id(op_share),
        "logs" => take(name, args, &["id"], &["kind", "lines"], false).and_then(|v| op_logs(&id_text(v[0]), v[1], v[2])),
        "add" => take(name, args, &["id", "kind", "dir"], &[], true).and_then(|v| {
            let rest: Map<String, Value> = args.iter().filter(|(k, _)| !["id", "kind", "dir"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
            op_add(v[0].unwrap(), v[1].unwrap(), v[2].unwrap(), &rest)
        }),
        "update" => take(name, args, &["id"], &[], true).and_then(|v| {
            let changes: Map<String, Value> = args.iter().filter(|(k, _)| k.as_str() != "id").map(|(k, v)| (k.clone(), v.clone())).collect();
            op_update(&id_text(v[0]), &changes)
        }),
        "cert_apply" => take(name, args, &["id", "cert"], &["lan"], false).and_then(|v| op_cert_apply(&id_text(v[0]), v[1].unwrap(), v[2])),
        _ => return None,
    })
}

/// 잠금 없이 부르는 사이트 명령(Python 의 _READ_ONLY 중 사이트 명령)
const READ_ONLY: &[&str] = &["list", "get", "logs", "share"];

/// 명령 하나를 처리함. 이름과 인자는 tools.rs 와 HTTP 규격(PORTING.md)을 따름.
/// 사이트 명령은 여기서, 나머지는 각 모듈의 call 이 맡음.
/// 사이트를 바꾸는 명령은 사이트 잠금을 쥠. Apache·PHP 를 바꾸는 명령은 apache::lock() 이 막음(apply_sites 도 같은 잠금을 씀)
pub fn call(name: &str, args: &Map<String, Value>) -> Result<Value> {
    if matches!(name, "list" | "get" | "add" | "update" | "remove" | "start" | "stop" | "restart" | "logs" | "share" | "cert_apply") {
        if let Some(why) = M.broken.lock().unwrap().clone() {
            return Err(HsmError(why));
        }
        let _g = (!READ_ONLY.contains(&name)).then(lock);
        return site_call(name, args).unwrap();
    }
    if name == "notice" {
        // 창이 보여 준 뒤에는 다시 알리지 않게 지움
        let text = util::notice();
        let _ = std::fs::remove_file(paths::notice());
        return Ok(json!({"text": text}));
    }
    type Call = fn(&str, &Map<String, Value>) -> Option<Result<Value>>;
    let modules: [Call; 8] = [
        crate::apache::call,
        crate::php::call,
        crate::detect::call,
        crate::editor::call,
        crate::autostart::call,
        crate::update::call,
        crate::mcp_setup::call,
        crate::certs::call,
    ];
    modules.iter().find_map(|f| f(name, args)).unwrap_or_else(|| Err(HsmError(format!("없는 명령: {name}"))))
}

fn caddy_started(pid: u32) {
    {
        let _g = lock();
        M.caddy_ready.store(false, Ordering::SeqCst);
        M.served.lock().unwrap().clear();
        match caddy::wait_ready() {
            Ok(()) => return serve(),
            Err(e) => caddy_failed(e),
        }
    }
    // 느린 컴퓨터에서 늦게 떠도 사이트를 엶. 기다리는 동안 다른 명령은 막지 않음
    while CADDY.pid() == Some(pid) {
        if caddy::wait_ready().is_ok() {
            let _g = lock();
            if CADDY.pid() == Some(pid) {
                serve();
            }
            return;
        }
    }
}

/// 뜬 Caddy 에 사이트를 넘김
fn serve() {
    M.caddy_ready.store(true, Ordering::SeqCst);
    match apply(&sites(), false) {
        Ok(()) => *M.caddy_error.lock().unwrap() = None,
        Err(e) => caddy_failed(e),
    }
}

fn caddy_failed(e: HsmError) {
    CADDY.log(&format!("[hsm] {e}"));
    *M.caddy_error.lock().unwrap() = Some(e.0);
}

/// reload 를 켠 사이트의 코드가 바뀌면 다시 시작함. 저장이 이어지는 동안은 기다려 한 번만 다시 시작함
fn watch_code() {
    type Key = (String, String, Option<String>);
    let mut known: BTreeMap<Key, watch::Snapshot> = BTreeMap::new(); // 지금 떠 있는 코드
    let mut last: BTreeMap<Key, watch::Snapshot> = BTreeMap::new(); // 바로 앞에 훑은 결과
    loop {
        let began = Instant::now();
        let mut now = BTreeMap::new();
        for s in sites() {
            if !s.has_app() || s.stopped || s.reload != Some(true) {
                continue;
            }
            let key = (s.id.clone(), s.dir.clone(), s.data_dir.clone());
            let files = watch::snapshot(&s.dir, s.data_dir.as_deref());
            now.insert(key.clone(), files.clone());
            let old = known.entry(key.clone()).or_insert_with(|| files.clone()).clone();
            let app = M.apps.lock().unwrap().get(&s.id).cloned();
            // 설치 도중에 다시 시작하면 같은 폴더에 두 번 설치하게 되므로 끝난 뒤에 함
            let Some(app) = app else { continue };
            if files == old || Some(&files) != last.get(&key) || app.state() == State::Installing {
                continue;
            }
            {
                let _g = lock();
                if !sites().contains(&s) {
                    continue; // 훑는 사이 설정이 바뀌거나 꺼짐
                }
                let mut changed: Vec<&String> = files.keys().chain(old.keys()).filter(|n| files.get(*n) != old.get(*n)).collect();
                changed.sort();
                changed.dedup();
                let shown: Vec<&str> = changed.iter().take(5).map(|s| s.as_str()).collect();
                app.proc.log(&format!("[hsm] 코드가 바뀌어 다시 시작함: {}{}", shown.join(", "), if changed.len() > 5 { " 등" } else { "" }));
                stop_app(&s.id);
                start_app(&s);
            }
            known.insert(key, files);
        }
        known.retain(|k, _| now.contains_key(k));
        last = now;
        // 폴더가 커서 오래 걸리면 그만큼 드물게 훑음
        std::thread::sleep(Duration::from_secs(1).max(began.elapsed() * 10));
    }
}

/// Apache 가 쓰는 PHP 사이트의 로그는 앱의 로그와 달리 우리를 거치지 않으므로 따로 크기를 봄
fn watch_php_logs() {
    loop {
        let php: Vec<Site> = sites().into_iter().filter(|s| s.kind == Kind::Php).collect();
        if let Err(e) = apache::rotate_logs(&php) {
            eprintln!("PHP 사이트의 로그를 넘기지 못함: {e}");
        }
        std::thread::sleep(Duration::from_secs(30));
    }
}

/// 관리자를 켤 때 한 번 부름. Caddy 를 내려받을 때까지 돌아오지 않을 수 있어 별도 스레드에서 부름
pub fn start() {
    {
        let _g = lock();
        match load_sites() {
            Ok(list) => *M.sites.lock().unwrap() = list,
            Err(e) => {
                let why = format!("{} 를 읽지 못해 사이트를 다루지 않음: {e}", paths::sites().display());
                eprintln!("{why}");
                *M.broken.lock().unwrap() = Some(why);
            }
        }
        cleanup_orphans();
        for mut s in sites() {
            if s.stopped || !s.has_app() {
                continue;
            }
            if let Ok(new) = to_start(&s)
                && new.inner_port != s.inner_port
                && replace(&new).is_ok()
            {
                s = new;
            }
            start_app(&s);
        }
    }
    std::thread::spawn(watch_code);
    std::thread::spawn(watch_php_logs);
    crate::legacy::update_apache();
    if let Err(e) = apache::hide_in_vhosts() {
        eprintln!("가상 호스트에 숨김 규칙을 넣지 못함: {e}");
    }
    loop {
        match caddy::ensure() {
            Ok(()) => break,
            Err(e) => {
                // 첫 실행 때 인터넷이 끊겨 있으면 이어질 때까지 다시 받음
                *M.caddy_error.lock().unwrap() = Some(e.0);
                std::thread::sleep(Duration::from_secs(15));
            }
        }
    }
    *M.caddy_error.lock().unwrap() = None;
    remove_empty_logs();
    match caddy::spec() {
        Ok(spec) => CADDY.start(spec, Arc::new(caddy_started)),
        Err(e) => *M.caddy_error.lock().unwrap() = Some(e.0),
    }
    crate::legacy::finish();
}

/// 모든 앱과 Caddy 를 끔
pub fn stop() {
    let ids: Vec<String> = M.apps.lock().unwrap().keys().cloned().collect();
    let mut jobs: Vec<_> = ids.into_iter().map(|id| std::thread::spawn(move || stop_app(&id))).collect();
    jobs.push(std::thread::spawn(|| CADDY.stop(if WIN { Some(&caddy::request_stop) } else { None })));
    for j in jobs {
        let _ = j.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_like_argument_errors() {
        let args = json!({"nope": 1}).as_object().unwrap().clone();
        assert_eq!(take("stop", &args, &["id"], &[], false).unwrap_err().0, "인자가 맞지 않음: op_stop() got an unexpected keyword argument 'nope'");
        let none = Map::new();
        assert_eq!(take("add", &none, &["id", "kind", "dir"], &[], true).unwrap_err().0,
            "인자가 맞지 않음: op_add() missing 3 required positional arguments: 'id', 'kind' and 'dir'");
    }

    #[test]
    fn patch_defaults_and_vars() {
        let base = json!({"id": "fl", "kind": "flask", "stopped": false, "vars": {"A": "1", "B": "2"}}).as_object().unwrap().clone();
        let out = patched(&base, json!({"vars": {"A": null, "C": "3"}, "dir": "/x"}).as_object().unwrap()).unwrap();
        assert_eq!(out["vars"], json!({"B": "2", "C": "3"}));
        assert_eq!((out["entry"].as_str(), out["maxConcurrent"].as_i64(), out["lan"].as_bool()), (Some("wsgi:app"), Some(50), Some(false)));
        assert_eq!(patched(&base, json!({"innerPort": 1}).as_object().unwrap()).unwrap_err().0, "바꿀 수 없는 항목: innerPort");
        assert_eq!(patched(&base, json!({"auth": {"user": "me"}}).as_object().unwrap()).unwrap_err().0, "비밀번호가 필요함");
    }

    #[test]
    fn tail_keeps_last_lines() {
        let dir = std::env::temp_dir().join(format!("hsm-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.log");
        let text: String = (0..30000).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&path, &text).unwrap();
        for keep in [1, 3, 2000] {
            let want: Vec<&str> = text.lines().collect();
            let got = tail(&path, keep);
            let got: Vec<&str> = got.lines().collect();
            assert_eq!(got[got.len() - keep..], want[want.len() - keep..]);
        }
        std::fs::write(&path, "a\nb").unwrap();
        assert_eq!(tail(&path, 5), "a\nb");
        assert_eq!(tail(&dir.join("none"), 5), "");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn access_line_shape() {
        let line = r#"{"ts":1765880000.1239,"status":200,"duration":0.0123,"request":{"method":"GET","uri":"/","remote_ip":"127.0.0.1"}}"#;
        assert_eq!(access_line(line), "2025-12-16T10:13:20.123+00:00 200 GET / 127.0.0.1 12ms");
        assert_eq!(access_line("plain"), "plain");
    }
}
