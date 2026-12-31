use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::slice;
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

type RouteEntry = (String, String, extern "C" fn() -> usize);

#[derive(Default, Clone)]
struct HttpReqCtx {
    method: String,
    path: String,
    body: String,
    params: HashMap<String, String>,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    cookies: HashMap<String, String>,
}

#[derive(Clone)]
struct HttpResCtx {
    status: u16,
    content_type: String,
    headers: Vec<(String, String)>,
    body_override: Option<Vec<u8>>,
    short_circuit: bool,
}

impl Default for HttpResCtx {
    fn default() -> Self {
        Self {
            status: 200,
            content_type: "text/plain; charset=utf-8".to_string(),
            headers: Vec::new(),
            body_override: None,
            short_circuit: false,
        }
    }
}

#[derive(Default)]
struct StoreData {
    kv: HashMap<String, String>,
    counters: HashMap<String, f64>,
    lists: HashMap<String, Vec<String>>,
}

static GLOBAL_STORE: Mutex<Option<StoreData>> = Mutex::new(None);

fn with_store<R>(f: impl FnOnce(&mut StoreData) -> R) -> R {
    let mut guard = GLOBAL_STORE.lock().unwrap_or_else(|e| e.into_inner());
    let data = guard.get_or_insert_with(StoreData::default);
    f(data)
}

#[derive(Default)]
struct HttpServerState {
    routes: Vec<RouteEntry>,
    befores: Vec<extern "C" fn() -> usize>,
    statics: Vec<(String, String)>,
    cors: bool,
    tls_p12: Option<(String, String)>,
}

static HTTP_STATE: Mutex<Option<HttpServerState>> = Mutex::new(None);

fn with_http<R>(f: impl FnOnce(&mut HttpServerState) -> R) -> R {
    let mut g = HTTP_STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(HttpServerState::default);
    f(st)
}

thread_local! {
    static CAPTURED_STDOUT: RefCell<Option<String>> = const { RefCell::new(None) };
    static MOCK_STDIN: RefCell<Option<VecDeque<String>>> = const { RefCell::new(None) };
    static RNG_STATE: RefCell<u64> = RefCell::new(seed_rng());
    static CURRENT_REQ: RefCell<HttpReqCtx> = RefCell::new(HttpReqCtx::default());
    static CURRENT_RES: RefCell<HttpResCtx> = RefCell::new(HttpResCtx::default());
    static HTTP_TEST_CONFIG: RefCell<Option<(Option<Sender<u16>>, usize)>> = const { RefCell::new(None) };
}

pub fn is_http_test_mode() -> bool {
    HTTP_TEST_CONFIG.with(|c| c.borrow().is_some())
}

pub fn url_decode_pub(s: &str) -> String {
    url_decode(s)
}

pub fn json_get_str(json: &str, path: &str) -> String {
    parse_json(json)
        .and_then(|v| json_lookup(&v, path).map(|x| x.to_plain_string()))
        .unwrap_or_default()
}

pub fn json_has_key(json: &str, path: &str) -> bool {
    parse_json(json)
        .and_then(|v| json_lookup(&v, path).map(|_| true))
        .unwrap_or(false)
}

pub fn json_is_valid(json: &str) -> bool {
    parse_json(json).is_some()
}

fn seed_rng() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    nanos ^ 0xBF58_476D_1CE4_E5B9
}

fn next_u64() -> u64 {
    RNG_STATE.with(|cell| {
        let mut s = cell.borrow_mut();
        *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    })
}

fn write_out(s: &str) {
    let captured = CAPTURED_STDOUT.with(|cell| {
        if let Some(ref mut buf) = *cell.borrow_mut() {
            buf.push_str(s);
            true
        } else {
            false
        }
    });
    if !captured {
        print!("{s}");
    }
}

