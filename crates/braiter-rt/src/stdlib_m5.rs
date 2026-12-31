use rusqlite::types::ValueRef;
use rusqlite::{params_from_iter, Connection};
use std::cell::Cell;
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

fn str_arg(h: usize) -> String {
    if h == 0 {
        String::new()
    } else {
        unsafe { (*(h as *const String)).clone() }
    }
}

fn new_str(s: String) -> usize {
    crate::arc::arc_register_str(s)
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

thread_local! {
    static LAST_HTTP_STATUS: Cell<f64> = const { Cell::new(0.0) };
}

// ==========================================================
// 1. Real HTTPS / TLS HTTP Client (Windows SChannel / native-tls)
// ==========================================================
pub fn http_request_impl(method: &str, url: &str, body: &str, headers_json: &str) -> String {
    let (is_tls, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        (false, url)
    };
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let default_port: u16 = if is_tls { 443 } else { 80 };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(default_port)),
        None => (host_port, default_port),
    };
    let Ok(tcp) = TcpStream::connect((host, port)) else {
        LAST_HTTP_STATUS.with(|c| c.set(0.0));
        return String::new();
    };
    let _ = tcp.set_read_timeout(Some(std::time::Duration::from_secs(15)));

    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !headers_json.trim().is_empty() && headers_json.trim() != "{}" {
        // Minimal flat JSON object {"Key":"Val"} header parser
        let inner = headers_json.trim().trim_start_matches('{').trim_end_matches('}');
        for pair in inner.split(',') {
            if let Some((k, v)) = pair.split_once(':') {
                let kh = k.trim().trim_matches('"');
                let vh = v.trim().trim_matches('"');
                if !kh.is_empty() {
                    req.push_str(&format!("{kh}: {vh}\r\n"));
                }
            }
        }
    }
    req.push_str("\r\n");
    req.push_str(body);

    let mut raw = Vec::new();
    if is_tls {
        let Ok(connector) = native_tls::TlsConnector::new() else {
            LAST_HTTP_STATUS.with(|c| c.set(0.0));
            return String::new();
        };
        let Ok(mut stream) = connector.connect(host, tcp) else {
            LAST_HTTP_STATUS.with(|c| c.set(0.0));
            return String::new();
        };
        if stream.write_all(req.as_bytes()).is_err() {
            return String::new();
        }
        let _ = stream.read_to_end(&mut raw);
    } else {
        let mut stream = tcp;
        if stream.write_all(req.as_bytes()).is_err() {
            return String::new();
        }
        let _ = stream.read_to_end(&mut raw);
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or(("", text.as_str()));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);
    LAST_HTTP_STATUS.with(|c| c.set(status));
    resp_body.to_string()
}

#[no_mangle]
pub extern "C" fn zeng_rt_http_request(
    method_h: usize,
    url_h: usize,
    body_h: usize,
    headers_h: usize,
) -> usize {
    let m = str_arg(method_h);
    let u = str_arg(url_h);
    let b = str_arg(body_h);
    let hdr = str_arg(headers_h);
    new_str(http_request_impl(
        if m.is_empty() { "GET" } else { &m },
        &u,
        &b,
        &hdr,
    ))
}

#[no_mangle]
pub extern "C" fn zeng_rt_http_last_status() -> f64 {
    LAST_HTTP_STATUS.with(|c| c.get())
}

// ==========================================================
// 2. Real WebSocket Client & Echo Server (tungstenite + TLS)
// ==========================================================
type WsClient = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>>;

