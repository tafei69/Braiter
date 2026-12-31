//! Native dynamic library / C FFI runtime (`ext ffi`).
//! Uses Win32 `LoadLibraryW`/`GetProcAddress`/`FreeLibrary` on Windows
//! and POSIX `dlopen`/`dlsym`/`dlclose` on Unix — zero external crates.

fn str_from_handle(h: usize) -> String {
    if h == 0 {
        String::new()
    } else {
        unsafe { (*(h as *const String)).clone() }
    }
}

fn str_to_handle(s: String) -> usize {
    crate::arc::arc_register_str(s)
}
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use std::sync::{Mutex, OnceLock};

#[cfg(windows)]
extern "system" {
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
    fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
    fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
}

#[cfg(unix)]
extern "C" {
    fn dlopen(filename: *const c_char, flag: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
}

struct FfiState {
    next_id: usize,
    libs: HashMap<usize, usize>,
    syms: HashMap<usize, usize>,
    allocs: HashMap<usize, (usize, usize)>, // id -> (ptr, len)
}

static FFI_STATE: OnceLock<Mutex<FfiState>> = OnceLock::new();

fn state() -> &'static Mutex<FfiState> {
    FFI_STATE.get_or_init(|| {
        Mutex::new(FfiState {
            next_id: 1,
            libs: HashMap::new(),
            syms: HashMap::new(),
            allocs: HashMap::new(),
        })
    })
}

fn alloc_id(st: &mut FfiState) -> usize {
    let id = st.next_id;
    st.next_id += 1;
    id
}