pub fn format_num(val: f64) -> String {
    if val.is_nan() {
        return "NaN".to_string();
    }
    if val.is_infinite() {
        return if val.is_sign_positive() {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    if val == 0.0 {
        return "0".to_string();
    }
    if val.fract() == 0.0 && val.abs() < 1e15 {
        format!("{}", val as i64)
    } else {
        format!("{val}")
    }
}

/// Runs a closure with captured stdout and optional mocked stdin lines (used by unit tests).
pub fn run_with_io<F, R>(mock_stdin: &[&str], f: F) -> (R, String)
where
    F: FnOnce() -> R,
{
    CAPTURED_STDOUT.with(|c| *c.borrow_mut() = Some(String::new()));
    MOCK_STDIN.with(|c| {
        *c.borrow_mut() = Some(mock_stdin.iter().map(|s| (*s).to_string()).collect());
    });

    let result = f();

    MOCK_STDIN.with(|c| *c.borrow_mut() = None);
    let out = CAPTURED_STDOUT.with(|c| c.borrow_mut().take().unwrap_or_default());
    (result, out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_print_str(ptr: *const u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    let bytes = unsafe { slice::from_raw_parts(ptr, len) };
    if let Ok(s) = std::str::from_utf8(bytes) {
        write_out(s);
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_print_num(val: f64) {
    write_out(&format_num(val));
}

#[no_mangle]
pub extern "C" fn zeng_rt_println() {
    write_out("\n");
    let _ = io::stdout().flush();
}

#[no_mangle]
pub extern "C" fn zeng_rt_random_range(lo: f64, hi: f64) -> f64 {
    let (a, b) = if hi < lo { (hi, lo) } else { (lo, hi) };
    if a.fract() == 0.0 && b.fract() == 0.0 {
        let ilo = a as i64;
        let ihi = b as i64;
        let span = ihi.saturating_sub(ilo).saturating_add(1);
        if span <= 0 {
            return a;
        }
        return (ilo + (next_u64() % (span as u64)) as i64) as f64;
    }
    let unit = (next_u64() >> 11) as f64 / ((1u64 << 53) as f64);
    a + unit * (b - a)
}

#[no_mangle]
pub extern "C" fn zeng_rt_fmod(a: f64, b: f64) -> f64 {
    a % b
}

#[no_mangle]
pub extern "C" fn zeng_rt_math_sqrt(x: f64) -> f64 {
    x.sqrt()
}

#[no_mangle]
pub extern "C" fn zeng_rt_math_abs(x: f64) -> f64 {
    x.abs()
}

#[no_mangle]
pub extern "C" fn zeng_rt_math_floor(x: f64) -> f64 {
    x.floor()
}

#[no_mangle]
pub extern "C" fn zeng_rt_math_ceil(x: f64) -> f64 {
    x.ceil()
}

#[no_mangle]
pub extern "C" fn zeng_rt_math_pow(a: f64, b: f64) -> f64 {
    a.powf(b)
}

#[no_mangle]
pub extern "C" fn zeng_rt_math_max(a: f64, b: f64) -> f64 {
    a.max(b)
}

#[no_mangle]
pub extern "C" fn zeng_rt_math_min(a: f64, b: f64) -> f64 {
    a.min(b)
}

#[no_mangle]
pub extern "C" fn zeng_rt_input_num(prompt_ptr: *const u8, prompt_len: usize) -> f64 {
    if !prompt_ptr.is_null() && prompt_len > 0 {
        let bytes = unsafe { slice::from_raw_parts(prompt_ptr, prompt_len) };
        if let Ok(s) = std::str::from_utf8(bytes) {
            write_out(s);
            let _ = io::stdout().flush();
        }
    }

    let maybe_mock = MOCK_STDIN.with(|cell| cell.borrow_mut().as_mut().and_then(|q| q.pop_front()));
    let line = if let Some(s) = maybe_mock {
        s
    } else {
        let using_mock = MOCK_STDIN.with(|cell| cell.borrow().is_some());
        if using_mock {
            return f64::NAN;
        }
        let mut buf = String::new();
        match io::stdin().read_line(&mut buf) {
            Ok(0) | Err(_) => return f64::NAN,
            Ok(_) => buf,
        }
    };

    let trimmed = line.trim();
    if trimmed.is_empty() {
        return f64::NAN;
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_new() -> usize {
    crate::arc::arc_register_num_list(Vec::new())
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_add(handle: usize, val: f64) {
    if handle == 0 {
        return;
    }
    let list = unsafe { &mut *(handle as *mut Vec<f64>) };
    list.push(val);
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_len(handle: usize) -> f64 {
    if handle == 0 {
        return 0.0;
    }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    list.len() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_free(handle: usize) {
    crate::arc::zeng_rt_arc_release(handle);
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_get(handle: usize, idx: f64) -> f64 {
    if handle == 0 {
        crate::arc::raise_runtime_error("NullError: cannot index null list");
        return 0.0;
    }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    if idx.is_nan() || idx < 0.0 || (idx as usize) >= list.len() {
        crate::arc::raise_runtime_error(&format!(
            "IndexError: index {} out of bounds for list of length {}",
            idx,
            list.len()
        ));
        return 0.0;
    }
    list[idx as usize]
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_set(handle: usize, idx: f64, val: f64) {
    if handle == 0 || idx.is_nan() || idx < 0.0 {
        return;
    }
    let list = unsafe { &mut *(handle as *mut Vec<f64>) };
    if let Some(slot) = list.get_mut(idx as usize) {
        *slot = val;
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_pop(handle: usize) -> f64 {
    if handle == 0 {
        return 0.0;
    }
    let list = unsafe { &mut *(handle as *mut Vec<f64>) };
    list.pop().unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_contains(handle: usize, val: f64) -> f64 {
    if handle == 0 {
        return 0.0;
    }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    if list.iter().any(|&x| x == val) {
        1.0
    } else {
        0.0
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_clear(handle: usize) {
    if handle == 0 {
        return;
    }
    let list = unsafe { &mut *(handle as *mut Vec<f64>) };
    list.clear();
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_reserve(handle: usize, cap: f64) -> f64 {
    if handle == 0 || cap <= 0.0 {
        return 0.0;
    }
    let list = unsafe { &mut *(handle as *mut Vec<f64>) };
    let want = cap as usize;
    if want > list.capacity() {
        list.reserve(want - list.len());
    }
    list.capacity() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_trim(handle: usize) -> usize {
    let s = if handle == 0 {
        String::new()
    } else {
        unsafe { (*(handle as *const String)).trim().to_string() }
    };
    crate::arc::arc_register_str(s)
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_replace(handle: usize, old_h: usize, new_h: usize) -> usize {
    if handle == 0 {
        return crate::arc::arc_register_str(String::new());
    }
    let src = unsafe { (*(handle as *const String)).as_str() };
    let old = if old_h == 0 {
        ""
    } else {
        unsafe { (*(old_h as *const String)).as_str() }
    };
    let new = if new_h == 0 {
        ""
    } else {
        unsafe { (*(new_h as *const String)).as_str() }
    };
    crate::arc::arc_register_str(src.replace(old, new))
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_starts_with(handle: usize, prefix_h: usize) -> f64 {
    if handle == 0 || prefix_h == 0 {
        return 0.0;
    }
    let s = unsafe { (*(handle as *const String)).as_str() };
    let p = unsafe { (*(prefix_h as *const String)).as_str() };
    if s.starts_with(p) { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_ends_with(handle: usize, suffix_h: usize) -> f64 {
    if handle == 0 || suffix_h == 0 {
        return 0.0;
    }
    let s = unsafe { (*(handle as *const String)).as_str() };
    let p = unsafe { (*(suffix_h as *const String)).as_str() };
    if s.ends_with(p) { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_from_utf8(ptr: *const u8, len: usize) -> usize {
    let s = if ptr.is_null() || len == 0 {
        String::new()
    } else {
        let bytes = unsafe { slice::from_raw_parts(ptr, len) };
        String::from_utf8_lossy(bytes).into_owned()
    };
    crate::arc::arc_register_str(s)
}

#[no_mangle]
pub extern "C" fn zeng_rt_print_str_handle(handle: usize) {
    if handle == 0 {
        return;
    }
    let s = unsafe { &*(handle as *const String) };
    write_out(s);
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_concat(a: usize, b: usize) -> usize {
    let sa = if a == 0 {
        ""
    } else {
        unsafe { (*(a as *const String)).as_str() }
    };
    let sb = if b == 0 {
        ""
    } else {
        unsafe { (*(b as *const String)).as_str() }
    };
    let mut combined = String::with_capacity(sa.len() + sb.len());
    combined.push_str(sa);
    combined.push_str(sb);
    crate::arc::arc_register_str(combined)
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_free(handle: usize) {
    crate::arc::zeng_rt_arc_release(handle);
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_eq(a: usize, b: usize) -> i8 {
    let sa = if a == 0 {
        ""
    } else {
        unsafe { (*(a as *const String)).as_str() }
    };
    let sb = if b == 0 {
        ""
    } else {
        unsafe { (*(b as *const String)).as_str() }
    };
    if sa == sb { 1 } else { 0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_len(handle: usize) -> f64 {
    if handle == 0 {
        return 0.0;
    }
    let s = unsafe { &*(handle as *const String) };
    s.chars().count() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_upper(handle: usize) -> usize {
    let s = if handle == 0 {
        String::new()
    } else {
        unsafe { (*(handle as *const String)).to_uppercase() }
    };
    crate::arc::arc_register_str(s)
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_lower(handle: usize) -> usize {
    let s = if handle == 0 {
        String::new()
    } else {
        unsafe { (*(handle as *const String)).to_lowercase() }
    };
    crate::arc::arc_register_str(s)
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_contains(haystack: usize, needle: usize) -> f64 {
    let h = if haystack == 0 {
        ""
    } else {
        unsafe { (*(haystack as *const String)).as_str() }
    };
    let n = if needle == 0 {
        ""
    } else {
        unsafe { (*(needle as *const String)).as_str() }
    };
    if h.contains(n) { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_fs_write_text(path_handle: usize, content_handle: usize) -> f64 {
    if path_handle == 0 {
        return 0.0;
    }
    let path = unsafe { (*(path_handle as *const String)).as_str() };
    let content = if content_handle == 0 {
        ""
    } else {
        unsafe { (*(content_handle as *const String)).as_str() }
    };
    if std::fs::write(path, content).is_ok() {
        1.0
    } else {
        0.0
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_fs_read_text(path_handle: usize) -> usize {
    let text = if path_handle == 0 {
        String::new()
    } else {
        let path = unsafe { (*(path_handle as *const String)).as_str() };
        std::fs::read_to_string(path).unwrap_or_default()
    };
    crate::arc::arc_register_str(text)
}

#[no_mangle]
pub extern "C" fn zeng_rt_time_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_struct_new(num_fields: i64) -> usize {
    let n = num_fields.max(0) as usize;
    let h = Box::into_raw(Box::new(vec![0u64; n])) as usize;
    crate::arc::arc_register(h, crate::arc::ArcKind::Struct)
}

#[no_mangle]
pub extern "C" fn zeng_rt_struct_get(handle: usize, idx: i64) -> f64 {
    if handle == 0 || idx < 0 {
        return 0.0;
    }
    let fields = unsafe { &*(handle as *const Vec<u64>) };
    fields
        .get(idx as usize)
        .copied()
        .map(f64::from_bits)
        .unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_struct_set(handle: usize, idx: i64, val: f64) {
    if handle == 0 || idx < 0 {
        return;
    }
    let fields = unsafe { &mut *(handle as *mut Vec<u64>) };
    if let Some(slot) = fields.get_mut(idx as usize) {
        *slot = val.to_bits();
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_struct_get_ptr(handle: usize, idx: i64) -> usize {
    if handle == 0 || idx < 0 {
        return 0;
    }
    let fields = unsafe { &*(handle as *const Vec<u64>) };
    fields.get(idx as usize).copied().unwrap_or(0) as usize
}

#[no_mangle]
pub extern "C" fn zeng_rt_struct_set_ptr(handle: usize, idx: i64, val: usize) {
    if handle == 0 || idx < 0 {
        return;
    }
    let fields = unsafe { &mut *(handle as *mut Vec<u64>) };
    if let Some(slot) = fields.get_mut(idx as usize) {
        *slot = val as u64;
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_struct_free(handle: usize) {
    crate::arc::zeng_rt_arc_release(handle);
}

// ---- M2 Generic pointer list (list<list<T>>, list<Struct>, list<Enum>, list<Func>) ----
#[no_mangle]
pub extern "C" fn zeng_rt_plist_new() -> usize {
    crate::arc::arc_register_ptr_list(Vec::new())
}
#[no_mangle]
pub extern "C" fn zeng_rt_plist_add(handle: usize, val: usize) {
    if handle == 0 {
        return;
    }
    if val != 0 {
        crate::arc::zeng_rt_arc_retain(val);
    }
    let list = unsafe { &mut *(handle as *mut Vec<usize>) };
    list.push(val);
}
#[no_mangle]
pub extern "C" fn zeng_rt_plist_get(handle: usize, idx: f64) -> usize {
    if handle == 0 {
        crate::arc::raise_runtime_error("NullError: cannot index null list");
        return 0;
    }
    let list = unsafe { &*(handle as *const Vec<usize>) };
    if idx.is_nan() || idx < 0.0 || (idx as usize) >= list.len() {
        crate::arc::raise_runtime_error(&format!(
            "IndexError: index {} out of bounds for list of length {}",
            idx,
            list.len()
        ));
        return 0;
    }
    list[idx as usize]
}
#[no_mangle]
pub extern "C" fn zeng_rt_plist_set(handle: usize, idx: f64, val: usize) {
    if handle == 0 || idx.is_nan() || idx < 0.0 {
        return;
    }
    let list = unsafe { &mut *(handle as *mut Vec<usize>) };
    if let Some(slot) = list.get_mut(idx as usize) {
        if val != 0 {
            crate::arc::zeng_rt_arc_retain(val);
        }
        let old = *slot;
        *slot = val;
        if old != 0 {
            crate::arc::zeng_rt_arc_release(old);
        }
    }
}
#[no_mangle]
pub extern "C" fn zeng_rt_plist_pop(handle: usize) -> usize {
    if handle == 0 {
        return 0;
    }
    let list = unsafe { &mut *(handle as *mut Vec<usize>) };
    list.pop().unwrap_or(0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_plist_len(handle: usize) -> f64 {
    if handle == 0 {
        return 0.0;
    }
    let list = unsafe { &*(handle as *const Vec<usize>) };
    list.len() as f64
}
#[no_mangle]
pub extern "C" fn zeng_rt_plist_clear(handle: usize) {
    if handle == 0 {
        return;
    }
    let list = unsafe { &mut *(handle as *mut Vec<usize>) };
    list.clear();
}
#[no_mangle]
pub extern "C" fn zeng_rt_plist_free(handle: usize) {
    crate::arc::zeng_rt_arc_release(handle);
}

// ---- M2 Generic pointer map (map<text, text>, map<text, Struct>, map<text, list<...>>) ----
#[no_mangle]
pub extern "C" fn zeng_rt_pmap_new() -> usize {
    crate::arc::arc_register_ptr_map(HashMap::new())
}
#[no_mangle]
pub extern "C" fn zeng_rt_pmap_set(handle: usize, key_handle: usize, val: usize) {
    if handle == 0 || key_handle == 0 {
        return;
    }
    let map = unsafe { &mut *(handle as *mut HashMap<String, usize>) };
    let key = unsafe { (*(key_handle as *const String)).clone() };
    if val != 0 {
        crate::arc::zeng_rt_arc_retain(val);
    }
    if let Some(old) = map.insert(key, val) {
        if old != 0 {
            crate::arc::zeng_rt_arc_release(old);
        }
    }
}
#[no_mangle]
pub extern "C" fn zeng_rt_pmap_get(handle: usize, key_handle: usize) -> usize {
    if handle == 0 || key_handle == 0 {
        return 0;
    }
    let map = unsafe { &*(handle as *const HashMap<String, usize>) };
    let key = unsafe { (*(key_handle as *const String)).as_str() };
    map.get(key).copied().unwrap_or(0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_pmap_has(handle: usize, key_handle: usize) -> f64 {
    if handle == 0 || key_handle == 0 {
        return 0.0;
    }
    let map = unsafe { &*(handle as *const HashMap<String, usize>) };
    let key = unsafe { (*(key_handle as *const String)).as_str() };
    if map.contains_key(key) { 1.0 } else { 0.0 }
}
#[no_mangle]
pub extern "C" fn zeng_rt_pmap_remove(handle: usize, key_handle: usize) {
    if handle == 0 || key_handle == 0 {
        return;
    }
    let map = unsafe { &mut *(handle as *mut HashMap<String, usize>) };
    let key = unsafe { (*(key_handle as *const String)).as_str() };
    if let Some(old) = map.remove(key) {
        if old != 0 {
            crate::arc::zeng_rt_arc_release(old);
        }
    }
}
#[no_mangle]
pub extern "C" fn zeng_rt_pmap_len(handle: usize) -> f64 {
    if handle == 0 {
        return 0.0;
    }
    let map = unsafe { &*(handle as *const HashMap<String, usize>) };
    map.len() as f64
}
#[no_mangle]
pub extern "C" fn zeng_rt_pmap_clear(handle: usize) {
    if handle == 0 {
        return;
    }
    let map = unsafe { &mut *(handle as *mut HashMap<String, usize>) };
    let olds: Vec<usize> = map.drain().map(|(_, v)| v).collect();
    for old in olds {
        if old != 0 {
            crate::arc::zeng_rt_arc_release(old);
        }
    }
}
#[no_mangle]
pub extern "C" fn zeng_rt_pmap_keys(handle: usize) -> usize {
    let mut keys = Vec::<String>::new();
    if handle != 0 {
        let map = unsafe { &*(handle as *const HashMap<String, usize>) };
        keys.extend(map.keys().cloned());
        keys.sort();
    }
    crate::arc::arc_register_str_list(keys)
}
#[no_mangle]
pub extern "C" fn zeng_rt_pmap_free(handle: usize) {
    crate::arc::zeng_rt_arc_release(handle);
}

#[no_mangle]
pub extern "C" fn zeng_rt_map_keys(handle: usize) -> usize {
    let mut keys = Vec::<String>::new();
    if handle != 0 {
        let map = unsafe { &*(handle as *const HashMap<String, f64>) };
        keys.extend(map.keys().cloned());
        keys.sort();
    }
    crate::arc::arc_register_str_list(keys)
}

// ---- M2 Algebraic Enum ----
#[repr(C)]
pub struct ZengEnum {
    pub tag: i64,
    pub fields: Vec<u64>,
}

#[no_mangle]
pub extern "C" fn zeng_rt_enum_new(tag: i64, n_fields: i64) -> usize {
    let n = n_fields.max(0) as usize;
    let h = Box::into_raw(Box::new(ZengEnum {
        tag,
        fields: vec![0u64; n],
    })) as usize;
    crate::arc::arc_register(h, crate::arc::ArcKind::Enum)
}
#[no_mangle]
pub extern "C" fn zeng_rt_enum_tag(handle: usize) -> i64 {
    if handle == 0 {
        return -1;
    }
    unsafe { (*(handle as *const ZengEnum)).tag }
}
#[no_mangle]
pub extern "C" fn zeng_rt_enum_set_f64(handle: usize, idx: i64, val: f64) {
    if handle == 0 || idx < 0 {
        return;
    }
    let e = unsafe { &mut *(handle as *mut ZengEnum) };
    if let Some(slot) = e.fields.get_mut(idx as usize) {
        *slot = val.to_bits();
    }
}
#[no_mangle]
pub extern "C" fn zeng_rt_enum_get_f64(handle: usize, idx: i64) -> f64 {
    if handle == 0 || idx < 0 {
        return 0.0;
    }
    let e = unsafe { &*(handle as *const ZengEnum) };
    e.fields
        .get(idx as usize)
        .copied()
        .map(f64::from_bits)
        .unwrap_or(0.0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_enum_set_ptr(handle: usize, idx: i64, val: usize) {
    if handle == 0 || idx < 0 {
        return;
    }
    let e = unsafe { &mut *(handle as *mut ZengEnum) };
    if let Some(slot) = e.fields.get_mut(idx as usize) {
        *slot = val as u64;
    }
}
#[no_mangle]
pub extern "C" fn zeng_rt_enum_get_ptr(handle: usize, idx: i64) -> usize {
    if handle == 0 || idx < 0 {
        return 0;
    }
    let e = unsafe { &*(handle as *const ZengEnum) };
    e.fields.get(idx as usize).copied().unwrap_or(0) as usize
}
#[no_mangle]
pub extern "C" fn zeng_rt_enum_free(handle: usize) {
    crate::arc::zeng_rt_arc_release(handle);
}

// ---- M2 First-class Closures ----
#[repr(C)]
pub struct ZengClosure {
    pub fn_ptr: usize,
    pub env: Vec<u64>,
}

#[no_mangle]
pub extern "C" fn zeng_rt_closure_new(fn_ptr: usize, n_caps: i64) -> usize {
    let n = n_caps.max(0) as usize;
    let h = Box::into_raw(Box::new(ZengClosure {
        fn_ptr,
        env: vec![0u64; n],
    })) as usize;
    crate::arc::arc_register(h, crate::arc::ArcKind::Closure)
}
#[no_mangle]
pub extern "C" fn zeng_rt_closure_fn(handle: usize) -> usize {
    if handle == 0 {
        return 0;
    }
    unsafe { (*(handle as *const ZengClosure)).fn_ptr }
}
#[no_mangle]
pub extern "C" fn zeng_rt_closure_env_set_f64(handle: usize, idx: i64, val: f64) {
    if handle == 0 || idx < 0 {
        return;
    }
    let c = unsafe { &mut *(handle as *mut ZengClosure) };
    if let Some(slot) = c.env.get_mut(idx as usize) {
        *slot = val.to_bits();
    }
}
#[no_mangle]
pub extern "C" fn zeng_rt_closure_env_get_f64(handle: usize, idx: i64) -> f64 {
    if handle == 0 || idx < 0 {
        return 0.0;
    }
    let c = unsafe { &*(handle as *const ZengClosure) };
    c.env
        .get(idx as usize)
        .copied()
        .map(f64::from_bits)
        .unwrap_or(0.0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_closure_env_set_ptr(handle: usize, idx: i64, val: usize) {
    if handle == 0 || idx < 0 {
        return;
    }
    let c = unsafe { &mut *(handle as *mut ZengClosure) };
    if let Some(slot) = c.env.get_mut(idx as usize) {
        *slot = val as u64;
    }
}
#[no_mangle]
pub extern "C" fn zeng_rt_closure_env_get_ptr(handle: usize, idx: i64) -> usize {
    if handle == 0 || idx < 0 {
        return 0;
    }
    let c = unsafe { &*(handle as *const ZengClosure) };
    c.env.get(idx as usize).copied().unwrap_or(0) as usize
}
#[no_mangle]
pub extern "C" fn zeng_rt_closure_free(handle: usize) {
    crate::arc::zeng_rt_arc_release(handle);
}

// ---- M2 Optional num? null sentinel ----
const NULL_F64_BITS: u64 = 0x7FF8_DEAD_BEEF_0001;

#[no_mangle]
pub extern "C" fn zeng_rt_null_f64() -> f64 {
    f64::from_bits(NULL_F64_BITS)
}
#[no_mangle]
pub extern "C" fn zeng_rt_is_null_f64(val: f64) -> i8 {
    if val.to_bits() == NULL_F64_BITS { 1 } else { 0 }
}


#[no_mangle]
pub extern "C" fn zeng_rt_map_new() -> usize {
    crate::arc::arc_register_num_map(HashMap::new())
}

#[no_mangle]
pub extern "C" fn zeng_rt_map_set(handle: usize, key_handle: usize, val: f64) {
    if handle == 0 || key_handle == 0 {
        return;
    }
    let map = unsafe { &mut *(handle as *mut HashMap<String, f64>) };
    let key = unsafe { (*(key_handle as *const String)).clone() };
    map.insert(key, val);
}

#[no_mangle]
pub extern "C" fn zeng_rt_map_get(handle: usize, key_handle: usize) -> f64 {
    if handle == 0 || key_handle == 0 {
        return 0.0;
    }
    let map = unsafe { &*(handle as *const HashMap<String, f64>) };
    let key = unsafe { (*(key_handle as *const String)).as_str() };
    map.get(key).copied().unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_map_has(handle: usize, key_handle: usize) -> f64 {
    if handle == 0 || key_handle == 0 {
        return 0.0;
    }
    let map = unsafe { &*(handle as *const HashMap<String, f64>) };
    let key = unsafe { (*(key_handle as *const String)).as_str() };
    if map.contains_key(key) { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_map_remove(handle: usize, key_handle: usize) {
    if handle == 0 || key_handle == 0 {
        return;
    }
    let map = unsafe { &mut *(handle as *mut HashMap<String, f64>) };
    let key = unsafe { (*(key_handle as *const String)).as_str() };
    map.remove(key);
}

#[no_mangle]
pub extern "C" fn zeng_rt_map_len(handle: usize) -> f64 {
    if handle == 0 {
        return 0.0;
    }
    let map = unsafe { &*(handle as *const HashMap<String, f64>) };
    map.len() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_map_free(handle: usize) {
    crate::arc::zeng_rt_arc_release(handle);
}

static HTTP_TEST_MUTEX: Mutex<()> = Mutex::new(());

/// Configures the HTTP runtime to bind on ephemeral port 0, send the port back, and exit after `max_requests`.
pub fn with_http_test_config<F, R>(port_tx: Sender<u16>, max_requests: usize, f: F) -> R
where
    F: FnOnce() -> R,
{
    let _guard = HTTP_TEST_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    HTTP_TEST_CONFIG.with(|c| *c.borrow_mut() = Some((Some(port_tx), max_requests)));
    let res = f();
    HTTP_TEST_CONFIG.with(|c| *c.borrow_mut() = None);
    res
}

#[no_mangle]
pub extern "C" fn zeng_rt_http_clear() {
    crate::stdlib_v10::SERVER_STOPPED.store(false, std::sync::atomic::Ordering::Relaxed);
    with_http(|st| {
        st.routes.clear();
        st.befores.clear();
        st.statics.clear();
        st.cors = false;
    });
}

#[no_mangle]
pub extern "C" fn zeng_rt_server_tls(p12_path_h: usize, password_h: usize) -> f64 {
    let path = str_arg(p12_path_h);
    let pass = str_arg(password_h);
    let Ok(der) = std::fs::read(&path) else {
        eprintln!("[Zscript TLS] failed to read PKCS#12 file '{path}'");
        return 0.0;
    };
    if native_tls::Identity::from_pkcs12(&der, &pass).is_err() {
        eprintln!("[Zscript TLS] failed to parse PKCS#12 identity '{path}'");
        return 0.0;
    }
    with_http(|st| st.tls_p12 = Some((path, pass)));
    1.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_http_serve_tls(port: f64, p12_path_h: usize, password_h: usize) -> f64 {
    if zeng_rt_server_tls(p12_path_h, password_h) == 0.0 {
        return 0.0;
    }
    zeng_rt_http_serve(port as i64);
    1.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_http_set_cors(enabled: f64) {
    with_http(|st| st.cors = enabled != 0.0);
}

#[no_mangle]
pub extern "C" fn zeng_rt_http_add_static(prefix_h: usize, dir_h: usize) {
    let prefix = str_arg(prefix_h);
    let dir = str_arg(dir_h);
    with_http(|st| st.statics.push((prefix, dir)));
}

#[no_mangle]
pub extern "C" fn zeng_rt_http_add_before(handler_ptr: usize) {
    if handler_ptr == 0 {
        return;
    }
    let handler: extern "C" fn() -> usize = unsafe { std::mem::transmute(handler_ptr) };
    with_http(|st| st.befores.push(handler));
}

#[no_mangle]
pub extern "C" fn zeng_rt_http_register(
    method_ptr: *const u8,
    method_len: usize,
    path_ptr: *const u8,
    path_len: usize,
    handler_ptr: usize,
) {
    if method_ptr.is_null() || path_ptr.is_null() || handler_ptr == 0 {
        return;
    }
    let method = unsafe {
        std::str::from_utf8(slice::from_raw_parts(method_ptr, method_len))
            .unwrap_or("GET")
            .to_string()
    };
    let path = unsafe {
        std::str::from_utf8(slice::from_raw_parts(path_ptr, path_len))
            .unwrap_or("/")
            .to_string()
    };
    let handler: extern "C" fn() -> usize = unsafe { std::mem::transmute(handler_ptr) };
    with_http(|st| st.routes.push((method, path, handler)));
}

fn str_arg(h: usize) -> String {
    if h == 0 {
        String::new()
    } else {
        unsafe { (*(h as *const String)).clone() }
    }
}

fn new_str_h(s: String) -> usize {
    Box::into_raw(Box::new(s)) as usize
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(h), Some(l)) = (
                    (bytes[i + 1] as char).to_digit(16),
                    (bytes[i + 2] as char).to_digit(16),
                ) {
                    out.push(((h << 4) | l) as u8);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn match_route_pattern(pattern: &str, path: &str) -> Option<HashMap<String, String>> {
    if pattern == path {
        return Some(HashMap::new());
    }
    if pattern == "*" || pattern == "/*" {
        return Some(HashMap::new());
    }
    let p_segs: Vec<&str> = pattern.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    let u_segs: Vec<&str> = path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    if p_segs.len() != u_segs.len() {
        return None;
    }
    let mut params = HashMap::new();
    for (ps, us) in p_segs.iter().zip(u_segs.iter()) {
        if let Some(key) = ps.strip_prefix(':') {
            params.insert(key.to_string(), url_decode(us));
        } else if ps != us {
            return None;
        }
    }
    Some(params)
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

fn mime_for_ext(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn write_http_response<S: Write>(stream: &mut S, res: &HttpResCtx, body: &[u8], cors: bool) {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n",
        res.status,
        reason_phrase(res.status),
        res.content_type,
        body.len()
    );
    if cors {
        head.push_str("Access-Control-Allow-Origin: *\r\n");
        head.push_str("Access-Control-Allow-Methods: GET, POST, PUT, PATCH, DELETE, OPTIONS\r\n");
        head.push_str("Access-Control-Allow-Headers: Content-Type, Authorization\r\n");
    }
    for (k, v) in &res.headers {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
    if !body.is_empty() {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

fn read_full_http_request<S: Read>(stream: &mut S) -> Option<(String, String, HashMap<String, String>, String)> {
    let mut data = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        data.extend_from_slice(&chunk[..n]);
        if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos;
            break;
        }
        if data.len() > 65536 {
            return None;
        }
    }
    let header_text = String::from_utf8_lossy(&data[..header_end]).into_owned();
    let mut lines = header_text.lines();
    let first_line = lines.next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_uppercase();
    let raw_target = parts.next().unwrap_or("/").to_string();

    let mut headers = HashMap::new();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let vt = v.trim().to_string();
            if kl == "content-length" {
                content_len = vt.parse::<usize>().unwrap_or(0).min(4 * 1024 * 1024);
            }
            headers.insert(kl, vt);
        }
    }
    let body_start = header_end + 4;
    while data.len() < body_start + content_len {
        let n = match stream.read(&mut chunk) {
            Ok(n) if n > 0 => n,
            _ => break,
        };
        data.extend_from_slice(&chunk[..n]);
    }
    let end = (body_start + content_len).min(data.len());
    let body = String::from_utf8_lossy(&data[body_start..end]).into_owned();
    Some((method, raw_target, headers, body))
}

fn try_serve_static(path: &str) -> Option<(String, Vec<u8>)> {
    let mounts = with_http(|st| st.statics.clone());
    for (prefix, dir) in mounts {
        let norm_prefix = if prefix == "/" {
            ""
        } else {
            prefix.trim_end_matches('/')
        };
        if norm_prefix.is_empty() || path == norm_prefix || path.starts_with(&format!("{norm_prefix}/")) {
            let rel = if norm_prefix.is_empty() {
                path.trim_start_matches('/')
            } else {
                path[norm_prefix.len()..].trim_start_matches('/')
            };
            let rel = if rel.is_empty() { "index.html" } else { rel };
            if rel.contains("..") {
                return None;
            }
            let base = Path::new(&dir);
            let full = base.join(rel);
            let canon_base = std::fs::canonicalize(base).ok()?;
            let canon_full = std::fs::canonicalize(&full).ok()?;
            if !canon_full.starts_with(&canon_base) || !canon_full.is_file() {
                return None;
            }
            let bytes = std::fs::read(&canon_full).ok()?;
            return Some((mime_for_ext(&canon_full).to_string(), bytes));
        }
    }
    None
}

fn handle_http_stream<S: Read + Write>(mut stream: S) {
    let (method, raw_target, headers, body) = match read_full_http_request(&mut stream) {
        Some(r) => r,
        None => return,
    };
    let cors = with_http(|st| st.cors);
    if cors && method == "OPTIONS" {
        let res = HttpResCtx {
            status: 204,
            ..Default::default()
        };
        write_http_response(&mut stream, &res, &[], true);
        return;
    }

    let (path, qs) = match raw_target.split_once('?') {
        Some((p, q)) => (p.to_string(), q),
        None => (raw_target.clone(), ""),
    };
    let mut query = HashMap::new();
    for pair in qs.split('&').filter(|s| !s.is_empty()) {
        if let Some((k, v)) = pair.split_once('=') {
            query.insert(url_decode(k), url_decode(v));
        } else {
            query.insert(url_decode(pair), String::new());
        }
    }
    let mut cookies = HashMap::new();
    if let Some(ck_hdr) = headers.get("cookie") {
        for part in ck_hdr.split(';') {
            if let Some((k, v)) = part.split_once('=') {
                cookies.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }

    CURRENT_REQ.with(|r| {
        *r.borrow_mut() = HttpReqCtx {
            method: method.clone(),
            path: path.clone(),
            body,
            params: HashMap::new(),
            query,
            headers,
            cookies,
        };
    });
    CURRENT_RES.with(|r| *r.borrow_mut() = HttpResCtx::default());

    // Run before hooks (short-circuit if non-empty body or error/redirect status set)
    let befores = with_http(|st| st.befores.clone());
    for hook in befores {
        let h = hook();
        let text = if h != 0 {
            let s = str_arg(h);
            zeng_rt_str_free(h);
            s
        } else {
            String::new()
        };
        let res = CURRENT_RES.with(|r| r.borrow().clone());
        if !text.is_empty() || res.short_circuit || res.body_override.is_some() {
            let out_bytes = res.body_override.clone().unwrap_or_else(|| text.into_bytes());
            write_http_response(&mut stream, &res, &out_bytes, cors);
            return;
        }
    }

    // Route matching: exact match first, then :param pattern match
    let matched = with_http(|st| {
        let list = &st.routes;
        if let Some((_, _, h)) = list.iter().find(|(m, p, _)| {
            (m == "ANY" || m.eq_ignore_ascii_case(&method)) && p == &path
        }) {
            return Some((*h, HashMap::new()));
        }
        for (m, p, h) in list.iter() {
            if m == "ANY" || m.eq_ignore_ascii_case(&method) {
                if let Some(params) = match_route_pattern(p, &path) {
                    return Some((*h, params));
                }
            }
        }
        None
    });

    if let Some((handler, params)) = matched {
        CURRENT_REQ.with(|r| r.borrow_mut().params = params);
        let handle = handler();
        let text = if handle != 0 {
            let s = str_arg(handle);
            zeng_rt_str_free(handle);
            s
        } else {
            String::new()
        };
        let res = CURRENT_RES.with(|r| r.borrow().clone());
        let out_bytes = res.body_override.clone().unwrap_or_else(|| text.into_bytes());
        write_http_response(&mut stream, &res, &out_bytes, cors);
        return;
    }

    if let Some((ctype, bytes)) = try_serve_static(&path) {
        let res = HttpResCtx {
            status: 200,
            content_type: ctype,
            ..Default::default()
        };
        write_http_response(&mut stream, &res, &bytes, cors);
        return;
    }

    let body = "Not Found";
    let res = HttpResCtx {
        status: 404,
        ..Default::default()
    };
    write_http_response(&mut stream, &res, body.as_bytes(), cors);
}

// ---- Conversions & JSON helpers ----

#[no_mangle]
pub extern "C" fn zeng_rt_num_to_str(val: f64) -> usize {
    new_str_h(format_num(val))
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_to_num(h: usize) -> f64 {
    str_arg(h).trim().parse::<f64>().unwrap_or(f64::NAN)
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

#[no_mangle]
pub extern "C" fn zeng_rt_json_quote(h: usize) -> usize {
    new_str_h(json_escape(&str_arg(h)))
}

#[derive(Debug, Clone)]
enum JVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(HashMap<String, JVal>),
}

impl JVal {
    fn to_plain_string(&self) -> String {
        match self {
            JVal::Null => String::new(),
            JVal::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            JVal::Num(n) => format_num(*n),
            JVal::Str(s) => s.clone(),
            JVal::Arr(a) => {
                let items: Vec<String> = a.iter().map(|x| x.to_json_string()).collect();
                format!("[{}]", items.join(","))
            }
            JVal::Obj(o) => {
                let items: Vec<String> = o
                    .iter()
                    .map(|(k, v)| format!("{}:{}", json_escape(k), v.to_json_string()))
                    .collect();
                format!("{{{}}}", items.join(","))
            }
        }
    }
    fn to_json_string(&self) -> String {
        match self {
            JVal::Null => "null".to_string(),
            JVal::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            JVal::Num(n) => format_num(*n),
            JVal::Str(s) => json_escape(s),
            JVal::Arr(_) | JVal::Obj(_) => self.to_plain_string(),
        }
    }
}

struct JsonParser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }
    fn parse_str(&mut self) -> Option<String> {
        self.skip_ws();
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        while self.i < self.s.len() {
            let b = self.s[self.i];
            self.i += 1;
            if b == b'"' {
                return Some(out);
            }
            if b == b'\\' && self.i < self.s.len() {
                let esc = self.s[self.i];
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    other => out.push(other as char),
                }
            } else if b < 0x80 {
                out.push(b as char);
            } else {
                // Copy UTF-8 multibyte sequence cleanly
                let start = self.i - 1;
                let width = if b & 0xE0 == 0xC0 {
                    2
                } else if b & 0xF0 == 0xE0 {
                    3
                } else {
                    4
                };
                let end = (start + width).min(self.s.len());
                if let Ok(ch) = std::str::from_utf8(&self.s[start..end]) {
                    out.push_str(ch);
                }
                self.i = end;
            }
        }
        None
    }
    fn parse_val(&mut self) -> Option<JVal> {
        self.skip_ws();
        let b = *self.s.get(self.i)?;
        match b {
            b'"' => Some(JVal::Str(self.parse_str()?)),
            b'{' => {
                self.i += 1;
                let mut map = HashMap::new();
                self.skip_ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Some(JVal::Obj(map));
                }
                loop {
                    let k = self.parse_str()?;
                    self.skip_ws();
                    if self.s.get(self.i) != Some(&b':') {
                        return None;
                    }
                    self.i += 1;
                    let v = self.parse_val()?;
                    map.insert(k, v);
                    self.skip_ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Some(JVal::Obj(map));
                        }
                        _ => return None,
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut arr = Vec::new();
                self.skip_ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Some(JVal::Arr(arr));
                }
                loop {
                    arr.push(self.parse_val()?);
                    self.skip_ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Some(JVal::Arr(arr));
                        }
                        _ => return None,
                    }
                }
            }
            b't' if self.s[self.i..].starts_with(b"true") => {
                self.i += 4;
                Some(JVal::Bool(true))
            }
            b'f' if self.s[self.i..].starts_with(b"false") => {
                self.i += 5;
                Some(JVal::Bool(false))
            }
            b'n' if self.s[self.i..].starts_with(b"null") => {
                self.i += 4;
                Some(JVal::Null)
            }
            b'-' | b'0'..=b'9' => {
                let start = self.i;
                while self.i < self.s.len()
                    && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                {
                    self.i += 1;
                }
                let num_s = std::str::from_utf8(&self.s[start..self.i]).ok()?;
                Some(JVal::Num(num_s.parse::<f64>().ok()?))
            }
            _ => None,
        }
    }
}

fn parse_json(src: &str) -> Option<JVal> {
    JsonParser {
        s: src.as_bytes(),
        i: 0,
    }
    .parse_val()
}

fn json_lookup<'a>(val: &'a JVal, path: &str) -> Option<&'a JVal> {
    let mut cur = val;
    for seg in path.split('.') {
        match cur {
            JVal::Obj(map) => cur = map.get(seg)?,
            JVal::Arr(arr) => {
                let idx = seg.parse::<usize>().ok()?;
                cur = arr.get(idx)?;
            }
            _ => return None,
        }
    }
    Some(cur)
}

// ---- req.* runtime API ----

#[no_mangle] pub extern "C" fn zeng_rt_req_method() -> usize {
    new_str_h(CURRENT_REQ.with(|r| r.borrow().method.clone()))
}
#[no_mangle] pub extern "C" fn zeng_rt_req_path() -> usize {
    new_str_h(CURRENT_REQ.with(|r| r.borrow().path.clone()))
}
#[no_mangle] pub extern "C" fn zeng_rt_req_body() -> usize {
    new_str_h(CURRENT_REQ.with(|r| r.borrow().body.clone()))
}
#[no_mangle] pub extern "C" fn zeng_rt_req_param(key_h: usize) -> usize {
    let k = str_arg(key_h);
    new_str_h(CURRENT_REQ.with(|r| r.borrow().params.get(&k).cloned().unwrap_or_default()))
}
#[no_mangle] pub extern "C" fn zeng_rt_req_query(key_h: usize) -> usize {
    let k = str_arg(key_h);
    new_str_h(CURRENT_REQ.with(|r| r.borrow().query.get(&k).cloned().unwrap_or_default()))
}
#[no_mangle] pub extern "C" fn zeng_rt_req_query_or(key_h: usize, def_h: usize) -> usize {
    let k = str_arg(key_h);
    let def = str_arg(def_h);
    new_str_h(CURRENT_REQ.with(|r| {
        r.borrow()
            .query
            .get(&k)
            .filter(|v| !v.is_empty())
            .cloned()
            .unwrap_or(def)
    }))
}
#[no_mangle] pub extern "C" fn zeng_rt_req_header(key_h: usize) -> usize {
    let k = str_arg(key_h).to_ascii_lowercase();
    new_str_h(CURRENT_REQ.with(|r| r.borrow().headers.get(&k).cloned().unwrap_or_default()))
}
#[no_mangle] pub extern "C" fn zeng_rt_req_cookie(key_h: usize) -> usize {
    let k = str_arg(key_h);
    new_str_h(CURRENT_REQ.with(|r| r.borrow().cookies.get(&k).cloned().unwrap_or_default()))
}
#[no_mangle] pub extern "C" fn zeng_rt_req_json(key_h: usize) -> usize {
    let k = str_arg(key_h);
    let body = CURRENT_REQ.with(|r| r.borrow().body.clone());
    let out = parse_json(&body)
        .and_then(|v| json_lookup(&v, &k).map(|x| x.to_plain_string()))
        .unwrap_or_default();
    new_str_h(out)
}
#[no_mangle] pub extern "C" fn zeng_rt_req_form(key_h: usize) -> usize {
    let k = str_arg(key_h);
    let body = CURRENT_REQ.with(|r| r.borrow().body.clone());
    for pair in body.split('&').filter(|s| !s.is_empty()) {
        if let Some((pk, pv)) = pair.split_once('=') {
            if url_decode(pk) == k {
                return new_str_h(url_decode(pv));
            }
        }
    }
    new_str_h(String::new())
}
#[no_mangle] pub extern "C" fn zeng_rt_req_json_or(key_h: usize, def_h: usize) -> usize {
    let k = str_arg(key_h);
    let def = str_arg(def_h);
    let body = CURRENT_REQ.with(|r| r.borrow().body.clone());
    let out = parse_json(&body)
        .and_then(|v| json_lookup(&v, &k).map(|x| x.to_plain_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or(def);
    new_str_h(out)
}

// ---- res.* runtime API ----

#[no_mangle] pub extern "C" fn zeng_rt_res_status(code: f64) -> f64 {
    CURRENT_RES.with(|r| r.borrow_mut().status = code.clamp(100.0, 599.0) as u16);
    code
}
#[no_mangle] pub extern "C" fn zeng_rt_res_header(key_h: usize, val_h: usize) -> f64 {
    let k = str_arg(key_h);
    let v = str_arg(val_h);
    CURRENT_RES.with(|r| r.borrow_mut().headers.push((k, v)));
    1.0
}
#[no_mangle] pub extern "C" fn zeng_rt_res_cookie(key_h: usize, val_h: usize) -> f64 {
    let k = str_arg(key_h);
    let v = str_arg(val_h);
    CURRENT_RES.with(|r| {
        r.borrow_mut()
            .headers
            .push(("Set-Cookie".to_string(), format!("{k}={v}; Path=/; HttpOnly")));
    });
    1.0
}
#[no_mangle] pub extern "C" fn zeng_rt_res_ok(body_h: usize) -> usize {
    CURRENT_RES.with(|r| {
        let mut res = r.borrow_mut();
        res.content_type = "text/plain; charset=utf-8".to_string();
    });
    new_str_h(str_arg(body_h))
}
#[no_mangle] pub extern "C" fn zeng_rt_res_html(body_h: usize) -> usize {
    CURRENT_RES.with(|r| {
        r.borrow_mut().content_type = "text/html; charset=utf-8".to_string();
    });
    new_str_h(str_arg(body_h))
}
#[no_mangle] pub extern "C" fn zeng_rt_res_json(body_h: usize) -> usize {
    CURRENT_RES.with(|r| {
        r.borrow_mut().content_type = "application/json; charset=utf-8".to_string();
    });
    new_str_h(str_arg(body_h))
}
#[no_mangle] pub extern "C" fn zeng_rt_res_file(path_h: usize) -> usize {
    let p_str = str_arg(path_h);
    let p = Path::new(&p_str);
    match std::fs::read(p) {
        Ok(bytes) => {
            CURRENT_RES.with(|r| {
                let mut res = r.borrow_mut();
                res.status = 200;
                res.content_type = mime_for_ext(p).to_string();
                res.body_override = Some(bytes);
            });
            new_str_h(String::new())
        }
        Err(_) => {
            CURRENT_RES.with(|r| {
                let mut res = r.borrow_mut();
                res.status = 404;
                res.content_type = "text/plain; charset=utf-8".to_string();
            });
            new_str_h(format!("File not found: {p_str}"))
        }
    }
}
#[no_mangle] pub extern "C" fn zeng_rt_res_redirect(url_h: usize) -> usize {
    let url = str_arg(url_h);
    CURRENT_RES.with(|r| {
        let mut res = r.borrow_mut();
        res.status = 302;
        res.short_circuit = true;
        res.headers.push(("Location".to_string(), url.clone()));
    });
    new_str_h(format!("Redirecting to {url}"))
}
#[no_mangle] pub extern "C" fn zeng_rt_res_error(code: f64, msg_h: usize) -> usize {
    let st = code.clamp(400.0, 599.0) as u16;
    let msg = str_arg(msg_h);
    CURRENT_RES.with(|r| {
        let mut res = r.borrow_mut();
        res.status = st;
        res.short_circuit = true;
        res.content_type = "application/json; charset=utf-8".to_string();
    });
    new_str_h(format!("{{\"error\":{},\"status\":{st}}}", json_escape(&msg)))
}

// ---- store.* beginner-friendly persistent store ----

#[no_mangle] pub extern "C" fn zeng_rt_store_reset() {
    let mut guard = GLOBAL_STORE.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(StoreData::default());
}
#[no_mangle] pub extern "C" fn zeng_rt_store_set(key_h: usize, val_h: usize) -> f64 {
    let k = str_arg(key_h);
    let v = str_arg(val_h);
    with_store(|s| {
        s.kv.insert(k, v);
    });
    1.0
}
#[no_mangle] pub extern "C" fn zeng_rt_store_get(key_h: usize) -> usize {
    let k = str_arg(key_h);
    new_str_h(with_store(|s| s.kv.get(&k).cloned().unwrap_or_default()))
}
#[no_mangle] pub extern "C" fn zeng_rt_store_get_or(key_h: usize, def_h: usize) -> usize {
    let k = str_arg(key_h);
    let def = str_arg(def_h);
    new_str_h(with_store(|s| s.kv.get(&k).cloned().unwrap_or(def)))
}
#[no_mangle] pub extern "C" fn zeng_rt_store_has(key_h: usize) -> f64 {
    let k = str_arg(key_h);
    with_store(|s| {
        if s.kv.contains_key(&k) || s.counters.contains_key(&k) || s.lists.contains_key(&k) {
            1.0
        } else {
            0.0
        }
    })
}
#[no_mangle] pub extern "C" fn zeng_rt_store_del(key_h: usize) -> f64 {
    let k = str_arg(key_h);
    with_store(|s| {
        let a = s.kv.remove(&k).is_some();
        let b = s.counters.remove(&k).is_some();
        let c = s.lists.remove(&k).is_some();
        if a || b || c { 1.0 } else { 0.0 }
    })
}
#[no_mangle] pub extern "C" fn zeng_rt_store_inc(key_h: usize) -> f64 {
    let k = str_arg(key_h);
    with_store(|s| {
        let entry = s.counters.entry(k).or_insert(0.0);
        *entry += 1.0;
        *entry
    })
}
#[no_mangle] pub extern "C" fn zeng_rt_store_dec(key_h: usize) -> f64 {
    let k = str_arg(key_h);
    with_store(|s| {
        let entry = s.counters.entry(k).or_insert(0.0);
        *entry -= 1.0;
        *entry
    })
}
#[no_mangle] pub extern "C" fn zeng_rt_store_push(list_h: usize, val_h: usize) -> f64 {
    let k = str_arg(list_h);
    let v = str_arg(val_h);
    with_store(|s| {
        let list = s.lists.entry(k).or_default();
        list.push(v);
        list.len() as f64
    })
}
#[no_mangle] pub extern "C" fn zeng_rt_store_all_json(list_h: usize) -> usize {
    let k = str_arg(list_h);
    let json = with_store(|s| {
        let items: Vec<String> = s
            .lists
            .get(&k)
            .map(|l| l.iter().map(|x| json_escape(x)).collect())
            .unwrap_or_default();
        format!("[{}]", items.join(","))
    });
    new_str_h(json)
}
#[no_mangle] pub extern "C" fn zeng_rt_store_count(list_h: usize) -> f64 {
    let k = str_arg(list_h);
    with_store(|s| s.lists.get(&k).map(|l| l.len()).unwrap_or(0) as f64)
}
#[no_mangle] pub extern "C" fn zeng_rt_store_remove_at(list_h: usize, idx: f64) -> f64 {
    let k = str_arg(list_h);
    with_store(|s| {
        if let Some(list) = s.lists.get_mut(&k) {
            let i = idx as isize;
            if i >= 0 && (i as usize) < list.len() {
                list.remove(i as usize);
                return list.len() as f64;
            }
        }
        -1.0
    })
}
#[no_mangle] pub extern "C" fn zeng_rt_store_clear(list_h: usize) -> f64 {
    let k = str_arg(list_h);
    with_store(|s| {
        if let Some(list) = s.lists.get_mut(&k) {
            list.clear();
        }
    });
    0.0
}
#[no_mangle] pub extern "C" fn zeng_rt_store_save(path_h: usize) -> f64 {
    let p_str = str_arg(path_h);
    let payload = with_store(|s| {
        let kv_parts: Vec<String> = s
            .kv
            .iter()
            .map(|(k, v)| format!("{}:{}", json_escape(k), json_escape(v)))
            .collect();
        let cnt_parts: Vec<String> = s
            .counters
            .iter()
            .map(|(k, v)| format!("{}:{}", json_escape(k), format_num(*v)))
            .collect();
        let list_parts: Vec<String> = s
            .lists
            .iter()
            .map(|(k, l)| {
                let items: Vec<String> = l.iter().map(|x| json_escape(x)).collect();
                format!("{}:[{}]", json_escape(k), items.join(","))
            })
            .collect();
        format!(
            "{{\"kv\":{{{}}},\"counters\":{{{}}},\"lists\":{{{}}}}}",
            kv_parts.join(","),
            cnt_parts.join(","),
            list_parts.join(",")
        )
    });
    let p = Path::new(&p_str);
    if let Some(parent) = p.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    if std::fs::write(p, payload).is_ok() { 1.0 } else { 0.0 }
}
#[no_mangle] pub extern "C" fn zeng_rt_store_load(path_h: usize) -> f64 {
    let p_str = str_arg(path_h);
    let raw = match std::fs::read_to_string(&p_str) {
        Ok(s) => s,
        Err(_) => return 0.0,
    };
    let val = match parse_json(&raw) {
        Some(v) => v,
        None => return 0.0,
    };
    with_store(|s| {
        if let Some(JVal::Obj(kv)) = json_lookup(&val, "kv") {
            for (k, v) in kv {
                s.kv.insert(k.clone(), v.to_plain_string());
            }
        }
        if let Some(JVal::Obj(cnt)) = json_lookup(&val, "counters") {
            for (k, v) in cnt {
                if let JVal::Num(n) = v {
                    s.counters.insert(k.clone(), *n);
                }
            }
        }
        if let Some(JVal::Obj(lists)) = json_lookup(&val, "lists") {
            for (k, v) in lists {
                if let JVal::Arr(arr) = v {
                    s.lists.insert(
                        k.clone(),
                        arr.iter().map(|x| x.to_plain_string()).collect(),
                    );
                }
            }
        }
    });
    1.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_http_serve(port: i64) {
    let test_cfg = HTTP_TEST_CONFIG.with(|c| c.borrow_mut().take());
    let bind_port = if test_cfg.is_some() { 0u16 } else { port.max(0) as u16 };
    let max_requests = test_cfg.as_ref().map(|(_, m)| *m).unwrap_or(0);

    let tls_cfg = with_http(|st| st.tls_p12.take());
    let tls_acceptor: Option<std::sync::Arc<native_tls::TlsAcceptor>> = if let Some((ref p12_path, ref pass)) = tls_cfg {
        match std::fs::read(p12_path).ok().and_then(|der| native_tls::Identity::from_pkcs12(&der, pass).ok()) {
            Some(id) => match native_tls::TlsAcceptor::builder(id).build() {
                Ok(acc) => Some(std::sync::Arc::new(acc)),
                Err(e) => {
                    eprintln!("[Zscript TLS] failed to build TlsAcceptor: {e}");
                    return;
                }
            },
            None => {
                eprintln!("[Zscript TLS] failed to load identity from '{p12_path}'");
                return;
            }
        }
    } else {
        None
    };

    let listener = match TcpListener::bind(("127.0.0.1", bind_port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("[Zscript] failed to bind 127.0.0.1:{bind_port}: {e}");
            return;
        }
    };
    let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(bind_port);
    if let Some((Some(tx), _)) = test_cfg {
        let _ = tx.send(actual_port);
    }
    let scheme = if tls_acceptor.is_some() { "https" } else { "http" };
    write_out(&format!("[Zscript] listening on {scheme}://127.0.0.1:{actual_port}\n"));
    let _ = io::stdout().flush();

    let mut handled = 0usize;
    let mut workers = Vec::new();
    for stream in listener.incoming() {
        if let Ok(s) = stream {
            let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let acc_opt = tls_acceptor.clone();
            workers.push(std::thread::spawn(move || {
                if let Some(acc) = acc_opt {
                    if let Ok(tls_stream) = acc.accept(s) {
                        handle_http_stream(tls_stream);
                    }
                } else {
                    handle_http_stream(s);
                }
            }));
            handled += 1;
            if max_requests > 0 && handled >= max_requests {
                break;
            }
        }
    }
    for w in workers {
        let _ = w.join();
    }
    crate::stdlib_v10::SERVER_STOPPED.store(true, std::sync::atomic::Ordering::Relaxed);
}

// ---- v0.7.0 Extended Math, Statistics, Numerical Calculus & System/FS ----

fn fact_inner(n: f64) -> f64 {
    if n < 0.0 {
        return f64::NAN;
    }
    if n == 0.0 || n == 1.0 {
        return 1.0;
    }
    if n.fract() == 0.0 && n <= 170.0 {
        let mut res = 1.0;
        let k = n as i64;
        for i in 2..=k {
            res *= i as f64;
        }
        return res;
    }
    // Stirling approximation for non-integer positive inputs
    let z = n + 1.0;
    (2.0 * std::f64::consts::PI / z).sqrt() * (z / std::f64::consts::E).powf(z)
}

#[no_mangle] pub extern "C" fn zeng_rt_math_fact(n: f64) -> f64 { fact_inner(n) }
#[no_mangle] pub extern "C" fn zeng_rt_math_comb(n: f64, k: f64) -> f64 {
    if k < 0.0 || k > n { 0.0 } else { fact_inner(n) / (fact_inner(k) * fact_inner(n - k)) }
}
#[no_mangle] pub extern "C" fn zeng_rt_math_perm(n: f64, k: f64) -> f64 {
    if k < 0.0 || k > n { 0.0 } else { fact_inner(n) / fact_inner(n - k) }
}
#[no_mangle] pub extern "C" fn zeng_rt_math_gcd(a: f64, b: f64) -> f64 {
    let mut x = (a as i64).abs();
    let mut y = (b as i64).abs();
    while y != 0 { let t = y; y = x % y; x = t; }
    x as f64
}
#[no_mangle] pub extern "C" fn zeng_rt_math_lcm(a: f64, b: f64) -> f64 {
    let g = zeng_rt_math_gcd(a, b);
    if g == 0.0 { 0.0 } else { (a * b).abs() / g }
}
#[no_mangle] pub extern "C" fn zeng_rt_math_clamp(x: f64, lo: f64, hi: f64) -> f64 { x.max(lo).min(hi) }
#[no_mangle] pub extern "C" fn zeng_rt_math_lerp(a: f64, b: f64, t: f64) -> f64 { a + (b - a) * t }
#[no_mangle] pub extern "C" fn zeng_rt_math_deg(rad: f64) -> f64 { rad.to_degrees() }
#[no_mangle] pub extern "C" fn zeng_rt_math_rad(deg: f64) -> f64 { deg.to_radians() }
#[no_mangle] pub extern "C" fn zeng_rt_math_sin(x: f64) -> f64 { x.sin() }
#[no_mangle] pub extern "C" fn zeng_rt_math_cos(x: f64) -> f64 { x.cos() }
#[no_mangle] pub extern "C" fn zeng_rt_math_tan(x: f64) -> f64 { x.tan() }
#[no_mangle] pub extern "C" fn zeng_rt_math_asin(x: f64) -> f64 { x.asin() }
#[no_mangle] pub extern "C" fn zeng_rt_math_acos(x: f64) -> f64 { x.acos() }
#[no_mangle] pub extern "C" fn zeng_rt_math_atan(x: f64) -> f64 { x.atan() }
#[no_mangle] pub extern "C" fn zeng_rt_math_atan2(y: f64, x: f64) -> f64 { y.atan2(x) }
#[no_mangle] pub extern "C" fn zeng_rt_math_log(x: f64) -> f64 { x.log10() }
#[no_mangle] pub extern "C" fn zeng_rt_math_ln(x: f64) -> f64 { x.ln() }
#[no_mangle] pub extern "C" fn zeng_rt_math_log2(x: f64) -> f64 { x.log2() }
#[no_mangle] pub extern "C" fn zeng_rt_math_exp(x: f64) -> f64 { x.exp() }
#[no_mangle] pub extern "C" fn zeng_rt_math_round(x: f64) -> f64 { x.round() }
#[no_mangle] pub extern "C" fn zeng_rt_math_sign(x: f64) -> f64 {
    if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }
}

#[no_mangle] pub extern "C" fn zeng_rt_stat_sum(handle: usize) -> f64 {
    if handle == 0 { return 0.0; }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    list.iter().sum()
}
#[no_mangle] pub extern "C" fn zeng_rt_stat_mean(handle: usize) -> f64 {
    if handle == 0 { return 0.0; }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    if list.is_empty() { 0.0 } else { list.iter().sum::<f64>() / list.len() as f64 }
}
#[no_mangle] pub extern "C" fn zeng_rt_stat_median(handle: usize) -> f64 {
    if handle == 0 { return 0.0; }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    if list.is_empty() { return 0.0; }
    let mut s = list.clone();
    s.sort_unstable_by(f64::total_cmp);
    let n = s.len();
    if n % 2 == 1 { s[n / 2] } else { 0.5 * (s[n / 2 - 1] + s[n / 2]) }
}
#[no_mangle] pub extern "C" fn zeng_rt_stat_mode(handle: usize) -> f64 {
    if handle == 0 { return 0.0; }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    if list.is_empty() { return 0.0; }
    let mut best = list[0];
    let mut best_c = 0usize;
    for &x in list {
        let c = list.iter().filter(|&&y| y == x).count();
        if c > best_c { best_c = c; best = x; }
    }
    best
}
#[no_mangle] pub extern "C" fn zeng_rt_stat_variance(handle: usize) -> f64 {
    if handle == 0 { return 0.0; }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    if list.is_empty() { return 0.0; }
    let m = list.iter().sum::<f64>() / list.len() as f64;
    list.iter().map(|&x| (x - m) * (x - m)).sum::<f64>() / list.len() as f64
}
#[no_mangle] pub extern "C" fn zeng_rt_stat_stdev(handle: usize) -> f64 {
    zeng_rt_stat_variance(handle).sqrt()
}
#[no_mangle] pub extern "C" fn zeng_rt_stat_min(handle: usize) -> f64 {
    if handle == 0 { return 0.0; }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    list.iter().copied().fold(f64::INFINITY, f64::min).min(if list.is_empty() { 0.0 } else { f64::INFINITY })
}
#[no_mangle] pub extern "C" fn zeng_rt_stat_max(handle: usize) -> f64 {
    if handle == 0 { return 0.0; }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    if list.is_empty() { 0.0 } else { list.iter().copied().fold(f64::NEG_INFINITY, f64::max) }
}
#[no_mangle] pub extern "C" fn zeng_rt_stat_range(handle: usize) -> f64 {
    if handle == 0 { return 0.0; }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    if list.is_empty() { 0.0 } else { zeng_rt_stat_max(handle) - zeng_rt_stat_min(handle) }
}
#[no_mangle] pub extern "C" fn zeng_rt_stat_percentile(handle: usize, p: f64) -> f64 {
    if handle == 0 { return 0.0; }
    let list = unsafe { &*(handle as *const Vec<f64>) };
    if list.is_empty() { return 0.0; }
    let mut s = list.clone();
    s.sort_unstable_by(f64::total_cmp);
    let clamped = p.clamp(0.0, 100.0) / 100.0;
    let pos = clamped * (s.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    s[lo] + (s[hi] - s[lo]) * (pos - lo as f64)
}

#[no_mangle] pub extern "C" fn zeng_rt_calc_diff(fn_ptr: usize, x: f64) -> f64 {
    if fn_ptr == 0 { return f64::NAN; }
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    let h = 1e-6;
    (f(x + h) - f(x - h)) / (2.0 * h)
}
#[no_mangle] pub extern "C" fn zeng_rt_calc_diff2(fn_ptr: usize, x: f64) -> f64 {
    if fn_ptr == 0 { return f64::NAN; }
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    let h = 1e-4;
    (f(x + h) - 2.0 * f(x) + f(x - h)) / (h * h)
}
#[no_mangle] pub extern "C" fn zeng_rt_calc_integrate(fn_ptr: usize, a: f64, b: f64) -> f64 {
    if fn_ptr == 0 { return f64::NAN; }
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    let n = 1000usize;
    let h = (b - a) / n as f64;
    let mut sum = f(a) + f(b);
    for i in 1..n {
        let coef = if i % 2 == 0 { 2.0 } else { 4.0 };
        sum += coef * f(a + i as f64 * h);
    }
    sum * h / 3.0
}
#[no_mangle] pub extern "C" fn zeng_rt_calc_root(fn_ptr: usize, guess: f64) -> f64 {
    if fn_ptr == 0 { return f64::NAN; }
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    let mut x = guess;
    for _ in 0..64 {
        let fx = f(x);
        if fx.abs() < 1e-12 { return x; }
        let dfx = zeng_rt_calc_diff(fn_ptr, x);
        if dfx.abs() < 1e-12 { break; }
        x -= fx / dfx;
    }
    x
}
#[no_mangle] pub extern "C" fn zeng_rt_calc_limit(fn_ptr: usize, x: f64) -> f64 {
    if fn_ptr == 0 { return f64::NAN; }
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    let h = 1e-6;
    0.5 * (f(x + h) + f(x - h))
}

