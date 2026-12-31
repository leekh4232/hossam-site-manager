//! 0.12.5 까지의 이름(hossam-site-manager)으로 된 데이터 폴더, 자동 시작, 앱 폴더, MCP 등록을 지금 이름으로 이어 씀.
//!
//! 1. relocate: 창이 뜰 때 앱 폴더를 옮김(맥). 관리자가 꺼져 있을 때만 함
//! 2. migrate: 관리자를 켜기 전에 데이터 폴더를 옮기고(맥) 자동 시작을 다시 등록함. 옮기지 못하면 util::data 가 옛 폴더를 그대로 씀
//! 3. finish: 새 관리자가 뜬 뒤 MCP 등록을 옮김
//!
//! 맥은 옛 자리에 링크를 남김. Apache 설정이나 사용자의 파일에 적힌 옛 경로가 그대로 열리고,
//! 옛 앱을 다시 켜도 같은 자료를 써서 갈라지지 않음.
//! Windows 는 두 폴더를 옛 자리에서 그대로 씀. 방화벽의 허용 규칙이 데이터 폴더 안 Caddy 의 경로에,
//! 바로 가기와 앱 관리자의 등록이 앱 폴더의 경로에 걸려 있고, 규칙을 다시 만들려면 관리자 권한이 필요함.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;

use crate::util::{self, HsmError, Result, WIN, paths};
use crate::{apache, autostart, client, mcp_setup, update};

const OLD_NAME: &str = "hossam-site-manager";
pub const OLD_BUNDLE: &str = if WIN { "Hossam Site Manager" } else { "Hossam Site Manager.app" };

/// 데이터 폴더를 옮기지 못했을 때 다시 해 보기까지
const RETRY: Duration = Duration::from_secs(600);
/// MCP 등록을 옮겨 보는 횟수. 관리자를 켤 때마다 한 번씩 함
const MCP_TRIES: u32 = 3;

/// 옛 데이터 폴더. 데이터 폴더를 따로 준 경우(시험)에는 없음
pub fn old_data() -> Option<PathBuf> {
    std::env::var_os("HSM_DATA_DIR").is_none_or(|v| v.is_empty()).then(|| util::default_data_dir().with_file_name(OLD_NAME))
}

/// MCP 등록을 아직 옮기지 않았다는 표시
fn mcp_mark() -> PathBuf {
    paths::run().join("move-mcp")
}

/// Apache 설정의 옛 경로를 아직 바꾸지 않았다는 표시
fn conf_mark() -> PathBuf {
    paths::run().join("move-apache")
}

/// 0.12.5 의 관리자와 등록을 이어받았다는 표시(Windows)
fn adopted_mark() -> PathBuf {
    paths::run().join("adopted")
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> Result<()> {
    Ok(std::os::unix::fs::symlink(target, at)?)
}

/// Windows 는 폴더를 옮기지 않음
#[cfg(not(unix))]
fn link(_: &Path, _: &Path) -> Result<()> {
    unreachable!()
}

/// 데이터 폴더와 자동 시작을 이어받음. 다른 모듈이 util::data 를 부르기 전에 불러야 함. in_manager: 이 프로세스가 관리자(run)로 뜨는 중
pub fn migrate(in_manager: bool) {
    let Some(old) = old_data() else { return };
    let new = util::default_data_dir();
    // 개발용 실행 파일이나 맥이 임시 위치에서 연 앱은 실제 자료를 옮기지 않음
    if !client::bundled() || autostart::translocated() {
        return;
    }
    let _ = std::fs::remove_dir(&new); // 빈 폴더일 때만 지워짐
    if new.exists() || !old.is_dir() || WIN && adopted_mark().exists() && !autostart::old_enabled(&old) {
        return;
    }
    // 할 때마다 관리자를 끄므로, 방금 실패했으면 명령마다 되풀이하지 않음
    let failed = old.join("run").join("move-failed");
    if failed.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < RETRY)) {
        return;
    }
    let (done, what) = if WIN {
        (adopt(&old, in_manager), "켜져 있던 0.12.5 의 관리자를 새 것으로 바꾸지 못함".to_string())
    } else {
        (move_data(&old, &new, in_manager), format!("데이터 폴더를 {} 로 옮기지 못해 지금 자리에서 그대로 씀", new.display()))
    };
    if let Err(e) = done {
        let _ = util::write_private(&failed, "");
        util::notify(&format!("{what}: {e}"));
    }
}

