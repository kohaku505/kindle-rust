use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process;
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MAX_HEADER_BYTES: usize = 16 * 1024;
const ALLOWED_EXT: &[&str] = &[
    "epub", "pdf", "mobi", "azw", "azw3", "txt", "md", "fb2", "djvu", "djv",
    "cbz", "cbr", "docx", "rtf", "html", "htm", "xps", "pdb",
];

struct Config {
    bind: String,
    dir: PathBuf,
    token: String,
    idle_secs: u64,
    max_mb: usize,
    detach: bool,
    pid_file: Option<PathBuf>,
    allow_wlan_inbound: bool,
    no_token: bool,
}

struct FilePart<'a> {
    filename: String,
    data: &'a [u8],
}

fn usage() -> ! {
    eprintln!(
        "kindle-send {}\n\nUsage:\n  kindle-send [--bind 0.0.0.0:8765] [--dir DIR] [--token TOKEN | --no-token]\n              [--idle-secs 300] [--max-mb 32]\n              [--detach --pid-file PATH] [--allow-wlan-inbound]\n\nWrites uploaded ebook files only under --dir. Stops after --idle-secs of inactivity.\nIf --token is omitted, a random one is generated and printed at startup.\n--no-token disables the upload password and hides the token field on the web page.\n--detach double-forks and starts a new session (Linux/Kindle only).\n--allow-wlan-inbound adds one temporary iptables rule for the bound TCP port on wlan0\nand removes it on clean exit (Linux/Kindle only; runtime state, lost on reboot).\n",
        env!("CARGO_PKG_VERSION")
    );
    process::exit(2);
}

fn hex_tail(mut value: u128, digits: usize) -> String {
    let chars = b"0123456789abcdef";
    let mut out = vec![b'0'; digits];
    for i in (0..digits).rev() {
        out[i] = chars[(value & 0xf) as usize];
        value >>= 4;
    }
    String::from_utf8(out).unwrap()
}

