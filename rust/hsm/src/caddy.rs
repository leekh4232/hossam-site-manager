//! 바깥 요청을 받는 웹 서버 Caddy 의 내려받기, 설정, 제어. hsm/caddy.py 대응.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::proc::{Spec, run_dir};
use crate::sites::{Kind, Site};
use crate::tls::read_ca;
use crate::util::{self, HsmError, Result, WIN, paths};

pub const VERSION: &str = "2.11.9";
pub const CA_PATH: &str = "/ca.crt";

pub fn exe() -> PathBuf {
    paths::bin().join(format!("caddy-{VERSION}{}", if WIN { ".exe" } else { "" }))
}

/// 유닉스 소켓 경로는 104바이트를 넘지 못함
fn socket_path() -> String {
    let path = run_dir().join("caddy.sock").to_string_lossy().into_owned();
    if path.len() < 100 { path } else { format!("/tmp/hsm-{}.sock", &util::sha256_hex(path.as_bytes())[..12]) }
}

fn admin_listen() -> String {
    // Windows 는 유닉스 소켓 대신 127.0.0.1 을 씀(Python 판과 같음)
    if WIN { format!("tcp/127.0.0.1:{}", util::config().port as u32 + 1) } else { format!("unix/{}|0600", socket_path()) }
}

fn admin_once(method: &str, path: &str, body: Option<&str>, timeout: f64) -> std::io::Result<(u16, String)> {
    let t = Some(Duration::from_secs_f64(timeout));
    #[cfg(unix)]
    if !WIN {
        let mut s = std::os::unix::net::UnixStream::connect(socket_path())?;
        s.set_read_timeout(t)?;
        s.set_write_timeout(t)?;
        return util::http_request(&mut s, method, path, body);
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], util::config().port + 1));
    let mut s = std::net::TcpStream::connect_timeout(&addr, t.unwrap())?;
    s.set_read_timeout(t)?;
    // Host: localhost 는 Caddy 가 403(host not allowed)으로 거절함(Python 판의 http.client 처럼 주소:포트를 보냄)
    util::http_request_host(&mut s, &addr.to_string(), method, path, body)
}

fn admin(method: &str, path: &str, body: Option<&Value>, timeout: f64) -> std::io::Result<(u16, String)> {
    let data = body.map(|b| b.to_string());
    match admin_once(method, path, data.as_deref(), timeout) {
        // 설정이 바뀐 직후 첫 요청이 끊길 수 있어 한 번만 다시 보냄. 같은 설정을 다시 보내도 안전함
        Err(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::UnexpectedEof) => {
            admin_once(method, path, data.as_deref(), timeout)
        }
        r => r,
    }
}

fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" }
}

