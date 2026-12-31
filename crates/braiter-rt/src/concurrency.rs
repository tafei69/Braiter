use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

pub struct ZengTask {
    handle: Option<JoinHandle<Result<u64, String>>>,
}

pub struct ZengChannel {
    state: Mutex<(VecDeque<u64>, bool)>,
    cv: Condvar,
}

pub struct ZengMutex {
    value: Mutex<u64>,
}

fn take_current_err_string() -> Option<String> {
    if crate::stdlib_v10::zeng_rt_has_err() != 0 {
        let eh = crate::stdlib_v10::zeng_rt_take_err();
        if eh == 0 {
            Some("Task error".to_string())
        } else {
            let s = unsafe { (*(eh as *const String)).clone() };
            crate::arc::zeng_rt_arc_release(eh);
            Some(s)
        }
    } else {
        None
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_task_spawn_f64(cl_h: usize) -> usize {
    if cl_h == 0 {
        return 0;
    }
    crate::arc::zeng_rt_arc_retain(cl_h);
    let fp = crate::runtime::zeng_rt_closure_fn(cl_h);
    let jh = thread::spawn(move || {
        let res = if fp == 0 {
            0.0
        } else {
            let f: extern "C" fn(usize) -> f64 = unsafe { std::mem::transmute(fp) };
            f(cl_h)
        };
        let err = take_current_err_string();
        crate::arc::zeng_rt_arc_release(cl_h);
        match err {
            Some(msg) => Err(msg),
            None => Ok(res.to_bits()),
        }
    });
    Box::into_raw(Box::new(ZengTask { handle: Some(jh) })) as usize
}

#[no_mangle]
pub extern "C" fn zeng_rt_task_spawn_ptr(cl_h: usize) -> usize {
    if cl_h == 0 {
        return 0;
    }
    crate::arc::zeng_rt_arc_retain(cl_h);
    let fp = crate::runtime::zeng_rt_closure_fn(cl_h);
    let jh = thread::spawn(move || {
        let res = if fp == 0 {
            0usize
        } else {
            let f: extern "C" fn(usize) -> usize = unsafe { std::mem::transmute(fp) };
            f(cl_h)
        };
        let err = take_current_err_string();
        crate::arc::zeng_rt_arc_release(cl_h);
        match err {
            Some(msg) => Err(msg),
            None => Ok(res as u64),
        }
    });
    Box::into_raw(Box::new(ZengTask { handle: Some(jh) })) as usize
}

#[no_mangle]
pub extern "C" fn zeng_rt_task_await_f64(task_h: usize) -> f64 {
    if task_h == 0 {
        return 0.0;
    }
    let mut task = unsafe { Box::from_raw(task_h as *mut ZengTask) };
    match task.handle.take() {
        Some(jh) => match jh.join() {
            Ok(Ok(bits)) => f64::from_bits(bits),
            Ok(Err(msg)) => {
                crate::arc::raise_runtime_error(&format!("TaskError: {msg}"));
                0.0
            }
            Err(_) => {
                crate::arc::raise_runtime_error("TaskError: background thread panicked");
                0.0
            }
        },
        None => 0.0,
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_task_await_ptr(task_h: usize) -> usize {
    if task_h == 0 {
        return 0;
    }
    let mut task = unsafe { Box::from_raw(task_h as *mut ZengTask) };
    match task.handle.take() {
        Some(jh) => match jh.join() {
            Ok(Ok(bits)) => bits as usize,
            Ok(Err(msg)) => {
                crate::arc::raise_runtime_error(&format!("TaskError: {msg}"));
                0
            }
            Err(_) => {
                crate::arc::raise_runtime_error("TaskError: background thread panicked");
                0
            }
        },
        None => 0,
    }
}

// ---- MPMC Thread-safe Channel ----
#[no_mangle]
pub extern "C" fn zeng_rt_chan_new() -> usize {
    let ch = Arc::new(ZengChannel {
        state: Mutex::new((VecDeque::new(), false)),
        cv: Condvar::new(),
    });
    Arc::into_raw(ch) as usize
}

fn chan_clone(h: usize) -> Option<Arc<ZengChannel>> {
    if h == 0 {
        return None;
    }
    unsafe {
        Arc::increment_strong_count(h as *const ZengChannel);
        Some(Arc::from_raw(h as *const ZengChannel))
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_chan_send_f64(h: usize, val: f64) {
    let Some(ch) = chan_clone(h) else { return };
    let mut guard = ch.state.lock().unwrap_or_else(|e| e.into_inner());
    if !guard.1 {
        guard.0.push_back(val.to_bits());
        ch.cv.notify_one();
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_chan_send_ptr(h: usize, val: usize) {
    let Some(ch) = chan_clone(h) else { return };
    if val != 0 {
        crate::arc::zeng_rt_arc_retain(val);
    }
    let mut guard = ch.state.lock().unwrap_or_else(|e| e.into_inner());
    if !guard.1 {
        guard.0.push_back(val as u64);
        ch.cv.notify_one();
    } else if val != 0 {
        crate::arc::zeng_rt_arc_release(val);
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_chan_recv_f64(h: usize) -> f64 {
    let Some(ch) = chan_clone(h) else { return crate::runtime::zeng_rt_null_f64() };
    let mut guard = ch.state.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(bits) = guard.0.pop_front() {
            return f64::from_bits(bits);
        }
        if guard.1 {
            return crate::runtime::zeng_rt_null_f64();
        }
        guard = ch.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_chan_recv_ptr(h: usize) -> usize {
    let Some(ch) = chan_clone(h) else { return 0 };
    let mut guard = ch.state.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some(bits) = guard.0.pop_front() {
            return bits as usize;
        }
        if guard.1 {
            return 0;
        }
        guard = ch.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_chan_try_recv_f64(h: usize) -> f64 {
    let Some(ch) = chan_clone(h) else { return crate::runtime::zeng_rt_null_f64() };
    let mut guard = ch.state.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .0
        .pop_front()
        .map(f64::from_bits)
        .unwrap_or_else(|| crate::runtime::zeng_rt_null_f64())
}

#[no_mangle]
pub extern "C" fn zeng_rt_chan_try_recv_ptr(h: usize) -> usize {
    let Some(ch) = chan_clone(h) else { return 0 };
    let mut guard = ch.state.lock().unwrap_or_else(|e| e.into_inner());
    guard.0.pop_front().unwrap_or(0) as usize
}

#[no_mangle]
pub extern "C" fn zeng_rt_chan_close(h: usize) {
    let Some(ch) = chan_clone(h) else { return };
    let mut guard = ch.state.lock().unwrap_or_else(|e| e.into_inner());
    guard.1 = true;
    ch.cv.notify_all();
}

#[no_mangle]
pub extern "C" fn zeng_rt_chan_free(h: usize) {
    if h == 0 {
        return;
    }
    unsafe {
        drop(Arc::from_raw(h as *const ZengChannel));
    }
}

// ---- Thread-safe Mutex<T> ----
#[no_mangle]
pub extern "C" fn zeng_rt_mutex_new_f64(init: f64) -> usize {
    let m = Arc::new(ZengMutex {
        value: Mutex::new(init.to_bits()),
    });
    Arc::into_raw(m) as usize
}

#[no_mangle]
pub extern "C" fn zeng_rt_mutex_new_ptr(init: usize) -> usize {
    if init != 0 {
        crate::arc::zeng_rt_arc_retain(init);
    }
    let m = Arc::new(ZengMutex {
        value: Mutex::new(init as u64),
    });
    Arc::into_raw(m) as usize
}

fn mutex_clone(h: usize) -> Option<Arc<ZengMutex>> {
    if h == 0 {
        return None;
    }
    unsafe {
        Arc::increment_strong_count(h as *const ZengMutex);
        Some(Arc::from_raw(h as *const ZengMutex))
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_mutex_get_f64(h: usize) -> f64 {
    let Some(m) = mutex_clone(h) else { return 0.0 };
    let g = m.value.lock().unwrap_or_else(|e| e.into_inner());
    f64::from_bits(*g)
}

#[no_mangle]
pub extern "C" fn zeng_rt_mutex_get_ptr(h: usize) -> usize {
    let Some(m) = mutex_clone(h) else { return 0 };
    let g = m.value.lock().unwrap_or_else(|e| e.into_inner());
    let p = *g as usize;
    if p != 0 {
        crate::arc::zeng_rt_arc_retain(p);
    }
    p
}

#[no_mangle]
pub extern "C" fn zeng_rt_mutex_set_f64(h: usize, val: f64) {
    let Some(m) = mutex_clone(h) else { return };
    let mut g = m.value.lock().unwrap_or_else(|e| e.into_inner());
    *g = val.to_bits();
}

#[no_mangle]
pub extern "C" fn zeng_rt_mutex_set_ptr(h: usize, val: usize) {
    let Some(m) = mutex_clone(h) else { return };
    if val != 0 {
        crate::arc::zeng_rt_arc_retain(val);
    }
    let mut g = m.value.lock().unwrap_or_else(|e| e.into_inner());
    let old = *g as usize;
    *g = val as u64;
    drop(g);
    if old != 0 {
        crate::arc::zeng_rt_arc_release(old);
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_mutex_update_f64(h: usize, cl_h: usize) -> f64 {
    let Some(m) = mutex_clone(h) else { return 0.0 };
    let fp = crate::runtime::zeng_rt_closure_fn(cl_h);
    if fp == 0 {
        return zeng_rt_mutex_get_f64(h);
    }
    let f: extern "C" fn(usize, f64) -> f64 = unsafe { std::mem::transmute(fp) };
    let mut g = m.value.lock().unwrap_or_else(|e| e.into_inner());
    let cur = f64::from_bits(*g);
    let next = f(cl_h, cur);
    *g = next.to_bits();
    next
}

#[no_mangle]
pub extern "C" fn zeng_rt_mutex_free(h: usize) {
    if h == 0 {
        return;
    }
    unsafe {
        drop(Arc::from_raw(h as *const ZengMutex));
    }
}
