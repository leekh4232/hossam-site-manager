//! Flask·Express·Hono 앱의 패키지를 설치하고 띄울 명령을 만듦. hsm/runtime.py 대응.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::proc::{self, Spec};
use crate::sites::{Kind, Site, normpath};
use crate::util::{self, HsmError, Result, WIN, home, paths};

const PYTHON_MIN: i64 = 11; // 3.11
const NODE_MIN: i64 = 22;
/// Hono 사이트가 import 하는 패키지. 없으면 앱이 뜨지 못함
const HONO_PACKAGES: [&str; 2] = ["hono", "@hono/node-server"];

/// root 아래에서 첫 칸만 * 를 쓰는 꼴(예: "Python3*", "python.exe")을 찾아 판 번호가 큰 것부터
fn newest(root: &Path, first: &str, rest: &str) -> Vec<PathBuf> {
    let (pre, post) = first.split_once('*').unwrap_or((first, ""));
    let mut found: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.len() >= pre.len() + post.len() && n.starts_with(pre) && n.ends_with(post)
        })
        .map(|e| e.path().join(rest))
        .filter(|p| p.exists())
        .collect();
    let nums = |p: &PathBuf| -> Vec<u64> {
        p.to_string_lossy().split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(|s| s.parse().unwrap_or(0)).collect()
    };
    found.sort_by_key(|p| std::cmp::Reverse(nums(p)));
    found
}

fn env_path(var: &str, fallback: PathBuf) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or(fallback)
}

/// 자동 시작으로 뜬 관리자의 PATH 에는 Python·Node 가 없을 수 있어 알려진 설치 위치를 차례로 봄
fn python_candidates() -> Vec<PathBuf> {
    if WIN {
        let local = env_path("LOCALAPPDATA", home().join("AppData").join("Local"));
        let mut v = newest(&local.join("Programs").join("Python"), "Python3*", "python.exe");
        v.extend(newest(&env_path("ProgramFiles", PathBuf::from(r"C:\Program Files")), "Python3*", "python.exe"));
        v.extend(newest(&home().join(".pyenv").join("pyenv-win").join("versions"), "3*", "python.exe"));
        // 새 Python 설치 관리자, Scoop, uv
        v.extend(newest(&local.join("Python"), "pythoncore-3*", "python.exe"));
        v.push(home().join("scoop").join("apps").join("python").join("current").join("python.exe"));
        v.extend(newest(&env_path("APPDATA", home().join("AppData").join("Roaming")).join("uv").join("python"), "cpython-3*", "python.exe"));
        // PATH 의 것. Microsoft Store 의 별칭(WindowsApps)은 Store 판이 없으면 설치 안내만 하는 빈 파일인데, find 가 판을 물어 가려냄
        v.extend(util::which_all("python"));
        return v;
    }
    let mut v: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin"]
        .iter()
        .flat_map(|d| ["3.14", "3.13", "3.12", "3.11", "3"].iter().map(move |ver| Path::new(d).join(format!("python{ver}"))))
        .collect();
    v.extend(newest(Path::new("/Library/Frameworks/Python.framework/Versions"), "3.*", "bin/python3"));
    v.extend(newest(&home().join(".pyenv").join("versions"), "3*", "bin/python3"));
    v.extend(newest(&home().join(".local").join("share").join("uv").join("python"), "cpython-3*", "bin/python3"));
    v.extend(util::which_all("python3"));
    v.push(PathBuf::from("/usr/bin/python3"));
    v
}

fn node_candidates() -> Vec<PathBuf> {
    let found: Vec<PathBuf> = util::which("node").into_iter().collect();
    if WIN {
        let mut v = vec![env_path("ProgramFiles", PathBuf::from(r"C:\Program Files")).join("nodejs").join("node.exe")];
        v.extend(found);
        return v;
    }
    let mut v = vec![PathBuf::from("/opt/homebrew/bin/node"), PathBuf::from("/usr/local/bin/node")];
    v.extend(newest(&home().join(".nvm").join("versions").join("node"), "*", "bin/node"));
    v.push(home().join(".volta").join("bin").join("node"));
    v.extend(found);
    v
}

