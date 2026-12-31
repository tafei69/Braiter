use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArcKind {
    Str,
    NumList,
    StrList,
    PtrList,
    NumMap,
    PtrMap,
    Struct,
    Enum,
    Closure,
    Bytes,
    Channel,
    Mutex,
}

struct ArcEntry {
    strong: usize,
    weak: usize, // +1 implicit weak while strong > 0 (standard Arc invariant)
    alive: bool,
    kind: ArcKind,
}

#[repr(C)]
pub struct WeakBox {
    pub target: usize,
}

static ARC_REGISTRY: OnceLock<Mutex<HashMap<usize, ArcEntry>>> = OnceLock::new();
static LIVE_ARC_OBJECTS: AtomicUsize = AtomicUsize::new(0);

fn registry() -> &'static Mutex<HashMap<usize, ArcEntry>> {
    ARC_REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn arc_register(handle: usize, kind: ArcKind) -> usize {
    if handle == 0 {
        return 0;
    }
    let mut map = registry().lock().unwrap_or_else(|e| e.into_inner());
    map.insert(
        handle,
        ArcEntry {
            strong: 1,
            weak: 1,
            alive: true,
            kind,
        },
    );
    LIVE_ARC_OBJECTS.fetch_add(1, Ordering::Relaxed);
    handle
}

pub fn arc_register_str(s: String) -> usize {
    let h = Box::into_raw(Box::new(s)) as usize;
    arc_register(h, ArcKind::Str)
}

pub fn arc_register_num_list(v: Vec<f64>) -> usize {
    let h = Box::into_raw(Box::new(v)) as usize;
    arc_register(h, ArcKind::NumList)
}

pub fn arc_register_str_list(v: Vec<String>) -> usize {
    let h = Box::into_raw(Box::new(v)) as usize;
    arc_register(h, ArcKind::StrList)
}

pub fn arc_register_ptr_list(v: Vec<usize>) -> usize {
    let h = Box::into_raw(Box::new(v)) as usize;
    arc_register(h, ArcKind::PtrList)
}

pub fn arc_register_num_map(m: HashMap<String, f64>) -> usize {
    let h = Box::into_raw(Box::new(m)) as usize;
    arc_register(h, ArcKind::NumMap)
}

pub fn arc_register_ptr_map(m: HashMap<String, usize>) -> usize {
    let h = Box::into_raw(Box::new(m)) as usize;
    arc_register(h, ArcKind::PtrMap)
}

pub fn arc_is_registered(handle: usize) -> bool {
    if handle == 0 {
        return false;
    }
    let map = registry().lock().unwrap_or_else(|e| e.into_inner());
    map.get(&handle).is_some_and(|e| e.alive)
}

