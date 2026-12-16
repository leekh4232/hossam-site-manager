//! 떠 있는 관리 창에 말을 보냄. hsm/single.py 대응.
//!
//! 중복 실행 막기 자체는 창 프로세스가 Qt(QLockFile·flock, QLocalServer)로 함. 여기서는 같은 이름을 계산하고
//! 그 창의 QLocalServer 에 말(open: 창을 앞으로, quit: 창을 닫고 끝냄)을 보내기만 함.
//! 맥은 유닉스 소켓(데이터 폴더의 <이름>.sock, 경로가 104바이트를 넘으면 임시 폴더), Windows 는 \\.\pipe\<이름>.

use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::util;

/// 창 프로세스가 잠금·소켓에 쓰는 이름. Python 의 f"hsm-{sha256(str(DATA))[:12]}"
pub fn name() -> String {
    format!("hsm-{}", util::data_hash(12))
}

/// QLocalSocket 이 이름으로 찾는 자리
fn address() -> PathBuf {
    let name = name();
    if util::WIN {
        return PathBuf::from(format!(r"\\.\pipe\{name}"));
    }
    let path = util::data().join(format!("{name}.sock"));
    if path.as_os_str().len() < 104 {
        return path;
    }
    // Qt 는 이름만 주면 임시 폴더(QDir::tempPath, 맥은 TMPDIR)의 그 이름을 씀
    std::env::temp_dir().join(name)
}

fn try_send(message: &[u8]) -> bool {
    #[cfg(unix)]
    {
        let Ok(mut s) = std::os::unix::net::UnixStream::connect(address()) else { return false };
        let _ = s.set_write_timeout(Some(Duration::from_secs(1)));
        s.write_all(message).is_ok()
    }
    #[cfg(windows)]
    {
        let Ok(mut pipe) = std::fs::OpenOptions::new().write(true).open(address()) else { return false };
        pipe.write_all(message).is_ok()
    }
}

/// 떠 있는 관리 창에 message 를 보냄. 받은 창이 있으면 true. 상대가 막 켜져 소켓을 열기 전이면 wait 초까지 다시 시도함
pub fn send(message: &[u8], wait: f64) -> bool {
    #[cfg(windows)]
    {
        // 사용자가 방금 누른 이쪽이 앞 창 권한을 가졌으므로, 창이 맨 앞으로 올라올 수 있게 넘겨줌
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX) };
    }
    let end = Instant::now() + Duration::from_secs_f64(wait);
    loop {
        if try_send(message) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn sends_to_listening_window() {
        // 데이터 폴더는 프로세스마다 한 번 정해지므로, 이 시험은 받는 쪽 소켓을 그 자리에 열어 확인함
        // 실제 데이터 폴더를 건드리지 않게 HSM_DATA_DIR 를 준 시험에서만 돌림
        if std::env::var_os("HSM_DATA_DIR").is_none() {
            return;
        }
        let path = address();
        if path.exists() || std::fs::create_dir_all(path.parent().unwrap()).is_err() {
            return; // 실제 창이 떠 있을 수 있는 자리면 건드리지 않음
        }
        let Ok(listener) = std::os::unix::net::UnixListener::bind(&path) else { return };
        let got = std::thread::spawn(move || {
            use std::io::Read;
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = String::new();
            s.read_to_string(&mut buf).unwrap();
            buf
        });
        assert!(send(b"quit", 1.0));
        assert_eq!(got.join().unwrap(), "quit");
        let _ = std::fs::remove_file(&path);
        assert!(!send(b"open", 0.0));
    }

    #[test]
    fn name_shape() {
        let n = name();
        assert!(n.starts_with("hsm-") && n.len() == 16);
    }
}
