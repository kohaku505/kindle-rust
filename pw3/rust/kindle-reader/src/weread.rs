//! Native Rust client for WeRead's read-only gateway API.
//!
//! The only credential used by this module is the device-local `api_key`
//! from `weread.lua` (gateway auth is `Authorization: Bearer <api_key>`).
//! Credentials never appear in Debug/Display output, error strings, argv, or
//! log lines. HTTP/JSON is delegated to the system `curl` binary on the
//! Kindle because pure-Rust TLS would add a large second TLS stack; all
//! request construction, authentication placement, response validation and
//! progress/shelf extraction are implemented here in Rust.
//!
//! Only read-only endpoints are exposed: `/book/getprogress` and
//! `/shelf/sync`. No upload/reporting endpoints exist in this module.

use serde_json::{Map, Value};
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

pub const GATEWAY_URL: &str = "https://i.weread.qq.com/api/agent/gateway";
pub const SKILL_VERSION: &str = "1.0.5";
pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/135.0.0.0 Safari/537.36 Edg/135.0.0.0";

// ---------------------------------------------------------------------------
// Device-local weread.lua parsing
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq)]
enum LuaValue {
    Nil,
    Bool(bool),
    Number(f64),
    Str(String),
    Table(Vec<(Option<String>, LuaValue)>),
}

