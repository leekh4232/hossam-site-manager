//! 코드 파일이 바뀌었는지 보기 위한 폴더 훑기. hsm/watch.py 대응.
//! 앱이 스스로 쓰는 파일(DB, 로그, 올린 파일) 때문에 다시 시작하지 않게 코드만 봄.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SUFFIXES: &[&str] = &[".py", ".js", ".mjs", ".cjs", ".ts", ".html", ".jinja", ".jinja2", ".j2", ".ejs", ".pug", ".hbs"];
/// package-lock.json 은 관리자가 부른 npm install 도 만들므로 보지 않음
const NAMES: &[&str] = &["requirements.txt", "package.json", ".env"];

/// {폴더 안의 상대 경로: (바뀐 시각 ns, 크기)}
pub type Snapshot = BTreeMap<String, (u128, u64)>;

pub fn snapshot(folder: &str, data_dir: Option<&str>) -> Snapshot {
    let skip = data_dir.map(|d| crate::sites::normpath(&Path::new(folder).join(d)));
    let mut out = Snapshot::new();
    let mut stack = vec![PathBuf::from(folder)];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let entries: Vec<_> = entries.flatten().collect();
        // 이름과 상관없이 Python 가상 환경
        if entries.iter().any(|e| e.file_name() == "pyvenv.cfg") {
            continue;
        }
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                if !name.starts_with('.') && name != "node_modules" && name != "__pycache__" && Some(&path) != skip.as_ref() {
                    stack.push(path);
                }
            } else if NAMES.contains(&name.as_str()) || SUFFIXES.iter().any(|s| name.ends_with(s)) {
                // 링크는 따라가서 봄(Python 의 os.stat)
                let Ok(meta) = std::fs::metadata(&path) else { continue };
                let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
                let rel = path.strip_prefix(folder).unwrap_or(&path).to_string_lossy().into_owned();
                out.insert(rel, (mtime, meta.len()));
            }
        }
    }
    out
}