/// "v?((\d+)\.(\d+)\.\d+)" 와 같은지 보고 (판, 큰 번호, 작은 번호)
fn parse_version(out: &str) -> Option<(String, i64, i64)> {
    let t = out.trim();
    let t = t.strip_prefix('v').unwrap_or(t);
    let parts: Vec<&str> = t.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    Some((t.to_string(), parts[0].parse().ok()?, parts[1].parse().ok()?))
}

/// (실행 파일, 판)
fn find(name: &str, candidates: Vec<PathBuf>, args: &[&str], ok: impl Fn(i64, i64) -> bool, need: &str) -> Result<(String, String)> {
    let configured = util::config().text(name).map(PathBuf::from);
    let list = configured.map(|c| vec![c]).unwrap_or(candidates);
    for path in list {
        // Store 의 별칭은 링크를 따라가면 읽지 못하므로 그 자리에 있는지만 봄
        if path.symlink_metadata().is_err() {
            continue;
        }
        let exe = path.to_string_lossy().into_owned();
        let mut cmd = vec![exe.as_str()];
        cmd.extend_from_slice(args);
        let (code, out) = util::run(&cmd, None, &[], 10.0, None);
        if let Some((ver, a, b)) = parse_version(&out) {
            if code == 0 && ok(a, b) {
                return Ok((exe, ver));
            }
        }
    }
    Err(HsmError(format!("{need} 이상을 찾지 못함. {} 에 {{\"{name}\": \"<절대 경로>\"}} 를 적음", paths::config().display())))
}

fn text(path: &Path) -> String {
    std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

fn must(what: &str, cmd: &[&str], cwd: Option<&Path>, env: &[(&str, &str)], cancelled: &dyn Fn() -> bool) -> Result<()> {
    let (code, out) = proc::run_tree(cmd, cwd, env, Duration::from_secs(600), cancelled);
    if code != 0 {
        let t = out.trim();
        let tail: String = t.chars().rev().take(1500).collect::<Vec<_>>().into_iter().rev().collect();
        crate::bail!("{what} 실패: {tail}");
    }
    Ok(())
}

/// 패키지 목록이나 실행 프로그램이 바뀌었을 때만 install 을 부름.
/// parts 는 설치한 뒤 다시 물음: npm install 은 package-lock.json 을 만들어 설치 앞뒤의 값이 다름
fn when_changed(env_dir: &Path, parts: impl Fn() -> Vec<String>, install: impl FnOnce() -> Result<()>) -> Result<()> {
    let stamp = env_dir.join("installed");
    let key = || util::sha256_hex(parts().join("\0").as_bytes());
    if text(&stamp) == key() {
        return Ok(());
    }
    std::fs::create_dir_all(env_dir)?;
    let _ = std::fs::remove_file(&stamp);
    install()?;
    std::fs::write(&stamp, key())?;
    Ok(())
}

/// requirements.txt 와, 그 안의 -r·-c 가 가리키는 파일들의 내용. 어느 하나가 바뀌면 다시 설치함
fn requirement_texts(file: &Path) -> Vec<String> {
    fn add(file: &Path, seen: &mut Vec<PathBuf>, out: &mut Vec<String>) {
        let file = normpath(file);
        if seen.contains(&file) {
            return;
        }
        let all = text(&file);
        seen.push(file.clone());
        for line in all.lines().map(str::trim) {
            let rest = ["--requirement", "--constraint", "-r", "-c"].iter().find_map(|o| line.strip_prefix(o));
            let Some(rest) = rest.map(|r| r.trim_start_matches([' ', '\t', '='])) else { continue };
            let name = rest.split(" #").next().unwrap_or("").trim().trim_matches(['"', '\'']);
            if !name.is_empty() && !name.contains("://") {
                add(&file.parent().unwrap_or(Path::new("")).join(name), seen, out);
            }
        }
        out.push(all);
    }
    let mut out = Vec::new();
    add(file, &mut Vec::new(), &mut out);
    out.reverse(); // requirements.txt 가 맨 앞
    out
}

/// cancelled 가 참이 되면 설치를 멈추고 오류를 돌려줌
pub fn prepare(s: &Site, log: &dyn Fn(&str), cancelled: &dyn Fn() -> bool) -> Result<Spec> {
    let folder = PathBuf::from(&s.dir);
    let env_dir = paths::envs(&s.id);
    let secrets = paths::secrets(&s.id);
    std::fs::create_dir_all(&secrets)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o700));
    }
    let mut env: Vec<(String, String)> = s.vars.clone().unwrap_or_default().into_iter().collect();
    let inner = s.inner_port.unwrap_or(0).to_string();
    for (k, v) in [
        ("PORT", inner.as_str()),
        ("HOST", "127.0.0.1"),
        ("APP_ENV", "production"),
        ("SITE_ID", s.id.as_str()),
        ("SITE_UNIT", &format!("{}.prod", s.id)),
        ("SECRETS_DIR", &secrets.to_string_lossy()),
    ] {
        env.push((k.into(), v.into()));
    }
    if let Some(d) = s.data_dir.as_deref().filter(|d| !d.is_empty()) {
        let data = normpath(&folder.join(d));
        std::fs::create_dir_all(&data)?;
        env.push(("DATA_DIR".into(), data.to_string_lossy().into_owned()));
    }
    if WIN {
        env.push(("HSM_STDIN_STOP".into(), "1".into()));
    }
    if s.kind == Kind::Flask { flask(s, &folder, &env_dir, env, log, cancelled) } else { node_app(s, &folder, &env_dir, env, log, cancelled) }
}

