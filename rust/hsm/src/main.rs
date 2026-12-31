//! hsm: 관리자, 명령, MCP 서버, 트레이. 늘 떠 있는 유일한 프로세스라 화면 라이브러리를 올리지 않음.
//!
//! 모듈은 hsm/*.py 와 1:1 로 대응함(화면 파일 gui·gui_apache·gui_mcp·theme 은 제외, 트레이는 tray).
//! 등록 줄을 미리 모두 적어 두어, 모듈을 나눠 채울 때 이 파일을 고치지 않게 함.

mod apache;
mod autostart;
mod caddy;
mod certs;
mod cli;
mod client;
mod detect;
mod editor;
mod httpdconf;
mod issue;
mod legacy;
mod manager;
mod mcp;
mod mcp_setup;
mod php;
mod proc;
mod runtime;
mod server;
mod single;
mod sites;
mod tls;
mod tools;
mod trash;
mod tray;
mod update;
mod util;
mod watch;

/// hsm/__init__.py 의 __version__ 과 같음
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    std::process::exit(cli::main());
}