#[no_mangle]
pub extern "C" fn zeng_rt_ws_connect(url_h: usize) -> usize {
    let url = str_arg(url_h);
    match tungstenite::connect(&url) {
        Ok((socket, _)) => Box::into_raw(Box::new(Mutex::new(socket))) as usize,
        Err(e) => {
            crate::arc::raise_runtime_error(&format!("WebSocketError: connect failed: {e}"));
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_ws_send(h: usize, msg_h: usize) -> f64 {
    if h == 0 {
        return 0.0;
    }
    let msg = str_arg(msg_h);
    let ws = unsafe { &*(h as *const Mutex<WsClient>) };
    let mut g = ws.lock().unwrap_or_else(|e| e.into_inner());
    if g.send(tungstenite::Message::Text(msg)).is_ok() {
        1.0
    } else {
        0.0
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_ws_recv(h: usize) -> usize {
    if h == 0 {
        return new_str(String::new());
    }
    let ws = unsafe { &*(h as *const Mutex<WsClient>) };
    let mut g = ws.lock().unwrap_or_else(|e| e.into_inner());
    match g.read() {
        Ok(tungstenite::Message::Text(t)) => new_str(t),
        Ok(tungstenite::Message::Binary(b)) => new_str(String::from_utf8_lossy(&b).into_owned()),
        _ => new_str(String::new()),
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_ws_close(h: usize) {
    if h == 0 {
        return;
    }
    let ws = unsafe { Box::from_raw(h as *mut Mutex<WsClient>) };
    let mut g = ws.lock().unwrap_or_else(|e| e.into_inner());
    let _ = g.close(None);
}

#[no_mangle]
pub extern "C" fn zeng_rt_ws_start_echo_server(port: f64) -> f64 {
    let p = port.max(0.0) as u16;
    let Ok(listener) = TcpListener::bind(("127.0.0.1", p)) else {
        return 0.0;
    };
    let bound_port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || {
                if let Ok(mut ws) = tungstenite::accept(stream) {
                    while let Ok(msg) = ws.read() {
                        if msg.is_close() {
                            break;
                        }
                        if ws.send(msg).is_err() {
                            break;
                        }
                    }
                }
            });
        }
    });
    bound_port as f64
}

// ==========================================================
// 3. Real Embedded SQLite Engine (rusqlite bundled)
// ==========================================================
#[no_mangle]
pub extern "C" fn zeng_rt_db_open(path_h: usize) -> usize {
    let p = str_arg(path_h);
    let conn = if p.is_empty() || p == ":memory:" {
        Connection::open_in_memory()
    } else {
        Connection::open(&p)
    };
    match conn {
        Ok(c) => Box::into_raw(Box::new(Mutex::new(c))) as usize,
        Err(e) => {
            crate::arc::raise_runtime_error(&format!("DatabaseError: failed to open '{p}': {e}"));
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_exec(h: usize, sql_h: usize) -> f64 {
    if h == 0 {
        return -1.0;
    }
    let sql = str_arg(sql_h);
    let m = unsafe { &*(h as *const Mutex<Connection>) };
    let conn = m.lock().unwrap_or_else(|e| e.into_inner());
    match conn.execute_batch(&sql) {
        Ok(_) => conn.changes() as f64,
        Err(e) => {
            crate::arc::raise_runtime_error(&format!("DatabaseError: {e}"));
            -1.0
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_exec_params(h: usize, sql_h: usize, params_h: usize) -> f64 {
    if h == 0 {
        return -1.0;
    }
    let sql = str_arg(sql_h);
    let params: Vec<String> = if params_h == 0 {
        Vec::new()
    } else {
        unsafe { (*(params_h as *const Vec<String>)).clone() }
    };
    let m = unsafe { &*(h as *const Mutex<Connection>) };
    let conn = m.lock().unwrap_or_else(|e| e.into_inner());
    match conn.execute(&sql, params_from_iter(params.iter())) {
        Ok(n) => n as f64,
        Err(e) => {
            crate::arc::raise_runtime_error(&format!("DatabaseError: {e}"));
            -1.0
        }
    }
}

fn rows_to_json(conn: &Connection, sql: &str, params: &[String]) -> Result<String, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let col_names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = stmt
        .query(params_from_iter(params.iter()))
        .map_err(|e| e.to_string())?;
    let mut out = String::from("[");
    let mut first_row = true;
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        if !first_row {
            out.push(',');
        }
        first_row = false;
        out.push('{');
        for (i, col) in col_names.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&json_escape(col));
            out.push(':');
            match row.get_ref(i).map_err(|e| e.to_string())? {
                ValueRef::Null => out.push_str("null"),
                ValueRef::Integer(v) => out.push_str(&v.to_string()),
                ValueRef::Real(v) => out.push_str(&crate::runtime::format_num(v)),
                ValueRef::Text(b) => out.push_str(&json_escape(&String::from_utf8_lossy(b))),
                ValueRef::Blob(b) => out.push_str(&json_escape(&format!("<blob {} bytes>", b.len()))),
            }
        }
        out.push('}');
    }
    out.push(']');
    Ok(out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_query_json(h: usize, sql_h: usize) -> usize {
    if h == 0 {
        return new_str("[]".to_string());
    }
    let sql = str_arg(sql_h);
    let m = unsafe { &*(h as *const Mutex<Connection>) };
    let conn = m.lock().unwrap_or_else(|e| e.into_inner());
    match rows_to_json(&conn, &sql, &[]) {
        Ok(j) => new_str(j),
        Err(e) => {
            crate::arc::raise_runtime_error(&format!("DatabaseError: {e}"));
            new_str("[]".to_string())
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_query_params_json(h: usize, sql_h: usize, params_h: usize) -> usize {
    if h == 0 {
        return new_str("[]".to_string());
    }
    let sql = str_arg(sql_h);
    let params: Vec<String> = if params_h == 0 {
        Vec::new()
    } else {
        unsafe { (*(params_h as *const Vec<String>)).clone() }
    };
    let m = unsafe { &*(h as *const Mutex<Connection>) };
    let conn = m.lock().unwrap_or_else(|e| e.into_inner());
    match rows_to_json(&conn, &sql, &params) {
        Ok(j) => new_str(j),
        Err(e) => {
            crate::arc::raise_runtime_error(&format!("DatabaseError: {e}"));
            new_str("[]".to_string())
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_query_scalar(h: usize, sql_h: usize) -> usize {
    if h == 0 {
        return new_str(String::new());
    }
    let sql = str_arg(sql_h);
    let m = unsafe { &*(h as *const Mutex<Connection>) };
    let conn = m.lock().unwrap_or_else(|e| e.into_inner());
    let res: Result<String, _> = conn.query_row(&sql, [], |row| match row.get_ref(0)? {
        ValueRef::Null => Ok(String::new()),
        ValueRef::Integer(v) => Ok(v.to_string()),
        ValueRef::Real(v) => Ok(crate::runtime::format_num(v)),
        ValueRef::Text(b) => Ok(String::from_utf8_lossy(b).into_owned()),
        ValueRef::Blob(b) => Ok(format!("<blob {}>", b.len())),
    });
    new_str(res.unwrap_or_default())
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_query_num(h: usize, sql_h: usize) -> f64 {
    if h == 0 {
        return 0.0;
    }
    let sql = str_arg(sql_h);
    let m = unsafe { &*(h as *const Mutex<Connection>) };
    let conn = m.lock().unwrap_or_else(|e| e.into_inner());
    conn.query_row(&sql, [], |row| match row.get_ref(0)? {
        ValueRef::Integer(v) => Ok(v as f64),
        ValueRef::Real(v) => Ok(v),
        ValueRef::Text(b) => Ok(String::from_utf8_lossy(b).trim().parse::<f64>().unwrap_or(0.0)),
        _ => Ok(0.0),
    })
    .unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_begin(h: usize) -> f64 {
    if h == 0 { return 0.0; }
    let m = unsafe { &*(h as *const Mutex<Connection>) };
    let conn = m.lock().unwrap_or_else(|e| e.into_inner());
    if conn.execute_batch("BEGIN TRANSACTION;").is_ok() { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_commit(h: usize) -> f64 {
    if h == 0 { return 0.0; }
    let m = unsafe { &*(h as *const Mutex<Connection>) };
    let conn = m.lock().unwrap_or_else(|e| e.into_inner());
    if conn.execute_batch("COMMIT;").is_ok() { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_rollback(h: usize) -> f64 {
    if h == 0 { return 0.0; }
    let m = unsafe { &*(h as *const Mutex<Connection>) };
    let conn = m.lock().unwrap_or_else(|e| e.into_inner());
    if conn.execute_batch("ROLLBACK;").is_ok() { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_db_close(h: usize) {
    if h == 0 { return; }
    unsafe { drop(Box::from_raw(h as *mut Mutex<Connection>)); }
}

// ==========================================================
// 4. Binary `bytes.*` & Streaming `fs.*`
// ==========================================================
fn reg_bytes(b: Vec<u8>) -> usize {
    let h = Box::into_raw(Box::new(b)) as usize;
    crate::arc::arc_register(h, crate::arc::ArcKind::Bytes)
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_new() -> usize {
    reg_bytes(Vec::new())
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_from_text(s_h: usize) -> usize {
    reg_bytes(str_arg(s_h).into_bytes())
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_to_text(h: usize) -> usize {
    if h == 0 { return new_str(String::new()); }
    let b = unsafe { &*(h as *const Vec<u8>) };
    new_str(String::from_utf8_lossy(b).into_owned())
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_to_hex(h: usize) -> usize {
    if h == 0 { return new_str(String::new()); }
    let b = unsafe { &*(h as *const Vec<u8>) };
    let mut s = String::with_capacity(b.len() * 2);
    for byte in b {
        s.push_str(&format!("{byte:02x}"));
    }
    new_str(s)
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_from_hex(s_h: usize) -> usize {
    let hex = str_arg(s_h);
    let clean: Vec<char> = hex.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = Vec::with_capacity(clean.len() / 2);
    let mut i = 0;
    while i + 1 < clean.len() {
        let pair: String = [clean[i], clean[i + 1]].iter().collect();
        if let Ok(v) = u8::from_str_radix(&pair, 16) {
            out.push(v);
        }
        i += 2;
    }
    reg_bytes(out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_read_file(path_h: usize) -> usize {
    let p = str_arg(path_h);
    reg_bytes(std::fs::read(&p).unwrap_or_default())
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_write_file(path_h: usize, h: usize) -> f64 {
    let p = str_arg(path_h);
    if h == 0 { return 0.0; }
    let b = unsafe { &*(h as *const Vec<u8>) };
    if std::fs::write(&p, b).is_ok() { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_len(h: usize) -> f64 {
    if h == 0 { return 0.0; }
    unsafe { (*(h as *const Vec<u8>)).len() as f64 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_get(h: usize, idx: f64) -> f64 {
    if h == 0 || idx < 0.0 { return 0.0; }
    let b = unsafe { &*(h as *const Vec<u8>) };
    b.get(idx as usize).copied().unwrap_or(0) as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_set(h: usize, idx: f64, val: f64) {
    if h == 0 || idx < 0.0 { return; }
    let b = unsafe { &mut *(h as *mut Vec<u8>) };
    if let Some(slot) = b.get_mut(idx as usize) {
        *slot = val.clamp(0.0, 255.0) as u8;
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_push(h: usize, val: f64) {
    if h == 0 { return; }
    let b = unsafe { &mut *(h as *mut Vec<u8>) };
    b.push(val.clamp(0.0, 255.0) as u8);
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_concat(a_h: usize, b_h: usize) -> usize {
    let mut out = Vec::new();
    if a_h != 0 {
        out.extend_from_slice(unsafe { &*(a_h as *const Vec<u8>) });
    }
    if b_h != 0 {
        out.extend_from_slice(unsafe { &*(b_h as *const Vec<u8>) });
    }
    reg_bytes(out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_slice(h: usize, start: f64, end: f64) -> usize {
    if h == 0 { return reg_bytes(Vec::new()); }
    let b = unsafe { &*(h as *const Vec<u8>) };
    let a = (start.max(0.0) as usize).min(b.len());
    let e = (end.max(a as f64) as usize).min(b.len());
    reg_bytes(b[a..e].to_vec())
}

#[no_mangle]
pub extern "C" fn zeng_rt_bytes_free(h: usize) {
    crate::arc::zeng_rt_arc_release(h);
}

// Streaming File I/O
#[no_mangle]
pub extern "C" fn zeng_rt_fs_open_read(path_h: usize) -> usize {
    let p = str_arg(path_h);
    match File::open(&p) {
        Ok(f) => Box::into_raw(Box::new(Mutex::new(f))) as usize,
        Err(_) => 0,
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_fs_open_write(path_h: usize) -> usize {
    let p = str_arg(path_h);
    match OpenOptions::new().create(true).write(true).truncate(true).open(&p) {
        Ok(f) => Box::into_raw(Box::new(Mutex::new(f))) as usize,
        Err(_) => 0,
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_fs_read_chunk(h: usize, size: f64) -> usize {
    if h == 0 { return reg_bytes(Vec::new()); }
    let n = size.clamp(1.0, 16_777_216.0) as usize;
    let m = unsafe { &*(h as *const Mutex<File>) };
    let mut f = m.lock().unwrap_or_else(|e| e.into_inner());
    let mut buf = vec![0u8; n];
    let read_n = f.read(&mut buf).unwrap_or(0);
    buf.truncate(read_n);
    reg_bytes(buf)
}

#[no_mangle]
pub extern "C" fn zeng_rt_fs_write_chunk(h: usize, bytes_h: usize) -> f64 {
    if h == 0 || bytes_h == 0 { return 0.0; }
    let m = unsafe { &*(h as *const Mutex<File>) };
    let mut f = m.lock().unwrap_or_else(|e| e.into_inner());
    let b = unsafe { &*(bytes_h as *const Vec<u8>) };
    match f.write(b) {
        Ok(n) => n as f64,
        Err(_) => -1.0,
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_fs_close(h: usize) {
    if h == 0 { return; }
    unsafe { drop(Box::from_raw(h as *mut Mutex<File>)); }
}

// ==========================================================
// 5. Official `csv.*`, `toml.*`, `zip.*`, `process.*`
// ==========================================================
fn parse_csv_rows(src: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => {
                    row.push(std::mem::take(&mut field));
                }
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    if !(row.len() == 1 && row[0].is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                '\r' => {}
                _ => field.push(c),
            }
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[no_mangle]
pub extern "C" fn zeng_rt_csv_parse_json(src_h: usize) -> usize {
    let src = str_arg(src_h);
    let rows = parse_csv_rows(&src);
    if rows.is_empty() {
        return new_str("[]".to_string());
    }
    let headers = &rows[0];
    let mut out = String::from("[");
    for (ri, row) in rows.iter().skip(1).enumerate() {
        if ri > 0 { out.push(','); }
        out.push('{');
        for (ci, h) in headers.iter().enumerate() {
            if ci > 0 { out.push(','); }
            out.push_str(&json_escape(h));
            out.push(':');
            out.push_str(&json_escape(row.get(ci).map(|s| s.as_str()).unwrap_or("")));
        }
        out.push('}');
    }
    out.push(']');
    new_str(out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_csv_row_count(src_h: usize) -> f64 {
    let rows = parse_csv_rows(&str_arg(src_h));
    rows.len().saturating_sub(1) as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_csv_read_file_json(path_h: usize) -> usize {
    let p = str_arg(path_h);
    let src = std::fs::read_to_string(&p).unwrap_or_default();
    let h = new_str(src);
    let res = zeng_rt_csv_parse_json(h);
    crate::arc::zeng_rt_arc_release(h);
    res
}

fn parse_toml_flat(src: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut section = String::new();
    for line in src.lines() {
        let t = line.split('#').next().unwrap_or("").trim();
        if t.is_empty() { continue; }
        if t.starts_with('[') && t.ends_with(']') {
            section = t[1..t.len() - 1].trim().to_string();
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
            let full_key = if section.is_empty() { key.to_string() } else { format!("{section}.{key}") };
            map.insert(full_key, val);
        }
    }
    map
}

#[no_mangle]
pub extern "C" fn zeng_rt_toml_get(src_h: usize, key_h: usize) -> usize {
    let m = parse_toml_flat(&str_arg(src_h));
    let k = str_arg(key_h);
    new_str(m.get(&k).cloned().unwrap_or_default())
}

#[no_mangle]
pub extern "C" fn zeng_rt_toml_to_json(src_h: usize) -> usize {
    let m = parse_toml_flat(&str_arg(src_h));
    let mut keys: Vec<_> = m.keys().collect();
    keys.sort();
    let mut out = String::from("{");
    for (i, k) in keys.iter().enumerate() {
        if i > 0 { out.push(','); }
        out.push_str(&json_escape(k));
        out.push(':');
        out.push_str(&json_escape(&m[*k]));
    }
    out.push('}');
    new_str(out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_zip_create(path_h: usize) -> f64 {
    let p = str_arg(path_h);
    let Ok(f) = File::create(&p) else { return 0.0 };
    let z = ZipWriter::new(f);
    if z.finish().is_ok() { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_zip_add_text(zip_h: usize, entry_h: usize, content_h: usize) -> f64 {
    let zp = str_arg(zip_h);
    let entry = str_arg(entry_h);
    let content = str_arg(content_h);
    let mut existing: Vec<(String, Vec<u8>)> = Vec::new();
    if Path::new(&zp).exists() {
        if let Ok(f) = File::open(&zp) {
            if let Ok(mut archive) = ZipArchive::new(f) {
                for i in 0..archive.len() {
                    if let Ok(mut file) = archive.by_index(i) {
                        let name = file.name().to_string();
                        if name == entry { continue; }
                        let mut buf = Vec::new();
                        let _ = file.read_to_end(&mut buf);
                        existing.push((name, buf));
                    }
                }
            }
        }
    }
    let Ok(f) = File::create(&zp) else { return 0.0 };
    let mut zw = ZipWriter::new(f);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in existing {
        if zw.start_file(name, opts).is_ok() {
            let _ = zw.write_all(&data);
        }
    }
    if zw.start_file(entry, opts).is_err() {
        return 0.0;
    }
    if zw.write_all(content.as_bytes()).is_err() {
        return 0.0;
    }
    if zw.finish().is_ok() { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_zip_read_text(zip_h: usize, entry_h: usize) -> usize {
    let zp = str_arg(zip_h);
    let entry = str_arg(entry_h);
    let Ok(f) = File::open(&zp) else { return new_str(String::new()) };
    let Ok(mut archive) = ZipArchive::new(f) else { return new_str(String::new()) };
    let Ok(mut file) = archive.by_name(&entry) else { return new_str(String::new()) };
    let mut s = String::new();
    let _ = file.read_to_string(&mut s);
    new_str(s)
}

#[no_mangle]
pub extern "C" fn zeng_rt_zip_list(zip_h: usize) -> usize {
    let zp = str_arg(zip_h);
    let mut names = Vec::new();
    if let Ok(f) = File::open(&zp) {
        if let Ok(mut archive) = ZipArchive::new(f) {
            for i in 0..archive.len() {
                if let Ok(file) = archive.by_index(i) {
                    names.push(file.name().to_string());
                }
            }
        }
    }
    crate::arc::arc_register_str_list(names)
}

#[no_mangle]
pub extern "C" fn zeng_rt_process_run(cmd_h: usize) -> usize {
    let cmd = str_arg(cmd_h);
    let out = if cfg!(windows) {
        Command::new("cmd").args(["/C", &cmd]).output()
    } else {
        Command::new("sh").args(["-c", &cmd]).output()
    };
    match out {
        Ok(o) => {
            let code = o.status.code().unwrap_or(-1);
            let stdout = String::from_utf8_lossy(&o.stdout).trim_end().to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).trim_end().to_string();
            new_str(format!(
                "{{\"code\":{code},\"stdout\":{},\"stderr\":{}}}",
                json_escape(&stdout),
                json_escape(&stderr)
            ))
        }
        Err(e) => new_str(format!(
            "{{\"code\":-1,\"stdout\":\"\",\"stderr\":{}}}",
            json_escape(&e.to_string())
        )),
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_process_pid() -> f64 {
    std::process::id() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_process_exit(code: f64) {
    std::process::exit(code as i32);
}
