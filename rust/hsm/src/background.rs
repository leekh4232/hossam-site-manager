//! mallang-site-manager-background: 작업 스케줄러가 부르는 창 없는 실행 파일(Windows). 같은 폴더의 `hsm run` 을 콘솔 창 없이 띄우고 끝날 때까지 기다림.
//!
//! hsm.exe 는 콘솔용이라 작업 스케줄러가 바로 띄우면 검은 창이 뜨고, cmd.exe 를 거치면 경로의 & 와 % 가 깨짐.
//! 기다리는 까닭: 이 프로세스가 살아 있어야 작업의 1분 반복이 관리자를 또 띄우지 않음(IgnoreNew).
//! 인자: <로그 파일> [데이터 폴더(시험용)]
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::{Command, Stdio};

fn run() -> std::io::Result<i32> {
    let mut args = std::env::args_os().skip(1);
    let log = args.next().ok_or(std::io::ErrorKind::InvalidInput)?;
    let log = std::fs::OpenOptions::new().create(true).append(true).open(log)?;
    let hsm = std::env::current_exe()?.with_file_name(if cfg!(windows) { "mallang-site-manager.exe" } else { "mallang-site-manager" });
    let mut c = Command::new(hsm);
    c.arg("run").stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    if let Some(data) = args.next() {
        c.env("HSM_DATA_DIR", data);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    Ok(c.status()?.code().unwrap_or(1))
}

fn main() {
    std::process::exit(run().unwrap_or(1));
}