impl LuaValue {
    fn field(&self, name: &str) -> Option<&LuaValue> {
        match self {
            LuaValue::Table(entries) => entries
                .iter()
                .find(|(k, _)| k.as_deref() == Some(name))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_scalar_string(&self) -> Option<String> {
        match self {
            LuaValue::Str(s) => Some(s.clone()),
            LuaValue::Number(n) if n.fract() == 0.0 => Some(format!("{}", *n as i64)),
            LuaValue::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }
}

struct LuaParser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> LuaParser<'a> {
    fn new(text: &'a str) -> Self {
        let mut p = Self { src: text.as_bytes(), pos: 0 };
        if p.src.starts_with(&[0xEF, 0xBB, 0xBF]) {
            p.pos = 3;
        }
        p
    }

    fn skip_ws(&mut self) {
        loop {
            while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.src[self.pos..].starts_with(b"--") {
                self.pos += 2;
                if self.consume_long_bracket_open().is_some() {
                    // Long comment.
                    let _ = self.read_long_bracket_body();
                } else {
                    while self.pos < self.src.len() && self.src[self.pos] != b'\n' {
                        self.pos += 1;
                    }
                }
                continue;
            }
            break;
        }
    }

    fn consume_long_bracket_open(&mut self) -> Option<usize> {
        if self.src.get(self.pos) != Some(&b'[') {
            return None;
        }
        let mut p = self.pos + 1;
        let mut eq = 0usize;
        while self.src.get(p) == Some(&b'=') {
            eq += 1;
            p += 1;
        }
        if self.src.get(p) == Some(&b'[') {
            self.pos = p + 1;
            Some(eq)
        } else {
            None
        }
    }

    fn read_long_bracket_body(&mut self) -> Option<String> {
        // Opening already consumed by caller path where return value is level;
        // comments ignore this helper's start-level distinction.
        let start = self.pos;
        while self.pos + 1 < self.src.len() {
            if self.src[self.pos] == b']' && self.src[self.pos + 1] == b']' {
                let body = String::from_utf8_lossy(&self.src[start..self.pos]).into_owned();
                self.pos += 2;
                return Some(body);
            }
            self.pos += 1;
        }
        self.pos = self.src.len();
        None
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn expect(&mut self, ch: u8) -> Result<(), String> {
        self.skip_ws();
        if self.peek() == Some(ch) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("lua parse error: expected '{}' at byte {}", ch as char, self.pos))
        }
    }

    fn parse_ident(&mut self) -> String {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        String::from_utf8_lossy(&self.src[start..self.pos]).into_owned()
    }

    fn parse_string(&mut self) -> Result<String, String> {
        let quote = self.peek().ok_or("unexpected eof in string")?;
        self.pos += 1;
        let mut out: Vec<u8> = Vec::new();
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            if b == quote {
                self.pos += 1;
                return String::from_utf8(out).map_err(|_| "invalid UTF-8 in Lua string".to_string());
            }
            if b != b'\\' {
                out.push(b);
                self.pos += 1;
                continue;
            }
            self.pos += 1;
            let esc = *self.src.get(self.pos).ok_or("unexpected eof in escape")?;
            self.pos += 1;
            match esc {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'a' => out.push(7),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'v' => out.push(11),
                b'\\' => out.push(b'\\'),
                b'"' => out.push(b'"'),
                b'\'' => out.push(b'\''),
                b'\n' => out.push(b'\n'),
                b'z' => {
                    while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
                        self.pos += 1;
                    }
                }
                b'x' => {
                    let hex = self.src.get(self.pos..self.pos + 2).ok_or("truncated \\x escape")?;
                    let v = u8::from_str_radix(&String::from_utf8_lossy(hex), 16)
                        .map_err(|_| "invalid \\x escape".to_string())?;
                    out.push(v);
                    self.pos += 2;
                }
                b'u' => {
                    if self.peek() != Some(b'{') {
                        return Err("invalid \\u escape".to_string());
                    }
                    self.pos += 1;
                    let start = self.pos;
                    while self.pos < self.src.len() && self.src[self.pos] != b'}' {
                        self.pos += 1;
                    }
                    let hex = String::from_utf8_lossy(&self.src[start..self.pos]);
                    let cp = u32::from_str_radix(&hex, 16).map_err(|_| "invalid \\u escape".to_string())?;
                    let ch = char::from_u32(cp).ok_or("invalid unicode codepoint")?;
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                    if self.peek() == Some(b'}') {
                        self.pos += 1;
                    }
                }
                d if d.is_ascii_digit() => {
                    let mut value: u32 = (d - b'0') as u32;
                    for _ in 0..2 {
                        if let Some(c) = self.peek() {
                            if c.is_ascii_digit() {
                                value = value * 10 + (c - b'0') as u32;
                                self.pos += 1;
                                continue;
                            }
                        }
                        break;
                    }
                    if value > 255 {
                        return Err("decimal escape out of range".to_string());
                    }
                    out.push(value as u8);
                }
                other => out.push(other),
            }
        }
        Err("unterminated Lua string".to_string())
    }

    fn parse_number(&mut self) -> Result<f64, String> {
        let start = self.pos;
        if matches!(self.peek(), Some(b'-') | Some(b'+')) {
            self.pos += 1;
        }
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = std::str::from_utf8(&self.src[start..self.pos]).map_err(|_| "bad number")?;
        text.parse::<f64>().map_err(|_| format!("invalid Lua number at byte {start}"))
    }

    fn parse_value(&mut self, depth: usize) -> Result<LuaValue, String> {
        if depth > 32 {
            return Err("Lua table nesting too deep".to_string());
        }
        self.skip_ws();
        let Some(c) = self.peek() else { return Ok(LuaValue::Nil) };
        match c {
            b'{' => self.parse_table(depth + 1),
            b'"' | b'\'' => self.parse_string().map(LuaValue::Str),
            b'[' => {
                if let Some(level) = self.consume_long_bracket_open() {
                    let start = self.pos;
                    let mut close: Vec<u8> = vec![b']'];
                    close.extend(std::iter::repeat(b'=').take(level));
                    close.push(b']');
                    let mut end = None;
                    let mut p = start;
                    while p + close.len() <= self.src.len() {
                        if &self.src[p..p + close.len()] == close.as_slice() {
                            end = Some(p);
                            break;
                        }
                        p += 1;
                    }
                    let e = end.unwrap_or(self.src.len());
                    let body = if e > start && self.src[start] == b'\n' { start + 1 } else { start };
                    let value = String::from_utf8_lossy(&self.src[body..e]).into_owned();
                    self.pos = (e + close.len()).min(self.src.len());
                    Ok(LuaValue::Str(value))
                } else {
                    Err(format!("unexpected '[' at byte {}", self.pos))
                }
            }
            b'-' | b'+' | b'0'..=b'9' | b'.' => self.parse_number().map(LuaValue::Number),
            _ if c.is_ascii_alphabetic() || c == b'_' => {
                let ident = self.parse_ident();
                match ident.as_str() {
                    "true" => Ok(LuaValue::Bool(true)),
                    "false" => Ok(LuaValue::Bool(false)),
                    "nil" => Ok(LuaValue::Nil),
                    _ => Err(format!("unexpected identifier in value at byte {}", self.pos)),
                }
            }
            _ => Err(format!("unexpected byte {} in Lua value", c)),
        }
    }

    fn parse_table(&mut self, depth: usize) -> Result<LuaValue, String> {
        self.expect(b'{')?;
        let mut entries: Vec<(Option<String>, LuaValue)> = Vec::new();
        let mut array_index = 1usize;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(LuaValue::Table(entries));
                }
                None => return Err("unterminated Lua table".to_string()),
                _ => {}
            }
            let save = self.pos;
            let key: Option<String>;
            if self.peek() == Some(b'[') {
                // `[expr] = value`; only string keys are used by weread.lua.
                self.pos += 1;
                self.skip_ws();
                let k = if matches!(self.peek(), Some(b'"') | Some(b'\'')) {
                    self.parse_string()?
                } else {
                    // Numeric key.
                    let n = self.parse_number()?;
                    format!("{}", n as i64)
                };
                self.expect(b']')?;
                self.expect(b'=')?;
                key = Some(k);
            } else if self.peek().map(|c| c.is_ascii_alphabetic() || c == b'_').unwrap_or(false) {
                // Either `name = value` or an array value starting with an ident.
                let ident = self.parse_ident();
                self.skip_ws();
                if self.peek() == Some(b'=') {
                    self.pos += 1;
                    key = Some(ident);
                } else {
                    // Only true/false/nil can be identifier values here.
                    self.pos = save;
                    key = None;
                }
            } else {
                key = None;
            }
            let value = self.parse_value(depth)?;
            let actual_key = match key {
                Some(k) => Some(k),
                None => {
                    let k = array_index.to_string();
                    array_index += 1;
                    Some(k)
                }
            };
            entries.push((actual_key, value));
            self.skip_ws();
            if self.peek() == Some(b',') || self.peek() == Some(b';') {
                self.pos += 1;
            }
        }
    }
}

