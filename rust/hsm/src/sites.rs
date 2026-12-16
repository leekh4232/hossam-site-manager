//! 사이트 설정의 항목과 검사. hsm/sites.py 대응.
//!
//! 사이트 하나는 sites.json 의 객체 하나이며 Python 판이 쓴 파일을 그대로 읽고 씀.
//! 모르는 항목은 `extra` 에 담아 두었다가 그대로 다시 씀(이후 버전이 더한 항목을 지우지 않게).
#![allow(dead_code)] // 채우는 동안 아직 부르지 않는 함수가 있음

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Static,
    Flask,
    Express,
    Php,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Static => "static",
            Kind::Flask => "flask",
            Kind::Express => "express",
            Kind::Php => "php",
        }
    }
}

/// 목록(list)이 알려 주는 사이트 상태
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Stopped,
    Installing,
    Starting,
    Running,
    Error,
}

impl State {
    /// 창과 트레이에 보이는 이름(gui.py 의 STATES)
    pub fn label(self) -> &'static str {
        match self {
            State::Running => "실행 중",
            State::Stopped => "중지됨",
            State::Starting => "시작 중",
            State::Installing => "패키지 설치 중",
            State::Error => "문제 있음",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Auth {
    pub user: String,
    /// bcrypt 해시(Caddy 의 hash-password 가 만든 것)
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tls {
    pub cert: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ca {
    pub cert: String,
    pub port: u16,
}

/// sites.json 의 사이트 하나. 항목 이름은 JSON 그대로(camelCase)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Site {
    pub id: String,
    pub kind: Kind,
    /// 사이트 폴더의 절대 경로
    pub dir: String,
    pub port: u16,
    pub stopped: bool,
    /// true 면 같은 네트워크의 다른 기기도 접속함(0.0.0.0)
    #[serde(default)]
    pub lan: bool,
    #[serde(rename = "maxBodyMB", default = "default_max_body")]
    pub max_body_mb: u64,
    /// static·php: dir 안의 공개 폴더
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// flask 는 모듈:속성, express 는 dir 안의 js 파일
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// 앱이 파일을 저장할 dir 안의 폴더. DATA_DIR 로 넘김
    #[serde(rename = "dataDir", default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
    /// 앱에 넘길 환경 변수
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vars: Option<BTreeMap<String, String>>,
    /// true 면 코드 파일이 바뀔 때 앱을 다시 시작함(flask·express)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload: Option<bool>,
    #[serde(rename = "maxConcurrent", default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<Auth>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls: Option<Tls>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca: Option<Ca>,
    /// 앱이나 Apache 가 실제로 듣는 포트. 관리자가 정함
    #[serde(rename = "innerPort", default, skip_serializing_if = "Option::is_none")]
    pub inner_port: Option<u16>,
    /// 이 판이 모르는 항목. 그대로 보존함
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn default_max_body() -> u64 {
    5
}

/// 창·명령·AI 가 바꿀 수 있는 항목
pub const EDITABLE: &[&str] =
    &["dir", "port", "lan", "maxBodyMB", "root", "entry", "dataDir", "vars", "reload", "maxConcurrent", "auth", "tls", "ca"];

impl Site {
    pub fn is_static(&self) -> bool {
        self.kind == Kind::Static
    }

    /// 관리자가 직접 띄우는 프로그램이 있음. PHP 는 사용자의 Apache 가 엶
    pub fn has_app(&self) -> bool {
        matches!(self.kind, Kind::Flask | Kind::Express)
    }

    /// dir 과 root 를 합친 공개 폴더
    pub fn site_root(&self) -> PathBuf {
        PathBuf::from(&self.dir).join(self.root.as_deref().unwrap_or("."))
    }

    /// 바깥에 여는 포트(사이트 포트, CA 내려받기 포트)
    pub fn outer_ports(&self) -> Vec<u16> {
        let mut v = vec![self.port];
        v.extend(self.ca.as_ref().map(|c| c.port));
        v
    }

    /// 이 사이트가 쓰는 모든 포트
    pub fn ports(&self) -> Vec<u16> {
        let mut v = self.outer_ports();
        v.extend(self.inner_port);
        v
    }
}

// 아래는 sites.py 에서 옮길 것. 묶음 A(PORTING.md) 몫
// check_site(검사 문구는 Python 과 글자까지 같게), _RESERVED 이름 검사, _inside·_abs 경로 검사.
// 주의: Python 은 잘못된 형(예: port 가 글자)을 check_site 에서 「포트는 1024~65535」로 알림.
// Site 로 바로 역직렬화하면 serde 오류가 나므로, 바꾸는 요청은 Value 로 덧씌운 뒤 형을 검사해 같은 문구로 알려야 함

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_unknown_fields_and_reads_python_file() {
        let text = r#"{"lan": false, "maxBodyMB": 5, "root": "public", "id": "web", "kind": "static", "stopped": false,
            "dir": "/sites/web", "port": 8080, "future": {"x": 1}}"#;
        let s: Site = serde_json::from_str(text).unwrap();
        assert_eq!(s.kind, Kind::Static);
        assert_eq!(s.outer_ports(), vec![8080]);
        let back = serde_json::to_value(&s).unwrap();
        assert_eq!(back["future"]["x"], 1);
        assert_eq!(back["maxBodyMB"], 5);
        assert!(back.get("innerPort").is_none());
    }
}
