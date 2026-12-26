//! hsm 명령과 MCP 가 함께 쓰는 사이트 명령 목록(JSON 스키마). hsm/tools.py 대응.
//!
//! 앞의 18개는 이름, 설명, 항목의 순서까지 Python 판과 같음. 인증서 도구는 Rust 판에만 있음. MCP 의 tools/list 와 hsm help 가 이 순서 그대로 내보냄.

use std::sync::OnceLock;

use serde_json::{Map, Value, json};

fn text(description: &str) -> Value {
    json!({"type": "string", "description": description})
}

fn text_enum(description: &str, values: &[&str]) -> Value {
    json!({"type": "string", "description": description, "enum": values})
}

fn int(description: &str) -> Value {
    json!({"type": "integer", "description": description})
}

fn boolean(description: &str) -> Value {
    json!({"type": "boolean", "description": description})
}

fn props(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn id() -> Vec<(&'static str, Value)> {
    vec![("id", text("사이트 이름(영문 소문자·숫자·-, 2~32자)"))]
}

fn dir() -> (&'static str, Value) {
    ("dir", text("사이트 폴더의 절대 경로"))
}

fn cert_dir() -> (&'static str, Value) {
    ("dir", text("저장할 폴더의 절대 경로. 없으면 본인만 쓰는 권한으로 만듦"))
}

fn site_lan() -> (&'static str, Value) {
    ("lan", boolean("적용할 사이트의 다른 기기 접속을 켜거나(true) 끔(false). 빼면 그대로 둠"))
}

fn settings() -> Vec<(&'static str, Value)> {
    vec![
        ("port", int("접속 포트 1024~65535. add 에서 빼면 빈 포트를 고름")),
        ("lan", boolean("true 면 같은 네트워크의 다른 기기도 접속함. 기본 false(이 컴퓨터만)")),
        ("root", text("static·php 전용. dir 안의 공개 폴더(상대 경로). 기본은 public 이 있으면 public, 없으면 dir 자체")),
        ("entry", text("flask 는 모듈:속성(기본 wsgi:app), express 는 js 파일(기본 server.js), hono 는 @hono/node-server 로 여는 js 파일(기본 dist/index.js)이나 Node 22.18 이상이 바로 실행하는 ts 파일. express·hono 앱은 환경 변수 HOST, PORT 로 열어야 함")),
        ("dataDir", json!({"type": ["string", "null"], "description": "앱이 파일을 저장할 dir 안의 폴더. 환경 변수 DATA_DIR 로 넘김. null 이면 지움"})),
        (
            "vars",
            json!({"type": "object", "additionalProperties": {"type": ["string", "null"]},
                   "description": "앱에 넘길 환경 변수. 준 이름만 바뀌고 null 은 그 이름을 지움. 비밀 값은 넣지 않음"}),
        ),
        ("reload", boolean("flask·express·hono 전용. true 면 코드 파일을 저장할 때마다 앱을 다시 시작함. 기본 false")),
        ("maxBodyMB", int("요청 본문 크기 제한(MB). 기본 5")),
        ("maxConcurrent", int("flask·express·hono·php 전용. 동시 요청 제한. 기본 50")),
        (
            "tls",
            json!({"type": ["object", "null"], "properties": {"cert": {"type": "string"}, "key": {"type": "string"}}, "required": ["cert", "key"],
                   "description": "HTTPS 인증서와 키 파일(PEM)의 절대 경로. null 이면 끔"}),
        ),
        (
            "ca",
            json!({"type": ["object", "null"], "properties": {"cert": {"type": "string"}, "port": {"type": "integer"}}, "required": ["cert", "port"],
                   "description": "휴대폰에 설치할 공개 CA 인증서의 절대 경로와 내려받기 포트. null 이면 끔"}),
        ),
    ]
}

fn tool(name: &str, description: &str, props: Map<String, Value>, required: &[&str], read_only: bool) -> Value {
    json!({
        "name": name, "description": description,
        "inputSchema": {"type": "object", "properties": props, "required": required, "additionalProperties": false},
        "annotations": {"readOnlyHint": read_only, "destructiveHint": matches!(name, "remove" | "vhost_remove" | "ca_trust" | "cert_forget"), "openWorldHint": false},
    })
}

fn build() -> Vec<Value> {
    let cat = |a: Vec<(&'static str, Value)>, b: Vec<(&'static str, Value)>| props(a.into_iter().chain(b).collect());
    let php = [
        ("memory_limit", "메모리 한도. 예: 256M"),
        ("upload_max_filesize", "올릴 파일 하나의 크기 한도"),
        ("post_max_size", "한 번에 보내는 양의 한도"),
        ("max_execution_time", "실행 시간 한도(초)"),
        ("max_file_uploads", "한 번에 올릴 파일 수"),
        ("max_input_vars", "입력 항목 수 한도"),
        ("session.gc_maxlifetime", "세션 유지 시간(초)"),
        ("date.timezone", "시간대. 예: Asia/Seoul"),
        ("display_errors", "화면에 오류 보이기(On·Off)"),
        ("log_errors", "오류를 로그에 남기기(On·Off)"),
    ];
    vec![
        tool("list", "등록된 사이트와 상태(stopped, installing, starting, running, error), 주소, 문제 까닭을 봄. apache 에는 Apache 의 가상 호스트가 나옴", Map::new(), &[], true),
        tool(
            "add",
            "사이트를 등록하고 켬. 사이트 폴더의 파일은 바꾸지 않음(express·hono 는 그 폴더에 npm 설치를 함)",
            cat(id(), [("kind", text_enum("사이트 종류", &["static", "flask", "express", "hono", "php"])), dir()].into_iter().chain(settings()).collect()),
            &["id", "kind", "dir"],
            false,
        ),
        tool("update", "사이트 설정을 바꿈. 준 항목만 바뀜. 비밀번호 보호는 관리 창에서만 바꿈", cat(id(), std::iter::once(dir()).chain(settings()).collect()), &["id"], false),
        tool("start", "사이트를 켬", props(id()), &["id"], false),
        tool("stop", "사이트를 끔. 다시 켤 때까지 꺼져 있음", props(id()), &["id"], false),
        tool("restart", "사이트를 다시 시작함. 앱 코드나 패키지 목록(requirements.txt, package.json), 인증서 파일을 바꾼 뒤에 씀", props(id()), &["id"], false),
        tool(
            "logs",
            "사이트 로그의 마지막 줄들을 봄",
            cat(id(), vec![("kind", text_enum("app: 앱 출력과 시작 기록, access: 접속 기록", &["app", "access"])), ("lines", int("줄 수. 기본 200, 최대 2000"))]),
            &["id"],
            true,
        ),
        tool("remove", "등록을 지우고 사이트를 끔. 로그와 설치한 Python 가상 환경도 지움. 사이트 폴더는 그대로 둠", props(id()), &["id"], false),
        tool("apache", "사용자가 설치한 Apache 의 상태, 설정, 모듈, 가상 호스트와 연결된 PHP 의 설정, 확장을 봄", Map::new(), &[], true),
        tool(
            "apache_control",
            "Apache 를 켜고 끔. restart 는 접속을 끊지 않고 설정을 다시 읽음",
            props(vec![("action", text_enum("할 일", &["start", "stop", "restart"]))]),
            &["action"],
            false,
        ),
        tool(
            "apache_settings",
            "Apache 의 기본 설정(httpd.conf)을 바꿈. 준 항목만 바뀌고, 검사에 걸리면 되돌림",
            props(vec![
                ("listen", json!({"type": "array", "items": {"type": "string"}, "description": "여는 포트 목록. 예: [\"80\", \"127.0.0.1:8080\"]"})),
                ("serverName", text("서버 이름. 예: localhost:80")),
                ("serverAdmin", text("관리자 메일")),
                ("documentRoot", text("기본 문서 폴더의 절대 경로")),
                ("directoryIndex", text("폴더를 열 때 찾는 첫 페이지. 예: index.php index.html")),
                ("htaccess", boolean("기본 문서 폴더에서 .htaccess 를 씀")),
                ("indexes", boolean("첫 페이지가 없으면 파일 목록을 보임")),
            ]),
            &[],
            false,
        ),
        tool(
            "apache_module",
            "Apache 모듈을 켜고 끔",
            props(vec![("name", text("모듈 이름. 예: rewrite_module")), ("on", boolean("true 면 켬"))]),
            &["name", "on"],
            false,
        ),
        tool(
            "vhost",
            "Apache 가상 호스트를 만들거나 바꿈. id 를 주면 그 가상 호스트를 바꿈(apache 의 vhosts 에 있음). 안 준 항목은 기본값이 됨",
            props(vec![
                ("id", text("바꿀 가상 호스트. 빼면 새로 만듦")),
                ("name", text("도메인. 예: shop.localhost")),
                ("root", text("문서 폴더의 절대 경로")),
                ("port", int("포트. 기본 80")),
                ("aliases", json!({"type": "array", "items": {"type": "string"}, "description": "함께 열 다른 도메인"})),
                ("htaccess", boolean(".htaccess 를 씀. 기본 true")),
                ("indexes", boolean("파일 목록을 보임. 기본 false")),
                ("cert", text("HTTPS 인증서(PEM)의 절대 경로")),
                ("key", text("HTTPS 키(PEM)의 절대 경로")),
            ]),
            &["name", "root"],
            false,
        ),
        tool("vhost_remove", "Apache 가상 호스트를 지움. 문서 폴더는 그대로 둠", props(vec![("id", text("apache 의 vhosts 에 있는 id"))]), &["id"], false),
        tool("php_settings", "Apache 에 연결된 PHP 의 설정을 바꿈. 준 항목만 바뀜", php.iter().map(|(k, v)| (k.to_string(), text(v))).collect(), &[], false),
        tool("php_connect", "Apache 에 PHP 를 연결하거나 다른 버전으로 바꿈", props(vec![("module", text("apache 의 php.modules 에 있는 파일"))]), &["module"], false),
        tool(
            "php_extension",
            "PHP 확장을 설치(install, PECL)하거나 켜고(enable) 끄고(disable) 지움(uninstall). 설치는 몇 분 걸릴 수 있고 php_job 으로 진행을 봄",
            props(vec![
                ("name", text("확장 이름. 예: redis, xdebug, imagick")),
                ("action", text_enum("할 일", &["install", "enable", "disable", "uninstall"])),
            ]),
            &["name", "action"],
            false,
        ),
        tool("php_job", "확장 설치의 진행과 결과를 봄", Map::new(), &[], true),
        tool("certs", "CA(cas)와 발급한 인증서(certs)의 파일 경로, 만료일, 들어 있는 이름과 IP, 이 컴퓨터의 신뢰 상태(trust: user, all, no)를 봄. hosts 와 range 는 이 컴퓨터의 주소와 공유기 대역으로, cert_issue 의 hosts 에 씀. 키는 경로만 나옴", Map::new(), &[], true),
        tool(
            "ca_create",
            "인증서에 서명할 CA 를 만들어 <dir>/<name>.crt 와 .key 로 저장하고 목록에 더함. 같은 이름의 파일이 있으면 만들지 않음",
            props(vec![("name", text("CA 이름이자 파일 이름")), cert_dir()]),
            &["name", "dir"],
            false,
        ),
        tool(
            "ca_add",
            "이미 있는 CA 를 목록에 더함. 파일은 복사하거나 고치지 않고 경로만 기억함",
            props(vec![("cert", text("CA 인증서(PEM)의 절대 경로")), ("key", text("암호 없는 CA 키(PEM)의 절대 경로"))]),
            &["cert", "key"],
            false,
        ),
        tool(
            "cert_issue",
            "CA 로 서명한 사이트 인증서를 발급해 <dir>/<name>.crt 와 .key 로 저장함. site 를 주면 그 사이트에 바로 적용함. 다시 발급할 때는 같은 name, dir 에 replace=true 를 줌",
            props(vec![
                ("ca", text("서명할 CA 인증서의 경로(certs 의 cas 에 있는 cert)")),
                ("name", text("인증서 이름이자 파일 이름")),
                cert_dir(),
                ("hosts", json!({"type": "array", "items": {"type": "string"}, "description": "접속할 이름과 IP. 192.168.0.1~254 처럼 대역도 적음. 예: [\"localhost\", \"127.0.0.1\"]"})),
                ("days", int("유효 기간(일) 1~825. 기본 825")),
                ("replace", boolean("true 면 같은 이름의 옛 파일을 휴지통으로 옮기고 새로 만듦. 그 인증서를 쓰던 사이트와 가상 호스트도 새 인증서로 바뀜. 기본 false(있으면 발급하지 않음)")),
                ("site", text("발급한 뒤 바로 적용할 사이트 이름")),
                site_lan(),
            ]),
            &["ca", "name", "dir", "hosts"],
            false,
        ),
        tool(
            "cert_apply",
            "발급한 인증서와 그 CA 내려받기(휴대폰 설치용)를 사이트에 적용하거나 풂. 내려받기 포트를 고르거나 다른 곳에서 받은 인증서를 쓸 때는 update 의 tls 와 ca 를 씀",
            cat(id(), vec![
                ("cert", json!({"type": ["string", "null"], "description": "인증서의 경로(certs 의 certs 에 있는 cert). null 이면 그 사이트의 HTTPS 와 CA 내려받기를 끔"})),
                site_lan(),
            ]),
            &["id", "cert"],
            false,
        ),
        tool("share", "다른 기기에서 사이트를 여는 주소와 CA 인증서를 내려받는 주소, 지문을 봄(관리 창의 QR 코드에 든 주소). 다른 기기 접속을 켠 사이트만 됨", props(id()), &["id"], true),
        tool(
            "ca_trust",
            "이 컴퓨터의 현재 사용자가 CA 를 신뢰하게 등록하거나 풂. 운영체제가 띄우는 암호·확인 창에 사용자가 답할 때까지 최대 180초 기다리므로, 부르기 전에 사용자에게 알림. 답을 받지 못했으면 certs 의 trust 로 결과를 확인함",
            props(vec![("ca", text("CA 인증서의 경로(certs 의 cas 에 있는 cert)")), ("on", boolean("true 면 신뢰 등록, false 면 신뢰 해제"))]),
            &["ca", "on"],
            false,
        ),
        tool(
            "cert_forget",
            "CA 나 인증서를 목록에서 뺌. trash=true 면 인증서와 키 파일도 운영체제 휴지통으로 옮김(가져온 CA 는 원본 파일이 옮겨짐). 신뢰 등록은 풀지 않음",
            props(vec![
                ("cert", text("뺄 CA 나 인증서의 경로(certs 에 있는 cert)")),
                ("trash", boolean("true 면 파일도 휴지통으로 옮김. 쓰는 사이트나 가상 호스트가 있거나 신뢰하는 CA 면 알려 주고 멈춤. 기본 false(파일은 그대로 둠)")),
                ("force", boolean("trash 와 함께 씀. true 면 쓰는 곳의 HTTPS 를 끄고 치움. 기본 false")),
            ]),
            &["cert"],
            false,
        ),
    ]
}

/// 도구 목록(Python 의 TOOLS.values() 순서)
pub fn all() -> &'static [Value] {
    static TOOLS: OnceLock<Vec<Value>> = OnceLock::new();
    TOOLS.get_or_init(build)
}