fn drop_arc_payload(handle: usize, kind: ArcKind) {
    match kind {
        ArcKind::Str => unsafe {
            drop(Box::from_raw(handle as *mut String));
        },
        ArcKind::NumList => unsafe {
            drop(Box::from_raw(handle as *mut Vec<f64>));
        },
        ArcKind::StrList => unsafe {
            drop(Box::from_raw(handle as *mut Vec<String>));
        },
        ArcKind::PtrList => {
            let list = unsafe { Box::from_raw(handle as *mut Vec<usize>) };
            for child in *list {
                if child != 0 {
                    zeng_rt_arc_release(child);
                }
            }
        }
        ArcKind::NumMap => unsafe {
            drop(Box::from_raw(handle as *mut HashMap<String, f64>));
        },
        ArcKind::PtrMap => {
            let m = unsafe { Box::from_raw(handle as *mut HashMap<String, usize>) };
            for (_, child) in *m {
                if child != 0 {
                    zeng_rt_arc_release(child);
                }
            }
        }
        ArcKind::Struct => unsafe {
            // Struct slots hold mixed f64 bits and ptr handles; release handled by runtime/struct cleanup when typed
            drop(Box::from_raw(handle as *mut Vec<u64>));
        },
        ArcKind::Enum => unsafe {
            drop(Box::from_raw(handle as *mut crate::runtime::ZengEnum));
        },
        ArcKind::Closure => unsafe {
            drop(Box::from_raw(handle as *mut crate::runtime::ZengClosure));
        },
        ArcKind::Bytes => unsafe {
            drop(Box::from_raw(handle as *mut Vec<u8>));
        },
        ArcKind::Channel | ArcKind::Mutex => {
            // Freed via dedicated typed destructors or external handles; registry tracks lifetime cleanly
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_arc_retain(handle: usize) {
    if handle == 0 {
        return;
    }
    let mut map = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = map.get_mut(&handle) {
        if entry.alive {
            entry.strong += 1;
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_arc_release(handle: usize) {
    if handle == 0 {
        return;
    }
    let drop_kind = {
        let mut map = registry().lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = map.get_mut(&handle) else {
            return;
        };
        if !entry.alive || entry.strong == 0 {
            return;
        }
        entry.strong -= 1;
        if entry.strong == 0 {
            entry.alive = false;
            let k = entry.kind;
            // Drop the implicit weak reference held by strong references
            entry.weak = entry.weak.saturating_sub(1);
            if entry.weak == 0 {
                map.remove(&handle);
            }
            LIVE_ARC_OBJECTS.fetch_sub(1, Ordering::Relaxed);
            Some(k)
        } else {
            None
        }
    };
    if let Some(k) = drop_kind {
        drop_arc_payload(handle, k);
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_weak_new(target: usize) -> usize {
    if target != 0 {
        let mut map = registry().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get_mut(&target) {
            entry.weak += 1;
        }
    }
    Box::into_raw(Box::new(WeakBox { target })) as usize
}

#[no_mangle]
pub extern "C" fn zeng_rt_weak_upgrade(weak_h: usize) -> usize {
    if weak_h == 0 {
        return 0;
    }
    let target = unsafe { (*(weak_h as *const WeakBox)).target };
    if target == 0 {
        return 0;
    }
    let mut map = registry().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(entry) = map.get_mut(&target) {
        if entry.alive && entry.strong > 0 {
            entry.strong += 1;
            return target;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn zeng_rt_weak_free(weak_h: usize) {
    if weak_h == 0 {
        return;
    }
    let wb = unsafe { Box::from_raw(weak_h as *mut WeakBox) };
    if wb.target != 0 {
        let mut map = registry().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get_mut(&wb.target) {
            entry.weak = entry.weak.saturating_sub(1);
            if !entry.alive && entry.weak == 0 {
                map.remove(&wb.target);
            }
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_arc_strong_count(handle: usize) -> f64 {
    if handle == 0 {
        return 0.0;
    }
    let map = registry().lock().unwrap_or_else(|e| e.into_inner());
    map.get(&handle)
        .filter(|e| e.alive)
        .map(|e| e.strong as f64)
        .unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_arc_weak_count(handle: usize) -> f64 {
    if handle == 0 {
        return 0.0;
    }
    let map = registry().lock().unwrap_or_else(|e| e.into_inner());
    map.get(&handle)
        .map(|e| {
            if e.alive {
                e.weak.saturating_sub(1) as f64
            } else {
                e.weak as f64
            }
        })
        .unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_arc_live_count() -> f64 {
    LIVE_ARC_OBJECTS.load(Ordering::Relaxed) as f64
}

// ==========================================================
// M3 Runtime Call Stack Trace & Safe Error Trapping
// ==========================================================

#[derive(Debug, Clone)]
pub struct StackFrame {
    pub fn_name: String,
    pub file: String,
    pub line: u32,
    pub col: u32,
}

thread_local! {
    static CALL_STACK: RefCell<Vec<StackFrame>> = const { RefCell::new(Vec::new()) };
}

fn utf8_from_raw(ptr: *const u8, len: usize) -> String {
    if ptr.is_null() || len == 0 {
        String::new()
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        String::from_utf8_lossy(bytes).into_owned()
    }
}

pub fn format_stack_trace() -> String {
    CALL_STACK.with(|st| {
        let frames = st.borrow();
        if frames.is_empty() {
            return String::new();
        }
        let mut out = String::from("\nStack trace:");
        for f in frames.iter().rev() {
            out.push_str(&format!(
                "\n  at {} ({}:{}:{})",
                f.fn_name, f.file, f.line, f.col
            ));
        }
        out
    })
}

pub fn raise_runtime_error(msg: &str) {
    let trace = format_stack_trace();
    let full = format!("{msg}{trace}");
    let h = arc_register_str(full);
    crate::stdlib_v10::zeng_rt_throw(h);
    zeng_rt_arc_release(h);
}

#[no_mangle]
pub extern "C" fn zeng_rt_trace_push(
    fn_ptr: *const u8,
    fn_len: usize,
    file_ptr: *const u8,
    file_len: usize,
    line: i64,
    col: i64,
) {
    let fn_name = utf8_from_raw(fn_ptr, fn_len);
    let file = utf8_from_raw(file_ptr, file_len);
    CALL_STACK.with(|st| {
        st.borrow_mut().push(StackFrame {
            fn_name,
            file,
            line: line.max(1) as u32,
            col: col.max(1) as u32,
        });
    });
}

#[no_mangle]
pub extern "C" fn zeng_rt_trace_set_loc(line: i64, col: i64) {
    CALL_STACK.with(|st| {
        if let Some(top) = st.borrow_mut().last_mut() {
            if line > 0 {
                top.line = line as u32;
            }
            if col > 0 {
                top.col = col as u32;
            }
        }
    });
}

#[no_mangle]
pub extern "C" fn zeng_rt_trace_pop() {
    CALL_STACK.with(|st| {
        st.borrow_mut().pop();
    });
}

#[no_mangle]
pub extern "C" fn zeng_rt_trace_clear() {
    CALL_STACK.with(|st| {
        st.borrow_mut().clear();
    });
}

#[no_mangle]
pub extern "C" fn zeng_rt_trace_format() -> usize {
    arc_register_str(format_stack_trace())
}

#[no_mangle]
pub extern "C" fn zeng_rt_runtime_error(msg_ptr: *const u8, msg_len: usize) {
    let msg = utf8_from_raw(msg_ptr, msg_len);
    raise_runtime_error(&msg);
}

#[no_mangle]
pub extern "C" fn zeng_rt_runtime_error_h(msg_h: usize) {
    let msg = if msg_h == 0 {
        String::from("RuntimeError")
    } else {
        unsafe { (*(msg_h as *const String)).clone() }
    };
    raise_runtime_error(&msg);
}

#[no_mangle]
pub extern "C" fn zeng_rt_checked_div(a: f64, b: f64) -> f64 {
    if b == 0.0 {
        raise_runtime_error("ZeroDivisionError: division by zero");
        return 0.0;
    }
    a / b
}

#[no_mangle]
pub extern "C" fn zeng_rt_checked_mod(a: f64, b: f64) -> f64 {
    if b == 0.0 {
        raise_runtime_error("ZeroDivisionError: modulo by zero");
        return 0.0;
    }
    a % b
}

#[no_mangle]
pub extern "C" fn zeng_rt_check_non_null(
    h: usize,
    field_ptr: *const u8,
    field_len: usize,
) -> usize {
    if h == 0 {
        let field = utf8_from_raw(field_ptr, field_len);
        raise_runtime_error(&format!("NullError: cannot access '.{field}' on null"));
    }
    h
}

#[no_mangle]
pub extern "C" fn zeng_rt_check_uncaught_at_exit() -> i32 {
    if crate::stdlib_v10::zeng_rt_has_err() != 0 {
        let err_h = crate::stdlib_v10::zeng_rt_take_err();
        let msg = if err_h == 0 {
            String::from("Uncaught runtime error")
        } else {
            unsafe { (*(err_h as *const String)).clone() }
        };
        if err_h != 0 {
            zeng_rt_arc_release(err_h);
        }
        eprintln!("[RUNTIME ERROR] {msg}");
        CALL_STACK.with(|st| st.borrow_mut().clear());
        1
    } else {
        CALL_STACK.with(|st| st.borrow_mut().clear());
        0
    }
}
