//! Apache 설정 파일을 글자 그대로 두고 필요한 지시어만 고침. 주석, 들여쓰기, 모르는 지시어는 건드리지 않음. hsm/httpdconf.py 대응.
//!
//! Python 판과 같은 파일을 만들어야 하므로 줄 나누기, 공백 판단, 따옴표 규칙을 Python 의 str 동작에 맞춤.

use crate::util::{HsmError, Result};

/// Python 의 str.isspace() 와 같은 판단(정규식 \s 와도 같음). Rust 의 is_whitespace 는 0x1C~0x1F 를 공백으로 보지 않음
pub fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

pub fn py_strip(s: &str) -> &str {
    s.trim_matches(py_space)
}

/// Python 의 정규식 \w(유니코드)
pub fn py_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// 파일 내용을 바이트 그대로 되돌릴 수 있게 읽음(Python 의 errors="surrogateescape" 대신).
/// UTF-8 이 아닌 바이트는 개인 영역 문자 U+10FF80~U+10FFFF 로 바꿔 두었다가 쓸 때 되돌림
pub fn decode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
        for b in chunk.invalid() {
            out.push(char::from_u32(0x10_FF00 + u32::from(*b)).unwrap_or('\u{FFFD}'));
        }
    }
    out
}

pub fn encode(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut buf = [0u8; 4];
    for c in text.chars() {
        match u32::from(c) {
            n @ 0x10_FF80..=0x10_FFFF => out.push((n - 0x10_FF00) as u8),
            _ => out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes()),
        }
    }
    out
}

/// Python 의 encode("utf-8", "replace"): 되돌림용 문자를 ? 로
pub fn replace_escapes(text: &str) -> String {
    text.chars().map(|c| if (0x10_FF80..=0x10_FFFF).contains(&u32::from(c)) { '?' } else { c }).collect()
}

/// 지시어의 값을 낱말로 나눔. 따옴표로 묶은 것은 하나로 보고 \" 를 " 로 바꿈
pub fn words(args: &str) -> Vec<String> {
    let chars: Vec<char> = args.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if py_space(chars[i]) {
            i += 1;
            continue;
        }
        if chars[i] == '"' {
            // "((?:\\.|[^"\\])*)" 가 맞으면 그것, 안 맞으면 \S+ 로 넘어감
            let mut j = i + 1;
            let mut closed = None;
            while j < chars.len() {
                match chars[j] {
                    '\\' if j + 1 < chars.len() && chars[j + 1] != '\n' => j += 2,
                    '\\' => break,
                    '"' => {
                        closed = Some(j);
                        break;
                    }
                    _ => j += 1,
                }
            }
            if let Some(end) = closed {
                let inner: String = chars[i + 1..end].iter().collect();
                out.push(inner.replace("\\\"", "\""));
                i = end + 1;
                continue;
            }
        }
        let start = i;
        while i < chars.len() && !py_space(chars[i]) {
            i += 1;
        }
        out.push(chars[start..i].iter().collect());
    }
    out
}