/// 공식 릴리스를 받아 SHA-512 를 확인함. 이미 있으면 받지 않음
pub fn ensure() -> Result<()> {
    let exe = exe();
    if exe.exists() {
        return Ok(());
    }
    let archive = format!("caddy_{VERSION}_{}_{}.{}", if WIN { "windows" } else { "mac" }, arch(), if WIN { "zip" } else { "tar.gz" });
    let sums_name = format!("caddy_{VERSION}_checksums.txt");
    let bin_dir = exe.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&bin_dir)?;
    let tmp = bin_dir.join(format!("tmp-{}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let result = (|| -> Result<()> {
        for name in [&archive, &sums_name] {
            // curl 은 맥과 Windows 10 이상에 들어 있고 운영체제의 인증서를 씀
            let url = format!("https://github.com/caddyserver/caddy/releases/download/v{VERSION}/{name}");
            let out = tmp.join(name).to_string_lossy().into_owned();
            let (code, text) = util::run(&["curl", "-fsSL", "-o", &out, &url], None, &[], 300.0, None);
            if code != 0 {
                crate::bail!("Caddy 내려받기 실패: {}", text.trim());
            }
        }
        let sums = std::fs::read_to_string(tmp.join(&sums_name))?;
        let want = sums.lines().filter_map(|l| l.split_once(char::is_whitespace)).find(|(_, n)| n.trim() == archive).map(|(h, _)| h.trim().to_string());
        let got = {
            // 16MB 넘는 파일을 통째로 읽으면 해제한 뒤에도 malloc 이 그만큼 쥐고 있어 나눠 읽음
            use sha2::{Digest, Sha512};
            use std::io::Read;
            let (mut f, mut hash, mut buf) = (std::fs::File::open(tmp.join(&archive))?, Sha512::new(), vec![0u8; 1 << 16]);
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
            }
            hash.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        if want.as_deref() != Some(got.as_str()) {
            crate::bail!("Caddy 체크섬이 맞지 않음: {archive}");
        }
        let binary = if WIN { "caddy.exe" } else { "caddy" };
        let (code, text) = util::run(&["tar", "-xf", &tmp.join(&archive).to_string_lossy(), "-C", &tmp.to_string_lossy(), binary], None, &[], 60.0, None);
        if code != 0 {
            crate::bail!("Caddy 압축 풀기 실패: {}", text.trim());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(tmp.join(binary), std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::rename(tmp.join(binary), &exe)?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

pub fn spec() -> Result<Spec> {
    let dir = run_dir();
    std::fs::create_dir_all(&dir)?;
    if !WIN {
        let _ = std::fs::remove_file(socket_path()); // 소켓 파일이 남아 있으면 Caddy 가 열지 못함
    }
    let boot = dir.join("caddy.json");
    util::write_json(&boot, &json!({"admin": {"listen": admin_listen()}}))?;
    Ok(Spec {
        command: vec![exe().to_string_lossy().into_owned(), "run".into(), "--config".into(), boot.to_string_lossy().into_owned()],
        cwd: dir.to_string_lossy().into_owned(),
        env: Vec::new(),
        matcher: String::new(),
    })
}

pub fn wait_ready() -> Result<()> {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        if matches!(admin("GET", "/config/", None, 2.0), Ok((200, _))) {
            return Ok(());
        }
        if Instant::now() > end {
            crate::bail!("Caddy 가 15초 안에 뜨지 않음. 뜨는 대로 사이트를 엶");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn request_stop() {
    let _ = admin("POST", "/stop", None, 2.0);
}

/// 비밀번호는 명령줄이 아니라 표준 입력으로 넘겨 프로세스 목록에 남지 않게 함
pub fn hash_password(plain: &str) -> Result<String> {
    if plain.len() > 72 {
        crate::bail!("비밀번호가 너무 긺. 영문 72자, 한글 24자까지 쓸 수 있음");
    }
    let exe = exe().to_string_lossy().into_owned();
    let out = util::run(&[&exe, "hash-password", "--algorithm", "bcrypt", "--bcrypt-cost", "12"], None, &[], 30.0, Some(plain)).1;
    // \$2[aby]\$\S+
    for (i, _) in out.match_indices("$2") {
        let rest = &out[i..];
        if rest.len() > 3 && matches!(rest.as_bytes()[2], b'a' | b'b' | b'y') && rest.as_bytes()[3] == b'$' {
            return Ok(rest.split_whitespace().next().unwrap_or("").to_string());
        }
    }
    Err(HsmError("비밀번호 해시를 만들지 못함".into()))
}

pub fn access_log(site_id: &str) -> PathBuf {
    paths::access_log(site_id)
}

/// 인증서 내용이 바뀌면 꼬리표도 달라져 Caddy 가 새 파일을 읽음
fn tag(s: &Site) -> Result<String> {
    let cert = &s.tls.as_ref().unwrap().cert;
    Ok(format!("{}_{}", s.id, &util::sha256_hex(&std::fs::read(cert)?)[..12]))
}

/// 이름 앞에 끼어도 맥의 HFS+ 디스크가 없는 셈 치는 글자
const IGNORED: &str = r"\x{200c}-\x{200f}\x{202a}-\x{202e}\x{206a}-\x{206f}\x{feff}";

/// 점으로 시작하는 파일과 폴더(.env, .git 등)를 404 로 막음. /.well-known 은 엶.
/// 맥과 Windows 의 디스크는 대소문자를 가리지 않아, 이름을 그대로 견주는 file_server 의 hide 로는 막히지 않음.
/// Flask·Express·Hono 는 앱이 점으로 시작하는 주소를 스스로 만들 수 있어 .git, .env*, .DS_Store 만 막음
fn hidden(s: &Site) -> Value {
    let files = s.is_static() || s.kind == Kind::Php;
    let mut paths = if files {
        let open = format!(r"(?i)^(?:\.|\*|(?:[/\\](?:\.well-known|[{IGNORED}]*(?:[^./\\{IGNORED}][^/\\]*)?))*)$");
        vec![json!({"not": [{"path_regexp": {"pattern": open}}]})]
    } else {
        let spaced = |name: &str| name.chars().map(|c| format!("[{IGNORED}]*{c}")).collect::<String>();
        // 합친 글자 ﬅ·ﬆ 도 맥에서는 st 와 같음
        let ds_store = spaced("ds_") + &format!(r"(?:{}|[\x{{fb05}}\x{{fb06}}])", spaced("st")) + &spaced("ore");
        let names = format!(r"{}[^/\\]*|(?:{}|{})[{IGNORED}]*(?:[. :][^/\\]*)?", spaced("env"), spaced("git"), ds_store);
        vec![json!({"path_regexp": {"pattern": format!(r"(?i)(?:^|[/\\])[{IGNORED}]*\.(?:{names})(?:[/\\]|$)")}})]
    };
    if WIN {
        // 짧은 이름(8.3). .git 은 GIT~1 로도 열림. 정적 사이트는 Caddy 도 스스로 막음
        let base = if files { r"[^/\\.]{1,6}" } else { r"(?:gi|en|ds)[^/\\.]{0,4}" };
        paths.push(json!({"path_regexp": {"pattern": format!(r"(?i)(?:^|[/\\]){base}~[0-9]+(?:\.[^/\\]{{0,3}})?(?:[. :][^/\\]*)?(?:[/\\]|$)")}}));
    }
    json!({"handler": "subroute", "routes": [{"match": paths, "handle": [{"handler": "static_response", "status_code": 404}]}]})
}

pub fn build(sites: &[Site]) -> Result<Value> {
    let (mut servers, mut logs, mut certs) = (Map::new(), Map::new(), Vec::new());
    for s in sites {
        let host = if s.lan { "0.0.0.0" } else { "127.0.0.1" };
        let log = format!("site_{}", s.id);
        logs.insert(
            log.clone(),
            json!({"writer": {"output": "file", "filename": access_log(&s.id).to_string_lossy(), "roll_size_mb": 5, "roll_keep": 2},
                   "encoder": {"format": "json"}, "include": [format!("http.log.access.{log}")]}),
        );
        let mut handle = Vec::new();
        if let Some(a) = &s.auth {
            // 맨 앞에 두어 인증 없는 요청은 본문을 읽기 전에 401 로 끝냄
            handle.push(json!({"handler": "authentication", "providers": {"http_basic": {
                "accounts": [{"username": a.user, "password": a.hash}],
                "hash": {"algorithm": "bcrypt"}, "hash_cache": {}, "realm": "restricted"}}}));
        }
        handle.push(hidden(s));
        handle.push(json!({"handler": "request_body", "max_size": s.max_body_mb * 1024 * 1024}));
        if s.is_static() {
            handle.push(json!({"handler": "file_server", "root": s.site_root().to_string_lossy()}));
        } else {
            handle.push(json!({"handler": "reverse_proxy", "upstreams": [{"dial": format!("127.0.0.1:{}", s.inner_port.unwrap_or(0)), "max_requests": s.max_concurrent}]}));
        }
        let mut server = json!({
            "listen": [format!("{host}:{}", s.port)],
            // 자동 발급은 쓰지 않음. 켜면 Caddy 가 자체 인증서를 sudo 로 설치하려 함
            "automatic_https": {"disable": true},
            "routes": [{"handle": handle}],
            "logs": {"default_logger_name": log},
        });
        if let Some(t) = &s.tls {
            let tag = tag(s)?;
            certs.push(json!({"certificate": t.cert, "key": t.key, "tags": [tag]}));
            server["tls_connection_policies"] = json!([{"certificate_selection": {"any_tag": [tag]}}]);
            if let Some(ca) = &s.ca {
                let pem = read_ca(&ca.cert, &t.cert, &t.key)?.0;
                servers.insert(
                    format!("{}_ca", s.id),
                    json!({
                        "listen": [format!("{host}:{}", ca.port)],
                        "automatic_https": {"disable": true},
                        "routes": [
                            {"match": [{"path": [CA_PATH]}], "handle": [{"handler": "static_response", "status_code": 200, "body": pem,
                                "headers": {"Content-Type": ["application/x-x509-ca-cert"], "Cache-Control": ["no-store"]}}]},
                            {"handle": [{"handler": "static_response", "status_code": 404}]},
                        ],
                    }),
                );
            }
        }
        servers.insert(s.id.clone(), server);
    }
    let mut all_logs = Map::new();
    all_logs.insert("default".into(), json!({"writer": {"output": "stderr"}, "level": "WARN", "exclude": ["http.log.access"]}));
    all_logs.extend(logs);
    let mut apps = json!({"http": {"servers": servers}});
    if !certs.is_empty() {
        apps["tls"] = json!({"certificates": {"load_files": certs}});
    }
    Ok(json!({"admin": {"listen": admin_listen()}, "logging": {"logs": all_logs}, "apps": apps}))
}

/// 실패하면 Caddy 가 이전 설정을 그대로 씀
pub fn apply(sites: &[Site]) -> Result<()> {
    let config = build(sites)?;
    let (status, body) = admin("POST", "/load", Some(&config), 15.0)?;
    if status != 200 {
        let b: String = body.trim().chars().take(500).collect();
        crate::bail!("웹 서버 설정을 적용하지 못함: {b}");
    }
    Ok(())
}


#[cfg(test)]
mod tests {
    /// bcrypt 는 72바이트까지만 받음(S12)
    #[test]
    fn long_password_is_explained() {
        for long in ["a".repeat(73), "가".repeat(25)] {
            assert!(super::hash_password(&long).unwrap_err().0.contains("영문 72자, 한글 24자"));
        }
    }
}
