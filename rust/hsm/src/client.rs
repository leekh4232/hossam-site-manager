//! 관리자를 부르고, 꺼져 있으면 켬. 관리 창(창 프로세스)을 띄움. hsm/client.py 대응.
//!
//! 채울 묶음: B (PORTING.md 「모듈 묶음」). 지금은 트레이가 쓰는 open_window 만 있음
#![allow(dead_code)]

use std::path::PathBuf;

use crate::util::WIN;

/// 같은 폴더의 관리 창 실행 파일(맥은 Contents/MacOS/Hossam Site Manager)
pub fn window_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let window = exe.with_file_name(if WIN { "Hossam Site Manager.exe" } else { "Hossam Site Manager" });
    window.exists().then_some(window)
}

/// 관리 창을 엶. 이미 떠 있으면 창 쪽의 중복 실행 막기가 그 창을 앞으로 올림
pub fn open_window() {
    match window_exe() {
        Some(exe) => {
            let _ = std::process::Command::new(exe).spawn();
        }
        None => eprintln!("관리 창 실행 파일이 없음(이 실행 파일 옆에 있어야 함)"),
    }
}