#[no_mangle] pub extern "C" fn zeng_rt_sys_sleep(ms: f64) {
    if ms > 0.0 {
        std::thread::sleep(std::time::Duration::from_millis(ms as u64));
    }
}
#[no_mangle] pub extern "C" fn zeng_rt_sys_env(key_h: usize) -> usize {
    let val = if key_h == 0 {
        String::new()
    } else {
        let k = unsafe { (*(key_h as *const String)).as_str() };
        std::env::var(k).unwrap_or_default()
    };
    Box::into_raw(Box::new(val)) as usize
}
#[no_mangle] pub extern "C" fn zeng_rt_sys_os() -> usize {
    Box::into_raw(Box::new(std::env::consts::OS.to_string())) as usize
}
#[no_mangle] pub extern "C" fn zeng_rt_sys_cwd() -> usize {
    let s = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    Box::into_raw(Box::new(s)) as usize
}
#[no_mangle] pub extern "C" fn zeng_rt_fs_exists(path_h: usize) -> f64 {
    if path_h == 0 { return 0.0; }
    let p = unsafe { (*(path_h as *const String)).as_str() };
    if std::path::Path::new(p).exists() { 1.0 } else { 0.0 }
}
#[no_mangle] pub extern "C" fn zeng_rt_fs_delete(path_h: usize) -> f64 {
    if path_h == 0 { return 0.0; }
    let p = unsafe { (*(path_h as *const String)).as_str() };
    if std::fs::remove_file(p).is_ok() { 1.0 } else { 0.0 }
}
#[no_mangle] pub extern "C" fn zeng_rt_fs_append_text(path_h: usize, content_h: usize) -> f64 {
    use std::fs::OpenOptions;
    if path_h == 0 { return 0.0; }
    let p = unsafe { (*(path_h as *const String)).as_str() };
    let c = if content_h == 0 { "" } else { unsafe { (*(content_h as *const String)).as_str() } };
    match OpenOptions::new().create(true).append(true).open(p) {
        Ok(mut f) => if f.write_all(c.as_bytes()).is_ok() { 1.0 } else { 0.0 },
        Err(_) => 0.0,
    }
}
#[no_mangle] pub extern "C" fn zeng_rt_fs_mkdir(path_h: usize) -> f64 {
    if path_h == 0 { return 0.0; }
    let p = unsafe { (*(path_h as *const String)).as_str() };
    if std::fs::create_dir_all(p).is_ok() { 1.0 } else { 0.0 }
}