fn parse_lua_file(text: &str) -> Result<LuaValue, String> {
    let mut parser = LuaParser::new(text);
    parser.skip_ws();
    let save = parser.pos;
    let word = parser.parse_ident();
    if word != "return" {
        parser.pos = save;
    }
    parser.skip_ws();
    parser.parse_value(0)
}

/// Device-local credentials. `Debug` never prints the key or user id.
#[derive(Clone)]
pub struct Credentials {
    pub api_key: String,
    pub user_vid: Option<String>,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("api_key", &"<redacted>")
            .field("user_vid", &if self.user_vid.is_some() { "<present>" } else { "<absent>" })
            .finish()
    }
}

impl Credentials {
    pub fn from_settings_file(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("cannot read WeRead settings: {e}"))?;
        Self::from_lua_text(&text)
    }

    pub fn from_lua_text(text: &str) -> Result<Self, String> {
        let root = parse_lua_file(text)?;
        let api_key = root
            .field("api_key")
            .and_then(LuaValue::as_scalar_string)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "WeRead api_key absent in device settings".to_string())?;
        if api_key.contains(['\r', '\n', '"', '\\']) || api_key.len() > 512 {
            return Err("WeRead api_key contains unsupported characters".to_string());
        }
        let user_vid = root.field("user_vid").and_then(LuaValue::as_scalar_string);
        Ok(Self { api_key, user_vid })
    }
}

// ---------------------------------------------------------------------------
// Transport boundary
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

pub trait HttpTransport {
    fn post_json(
        &self,
        url: &str,
        bearer_token: &str,
        extra_headers: &[(&str, &str)],
        body: &str,
        timeout: Duration,
    ) -> Result<HttpResponse, String>;
}

/// Uses the Kindle's system curl. The bearer token is supplied through curl's
/// stdin config (`-K -`) so it does not appear in the process argument list.
pub struct CurlTransport {
    pub program: String,
}

impl Default for CurlTransport {
    fn default() -> Self {
        Self { program: std::env::var("WEREAD_CURL").unwrap_or_else(|_| "curl".to_string()) }
    }
}