/// Windows: 폴더는 두고, 켜져 있는 옛 관리자를 끄고 자동 시작만 지금 이름으로 바꿈
fn adopt(old: &Path, in_manager: bool) -> Result<()> {
    let auto = pause_auto(old, in_manager)?;
    client::stop_manager().inspect_err(|_| resume_auto(auto))?;
    util::write_private(&mcp_mark(), "")?;
    util::write_private(&adopted_mark(), "")?;
    adopt_auto(auto);
    Ok(())
}

/// 옛 자동 시작이 켜져 있었으면 true
fn pause_auto(old: &Path, in_manager: bool) -> Result<bool> {
    let auto = autostart::old_enabled(old);
    if auto {
        autostart::pause_old(in_manager)?;
    }
    Ok(auto)
}

fn resume_auto(auto: bool) {
    if auto {
        autostart::resume_old();
    }
}

fn adopt_auto(auto: bool) {
    if auto && let Err(e) = autostart::adopt_old() {
        util::notify(&format!("자동 시작을 다시 등록하지 못함. 트레이에서 「로그인할 때 자동 시작」을 다시 켬: {e}"));
    }
}

/// 옛 폴더를 쓰는 관리자를 끔. util::data 는 프로세스마다 한 번만 정해져, 옛 폴더로 하는 일은 자식 프로세스에 맡김
fn free(old: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    let (code, out) = util::run(&[&exe.to_string_lossy(), RELEASE], None, &[("HSM_DATA_DIR", &old.to_string_lossy())], 60.0, None);
    if code != 0 {
        crate::bail!("{}", out.trim());
    }
    Ok(())
}

/// 숨은 명령 __release. 창을 거치지 않고 관리자만 끔(자동 시작은 옛 이름으로 부른 쪽이 멈춤)
pub fn release_command() -> Result<()> {
    client::stop_manager()
}

fn move_data(old: &Path, new: &Path, in_manager: bool) -> Result<()> {
    let auto = pause_auto(old, in_manager)?;
    swap_folder(old, new).inspect_err(|_| resume_auto(auto))?;
    // 여기부터는 실패해도 자료는 옮겨졌고 옛 경로도 열리므로 알리기만 함
    for f in [paths::config(), paths::sites(), paths::certs()] {
        if let Err(e) = rewrite(&f, old, new) {
            eprintln!("{} 의 옛 경로를 바꾸지 못함: {e}", f.display());
        }
    }
    util::write_private(&mcp_mark(), "")?;
    util::write_private(&conf_mark(), "")?;
    adopt_auto(auto);
    Ok(())
}

/// 폴더를 옮기고 옛 자리에 링크를 남김. 링크를 만들지 못하면 되돌림
fn swap_folder(old: &Path, new: &Path) -> Result<()> {
    free(old)?;
    std::fs::rename(old, new)?;
    if let Err(e) = link(new, old) {
        std::fs::rename(new, old)?;
        return Err(e);
    }
    Ok(())
}

/// 설정에 적힌 경로가 옛 데이터 폴더 안이면 새 폴더로 바꿈. 바꾼 것이 있으면 true
fn replace_paths(v: &mut Value, old: &str, new: &str) -> bool {
    match v {
        Value::String(s) => match s.replace('\\', "/").strip_prefix(&old.replace('\\', "/")) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                *s = format!("{new}{}", &s[old.len()..]);
                true
            }
            _ => false,
        },
        Value::Array(a) => a.iter_mut().fold(false, |any, x| replace_paths(x, old, new) | any),
        Value::Object(o) => o.values_mut().fold(false, |any, x| replace_paths(x, old, new) | any),
        _ => false,
    }
}

fn rewrite(file: &Path, old: &Path, new: &Path) -> Result<()> {
    let mut value = util::read_json(file, Value::Null)?;
    if replace_paths(&mut value, &old.to_string_lossy(), &new.to_string_lossy()) {
        util::write_json(file, &value)?;
    }
    Ok(())
}

pub const RELEASE: &str = "__release";

/// Apache 설정의 옛 경로를 바꿈. 관리자가 PHP 사이트를 열기 전에 부름
pub fn update_apache() {
    let Some(old) = old_data() else { return };
    if conf_mark().exists() {
        match apache::move_data_paths(&old) {
            Ok(()) => drop(std::fs::remove_file(conf_mark())),
            Err(e) => eprintln!("Apache 설정의 옛 경로를 바꾸지 못해 다음에 켤 때 다시 함: {e}"),
        }
    }
}