#[no_mangle]
pub extern "C" fn zeng_rt_ffi_open(path_h: usize) -> f64 {
    let path = str_from_handle(path_h);
    if path.is_empty() {
        return 0.0;
    }
    #[cfg(windows)]
    let ptr = {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe { LoadLibraryW(wide.as_ptr()) }
    };
    #[cfg(unix)]
    let ptr = {
        let Ok(cpath) = CString::new(path) else {
            return 0.0;
        };
        unsafe { dlopen(cpath.as_ptr(), 2 /* RTLD_NOW */) }
    };
    if ptr.is_null() {
        return 0.0;
    }
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    let id = alloc_id(&mut st);
    st.libs.insert(id, ptr as usize);
    id as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_ffi_close(lib_id: f64) -> f64 {
    let id = lib_id as usize;
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(raw) = st.libs.remove(&id) {
        let ptr = raw as *mut c_void;
        #[cfg(windows)]
        unsafe {
            FreeLibrary(ptr);
        }
        #[cfg(unix)]
        unsafe {
            dlclose(ptr);
        }
        return 1.0;
    }
    0.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_ffi_sym(lib_id: f64, name_h: usize) -> f64 {
    let id = lib_id as usize;
    let name = str_from_handle(name_h);
    let Ok(cname) = CString::new(name) else {
        return 0.0;
    };
    let lib_raw = {
        let st = state().lock().unwrap_or_else(|e| e.into_inner());
        match st.libs.get(&id).copied() {
            Some(v) => v,
            None => return 0.0,
        }
    };
    let lib_ptr = lib_raw as *mut c_void;
    #[cfg(windows)]
    let sym_ptr = unsafe { GetProcAddress(lib_ptr, cname.as_ptr()) };
    #[cfg(unix)]
    let sym_ptr = unsafe { dlsym(lib_ptr, cname.as_ptr()) };
    if sym_ptr.is_null() {
        return 0.0;
    }
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    let sid = alloc_id(&mut st);
    st.syms.insert(sid, sym_ptr as usize);
    sid as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_ffi_alloc(bytes: f64) -> f64 {
    let len = (bytes.max(1.0)) as usize;
    let mut buf = vec![0u8; len].into_boxed_slice();
    let raw = buf.as_mut_ptr() as usize;
    std::mem::forget(buf);
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    let id = alloc_id(&mut st);
    st.allocs.insert(id, (raw, len));
    id as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_ffi_free(ptr_id: f64) -> f64 {
    let id = ptr_id as usize;
    let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
    if let Some((raw, len)) = st.allocs.remove(&id) {
        unsafe {
            let slice = std::slice::from_raw_parts_mut(raw as *mut u8, len);
            drop(Box::from_raw(slice));
        }
        return 1.0;
    }
    0.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_ffi_write_text(ptr_id: f64, text_h: usize) -> f64 {
    let id = ptr_id as usize;
    let s = str_from_handle(text_h);
    let st = state().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(raw, len)) = st.allocs.get(&id) {
        if len == 0 {
            return 0.0;
        }
        let copy_n = s.len().min(len - 1);
        unsafe {
            let dst = raw as *mut u8;
            std::ptr::copy_nonoverlapping(s.as_ptr(), dst, copy_n);
            *dst.add(copy_n) = 0;
        }
        return copy_n as f64;
    }
    0.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_ffi_read_text(ptr_id: f64) -> usize {
    let id = ptr_id as usize;
    let st = state().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(raw, _len)) = st.allocs.get(&id) {
        let s = unsafe { CStr::from_ptr(raw as *const c_char) }
            .to_string_lossy()
            .into_owned();
        return str_to_handle(s);
    }
    str_to_handle(String::new())
}

fn lookup_sym(fn_id: f64) -> Option<*const c_void> {
    let id = fn_id as usize;
    let st = state().lock().unwrap_or_else(|e| e.into_inner());
    st.syms.get(&id).copied().map(|v| v as *const c_void)
}

fn lookup_ptr(ptr_id: f64) -> *mut c_void {
    let id = ptr_id as usize;
    let st = state().lock().unwrap_or_else(|e| e.into_inner());
    st.allocs
        .get(&id)
        .map(|&(raw, _)| raw as *mut c_void)
        .unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "C" fn zeng_rt_ffi_call_num(
    fn_id: f64,
    sig_h: usize,
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    s0_h: usize,
    s1_h: usize,
) -> f64 {
    let Some(sym) = lookup_sym(fn_id) else {
        return 0.0;
    };
    let sig = str_from_handle(sig_h);
    unsafe {
        match sig.as_str() {
            "->i" => {
                let f: extern "C" fn() -> i64 = std::mem::transmute(sym);
                f() as f64
            }
            "->u" => {
                let f: extern "C" fn() -> u64 = std::mem::transmute(sym);
                f() as f64
            }
            "->d" => {
                let f: extern "C" fn() -> f64 = std::mem::transmute(sym);
                f()
            }
            "->v" => {
                let f: extern "C" fn() = std::mem::transmute(sym);
                f();
                0.0
            }
            "i->i" => {
                let f: extern "C" fn(i64) -> i64 = std::mem::transmute(sym);
                f(a0 as i64) as f64
            }
            "ii->i" => {
                let f: extern "C" fn(i64, i64) -> i64 = std::mem::transmute(sym);
                f(a0 as i64, a1 as i64) as f64
            }
            "iii->i" => {
                let f: extern "C" fn(i64, i64, i64) -> i64 = std::mem::transmute(sym);
                f(a0 as i64, a1 as i64, a2 as i64) as f64
            }
            "iiii->i" => {
                let f: extern "C" fn(i64, i64, i64, i64) -> i64 = std::mem::transmute(sym);
                f(a0 as i64, a1 as i64, a2 as i64, a3 as i64) as f64
            }
            "d->d" => {
                let f: extern "C" fn(f64) -> f64 = std::mem::transmute(sym);
                f(a0)
            }
            "dd->d" => {
                let f: extern "C" fn(f64, f64) -> f64 = std::mem::transmute(sym);
                f(a0, a1)
            }
            "s->i" => {
                let c0 = CString::new(str_from_handle(s0_h)).unwrap_or_default();
                let f: extern "C" fn(*const c_char) -> i64 = std::mem::transmute(sym);
                f(c0.as_ptr()) as f64
            }
            "ss->i" => {
                let c0 = CString::new(str_from_handle(s0_h)).unwrap_or_default();
                let c1 = CString::new(str_from_handle(s1_h)).unwrap_or_default();
                let f: extern "C" fn(*const c_char, *const c_char) -> i64 = std::mem::transmute(sym);
                f(c0.as_ptr(), c1.as_ptr()) as f64
            }
            "p->i" => {
                let p0 = lookup_ptr(a0);
                let f: extern "C" fn(*mut c_void) -> i64 = std::mem::transmute(sym);
                f(p0) as f64
            }
            "i->v" => {
                let f: extern "C" fn(i64) = std::mem::transmute(sym);
                f(a0 as i64);
                0.0
            }
            "s->v" => {
                let c0 = CString::new(str_from_handle(s0_h)).unwrap_or_default();
                let f: extern "C" fn(*const c_char) = std::mem::transmute(sym);
                f(c0.as_ptr());
                0.0
            }
            "ss->v" => {
                let c0 = CString::new(str_from_handle(s0_h)).unwrap_or_default();
                let c1 = CString::new(str_from_handle(s1_h)).unwrap_or_default();
                let f: extern "C" fn(*const c_char, *const c_char) = std::mem::transmute(sym);
                f(c0.as_ptr(), c1.as_ptr());
                0.0
            }
            _ => 0.0,
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_ffi_call_text(
    fn_id: f64,
    sig_h: usize,
    _a0: f64,
    _a1: f64,
    s0_h: usize,
    _s1_h: usize,
) -> usize {
    let Some(sym) = lookup_sym(fn_id) else {
        return str_to_handle(String::new());
    };
    let sig = str_from_handle(sig_h);
    unsafe {
        match sig.as_str() {
            "s->s" => {
                let c0 = CString::new(str_from_handle(s0_h)).unwrap_or_default();
                let f: extern "C" fn(*const c_char) -> *const c_char = std::mem::transmute(sym);
                let out = f(c0.as_ptr());
                if out.is_null() {
                    str_to_handle(String::new())
                } else {
                    str_to_handle(CStr::from_ptr(out).to_string_lossy().into_owned())
                }
            }
            "->s" => {
                let f: extern "C" fn() -> *const c_char = std::mem::transmute(sym);
                let out = f();
                if out.is_null() {
                    str_to_handle(String::new())
                } else {
                    str_to_handle(CStr::from_ptr(out).to_string_lossy().into_owned())
                }
            }
            _ => str_to_handle(String::new()),
        }
    }
}