fn generate_token() -> String {
    let mut bytes = [0u8; 8];
    if let Ok(mut f) = File::open("/dev/urandom") {
        if f.read_exact(&mut bytes).is_ok() {
            let mut v = 0u128;
            for b in bytes {
                v = (v << 8) | b as u128;
            }
            return hex_tail(v, 16);
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mixed = nanos ^ ((process::id() as u128) << 37) ^ 0x9e3779b97f4a7c15u128;
    hex_tail(mixed, 12)
}

fn parse_args() -> Config {
    let default_dir = if Path::new("/mnt/us").is_dir() {
        "/mnt/us/documents/inbox"
    } else {
        "inbox"
    };
    let mut cfg = Config {
        bind: "0.0.0.0:8765".to_string(),
        dir: PathBuf::from(default_dir),
        token: String::new(),
        idle_secs: 300,
        max_mb: 32,
        detach: false,
        pid_file: None,
        allow_wlan_inbound: false,
        no_token: false,
    };
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut take = |name: &str| -> String {
            args.next().unwrap_or_else(|| {
                eprintln!("missing value for {name}");
                process::exit(2);
            })
        };
        match arg.as_str() {
            "--bind" => cfg.bind = take("--bind"),
            "--dir" => cfg.dir = PathBuf::from(take("--dir")),
            "--token" => cfg.token = take("--token"),
            "--no-token" => cfg.no_token = true,
            "--detach" => cfg.detach = true,
            "--pid-file" => cfg.pid_file = Some(PathBuf::from(take("--pid-file"))),
            "--allow-wlan-inbound" => cfg.allow_wlan_inbound = true,
            "--idle-secs" => {
                cfg.idle_secs = take("--idle-secs").parse().unwrap_or_else(|_| usage());
            }
            "--max-mb" => {
                cfg.max_mb = take("--max-mb").parse().unwrap_or_else(|_| usage());
            }
            "-h" | "--help" => usage(),
            other => {
                eprintln!("unknown argument: {other}");
                usage();
            }
        }
    }
    if cfg.no_token {
        cfg.token.clear();
    } else if cfg.token.is_empty() {
        cfg.token = generate_token();
    }
    if !cfg.token.is_empty() && (cfg.token.len() < 8 || cfg.token.len() > 128) {
        eprintln!("--token must be 8..=128 characters");
        process::exit(2);
    }
    if cfg.max_mb == 0 || cfg.max_mb > 256 {
        eprintln!("--max-mb must be in 1..=256");
        process::exit(2);
    }
    cfg
}

fn main() {
    let cfg = parse_args();
    if cfg.detach {
        if let Err(e) = daemonize(cfg.pid_file.as_deref()) {
            eprintln!("detach failed: {e}");
            process::exit(1);
        }
    }
    if let Err(e) = fs::create_dir_all(&cfg.dir) {
        eprintln!("create upload dir {} failed: {e}", cfg.dir.display());
        process::exit(1);
    }
    let listener = match TcpListener::bind(&cfg.bind) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("bind {} failed: {e}", cfg.bind);
            process::exit(1);
        }
    };
    if let Err(e) = listener.set_nonblocking(true) {
        eprintln!("set_nonblocking failed: {e}");
        process::exit(1);
    }
    let bound_port = match listener.local_addr() {
        Ok(a) => a.port(),
        Err(e) => {
            eprintln!("local_addr failed: {e}");
            process::exit(1);
        }
    };
    if cfg.allow_wlan_inbound {
        if let Err(e) = ensure_wlan_inbound_rule(bound_port) {
            eprintln!("failed to allow wlan0 tcp/{bound_port}: {e}");
            process::exit(1);
        }
        println!("firewall: temporary wlan0 tcp/{bound_port} NEW accept rule active");
    }
    println!("kindle-send {} ready", env!("CARGO_PKG_VERSION"));
    println!("url: http://{}/", cfg.bind);
    if cfg.token.is_empty() {
        println!("token: disabled (--no-token)");
    } else {
        println!("token: {}", cfg.token);
    }
    println!("upload_dir: {}", cfg.dir.display());
    println!("max_mb: {} idle_secs: {}", cfg.max_mb, cfg.idle_secs);
    println!("pid: {}", process::id());
    let _ = io::stdout().flush();

    let started = Instant::now();
    let mut last_activity = started;
    let mut last_heartbeat = started;
    loop {
        match listener.accept() {
            Ok((stream, peer)) => {
                println!("connection from {peer}");
                let _ = io::stdout().flush();
                handle_connection(stream, &cfg);
                last_activity = Instant::now();
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if cfg.idle_secs > 0
                    && last_activity.elapsed() >= Duration::from_secs(cfg.idle_secs)
                {
                    println!("idle timeout reached, exiting");
                    let _ = io::stdout().flush();
                    break;
                }
                if last_heartbeat.elapsed() >= Duration::from_secs(10) {
                    println!("heartbeat pid={} uptime_secs={}", process::id(), started.elapsed().as_secs());
                    let _ = io::stdout().flush();
                    last_heartbeat = Instant::now();
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                eprintln!("accept error: {e}");
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
    if let Some(pid_file) = cfg.pid_file.as_deref() {
        let _ = fs::remove_file(pid_file);
    }
    if cfg.allow_wlan_inbound {
        if let Err(e) = remove_wlan_inbound_rule(bound_port) {
            eprintln!("failed to remove temporary wlan0 tcp/{bound_port} rule: {e}");
        } else {
            println!("firewall: temporary wlan0 tcp/{bound_port} rule removed");
        }
        let _ = io::stdout().flush();
    }
}

#[cfg(unix)]
fn daemonize(pid_file: Option<&Path>) -> io::Result<()> {
    unsafe extern "C" {
        fn fork() -> i32;
        fn setsid() -> i32;
        fn _exit(status: i32) -> !;
    }
    unsafe {
        match fork() {
            -1 => return Err(io::Error::last_os_error()),
            0 => {}
            _ => _exit(0),
        }
        if setsid() == -1 {
            return Err(io::Error::last_os_error());
        }
        match fork() {
            -1 => return Err(io::Error::last_os_error()),
            0 => {}
            _ => _exit(0),
        }
    }
    if let Some(path) = pid_file {
        fs::write(path, format!("{}\n", process::id()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn daemonize(_pid_file: Option<&Path>) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "--detach is only available on Linux/Unix",
    ))
}

#[cfg(unix)]
fn ensure_wlan_inbound_rule(port: u16) -> io::Result<()> {
    let iptables = "/usr/sbin/iptables";
    let port = port.to_string();
    let rule = [
        "-i", "wlan0", "-p", "tcp", "-m", "tcp", "--dport", &port, "-m", "state",
        "--state", "NEW", "-j", "ACCEPT",
    ];
    let exists = Command::new(iptables)
        .arg("-C")
        .arg("INPUT")
        .args(rule)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?
        .success();
    if exists {
        return Ok(());
    }
    let status = Command::new(iptables)
        .arg("-I")
        .arg("INPUT")
        .arg("1")
        .args(rule)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Other,
            format!("iptables -I exited with {status}"),
        ))
    }
}

#[cfg(not(unix))]
fn ensure_wlan_inbound_rule(_port: u16) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "--allow-wlan-inbound is only available on Linux/Unix",
    ))
}

