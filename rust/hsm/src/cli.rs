//! 명령줄 시작점. hsm/cli.py 대응.
//!
//! 지금은 run·help 만 있음. 나머지 명령(사이트 명령, mcp, manager, autostart, 인자 없음·--tray)은 묶음 B 몫
#![allow(dead_code)]

use crate::util::HsmError;

fn help() -> &'static str {
    "hsm\n    관리 창을 엶(관리자가 꺼져 있으면 켬)\nhsm run\n    관리자(트레이 포함)를 이 프로세스로 띄움\n\n(Rust 판은 옮기는 중. 전체 도움말은 cli.py 의 _help 와 같게 만듦)"
}

fn run(args: &[String]) -> Result<i32, HsmError> {
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["run"] => {
            crate::server::serve()?;
            Ok(0)
        }
        ["help" | "-h" | "--help"] => {
            println!("{}", help());
            Ok(0)
        }
        _ => Err(HsmError(format!("알 수 없는 명령: {}\n\n{}", args.join(" "), help()))),
    }
}

pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}