pub fn get(name: &str) -> Option<&'static Value> {
    all().iter().find(|t| t["name"] == name)
}

/// 도구의 inputSchema.properties
pub fn properties(tool: &Value) -> &Map<String, Value> {
    tool["inputSchema"]["properties"].as_object().expect("도구마다 properties 가 있음")
}

pub fn required(tool: &Value) -> Vec<&str> {
    tool["inputSchema"]["required"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// Python 의 json.dumps(value, ensure_ascii=False) 와 같은 꼴(항목 사이 ", ", 이름 뒤 ": ")
pub fn py_compact(value: &Value) -> String {
    use serde::Serialize;
    struct Py;
    impl serde_json::ser::Formatter for Py {
        fn begin_array_value<W: ?Sized + std::io::Write>(&mut self, w: &mut W, first: bool) -> std::io::Result<()> {
            if first { Ok(()) } else { w.write_all(b", ") }
        }
        fn begin_object_key<W: ?Sized + std::io::Write>(&mut self, w: &mut W, first: bool) -> std::io::Result<()> {
            if first { Ok(()) } else { w.write_all(b", ") }
        }
        fn begin_object_value<W: ?Sized + std::io::Write>(&mut self, w: &mut W) -> std::io::Result<()> {
            w.write_all(b": ")
        }
    }
    let mut out = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut out, Py);
    value.serialize(&mut ser).expect("Value 는 언제나 직렬화됨");
    String::from_utf8(out).expect("serde_json 은 UTF-8 을 씀")
}

/// Python 의 json.dumps(value, ensure_ascii=False, indent=2) 와 같은 꼴
pub fn py_pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("Value 는 언제나 직렬화됨")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_order() {
        let names: Vec<&str> = all().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), 26);
        assert_eq!(names[..3], ["list", "add", "update"]);
        assert_eq!(names[17], "php_job");
        let add = get("add").unwrap();
        assert_eq!(required(add), ["id", "kind", "dir"]);
        assert_eq!(properties(add).keys().take(4).collect::<Vec<_>>(), ["id", "kind", "dir", "port"]);
        assert_eq!(get("remove").unwrap()["annotations"]["destructiveHint"], true);
        assert_eq!(get("cert_forget").unwrap()["annotations"]["destructiveHint"], true);
        assert_eq!(get("cert_issue").unwrap()["annotations"]["destructiveHint"], false);
    }

    #[test]
    fn python_json_shapes() {
        let v = json!({"a": [1, {"b": null}], "c": "한글"});
        assert_eq!(py_compact(&v), r#"{"a": [1, {"b": null}], "c": "한글"}"#);
        assert_eq!(py_pretty(&json!({"a": [], "b": {}})), "{\n  \"a\": [],\n  \"b\": {}\n}");
    }
}