impl HttpTransport for CurlTransport {
    fn post_json(
        &self,
        url: &str,
        bearer_token: &str,
        extra_headers: &[(&str, &str)],
        body: &str,
        timeout: Duration,
    ) -> Result<HttpResponse, String> {
        if bearer_token.contains(['\r', '\n']) {
            return Err("invalid bearer token".to_string());
        }
        let marker = "\n__KINDLE_READER_HTTP_STATUS__:";
        let mut child = Command::new(&self.program)
            .arg("-sS")
            .arg("-L")
            .arg("--max-time")
            .arg(timeout.as_secs().max(1).to_string())
            .arg("--connect-timeout")
            .arg("8")
            .arg("-A")
            .arg(USER_AGENT)
            .arg("-K")
            .arg("-")
            .arg("-H")
            .arg("Accept: application/json, text/plain, */*")
            .arg("-H")
            .arg("Content-Type: application/json;charset=UTF-8")
            .arg("-H")
            .arg("Origin: https://weread.qq.com")
            .arg("-H")
            .arg("Referer: https://weread.qq.com/")
            .args(extra_headers.iter().flat_map(|(k, v)| ["-H".to_string(), format!("{k}: {v}")]))
            .arg("--data-raw")
            .arg(body)
            .arg("--write-out")
            .arg(format!("{marker}%{{http_code}}"))
            .arg(url)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("WeRead transport: cannot start {}: {e}", self.program))?;
        if let Some(mut stdin) = child.stdin.take() {
            let escaped = bearer_token.replace('\\', "\\\\").replace('"', "\\\"");
            let config = format!("header = \"Authorization: Bearer {escaped}\"\n");
            stdin.write_all(config.as_bytes()).map_err(|e| format!("WeRead transport stdin: {e}"))?;
        }
        let output = child.wait_with_output().map_err(|e| format!("WeRead transport wait: {e}"))?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            let short: String = err.chars().filter(|c| !c.is_control()).take(240).collect();
            return Err(format!("WeRead transport curl exit {:?}: {}", output.status.code(), short));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let (resp_body, status_text) = stdout
            .rsplit_once(marker)
            .ok_or_else(|| "WeRead transport: missing HTTP status marker".to_string())?;
        let status = status_text.trim().parse::<u16>().map_err(|_| "WeRead transport: bad HTTP status".to_string())?;
        Ok(HttpResponse { status, body: resp_body.to_string() })
    }
}

// ---------------------------------------------------------------------------
// Gateway protocol
// ---------------------------------------------------------------------------

/// Builds the same JSON body as weread.koplugin's `Client:gateway`.
pub fn gateway_body(api_name: &str, params: &[(&str, &str)]) -> Result<String, String> {
    let mut map = Map::new();
    map.insert("api_name".to_string(), Value::String(api_name.to_string()));
    map.insert("skill_version".to_string(), Value::String(SKILL_VERSION.to_string()));
    for (k, v) in params {
        if *k == "api_name" || *k == "skill_version" {
            return Err("gateway params must not override protocol fields".to_string());
        }
        map.insert((*k).to_string(), Value::String((*v).to_string()));
    }
    serde_json::to_string(&Value::Object(map)).map_err(|e| format!("JSON encode failed: {e}"))
}

fn envelope_error(value: &Value) -> Option<String> {
    let code = value
        .get("errCode")
        .or_else(|| value.get("errcode"))
        .or_else(|| value.get("err_code"))
        .and_then(Value::as_i64);
    if let Some(c) = code.filter(|c| *c != 0) {
        return Some(format!("WeRead API errCode={c}"));
    }
    if let Some(succ) = value.get("succ") {
        let ok = succ.as_bool() == Some(true) || succ.as_i64() == Some(1) || succ.as_u64() == Some(1);
        if !ok {
            return Some("WeRead API succ is not true/1".to_string());
        }
    }
    None
}

fn parse_gateway_response(response: HttpResponse) -> Result<Value, String> {
    if !(200..300).contains(&response.status) {
        return Err(format!("WeRead gateway HTTP {} (body {} bytes)", response.status, response.body.len()));
    }
    let value: Value = serde_json::from_str(&response.body).map_err(|_| "WeRead gateway returned invalid JSON".to_string())?;
    if let Some(err) = envelope_error(&value) {
        return Err(err);
    }
    Ok(value)
}

fn gateway_post(
    transport: &dyn HttpTransport,
    credentials: &Credentials,
    api_name: &str,
    params: &[(&str, &str)],
) -> Result<Value, String> {
    let body = gateway_body(api_name, params)?;
    let response = transport.post_json(
        GATEWAY_URL,
        &credentials.api_key,
        &[],
        &body,
        Duration::from_secs(20),
    )?;
    parse_gateway_response(response)
}