/// Python 의 repr(str) 과 같은 꼴(오류 글에 씀)
pub fn py_repr(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if (0x10_FF80..=0x10_FFFF).contains(&u32::from(c)) => out.push_str(&format!("\\udc{:02x}", u32::from(c) - 0x10_FF00)),
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

/// 설정에 쓸 값. 공백이나 특수 글자, / 가 있으면 따옴표로 묶음
pub fn quote(value: &str) -> Result<String> {
    if value.contains(['"', '\r', '\n', '\0']) || value.ends_with('\\') {
        return Err(HsmError(format!("설정에 쓸 수 없는 글자가 있음: {}", py_repr(value))));
    }
    let special = value.chars().any(|c| py_space(c) || matches!(c, '<' | '>' | '#' | '\'')) || value.contains('/');
    Ok(if value.is_empty() || special { format!("\"{value}\"") } else { value.to_string() })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Line,
    Open,
    Close,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub start: usize,
    /// 이 줄 앞까지
    pub end: usize,
    pub name: String,
    pub args: String,
    pub kind: ItemKind,
    /// 감싸는 구역의 차례. <IfModule> 같은 조건은 건너뜀
    pub parent: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct Conf {
    pub lines: Vec<String>,
    pub items: Vec<Item>,
}

/// `</이름>` 이면 이름
fn close_tag(full: &str) -> Option<String> {
    let inner = full.strip_prefix("</")?.strip_suffix('>')?;
    let inner = inner.trim_start_matches(py_space);
    let name_len: usize = inner.chars().take_while(|c| py_word(*c)).map(char::len_utf8).sum();
    if name_len == 0 || !inner[name_len..].chars().all(py_space) {
        return None;
    }
    Some(inner[..name_len].to_string())
}

/// `<이름 값>` 이면 (이름, 값)
fn open_tag(full: &str) -> Option<(String, String)> {
    let inner = full.strip_prefix('<')?.strip_suffix('>')?;
    let inner = inner.trim_start_matches(py_space);
    let name_len: usize = inner.chars().take_while(|c| py_word(*c)).map(char::len_utf8).sum();
    if name_len == 0 {
        return None;
    }
    Some((inner[..name_len].to_string(), py_strip(&inner[name_len..]).to_string()))
}

fn indent_of(line: &str) -> String {
    line.chars().take_while(|c| py_space(*c)).collect()
}

impl Conf {
    pub fn new(text: &str) -> Conf {
        let mut c = Conf { lines: text.split('\n').map(str::to_string).collect(), items: Vec::new() };
        c.parse();
        c
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn parse(&mut self) {
        let mut items = Vec::new();
        let mut stack: Vec<(usize, bool)> = Vec::new();
        let mut i = 0;
        while i < self.lines.len() {
            let start = i;
            let mut full = self.lines[i].trim_end_matches('\r').to_string();
            while full.ends_with('\\') && i + 1 < self.lines.len() {
                i += 1;
                full.pop();
                full.push(' ');
                full.push_str(self.lines[i].trim_end_matches('\r'));
            }
            i += 1;
            let full = py_strip(&full);
            if full.is_empty() || full.starts_with('#') {
                continue;
            }
            let parent = stack.iter().rev().find(|(_, real)| *real).map(|(n, _)| *n);
            if let Some(name) = close_tag(full) {
                items.push(Item { start, end: i, name: name.to_lowercase(), args: String::new(), kind: ItemKind::Close, parent });
                stack.pop();
            } else if let Some((name, args)) = open_tag(full) {
                let lower = name.to_lowercase();
                stack.push((items.len(), !lower.starts_with("if")));
                items.push(Item { start, end: i, name: lower, args, kind: ItemKind::Open, parent });
            } else {
                // Python: full.partition(" ") if " " in full else full.partition("\t")
                let (name, args) = match full.split_once(' ') {
                    Some(p) => p,
                    None => full.split_once('\t').unwrap_or((full, "")),
                };
                items.push(Item { start, end: i, name: name.to_lowercase(), args: py_strip(args).to_string(), kind: ItemKind::Line, parent });
            }
        }
        self.items = items;
    }

    pub fn find(&self, name: &str, scope: Option<usize>) -> Vec<usize> {
        let name = name.to_lowercase();
        (0..self.items.len())
            .filter(|&n| {
                let x = &self.items[n];
                x.name == name && x.parent == scope && x.kind != ItemKind::Close
            })
            .collect()
    }

    pub fn get(&self, name: &str, scope: Option<usize>) -> Option<Vec<String>> {
        self.find(name, scope).last().map(|&n| words(&self.items[n].args))
    }

    /// get 의 첫 낱말(Python 의 (c.get(..) or [None])[0])
    pub fn first(&self, name: &str, scope: Option<usize>) -> Option<String> {
        self.get(name, scope).filter(|w| !w.is_empty()).map(|w| w[0].clone())
    }

    pub fn close_of(&self, scope: usize) -> Result<&Item> {
        let mut depth = 0i64;
        for x in &self.items[scope..] {
            depth += match x.kind {
                ItemKind::Open => 1,
                ItemKind::Close => -1,
                ItemKind::Line => 0,
            };
            if depth == 0 {
                return Ok(x);
            }
        }
        Err(HsmError("닫히지 않은 구역이 설정 파일에 있음".into()))
    }

    pub fn block(&self, scope: usize) -> Result<String> {
        let end = self.close_of(scope)?.end;
        Ok(self.lines[self.items[scope].start..end].join("\n"))
    }

    /// 지시어를 하나만 남기고 값을 바꿈. args 가 None 이면 지움. scope 의 차례는 그대로임
    pub fn set(&mut self, name: &str, args: Option<&str>, scope: Option<usize>) -> Result<()> {
        let found = self.find(name, scope);
        if args.is_none() && found.is_empty() {
            return Ok(());
        }
        if let Some(&last_n) = found.last() {
            let (start, end) = (self.items[last_n].start, self.items[last_n].end);
            let indent = indent_of(&self.lines[start]);
            let new: Vec<String> = args.map(|a| vec![format!("{indent}{name} {a}")]).unwrap_or_default();
            self.lines.splice(start..end, new);
            for &n in found[..found.len() - 1].iter().rev() {
                let (s, e) = (self.items[n].start, self.items[n].end);
                self.lines.drain(s..e);
            }
        } else if let Some(scope) = scope {
            let at = self.close_of(scope)?.start;
            let indent = indent_of(&self.lines[self.items[scope].start]);
            self.lines.insert(at, format!("{indent}    {name} {}", args.unwrap_or_default()));
        } else {
            self.append(&format!("{name} {}", args.unwrap_or_default()));
        }
        self.parse();
        Ok(())
    }

    /// 구역을 여는 줄의 값을 바꿈
    pub fn rename(&mut self, scope: usize, args: &str) {
        let (start, end) = (self.items[scope].start, self.items[scope].end);
        let line = &self.lines[start];
        let indent = indent_of(line);
        let rest = line[indent.len()..].strip_prefix('<').unwrap_or("").trim_start_matches(py_space);
        let name: String = rest.chars().take_while(|c| py_word(*c)).collect();
        self.lines.splice(start..end, [format!("{indent}<{name} {args}>")]);
        self.parse();
    }

    pub fn remove(&mut self, scope: usize) -> Result<()> {
        let end = self.close_of(scope)?.end;
        self.lines.drain(self.items[scope].start..end);
        self.parse();
        Ok(())
    }

    pub fn append(&mut self, text: &str) {
        while self.lines.last().is_some_and(|l| py_strip(l).is_empty()) {
            self.lines.pop();
        }
        self.lines.extend(text.split('\n').map(str::to_string));
        self.lines.push(String::new());
        self.parse();
    }

    /// 구역의 끝에 여러 줄을 넣음
    pub fn insert(&mut self, scope: usize, text: &str) -> Result<()> {
        let at = self.close_of(scope)?.start;
        self.lines.splice(at..at, text.split('\n').map(str::to_string));
        self.parse();
        Ok(())
    }

    /// 줄 범위를 지우고 다시 읽음(Python 의 del c.lines[a:b]; c._parse())
    pub fn drain_lines(&mut self, start: usize, end: usize) {
        self.lines.drain(start..end);
        self.parse();
    }

    /// 줄을 끼워 넣고 다시 읽음(Python 의 c.lines[at:at] = [...]; c._parse())
    pub fn splice_lines(&mut self, start: usize, end: usize, new: Vec<String>) {
        self.lines.splice(start..end, new);
        self.parse();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/test_apache.py 의 test_conf_edit_keeps_the_rest 와 같음
    #[test]
    fn conf_edit_keeps_the_rest() {
        let text = "# 주석\nListen 80\nListen 81\n<IfModule dir_module>\n    DirectoryIndex a.html \\\n        b.html\n</IfModule>\n<VirtualHost *:80>\n  ServerName a.test\n</VirtualHost>\n";
        let mut c = Conf::new(text);
        assert_eq!(c.text(), text);
        assert_eq!(c.get("directoryindex", None), Some(vec!["a.html".to_string(), "b.html".to_string()]));
        c.set("Listen", Some("8080"), None).unwrap();
        let v = c.find("VirtualHost", None)[0];
        c.set("ServerName", Some("b.test"), Some(v)).unwrap();
        let v = c.find("VirtualHost", None)[0];
        c.set("ServerAlias", Some("c.test"), Some(v)).unwrap();
        let want = text.replace("Listen 80\nListen 81\n", "Listen 8080\n").replace("  ServerName a.test\n", "  ServerName b.test\n    ServerAlias c.test\n");
        assert_eq!(c.text(), want);
    }

    #[test]
    fn words_and_quote() {
        assert_eq!(words(r#""a b" c "d\"e" "open"#), vec!["a b", "c", "d\"e", "\"open"]);
        assert_eq!(quote("/x y").unwrap(), "\"/x y\"");
        assert_eq!(quote("on").unwrap(), "on");
        assert_eq!(quote("").unwrap(), "\"\"");
        assert_eq!(quote("a\"b").unwrap_err().0, "설정에 쓸 수 없는 글자가 있음: 'a\"b'");
    }

    #[test]
    fn keeps_bytes() {
        let raw = b"Listen 80\n# \xff\xfe\r\n";
        assert_eq!(encode(&decode(raw)), raw);
    }
}