#[cfg(unix)]
fn remove_wlan_inbound_rule(port: u16) -> io::Result<()> {
    let iptables = "/usr/sbin/iptables";
    let port = port.to_string();
    let rule = [
        "-i", "wlan0", "-p", "tcp", "-m", "tcp", "--dport", &port, "-m", "state",
        "--state", "NEW", "-j", "ACCEPT",
    ];
    for _ in 0..8 {
        let removed = Command::new(iptables)
            .arg("-D")
            .arg("INPUT")
            .args(rule)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?
            .success();
        if !removed {
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn remove_wlan_inbound_rule(_port: u16) -> io::Result<()> {
    Ok(())
}

fn status_reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        500 => "Internal Server Error",
        _ => "Error",
    }
}

fn respond(stream: &mut TcpStream, code: u16, content_type: &str, body: &[u8]) {
    let header = format!(
        "HTTP/1.1 {code} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status_reason(code),
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn respond_text(stream: &mut TcpStream, code: u16, text: &str) {
    respond(stream, code, "text/plain; charset=utf-8", text.as_bytes());
}

fn page_html(require_token: bool) -> String {
    let accept = ALLOWED_EXT
        .iter()
        .map(|e| format!(".{e}"))
        .collect::<Vec<_>>()
        .join(",");
    let token_field = if require_token {
        r#"<label for="token">口令（Kindle 启动日志里的 token）</label>
<input id="token" name="token" type="password" autocomplete="off" required>"#
    } else {
        ""
    };
    format!(
        r#"<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Kindle Send</title>
<style>
body{{font-family:system-ui,sans-serif;max-width:34rem;margin:2rem auto;padding:0 1rem;line-height:1.5;color:#111}}
h1{{font-size:1.6rem}} label{{display:block;margin:.8rem 0 .25rem}}
input{{font-size:1rem;padding:.55rem;width:100%;box-sizing:border-box}}
button{{font-size:1.05rem;padding:.7rem 1.2rem;margin-top:1rem}}
small{{color:#555}} code{{background:#eee;padding:.1rem .25rem}}
</style></head><body>
<h1>Kindle Send</h1>
<p>把电子书传到 Kindle 的 <code>documents/inbox</code>。</p>
<form method="post" action="/upload" enctype="multipart/form-data">
{token_field}
<label for="file">电子书文件</label>
<input id="file" name="file" type="file" accept="{accept}" multiple required>
<button type="submit">上传到 Kindle</button>
</form>
<p><small>支持：{exts}。单次上限由服务端 --max-mb 决定；仅限可信局域网，用完关闭服务。</small></p>
</body></html>"#,
        exts = ALLOWED_EXT.join("、")
    )
}

fn find_bytes(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from > haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| -> Option<u8> {
                match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                }
            };
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn handle_connection(mut stream: TcpStream, cfg: &Config) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(45)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
    let clone = match stream.try_clone() {
        Ok(c) => c,
        Err(_) => return,
    };
    let mut reader = BufReader::new(clone);
    let mut headers = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    loop {
        match reader.read(&mut byte) {
            Ok(0) => return,
            Ok(_) => {
                headers.push(byte[0]);
                if headers.len() > MAX_HEADER_BYTES {
                    respond_text(&mut stream, 413, "请求头过大\n");
                    return;
                }
                if headers.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => return,
        }
    }
    let header_text = String::from_utf8_lossy(&headers);
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method.is_empty() || target.is_empty() {
        respond_text(&mut stream, 400, "无效请求\n");
        return;
    }
    let mut content_length: Option<usize> = None;
    let mut content_type: Option<String> = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => content_length = value.trim().parse().ok(),
                "content-type" => content_type = Some(value.trim().to_string()),
                _ => {}
            }
        }
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    match method {
        "GET" | "HEAD" => match path {
            "/" | "/index.html" => {
                let html = page_html(!cfg.token.is_empty());
                if method == "HEAD" {
                    respond(&mut stream, 200, "text/html; charset=utf-8", b"");
                } else {
                    respond(&mut stream, 200, "text/html; charset=utf-8", html.as_bytes());
                }
            }
            "/favicon.ico" => respond(&mut stream, 204, "image/x-icon", b""),
            _ => respond_text(&mut stream, 404, "Not found\n"),
        },
        "POST" if path == "/upload" => {
            let query_token = query.split('&').find_map(|kv| {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                if k == "token" {
                    Some(percent_decode(v))
                } else {
                    None
                }
            });
            handle_upload(
                &mut stream,
                &mut reader,
                cfg,
                content_length,
                content_type.as_deref(),
                query_token,
            );
        }
        _ => respond_text(&mut stream, 405, "Method not allowed\n"),
    }
}

fn handle_upload(
    stream: &mut TcpStream,
    reader: &mut BufReader<TcpStream>,
    cfg: &Config,
    content_length: Option<usize>,
    content_type: Option<&str>,
    query_token: Option<String>,
) {
    let ctype = match content_type {
        Some(c) if c.to_ascii_lowercase().starts_with("multipart/form-data") => c,
        _ => {
            respond_text(stream, 415, "需要 multipart/form-data 表单\n");
            return;
        }
    };
    let boundary = ctype
        .split(';')
        .skip(1)
        .find_map(|part| {
            let part = part.trim();
            let lower = part.to_ascii_lowercase();
            if lower.starts_with("boundary=") {
                Some(part[9..].trim().trim_matches('"').to_string())
            } else {
                None
            }
        })
        .filter(|b| !b.is_empty() && b.len() <= 100);
    let boundary = match boundary {
        Some(b) => b,
        None => {
            respond_text(stream, 400, "缺少 multipart boundary\n");
            return;
        }
    };
    let length = match content_length {
        Some(n) if n > 0 => n,
        _ => {
            respond_text(stream, 411, "需要 Content-Length\n");
            return;
        }
    };
    let max_body = cfg.max_mb * 1024 * 1024 + 128 * 1024;
    if length > max_body {
        respond_text(stream, 413, "上传内容超过 --max-mb 限制\n");
        return;
    }
    let mut body = vec![0u8; length];
    if reader.read_exact(&mut body).is_err() {
        respond_text(stream, 400, "读取请求体失败\n");
        return;
    }

    let delim = format!("--{boundary}").into_bytes();
    let first = match find_bytes(&body, &delim, 0) {
        Some(p) => p,
        None => {
            respond_text(stream, 400, "multipart 格式无效\n");
            return;
        }
    };
    let marker = {
        let mut m = b"\r\n--".to_vec();
        m.extend_from_slice(boundary.as_bytes());
        m
    };
    let mut cursor = first + delim.len();
    let mut token = query_token.unwrap_or_default();
    let mut files: Vec<FilePart> = Vec::new();
    loop {
        if cursor + 2 <= body.len() && &body[cursor..cursor + 2] == b"--" {
            break;
        }
        if cursor + 2 <= body.len() && &body[cursor..cursor + 2] == b"\r\n" {
            cursor += 2;
        } else {
            respond_text(stream, 400, "multipart 分段格式无效\n");
            return;
        }
        let header_end = match find_bytes(&body, b"\r\n\r\n", cursor) {
            Some(p) => p,
            None => {
                respond_text(stream, 400, "multipart 分段头无效\n");
                return;
            }
        };
        let part_headers = String::from_utf8_lossy(&body[cursor..header_end]);
        let data_start = header_end + 4;
        let rel_end = match find_bytes(&body[data_start..], &marker, 0) {
            Some(p) => p,
            None => {
                respond_text(stream, 400, "multipart 结束边界缺失\n");
                return;
            }
        };
        let data_end = data_start + rel_end;
        let data = &body[data_start..data_end];
        let mut field_name = String::new();
        let mut field_filename: Option<String> = None;
        for line in part_headers.split("\r\n") {
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-disposition") {
                    for seg in value.split(';') {
                        let seg = seg.trim();
                        if let Some(v) = seg.strip_prefix("name=\"") {
                            field_name = v.trim_end_matches('"').to_string();
                        } else if let Some(v) = seg.strip_prefix("filename=\"") {
                            field_filename = Some(v.trim_end_matches('"').to_string());
                        } else if let Some(v) = seg.strip_prefix("filename*=UTF-8''") {
                            field_filename = Some(percent_decode(v.trim_matches('"')));
                        }
                    }
                }
            }
        }
        if let Some(name) = field_filename {
            if !name.is_empty() {
                files.push(FilePart { filename: name, data });
            }
        } else if field_name == "token" {
            token = String::from_utf8_lossy(data).trim().to_string();
        }
        cursor = data_end + 2 + delim.len();
    }

    if !cfg.token.is_empty() && token != cfg.token {
        println!("upload rejected: bad or missing token");
        respond_text(stream, 403, "口令不正确\n");
        return;
    }
    if files.is_empty() {
        respond_text(stream, 400, "没有选择文件\n");
        return;
    }
    let mut prepared: Vec<(String, &[u8])> = Vec::new();
    for f in &files {
        match sanitize_filename(&f.filename) {
            Some(name) => prepared.push((name, f.data)),
            None => {
                respond_text(stream, 400, "文件名无效或格式不允许\n");
                return;
            }
        }
    }
    if let Err(e) = fs::create_dir_all(&cfg.dir) {
        respond_text(stream, 500, &format!("创建上传目录失败：{e}\n"));
        return;
    }
    let mut saved: Vec<(String, usize)> = Vec::new();
    for (name, data) in prepared {
        match write_unique(&cfg.dir, &name, data) {
            Ok((path, written)) => {
                let saved_name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| name.clone());
                println!("saved {saved_name} bytes={written}");
                saved.push((saved_name, written));
            }
            Err(e) => {
                eprintln!("write error: {e}");
                respond_text(stream, 500, &format!("写入失败：{e}\n"));
                return;
            }
        }
    }
    let _ = io::stdout().flush();
    let mut rows = String::new();
    for (name, bytes) in &saved {
        rows.push_str(&format!(
            "<li>{}</li>",
            html_escape(name)
        ));
        let _ = bytes;
    }
    let html = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>上传完成</title><h1>已保存到 Kindle</h1><ul>{rows}</ul><p><a href=\"/\">继续上传</a></p>"
    );
    respond(stream, 200, "text/html; charset=utf-8", html.as_bytes());
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn sanitize_filename(raw: &str) -> Option<String> {
    let base = raw.rsplit(|c| c == '/' || c == '\\').next().unwrap_or("");
    let mut cleaned = String::new();
    for c in base.chars() {
        if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') {
            cleaned.push('_');
        } else {
            cleaned.push(c);
        }
    }
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        return None;
    }
    let path = Path::new(&cleaned);
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    if !ALLOWED_EXT.contains(&ext.as_str()) {
        return None;
    }
    let stem = path.file_stem()?.to_string_lossy();
    let mut stem_short: String = stem.chars().take(100).collect();
    if stem_short.is_empty() {
        stem_short = "book".to_string();
    }
    let ext_short: String = ext.chars().take(10).collect();
    Some(format!("{stem_short}.{ext_short}"))
}

fn write_unique(dir: &Path, name: &str, data: &[u8]) -> io::Result<(PathBuf, usize)> {
    let original = Path::new(name);
    let stem = original
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "book".to_string());
    let ext = original
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for n in 0..1000u32 {
        let candidate_name = if n == 0 {
            name.to_string()
        } else {
            format!("{stem}-{n}.{ext}")
        };
        let path = dir.join(&candidate_name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(data)?;
                file.sync_all()?;
                return Ok((path, data.len()));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "too many name collisions",
    ))
}