// ---------------------------------------------------------------------------
// Read-only progress
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct RemoteProgress {
    pub book_id: String,
    pub percent: f64,
    pub chapter_uid: Option<String>,
    pub chapter_idx: i64,
    pub chapter_offset: i64,
    pub updated_at: i64,
    pub summary: String,
    pub source: &'static str,
}

fn value_id_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn field_f64(node: &Value, names: &[&str]) -> Option<f64> {
    for name in names {
        match node.get(*name) {
            Some(Value::Number(n)) => {
                if let Some(f) = n.as_f64() {
                    return Some(f);
                }
            }
            Some(Value::String(s)) => {
                if let Ok(f) = s.trim().parse::<f64>() {
                    return Some(f);
                }
            }
            _ => {}
        }
    }
    None
}

fn field_i64(node: &Value, names: &[&str]) -> Option<i64> {
    field_f64(node, names).map(|f| f as i64)
}

fn field_string(node: &Value, names: &[&str]) -> Option<String> {
    for name in names {
        if let Some(v) = node.get(*name) {
            if let Some(s) = value_id_string(v) {
                return Some(s);
            }
        }
    }
    None
}

fn find_progress_node<'a>(value: &'a Value, book_id: &str, depth: usize) -> Option<&'a Value> {
    if depth > 7 {
        return None;
    }
    match value {
        Value::Object(map) => {
            let has_progress = ["progress", "readingProgress", "bookProgress"]
                .iter()
                .any(|k| map.contains_key(*k));
            let node_book = map
                .get("bookId")
                .or_else(|| map.get("book_id"))
                .and_then(value_id_string);
            if has_progress && node_book.as_deref().map(|id| id == book_id).unwrap_or(true) {
                return Some(value);
            }
            for child in map.values() {
                if let Some(found) = find_progress_node(child, book_id, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => {
            for child in items {
                if let Some(found) = find_progress_node(child, book_id, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// Mirrors PositionMapper.normalize_remote's field aliases. Returns raw
/// server percent (0..100); word-count-based recomputation belongs to a later
/// catalog-aware mapping layer.
pub fn extract_progress(value: &Value, book_id: &str, source: &'static str) -> Result<RemoteProgress, String> {
    let node = find_progress_node(value, book_id, 0).ok_or_else(|| "WeRead progress_not_found".to_string())?;
    let percent = field_f64(node, &["progress", "readingProgress", "bookProgress"])
        .filter(|p| p.is_finite())
        .ok_or_else(|| "WeRead progress_invalid".to_string())?
        .clamp(0.0, 100.0);
    let chapter_uid = field_string(node, &["chapterUid", "chapterId", "chapter_uid"]);
    let chapter_offset = field_i64(node, &["chapterOffset", "chapterPos", "offset", "chapter_offset"])
        .unwrap_or(0)
        .max(0);
    Ok(RemoteProgress {
        book_id: field_string(node, &["bookId", "book_id"]).unwrap_or_else(|| book_id.to_string()),
        percent,
        chapter_uid,
        chapter_idx: field_i64(node, &["chapterIdx", "chapterIndex", "chapter_idx"]).unwrap_or(0),
        chapter_offset,
        updated_at: field_i64(node, &["updateTime", "updatedAt", "update_time"]).unwrap_or(0),
        summary: field_string(node, &["summary", "chapterTitle"]).unwrap_or_default(),
        source,
    })
}

/// Read-only: GET-equivalent gateway call `/book/getprogress`.
pub fn fetch_progress(
    transport: &dyn HttpTransport,
    credentials: &Credentials,
    book_id: &str,
) -> Result<RemoteProgress, String> {
    if book_id.trim().is_empty() {
        return Err("book_id is empty".to_string());
    }
    let value = gateway_post(transport, credentials, "/book/getprogress", &[("bookId", book_id)])?;
    extract_progress(&value, book_id, "gateway")
}

// ---------------------------------------------------------------------------
// Read-only shelf
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct ShelfBook {
    pub book_id: String,
    pub title: String,
    pub author: String,
    pub progress: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShelfSnapshot {
    pub total: usize,
    pub books: Vec<ShelfBook>,
}

fn collect_shelf_books(value: &Value, out: &mut Vec<ShelfBook>) {
    let arrays: Vec<&Vec<Value>> = ["books", "archive", "albums", "mp"]
        .iter()
        .filter_map(|k| value.get(*k).and_then(Value::as_array))
        .collect();
    for arr in arrays {
        for item in arr {
            let Some(book_id) = item.get("bookId").or_else(|| item.get("book_id")).and_then(value_id_string) else {
                continue;
            };
            let nested = item.get("book").unwrap_or(item);
            let title = field_string(nested, &["title", "name"])
                .or_else(|| field_string(item, &["title", "name"]))
                .unwrap_or_default();
            let author = field_string(nested, &["author", "authorName"])
                .or_else(|| field_string(item, &["author", "authorName"]))
                .unwrap_or_default();
            let progress = item
                .get("progress")
                .and_then(|p| p.get("progress").or(Some(p)))
                .and_then(|p| match p {
                    Value::Number(n) => n.as_f64(),
                    Value::String(s) => s.parse::<f64>().ok(),
                    _ => None,
                });
            if out.iter().all(|b| b.book_id != book_id) {
                out.push(ShelfBook { book_id, title, author, progress });
            }
        }
    }
}

/// Read-only: gateway `/shelf/sync`. Returns only shelf metadata needed by the
/// Rust library (no cookies or raw response are logged).
pub fn fetch_shelf(
    transport: &dyn HttpTransport,
    credentials: &Credentials,
) -> Result<ShelfSnapshot, String> {
    let value = gateway_post(transport, credentials, "/shelf/sync", &[])?;
    let mut books = Vec::new();
    collect_shelf_books(&value, &mut books);
    Ok(ShelfSnapshot { total: books.len(), books })
}

/// Dry-run helper for command-line diagnostics; never contacts the network.
pub fn dry_run_summary(api_name: &str, params: &[(&str, &str)]) -> Result<String, String> {
    let body = gateway_body(api_name, params)?;
    Ok(format!("POST {GATEWAY_URL} (Authorization: Bearer <redacted>), JSON {body}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE_LUA: &str = r#"
-- synthetic fixture, not a real credential
return {
    ["account"] = { ["name"] = "tester", ["login_time"] = 123 },
    ["user_vid"] = 90000000001,
    ["api_key"] = "fixture-key-!ok@2026",
    ["cookies"] = { ["wr_skey"] = "dummy", ["wr_fp"] = "dummy2" },
    ["sync"] = { enabled = true, interval_seconds = 30, },
}
"#;

    #[test]
    fn parses_device_lua_without_leaking_in_debug() {
        let creds = Credentials::from_lua_text(FIXTURE_LUA).unwrap();
        assert_eq!(creds.api_key, "fixture-key-!ok@2026");
        assert_eq!(creds.user_vid.as_deref(), Some("90000000001"));
        let shown = format!("{creds:?}");
        assert!(!shown.contains("fixture"));
        assert!(shown.contains("redacted"));
    }

    #[test]
    fn rejects_missing_or_multiline_key() {
        assert!(Credentials::from_lua_text("return { [\"api_key\"] = \"\" }").is_err());
        assert!(Credentials::from_lua_text("return { [\"api_key\"] = \"a\\nb\" }").is_err());
        assert!(Credentials::from_lua_text("not lua at all").is_err());
    }

    #[test]
    fn gateway_body_matches_plugin() {
        let body = gateway_body("/book/getprogress", &[("bookId", "39609596")]).unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["api_name"], "/book/getprogress");
        assert_eq!(value["skill_version"], "1.0.5");
        assert_eq!(value["bookId"], "39609596");
        assert!(gateway_body("/x", &[("api_name", "evil")]).is_err());
        let dry = dry_run_summary("/shelf/sync", &[]).unwrap();
        assert!(!dry.contains("fixture"));
    }

    fn node(book: Option<&str>, progress: Value) -> Value {
        let mut m = Map::new();
        m.insert("progress".into(), progress);
        m.insert("chapterUid".into(), Value::from(17));
        m.insert("chapterIdx".into(), Value::from(3));
        m.insert("chapterOffset".into(), Value::from("420"));
        m.insert("updateTime".into(), Value::from(1700000000));
        m.insert("summary".into(), Value::from("测试章节"));
        if let Some(b) = book {
            m.insert("bookId".into(), Value::from(b));
        }
        Value::Object(m)
    }

    #[test]
    fn extracts_nested_gateway_progress_with_matching_id() {
        let other = node(Some("111"), Value::from(9.0));
        let wanted = node(Some("39609596"), Value::from(12.5));
        let root = serde_json::json!({"succ": true, "data": {"list": [other, wanted]}});
        let p = extract_progress(&root, "39609596", "gateway").unwrap();
        assert_eq!(p.book_id, "39609596");
        assert_eq!(p.percent, 12.5);
        assert_eq!(p.chapter_uid.as_deref(), Some("17"));
        assert_eq!(p.chapter_idx, 3);
        assert_eq!(p.chapter_offset, 420);
        assert_eq!(p.updated_at, 1700000000);
        assert_eq!(p.summary, "测试章节");
    }

    #[test]
    fn progress_accepts_alias_fields_clamps_and_rejects_invalid() {
        let root = serde_json::json!({"bookProgress": "150", "chapterPosition": 5});
        let p = extract_progress(&root, "x", "gateway").unwrap();
        assert_eq!(p.percent, 100.0);
        assert!(extract_progress(&serde_json::json!({"succ": true}), "x", "gateway").is_err());
        assert!(extract_progress(&serde_json::json!({"readingProgress": "abc"}), "x", "gateway").is_err());
    }

    struct MockTransport {
        last: std::cell::RefCell<Option<(String, String, String)>>,
        response: HttpResponse,
    }
    impl HttpTransport for MockTransport {
        fn post_json(&self, url: &str, token: &str, _headers: &[(&str, &str)], body: &str, _t: Duration) -> Result<HttpResponse, String> {
            *self.last.borrow_mut() = Some((url.to_string(), token.to_string(), body.to_string()));
            Ok(self.response.clone())
        }
    }

    fn creds() -> Credentials {
        Credentials { api_key: "synthetic-token".into(), user_vid: Some("1".into()) }
    }

    #[test]
    fn fetch_progress_uses_bearer_and_readonly_api() {
        let mock = MockTransport {
            last: std::cell::RefCell::new(None),
            response: HttpResponse { status: 200, body: r#"{"succ":1,"data":{"bookId":"39609596","progress":42.25,"chapterUid":9}}"#.into() },
        };
        let p = fetch_progress(&mock, &creds(), "39609596").unwrap();
        assert_eq!(p.percent, 42.25);
        let last = mock.last.borrow().clone().unwrap();
        assert_eq!(last.0, GATEWAY_URL);
        assert_eq!(last.1, "synthetic-token");
        let body: Value = serde_json::from_str(&last.2).unwrap();
        assert_eq!(body["api_name"], "/book/getprogress");
        assert_eq!(body["bookId"], "39609596");
    }

    #[test]
    fn api_errors_are_reported_without_body_dump() {
        let mock = MockTransport {
            last: std::cell::RefCell::new(None),
            response: HttpResponse { status: 200, body: r#"{"succ":false,"errCode":-2012,"errMsg":"secret-ish raw text"}"#.into() },
        };
        let err = fetch_progress(&mock, &creds(), "1").unwrap_err();
        assert!(err.contains("errCode=-2012"));
        assert!(!err.contains("secret-ish"));
        let bad = MockTransport { last: std::cell::RefCell::new(None), response: HttpResponse { status: 401, body: "raw upstream secret".into() } };
        let err = fetch_progress(&bad, &creds(), "1").unwrap_err();
        assert!(err.contains("HTTP 401"));
        assert!(!err.contains("raw upstream"));
    }

    #[test]
    fn shelf_snapshot_deduplicates_and_keeps_metadata() {
        let mock = MockTransport {
            last: std::cell::RefCell::new(None),
            response: HttpResponse { status: 200, body: r#"{"succ":true,"books":[{"bookId":"1","title":"甲","author":"作者","progress":{"progress":10}},{"bookId":2,"title":"乙"}],"archive":[{"bookId":"1","title":"甲","author":"作者"}],"albums":[]}"#.into() },
        };
        let shelf = fetch_shelf(&mock, &creds()).unwrap();
        assert_eq!(shelf.total, 2);
        assert_eq!(shelf.books[0].title, "甲");
        assert_eq!(shelf.books[0].progress, Some(10.0));
        let body: Value = serde_json::from_str(&mock.last.borrow().as_ref().unwrap().2).unwrap();
        assert_eq!(body["api_name"], "/shelf/sync");
        assert!(body.get("bookId").is_none());
    }
}