fn flask(s: &Site, folder: &Path, env_dir: &Path, mut env: Vec<(String, String)>, log: &dyn Fn(&str), cancelled: &dyn Fn() -> bool) -> Result<Spec> {
    let (py, version) = find(
        "python",
        python_candidates(),
        &["-c", "import sys;print(\"%d.%d.%d\" % sys.version_info[:3])"],
        |a, b| a == 3 && b >= PYTHON_MIN,
        &format!("Python 3.{PYTHON_MIN}"),
    )?;
    let venv = env_dir.join("venv");
    let vpy = venv.join(if WIN { "Scripts/python.exe" } else { "bin/python" });
    let req = folder.join("requirements.txt");
    let req_texts = requirement_texts(&req);
    let req_text = &req_texts[0];
    let install = || -> Result<()> {
        log(&format!("[hsm] Python {version} 가상 환경을 만들고 패키지를 설치함"));
        let _ = std::fs::remove_dir_all(&venv);
        must("가상 환경 만들기", &[&py, "-m", "venv", &venv.to_string_lossy()], None, &[], cancelled)?;
        // requirements.txt 에 waitress 가 이미 있으면 고정판을 더하지 않음
        let has_waitress = req_text.lines().any(|l| {
            let t = l.trim_start().to_ascii_lowercase();
            t.starts_with("waitress") && !t[8..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
        });
        let vpy_s = vpy.to_string_lossy().into_owned();
        let req_s = req.to_string_lossy().into_owned();
        let mut cmd = vec![vpy_s.as_str(), "-m", "pip", "install", "--disable-pip-version-check", "--no-input", "-q"];
        if !req_text.is_empty() {
            cmd.extend(["-r", req_s.as_str()]);
        }
        if !has_waitress {
            cmd.push("waitress==3.0.2");
        }
        // Windows 의 pip 은 목록을 시스템 코드 페이지로 읽어 UTF-8 한글 주석에서 멈춤. 다른 인코딩으로 쓴 파일은 그대로 둠
        let utf8 = std::fs::read(&req).is_ok_and(|b| std::str::from_utf8(&b).is_ok());
        must("패키지 설치", &cmd, Some(folder), if utf8 { &[("PYTHONUTF8", "1")] } else { &[] }, cancelled)
    };
    let parts = || {
        let mut v = vec![py.clone(), version.clone()];
        v.extend(req_texts.iter().cloned());
        if !vpy.exists() {
            v.push("가상 환경 없음".into());
        }
        v
    };
    when_changed(env_dir, parts, install)?;
    let launcher = util::assets().join("hsm_launcher.py");
    // Windows 의 파이프 출력은 시스템 코드 페이지라 로그의 한글이 깨지고 이모지 print 가 오류를 냄
    if !env.iter().any(|(k, _)| k == "PYTHONIOENCODING") {
        env.push(("PYTHONIOENCODING".into(), "utf-8".into()));
    }
    env.extend([
        ("HSM_ENTRY".into(), s.entry.clone().unwrap_or_default()),
        ("PYTHONUNBUFFERED".into(), "1".into()),
        ("PYTHONDONTWRITEBYTECODE".into(), "1".into()),
    ]);
    Ok(Spec {
        command: vec![vpy.to_string_lossy().into_owned(), launcher.to_string_lossy().into_owned()],
        cwd: s.dir.clone(),
        env,
        matcher: "hsm_launcher.py".into(),
    })
}

/// 옵션 없이 .ts 를 바로 실행하는 Node 인지. 22.18 과 23.6 부터 기본으로 켜짐(nodejs.org/api/typescript.html)
fn runs_ts(major: i64, minor: i64) -> bool {
    (major == 22 && minor >= 18) || (major, minor) >= (23, 6)
}

/// names 가운데 folder 에서 import 할 수 없는 것. Node 처럼 위 폴더의 node_modules 까지 봄
fn missing_packages(folder: &Path, names: &[&'static str]) -> Vec<&'static str> {
    names.iter().copied().filter(|n| !folder.ancestors().any(|d| d.join("node_modules").join(n).is_dir())).collect()
}

/// Express 와 Hono
fn node_app(s: &Site, folder: &Path, env_dir: &Path, mut env: Vec<(String, String)>, log: &dyn Fn(&str), cancelled: &dyn Fn() -> bool) -> Result<Spec> {
    let script = s.entry.as_deref().unwrap_or("server.js");
    let (node, version) = if script.ends_with(".ts") {
        find("node", node_candidates(), &["--version"], runs_ts, ".ts 파일을 바로 실행하는 Node 22.18(23 은 23.6)")?
    } else {
        find("node", node_candidates(), &["--version"], |a, _| a >= NODE_MIN, &format!("Node {NODE_MIN}"))?
    };
    let lock = folder.join("package-lock.json");
    // 설치 스크립트와 npm 이 같은 node 를 쓰게 PATH 맨 앞에 둠
    let node_dir = Path::new(&node).parent().map(Path::to_path_buf).unwrap_or_default();
    let mut dirs = vec![node_dir.clone()];
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    let path = std::env::join_paths(dirs).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    if folder.join("package.json").exists() {
        let install = || -> Result<()> {
            let command = if lock.exists() { "ci" } else { "install" };
            log(&format!("[hsm] npm {command} 로 패키지를 설치함"));
            let npm = node_dir.join(if WIN { "npm.cmd" } else { "npm" }).to_string_lossy().into_owned();
            must(&format!("npm {command}"), &[&npm, command, "--no-audit", "--no-fund"], Some(folder), &[("PATH", &path)], cancelled)
        };
        // node_modules 가 없는 것도 표시에 넣음. 의존성이 없는 앱은 설치해도 생기지 않아, 없다고 늘 설치하면 켤 때마다 하게 됨
        let parts = || {
            let mut v = vec![version.clone(), text(&folder.join("package.json")), text(&lock)];
            if !folder.join("node_modules").exists() {
                v.push("node_modules 없음".into());
            }
            v
        };
        when_changed(env_dir, parts, install)?;
    }
    if s.kind == Kind::Hono {
        let missing = missing_packages(folder, &HONO_PACKAGES).join(" ");
        if !missing.is_empty() {
            crate::bail!("Hono 사이트에 필요한 패키지가 없음: {missing}. 사이트 폴더에서 npm install {missing} 를 실행한 뒤 다시 시작함");
        }
    }
    let entry = folder.join(script).to_string_lossy().into_owned();
    let mut command = vec![node];
    if WIN {
        command.extend(["--require".into(), util::assets().join("hsm_stop.cjs").to_string_lossy().into_owned()]);
    }
    command.push(entry.clone());
    env.push(("NODE_ENV".into(), "production".into()));
    Ok(Spec { command, cwd: s.dir.clone(), env, matcher: entry })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v22.3.1\n"), Some(("22.3.1".into(), 22, 3)));
        assert_eq!(parse_version("3.12.4"), Some(("3.12.4".into(), 3, 12)));
        assert_eq!(parse_version("Python 3.12"), None);
        assert!(runs_ts(22, 18) && runs_ts(23, 6) && runs_ts(24, 0) && !runs_ts(22, 17) && !runs_ts(23, 5));
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hsm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 설치가 만든 잠금 파일 때문에 다시 설치하지 않고, 실제로 바뀌면 설치함(S13)
    #[test]
    fn installs_once() {
        let dir = temp("stamp");
        let (lock, count) = (dir.join("lock"), std::cell::Cell::new(0));
        let go = || {
            when_changed(&dir.join("env"), || vec![text(&lock)], || {
                count.set(count.get() + 1);
                std::fs::write(&lock, "made")?;
                Ok(())
            })
            .unwrap();
            count.get()
        };
        assert_eq!((go(), go(), go()), (1, 1, 1));
        std::fs::remove_file(&lock).unwrap();
        assert_eq!((go(), go()), (2, 2));
        // 실패한 설치는 다음에 다시 함
        std::fs::write(&lock, "other").unwrap();
        assert!(when_changed(&dir.join("env"), || vec![text(&lock)], || Err(HsmError("x".into()))).is_err());
        assert_eq!(go(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// -r·-c 가 가리키는 파일까지 봄. 서로 가리켜도 끝남(S14)
    #[test]
    fn reads_nested_requirements() {
        let dir = temp("req");
        std::fs::create_dir_all(dir.join("req")).unwrap();
        std::fs::write(dir.join("requirements.txt"), "-r req/base.txt # 공통\n--constraint=limits.txt\nflask\n-r https://x.test/a.txt\n").unwrap();
        std::fs::write(dir.join("req/base.txt"), "-r ../requirements.txt\nredis==1\n").unwrap();
        std::fs::write(dir.join("limits.txt"), "six<2\n").unwrap();
        let all = requirement_texts(&dir.join("requirements.txt"));
        assert!(all.len() == 3 && all[0].contains("flask") && all.iter().any(|t| t.contains("redis==1")) && all.iter().any(|t| t.contains("six<2")), "{all:?}");
        assert_eq!(requirement_texts(&dir.join("none.txt")), [""]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hono_packages() {
        let root = std::env::temp_dir().join(format!("hsm-hono-{}", std::process::id()));
        let folder = root.join("apps/api");
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(missing_packages(&folder, &HONO_PACKAGES), HONO_PACKAGES);
        std::fs::create_dir_all(folder.join("node_modules/hono")).unwrap();
        assert_eq!(missing_packages(&folder, &HONO_PACKAGES), ["@hono/node-server"]);
        // 작업 공간(workspaces)은 위 폴더에 설치함
        std::fs::create_dir_all(root.join("node_modules/@hono/node-server")).unwrap();
        assert!(missing_packages(&folder, &HONO_PACKAGES).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