/// 옛 이름의 앱 폴더 자리에 남긴 링크(맥)
fn app_link() -> Option<PathBuf> {
    let at = update::install_target()?.with_file_name(OLD_BUNDLE);
    at.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()).then_some(at)
}

/// 새 관리자가 뜬 뒤 MCP 등록을 옮김. 열려 있는 대화가 옛 경로로 다시 연결할 수 있어, 앱 폴더의 링크는 다음에 켤 때 지움
pub fn finish() {
    if old_data().is_none() {
        return;
    }
    if !mcp_mark().exists() {
        if let Some(at) = app_link() {
            let _ = std::fs::remove_file(at);
        }
        return;
    }
    // 앱 폴더가 아직 옛 이름이면(Homebrew) 경로가 또 바뀌므로 그 뒤에 함
    let Some(command) = mcp_setup::server_command() else { return };
    if !WIN && command[0].contains(OLD_BUNDLE) {
        return;
    }
    match mcp_setup::move_old(&command) {
        Ok(()) => drop(std::fs::remove_file(mcp_mark())),
        Err(e) => {
            let tries = std::fs::read_to_string(mcp_mark()).ok().and_then(|t| t.parse().ok()).unwrap_or(0) + 1;
            if tries < MCP_TRIES {
                eprintln!("MCP 등록을 옮기지 못해 다음에 켤 때 다시 함({tries}/{MCP_TRIES}): {e}");
                let _ = util::write_private(&mcp_mark(), &tries.to_string());
            } else {
                let _ = std::fs::remove_file(mcp_mark());
                util::notify(&format!("옛 이름의 MCP 등록을 옮기지 못함. 창의 「MCP 등록」에서 다시 등록해 주세요.\n{e}"));
            }
        }
    }
}

fn by_brew() -> bool {
    ["/opt/homebrew", "/usr/local"].iter().any(|p| [OLD_NAME, util::NAME].iter().any(|n| Path::new(p).join("Caskroom").join(n).exists()))
}

/// 앱 폴더를 지금 이름으로 옮기는 보조 스크립트를 띄움(맥). window: 끝나길 기다릴 창. 창이 닫혀야 하면 true
fn relocate(window: u32) -> Result<bool> {
    if WIN {
        return Ok(false);
    }
    let Some(app) = update::install_target() else { return Ok(false) };
    let new = app.with_file_name(update::BUNDLE);
    // Homebrew 는 설치한 앱의 이름을 적어 두므로 brew upgrade 가 바꿈
    if app.file_name().is_none_or(|n| n != OLD_BUNDLE) || app.is_symlink() || new.exists() || by_brew() || client::is_up().unwrap_or(true) {
        return Ok(false);
    }
    let work = update::temp_dir()?;
    let pids = [window, std::process::id()];
    update::launch(&work, &mac_script(&app, &new, &work, &pids))?;
    Ok(true)
}

fn mac_script(app: &Path, new: &Path, work: &Path, pids: &[u32]) -> String {
    let [app, new, work] = [app, new, work].map(|p| update::sh(&update::s(p)));
    format!(
        r#"#!/bin/sh
i=0
while {alive}; do
    i=$((i + 1))
    [ "$i" -gt 50 ] && break
    sleep 0.2
done
if [ ! -e {new} ] && mv {app} {new}; then
    ln -s {new} {app}
    open {new}
else
    open {app} --args --stay
fi
rm -rf {work}
"#,
        alive = update::alive(pids),
    )
}

/// 숨은 명령 __relocate <창의 pid>. 창이 닫혀야 하면 종료 코드 3
pub fn relocate_command(pid: &str) -> Result<i32> {
    let pid = pid.parse().map_err(|_| HsmError(format!("pid 가 아님: {pid}")))?;
    Ok(if relocate(pid)? { 3 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn replaces_only_paths_inside() {
        let mut v = json!([{"cert": "/d/old/certs/a.crt", "dir": "/d/older", "n": 1}, "/d/old", "see /d/old/x"]);
        assert!(replace_paths(&mut v, "/d/old", "/d/new"));
        assert_eq!(v, json!([{"cert": "/d/new/certs/a.crt", "dir": "/d/older", "n": 1}, "/d/new", "see /d/old/x"]));
        let mut v = json!([r"C:\d\old\a", "C:/d/old/b"]);
        assert!(replace_paths(&mut v, r"C:\d\old", r"C:\d\new"));
        assert_eq!(v, json!([r"C:\d\new\a", r"C:\d\new/b"]));
        assert!(!replace_paths(&mut v, "/d/old", "/d/new"));
    }
}
