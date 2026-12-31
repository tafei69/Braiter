use regex::Regex;
use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub static SERVER_STOPPED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static CURRENT_ERR: RefCell<Option<String>> = const { RefCell::new(None) };
    static V10_RNG: RefCell<u64> = RefCell::new(seed_v10());
}

fn seed_v10() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0xCAFE_BABE_1234_5678)
        ^ 0x9E37_79B9_7F4A_7C15
}

fn rand_u64() -> u64 {
    V10_RNG.with(|c| {
        let mut s = c.borrow_mut();
        *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    })
}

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

// ---- try / catch / throw error bridge ----
#[no_mangle]
pub extern "C" fn zeng_rt_throw(msg_h: usize) {
    let msg = str_arg(msg_h);
    CURRENT_ERR.with(|e| *e.borrow_mut() = Some(msg));
}

#[no_mangle]
pub extern "C" fn zeng_rt_has_err() -> i8 {
    CURRENT_ERR.with(|e| if e.borrow().is_some() { 1 } else { 0 })
}

#[no_mangle]
pub extern "C" fn zeng_rt_take_err() -> usize {
    let msg = CURRENT_ERR.with(|e| e.borrow_mut().take()).unwrap_or_default();
    new_str(msg)
}

#[no_mangle]
pub extern "C" fn zeng_rt_clear_err() {
    CURRENT_ERR.with(|e| *e.borrow_mut() = None);
}

// ---- typeof helper ----
#[no_mangle]
pub extern "C" fn zeng_rt_typeof_str(kind_h: usize) -> usize {
    new_str(str_arg(kind_h))
}

// ---- Background timers (after / every) ----
#[no_mangle]
pub extern "C" fn zeng_rt_timer_spawn(is_interval: f64, delay_ms: f64, fn_ptr: usize) {
    if fn_ptr == 0 || crate::runtime::is_http_test_mode() {
        return;
    }
    let ms = delay_ms.max(10.0) as u64;
    let repeat = is_interval != 0.0;
    let cb: extern "C" fn() -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(ms));
        if SERVER_STOPPED.load(Ordering::Relaxed) {
            break;
        }
        let _ = cb();
        if !repeat {
            break;
        }
    });
}

// ---- Extended math ----
#[no_mangle] pub extern "C" fn zeng_rt_math_cbrt(x: f64) -> f64 { x.cbrt() }
#[no_mangle] pub extern "C" fn zeng_rt_math_hypot(x: f64, y: f64) -> f64 { x.hypot(y) }
#[no_mangle] pub extern "C" fn zeng_rt_math_sinh(x: f64) -> f64 { x.sinh() }
#[no_mangle] pub extern "C" fn zeng_rt_math_cosh(x: f64) -> f64 { x.cosh() }
#[no_mangle] pub extern "C" fn zeng_rt_math_tanh(x: f64) -> f64 { x.tanh() }
#[no_mangle] pub extern "C" fn zeng_rt_math_trunc(x: f64) -> f64 { x.trunc() }

// ---- Extended text methods ----
#[no_mangle]
pub extern "C" fn zeng_rt_str_slice(h: usize, start: f64, end: f64) -> usize {
    let s = str_arg(h);
    let chars: Vec<char> = s.chars().collect();
    let len = chars.len() as i64;
    let mut a = start as i64;
    let mut b = end as i64;
    if a < 0 { a = (len + a).max(0); }
    if b < 0 { b = (len + b).max(0); }
    let a = a.clamp(0, len) as usize;
    let b = b.clamp(a as i64, len) as usize;
    new_str(chars[a..b].iter().collect())
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_index_of(h: usize, sub_h: usize) -> f64 {
    let s = str_arg(h);
    let sub = str_arg(sub_h);
    match s.find(&sub) {
        Some(byte_idx) => s[..byte_idx].chars().count() as f64,
        None => -1.0,
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_last_index_of(h: usize, sub_h: usize) -> f64 {
    let s = str_arg(h);
    let sub = str_arg(sub_h);
    match s.rfind(&sub) {
        Some(byte_idx) => s[..byte_idx].chars().count() as f64,
        None => -1.0,
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_repeat(h: usize, n: f64) -> usize {
    let s = str_arg(h);
    let count = n.max(0.0).min(10_000.0) as usize;
    new_str(s.repeat(count))
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_pad_start(h: usize, target_len: f64, fill_h: usize) -> usize {
    let s = str_arg(h);
    let fill = str_arg(fill_h);
    let fc = fill.chars().next().unwrap_or(' ');
    let cur = s.chars().count();
    let tgt = target_len.max(0.0) as usize;
    if cur >= tgt {
        return new_str(s);
    }
    let pad: String = std::iter::repeat_n(fc, tgt - cur).collect();
    new_str(format!("{pad}{s}"))
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_pad_end(h: usize, target_len: f64, fill_h: usize) -> usize {
    let s = str_arg(h);
    let fill = str_arg(fill_h);
    let fc = fill.chars().next().unwrap_or(' ');
    let cur = s.chars().count();
    let tgt = target_len.max(0.0) as usize;
    if cur >= tgt {
        return new_str(s);
    }
    let pad: String = std::iter::repeat_n(fc, tgt - cur).collect();
    new_str(format!("{s}{pad}"))
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_char_at(h: usize, idx: f64) -> usize {
    let s = str_arg(h);
    let i = idx as isize;
    if i < 0 {
        return new_str(String::new());
    }
    new_str(s.chars().nth(i as usize).map(|c| c.to_string()).unwrap_or_default())
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_replace_all(h: usize, old_h: usize, new_h: usize) -> usize {
    new_str(str_arg(h).replace(&str_arg(old_h), &str_arg(new_h)))
}

#[no_mangle]
pub extern "C" fn zeng_rt_str_split(h: usize, sep_h: usize) -> usize {
    let s = str_arg(h);
    let sep = str_arg(sep_h);
    let items: Vec<String> = if sep.is_empty() {
        s.chars().map(|c| c.to_string()).collect()
    } else {
        s.split(&sep).map(|p| p.to_string()).collect()
    };
    crate::arc::arc_register_str_list(items)
}

// ---- Extended numeric list methods & higher-order arrow functions ----
#[inline]
fn f64_to_sortable(d: f64) -> u64 {
    let u = d.to_bits();
    let mask = ((u >> 63).wrapping_neg()) | 0x8000_0000_0000_0000;
    u ^ mask
}

#[inline]
fn sortable_to_f64(u: u64) -> f64 {
    let mask = ((u >> 63).wrapping_sub(1)) | 0x8000_0000_0000_0000;
    f64::from_bits(u ^ mask)
}

fn sort_f64_slice(slice: &mut [f64]) {
    let n = slice.len();
    if n <= 1 {
        return;
    }
    if n < 2048 {
        slice.sort_unstable_by(f64::total_cmp);
        return;
    }
    let mut hist = [[0usize; 256]; 8];
    let mut prev = 0u64;
    let mut sorted = true;
    for &d in slice.iter() {
        let u = f64_to_sortable(d);
        if u < prev {
            sorted = false;
        }
        prev = u;
        hist[0][(u & 0xFF) as usize] += 1;
        hist[1][((u >> 8) & 0xFF) as usize] += 1;
        hist[2][((u >> 16) & 0xFF) as usize] += 1;
        hist[3][((u >> 24) & 0xFF) as usize] += 1;
        hist[4][((u >> 32) & 0xFF) as usize] += 1;
        hist[5][((u >> 40) & 0xFF) as usize] += 1;
        hist[6][((u >> 48) & 0xFF) as usize] += 1;
        hist[7][((u >> 56) & 0xFF) as usize] += 1;
    }
    if sorted {
        return;
    }
    let mut passes = [0usize; 8];
    let mut n_passes = 0usize;
    for p in 0..8 {
        let h = &mut hist[p];
        let mut skip = false;
        let mut sum = 0usize;
        for b in 0..256 {
            let c = h[b];
            if c == n {
                skip = true;
                break;
            }
            h[b] = sum;
            sum += c;
        }
        if !skip {
            passes[n_passes] = p;
            n_passes += 1;
        }
    }
    if n_passes == 0 {
        return;
    }
    let mut tmp: Vec<u64> = Vec::new();
    if tmp.try_reserve_exact(n).is_err() {
        slice.sort_unstable_by(f64::total_cmp);
        return;
    }
    // Safe: tmp has capacity >= n and we overwrite every slot during pass k == 0 before reading.
    unsafe {
        tmp.set_len(n);
    }
    for k in 0..n_passes {
        let p = passes[k];
        let shift = p * 8;
        let cnt = &mut hist[p];
        if k == 0 {
            for &d in slice.iter() {
                let u = f64_to_sortable(d);
                let b = ((u >> shift) & 0xFF) as usize;
                let dst = cnt[b];
                cnt[b] = dst + 1;
                tmp[dst] = u;
            }
        } else if (k & 1) == 1 {
            if k == n_passes - 1 {
                for i in 0..n {
                    let u = tmp[i];
                    let b = ((u >> shift) & 0xFF) as usize;
                    let dst = cnt[b];
                    cnt[b] = dst + 1;
                    slice[dst] = sortable_to_f64(u);
                }
            } else {
                for i in 0..n {
                    let u = tmp[i];
                    let b = ((u >> shift) & 0xFF) as usize;
                    let dst = cnt[b];
                    cnt[b] = dst + 1;
                    slice[dst] = f64::from_bits(u);
                }
            }
        } else {
            for &d in slice.iter() {
                let u = d.to_bits();
                let b = ((u >> shift) & 0xFF) as usize;
                let dst = cnt[b];
                cnt[b] = dst + 1;
                tmp[dst] = u;
            }
        }
    }
    if (n_passes & 1) == 1 {
        for i in 0..n {
            slice[i] = sortable_to_f64(tmp[i]);
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_sort(h: usize) -> f64 {
    if h == 0 { return 0.0; }
    let l = unsafe { &mut *(h as *mut Vec<f64>) };
    sort_f64_slice(l.as_mut_slice());
    l.len() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_reverse(h: usize) -> f64 {
    if h == 0 { return 0.0; }
    let l = unsafe { &mut *(h as *mut Vec<f64>) };
    l.reverse();
    l.len() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_slice(h: usize, start: f64, end: f64) -> usize {
    if h == 0 {
        return crate::arc::arc_register_num_list(Vec::new());
    }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let len = l.len() as i64;
    let a = (start as i64).clamp(0, len) as usize;
    let b = (end as i64).clamp(a as i64, len) as usize;
    crate::arc::arc_register_num_list(l[a..b].to_vec())
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_index_of(h: usize, val: f64) -> f64 {
    if h == 0 { return -1.0; }
    let l = unsafe { &*(h as *const Vec<f64>) };
    l.iter()
        .position(|&x| (x - val).abs() < 1e-12)
        .map(|i| i as f64)
        .unwrap_or(-1.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_shift(h: usize) -> f64 {
    if h == 0 { return f64::NAN; }
    let l = unsafe { &mut *(h as *mut Vec<f64>) };
    if l.is_empty() { f64::NAN } else { l.remove(0) }
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_unshift(h: usize, val: f64) -> f64 {
    if h == 0 { return 0.0; }
    let l = unsafe { &mut *(h as *mut Vec<f64>) };
    l.insert(0, val);
    l.len() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_first(h: usize) -> f64 {
    if h == 0 { return f64::NAN; }
    let l = unsafe { &*(h as *const Vec<f64>) };
    l.first().copied().unwrap_or(f64::NAN)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_last(h: usize) -> f64 {
    if h == 0 { return f64::NAN; }
    let l = unsafe { &*(h as *const Vec<f64>) };
    l.last().copied().unwrap_or(f64::NAN)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_join(h: usize, sep_h: usize) -> usize {
    if h == 0 { return new_str(String::new()); }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let sep = str_arg(sep_h);
    let parts: Vec<String> = l.iter().map(|&v| crate::runtime::format_num(v)).collect();
    new_str(parts.join(&sep))
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_map(h: usize, fn_ptr: usize) -> usize {
    if h == 0 || fn_ptr == 0 {
        return crate::arc::arc_register_num_list(Vec::new());
    }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    let out: Vec<f64> = l.iter().map(|&x| f(x)).collect();
    crate::arc::arc_register_num_list(out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_filter(h: usize, fn_ptr: usize) -> usize {
    if h == 0 || fn_ptr == 0 {
        return crate::arc::arc_register_num_list(Vec::new());
    }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    let out: Vec<f64> = l.iter().copied().filter(|&x| f(x) != 0.0).collect();
    crate::arc::arc_register_num_list(out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_reduce(h: usize, fn_ptr: usize, init: f64) -> f64 {
    if h == 0 || fn_ptr == 0 { return init; }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(f64, f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    l.iter().fold(init, |acc, &x| f(acc, x))
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_find(h: usize, fn_ptr: usize) -> f64 {
    if h == 0 || fn_ptr == 0 { return f64::NAN; }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    l.iter().copied().find(|&x| f(x) != 0.0).unwrap_or(f64::NAN)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_some(h: usize, fn_ptr: usize) -> f64 {
    if h == 0 || fn_ptr == 0 { return 0.0; }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    if l.iter().any(|&x| f(x) != 0.0) { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_every(h: usize, fn_ptr: usize) -> f64 {
    if h == 0 || fn_ptr == 0 { return 1.0; }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    if l.iter().all(|&x| f(x) != 0.0) { 1.0 } else { 0.0 }
}

// ---- Text lists (Vec<String>) ----
#[no_mangle] pub extern "C" fn zeng_rt_slist_new() -> usize {
    crate::arc::arc_register_str_list(Vec::new())
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_add(h: usize, val_h: usize) {
    if h == 0 { return; }
    let l = unsafe { &mut *(h as *mut Vec<String>) };
    l.push(str_arg(val_h));
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_pop(h: usize) -> usize {
    if h == 0 { return new_str(String::new()); }
    let l = unsafe { &mut *(h as *mut Vec<String>) };
    new_str(l.pop().unwrap_or_default())
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_len(h: usize) -> f64 {
    if h == 0 { return 0.0; }
    unsafe { (*(h as *const Vec<String>)).len() as f64 }
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_get(h: usize, idx: f64) -> usize {
    if h == 0 {
        crate::arc::raise_runtime_error("NullError: cannot index null list");
        return new_str(String::new());
    }
    let l = unsafe { &*(h as *const Vec<String>) };
    let i = idx as isize;
    if i < 0 || (i as usize) >= l.len() {
        crate::arc::raise_runtime_error(&format!(
            "IndexError: index {} out of bounds for list of length {}",
            idx,
            l.len()
        ));
        new_str(String::new())
    } else {
        new_str(l[i as usize].clone())
    }
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_set(h: usize, idx: f64, val_h: usize) {
    if h == 0 { return; }
    let l = unsafe { &mut *(h as *mut Vec<String>) };
    let i = idx as isize;
    if i >= 0 && (i as usize) < l.len() {
        l[i as usize] = str_arg(val_h);
    }
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_contains(h: usize, val_h: usize) -> f64 {
    if h == 0 { return 0.0; }
    let l = unsafe { &*(h as *const Vec<String>) };
    let target = str_arg(val_h);
    if l.iter().any(|x| x == &target) { 1.0 } else { 0.0 }
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_index_of(h: usize, val_h: usize) -> f64 {
    if h == 0 { return -1.0; }
    let l = unsafe { &*(h as *const Vec<String>) };
    let target = str_arg(val_h);
    l.iter().position(|x| x == &target).map(|i| i as f64).unwrap_or(-1.0)
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_reverse(h: usize) -> f64 {
    if h == 0 { return 0.0; }
    let l = unsafe { &mut *(h as *mut Vec<String>) };
    l.reverse();
    l.len() as f64
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_sort(h: usize) -> f64 {
    if h == 0 { return 0.0; }
    let l = unsafe { &mut *(h as *mut Vec<String>) };
    l.sort();
    l.len() as f64
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_join(h: usize, sep_h: usize) -> usize {
    if h == 0 { return new_str(String::new()); }
    let l = unsafe { &*(h as *const Vec<String>) };
    new_str(l.join(&str_arg(sep_h)))
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_clear(h: usize) {
    if h == 0 { return; }
    unsafe { (*(h as *mut Vec<String>)).clear() };
}
#[no_mangle] pub extern "C" fn zeng_rt_slist_free(h: usize) {
    crate::arc::zeng_rt_arc_release(h);
}

#[no_mangle]
pub extern "C" fn zeng_rt_map_clear(h: usize) {
    if h == 0 { return; }
    let m = unsafe { &mut *(h as *mut std::collections::HashMap<String, f64>) };
    m.clear();
}

// ---- regex.* ----
#[no_mangle]
pub extern "C" fn zeng_rt_regex_test(pat_h: usize, text_h: usize) -> f64 {
    let pat = str_arg(pat_h);
    let text = str_arg(text_h);
    match Regex::new(&pat) {
        Ok(re) => if re.is_match(&text) { 1.0 } else { 0.0 },
        Err(_) => 0.0,
    }
}
#[no_mangle]
pub extern "C" fn zeng_rt_regex_find(pat_h: usize, text_h: usize) -> usize {
    let pat = str_arg(pat_h);
    let text = str_arg(text_h);
    let found = Regex::new(&pat)
        .ok()
        .and_then(|re| re.find(&text).map(|m| m.as_str().to_string()))
        .unwrap_or_default();
    new_str(found)
}
#[no_mangle]
pub extern "C" fn zeng_rt_regex_replace(pat_h: usize, text_h: usize, rep_h: usize) -> usize {
    let pat = str_arg(pat_h);
    let text = str_arg(text_h);
    let rep = str_arg(rep_h);
    let out = match Regex::new(&pat) {
        Ok(re) => re.replace_all(&text, rep.as_str()).into_owned(),
        Err(_) => text,
    };
    new_str(out)
}
#[no_mangle]
pub extern "C" fn zeng_rt_regex_count(pat_h: usize, text_h: usize) -> f64 {
    let pat = str_arg(pat_h);
    let text = str_arg(text_h);
    Regex::new(&pat)
        .map(|re| re.find_iter(&text).count() as f64)
        .unwrap_or(0.0)
}

// ---- Pure-Rust RFC 6234 SHA-256, HMAC-SHA256, Base64, UUID v4 ----
const SHA256_K: [u32; 64] = [
    0x428a2f98,0x71374491,0xb5c0fbcf,0xe9b5dba5,0x3956c25b,0x59f111f1,0x923f82a4,0xab1c5ed5,
    0xd807aa98,0x12835b01,0x243185be,0x550c7dc3,0x72be5d74,0x80deb1fe,0x9bdc06a7,0xc19bf174,
    0xe49b69c1,0xefbe4786,0x0fc19dc6,0x240ca1cc,0x2de92c6f,0x4a7484aa,0x5cb0a9dc,0x76f988da,
    0x983e5152,0xa831c66d,0xb00327c8,0xbf597fc7,0xc6e00bf3,0xd5a79147,0x06ca6351,0x14292967,
    0x27b70a85,0x2e1b2138,0x4d2c6dfc,0x53380d13,0x650a7354,0x766a0abb,0x81c2c92e,0x92722c85,
    0xa2bfe8a1,0xa81a664b,0xc24b8b70,0xc76c51a3,0xd192e819,0xd6990624,0xf40e3585,0x106aa070,
    0x19a4c116,0x1e376c08,0x2748774c,0x34b0bcb5,0x391c0cb3,0x4ed8aa4a,0x5b9cca4f,0x682e6ff3,
    0x748f82ee,0x78a5636f,0x84c87814,0x8cc70208,0x90befffa,0xa4506ceb,0xbef9a3f7,0xc67178f2,
];

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667,0xbb67ae85,0x3c6ef372,0xa54ff53a,
        0x510e527f,0x9b05688c,0x1f83d9ab,0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i*4], chunk[i*4+1], chunk[i*4+2], chunk[i*4+3]]);
        }
        for i in 16..64 {
            let s0 = w[i-15].rotate_right(7) ^ w[i-15].rotate_right(18) ^ (w[i-15] >> 3);
            let s1 = w[i-2].rotate_right(17) ^ w[i-2].rotate_right(19) ^ (w[i-2] >> 10);
            w[i] = w[i-16].wrapping_add(s0).wrapping_add(w[i-7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a); h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c); h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e); h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g); h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, val) in h.iter().enumerate() {
        out[i*4..i*4+4].copy_from_slice(&val.to_be_bytes());
    }
    out
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0F) as usize] as char);
    }
    s
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let kh = sha256_bytes(key);
        k[..32].copy_from_slice(&kh);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Vec::with_capacity(64 + msg.len());
    let mut outer = Vec::with_capacity(64 + 32);
    for &b in &k {
        inner.push(b ^ 0x36);
        outer.push(b ^ 0x5c);
    }
    inner.extend_from_slice(msg);
    let ih = sha256_bytes(&inner);
    outer.extend_from_slice(&ih);
    sha256_bytes(&outer)
}

fn b64_encode(bytes: &[u8], url_safe: bool) -> String {
    const STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let tbl = if url_safe { URL } else { STD };
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(tbl[b0 >> 2] as char);
        out.push(tbl[((b0 & 3) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(tbl[((b1 & 15) << 2) | (b2 >> 6)] as char);
        } else if !url_safe {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(tbl[b2 & 63] as char);
        } else if !url_safe {
            out.push('=');
        }
    }
    out
}

fn b64_decode(s: &str) -> Vec<u8> {
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    };
    let clean: Vec<u8> = s.bytes().filter(|&b| val(b).is_some()).collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        if chunk.len() < 2 { break; }
        let v0 = val(chunk[0]).unwrap();
        let v1 = val(chunk[1]).unwrap();
        out.push((v0 << 2) | (v1 >> 4));
        if chunk.len() > 2 {
            let v2 = val(chunk[2]).unwrap();
            out.push((v1 << 4) | (v2 >> 2));
            if chunk.len() > 3 {
                let v3 = val(chunk[3]).unwrap();
                out.push((v2 << 6) | v3);
            }
        }
    }
    out
}

// ---- crypto.* ----
#[no_mangle] pub extern "C" fn zeng_rt_crypto_uuid() -> usize {
    let mut b = [0u8; 16];
    let r1 = rand_u64().to_le_bytes();
    let r2 = rand_u64().to_le_bytes();
    b[..8].copy_from_slice(&r1);
    b[8..].copy_from_slice(&r2);
    b[6] = (b[6] & 0x0F) | 0x40; // v4
    b[8] = (b[8] & 0x3F) | 0x80; // variant 1
    let h = to_hex(&b);
    new_str(format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32]))
}
#[no_mangle] pub extern "C" fn zeng_rt_crypto_sha256(h: usize) -> usize {
    new_str(to_hex(&sha256_bytes(str_arg(h).as_bytes())))
}
#[no_mangle] pub extern "C" fn zeng_rt_crypto_hmac(key_h: usize, msg_h: usize) -> usize {
    new_str(to_hex(&hmac_sha256(str_arg(key_h).as_bytes(), str_arg(msg_h).as_bytes())))
}
#[no_mangle] pub extern "C" fn zeng_rt_crypto_token(bytes_len: f64) -> usize {
    let n = bytes_len.clamp(4.0, 128.0) as usize;
    let mut buf = Vec::with_capacity(n);
    while buf.len() < n {
        buf.extend_from_slice(&rand_u64().to_le_bytes());
    }
    buf.truncate(n);
    new_str(to_hex(&buf))
}
#[no_mangle] pub extern "C" fn zeng_rt_crypto_b64_enc(h: usize) -> usize {
    new_str(b64_encode(str_arg(h).as_bytes(), false))
}
#[no_mangle] pub extern "C" fn zeng_rt_crypto_b64_dec(h: usize) -> usize {
    new_str(String::from_utf8_lossy(&b64_decode(&str_arg(h))).into_owned())
}

// ---- auth.* (Real HS256 JWT + salted SHA-256 password hash) ----
#[no_mangle] pub extern "C" fn zeng_rt_auth_sign(payload_json_h: usize, secret_h: usize) -> usize {
    let hdr = b64_encode(br#"{"alg":"HS256","typ":"JWT"}"#, true);
    let pay = b64_encode(str_arg(payload_json_h).as_bytes(), true);
    let signing = format!("{hdr}.{pay}");
    let sig = b64_encode(&hmac_sha256(str_arg(secret_h).as_bytes(), signing.as_bytes()), true);
    new_str(format!("{signing}.{sig}"))
}
#[no_mangle] pub extern "C" fn zeng_rt_auth_verify(token_h: usize, secret_h: usize) -> usize {
    let mut raw = str_arg(token_h);
    if let Some(stripped) = raw.strip_prefix("Bearer ").or_else(|| raw.strip_prefix("bearer ")) {
        raw = stripped.trim().to_string();
    }
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() != 3 {
        return new_str(String::new());
    }
    let signing = format!("{}.{}", parts[0], parts[1]);
    let expected = b64_encode(&hmac_sha256(str_arg(secret_h).as_bytes(), signing.as_bytes()), true);
    if expected != parts[2] {
        return new_str(String::new());
    }
    new_str(String::from_utf8_lossy(&b64_decode(parts[1])).into_owned())
}
#[no_mangle] pub extern "C" fn zeng_rt_auth_hash_pw(pw_h: usize) -> usize {
    let salt = to_hex(&rand_u64().to_le_bytes());
    let mut data = format!("{salt}:{}", str_arg(pw_h)).into_bytes();
    for _ in 0..1000 {
        data = sha256_bytes(&data).to_vec();
    }
    new_str(format!("{salt}${}", to_hex(&data)))
}
#[no_mangle] pub extern "C" fn zeng_rt_auth_verify_pw(pw_h: usize, stored_h: usize) -> f64 {
    let stored = str_arg(stored_h);
    let Some((salt, expected_hex)) = stored.split_once('$') else {
        return 0.0;
    };
    let mut data = format!("{salt}:{}", str_arg(pw_h)).into_bytes();
    for _ in 0..1000 {
        data = sha256_bytes(&data).to_vec();
    }
    if to_hex(&data) == expected_hex { 1.0 } else { 0.0 }
}

// ---- Native HTTP/1.1 client (http.get/post/put/delete) ----
#[no_mangle]
pub extern "C" fn zeng_rt_http_client_req(method_h: usize, url_h: usize, body_h: usize) -> usize {
    let method = str_arg(method_h).to_uppercase();
    let url = str_arg(url_h);
    let body = str_arg(body_h);
    if url.starts_with("https://") {
        return new_str(crate::stdlib_m5::http_request_impl(&method, &url, &body, ""));
    }
    let rest = if let Some(r) = url.strip_prefix("http://") {
        r
    } else {
        return new_str("Error: http.* supports http:// and https:// URLs".to_string());
    };
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(80)),
        None => (host_port, 80),
    };
    let mut stream = match TcpStream::connect((host, port)) {
        Ok(s) => s,
        Err(e) => return new_str(format!("Error: {e}")),
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let req = if body.is_empty() {
        format!("{method} {path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n")
    } else {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    if stream.write_all(req.as_bytes()).is_err() {
        return new_str("Error: write failed".to_string());
    }
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let out = match text.split_once("\r\n\r\n") {
        Some((_, b)) => b.to_string(),
        None => text.into_owned(),
    };
    new_str(out)
}

// ---- json.* ----
#[no_mangle] pub extern "C" fn zeng_rt_json_get(json_h: usize, path_h: usize) -> usize {
    new_str(crate::runtime::json_get_str(&str_arg(json_h), &str_arg(path_h)))
}
#[no_mangle] pub extern "C" fn zeng_rt_json_has(json_h: usize, path_h: usize) -> f64 {
    if crate::runtime::json_has_key(&str_arg(json_h), &str_arg(path_h)) { 1.0 } else { 0.0 }
}
#[no_mangle] pub extern "C" fn zeng_rt_json_valid(json_h: usize) -> f64 {
    if crate::runtime::json_is_valid(&str_arg(json_h)) { 1.0 } else { 0.0 }
}
#[no_mangle] pub extern "C" fn zeng_rt_json_pretty(json_h: usize) -> usize {
    let raw = str_arg(json_h);
    let mut out = String::new();
    let mut indent = 0usize;
    let mut in_str = false;
    let mut esc = false;
    for ch in raw.chars() {
        if in_str {
            out.push(ch);
            if esc { esc = false; }
            else if ch == '\\' { esc = true; }
            else if ch == '"' { in_str = false; }
            continue;
        }
        match ch {
            '"' => { in_str = true; out.push(ch); }
            '{' | '[' => {
                out.push(ch);
                indent += 1;
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
            }
            '}' | ']' => {
                indent = indent.saturating_sub(1);
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
                out.push(ch);
            }
            ',' => {
                out.push(ch);
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
            }
            ':' => { out.push_str(": "); }
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    new_str(out)
}

// ---- Exact UTC civil date/time helpers (Howard Hinnant algorithm) ----
fn civil_from_epoch_secs(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86400);
    let sod = secs.rem_euclid(86400) as u32;
    let hour = sod / 3600;
    let min = (sod % 3600) / 60;
    let sec = sod % 60;
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32, hour, min, sec)
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[no_mangle] pub extern "C" fn zeng_rt_time_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}
#[no_mangle] pub extern "C" fn zeng_rt_time_iso() -> usize {
    let (y, m, d, hh, mm, ss) = civil_from_epoch_secs(now_secs());
    new_str(format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z"))
}
#[no_mangle] pub extern "C" fn zeng_rt_time_year() -> f64 { civil_from_epoch_secs(now_secs()).0 as f64 }
#[no_mangle] pub extern "C" fn zeng_rt_time_month() -> f64 { civil_from_epoch_secs(now_secs()).1 as f64 }
#[no_mangle] pub extern "C" fn zeng_rt_time_day() -> f64 { civil_from_epoch_secs(now_secs()).2 as f64 }
#[no_mangle] pub extern "C" fn zeng_rt_time_hour() -> f64 { civil_from_epoch_secs(now_secs()).3 as f64 }
#[no_mangle] pub extern "C" fn zeng_rt_time_minute() -> f64 { civil_from_epoch_secs(now_secs()).4 as f64 }
#[no_mangle] pub extern "C" fn zeng_rt_time_second() -> f64 { civil_from_epoch_secs(now_secs()).5 as f64 }
#[no_mangle] pub extern "C" fn zeng_rt_time_format(fmt_h: usize) -> usize {
    let (y, m, d, hh, mm, ss) = civil_from_epoch_secs(now_secs());
    let out = str_arg(fmt_h)
        .replace("YYYY", &format!("{y:04}"))
        .replace("MM", &format!("{m:02}"))
        .replace("DD", &format!("{d:02}"))
        .replace("HH", &format!("{hh:02}"))
        .replace("mm", &format!("{mm:02}"))
        .replace("ss", &format!("{ss:02}"));
    new_str(out)
}

// ---- url.* ----
#[no_mangle] pub extern "C" fn zeng_rt_url_encode(h: usize) -> usize {
    let mut out = String::new();
    for b in str_arg(h).bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    new_str(out)
}
#[no_mangle] pub extern "C" fn zeng_rt_url_decode(h: usize) -> usize {
    new_str(crate::runtime::url_decode_pub(&str_arg(h)))
}

// ---- path.* ----
#[no_mangle] pub extern "C" fn zeng_rt_path_join(a_h: usize, b_h: usize) -> usize {
    let p = Path::new(&str_arg(a_h)).join(str_arg(b_h));
    new_str(p.to_string_lossy().replace('\\', "/"))
}
#[no_mangle] pub extern "C" fn zeng_rt_path_ext(h: usize) -> usize {
    let e = Path::new(&str_arg(h))
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    new_str(e)
}
#[no_mangle] pub extern "C" fn zeng_rt_path_name(h: usize) -> usize {
    let n = Path::new(&str_arg(h))
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    new_str(n)
}
#[no_mangle] pub extern "C" fn zeng_rt_path_dir(h: usize) -> usize {
    let d = Path::new(&str_arg(h))
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    new_str(d)
}

// ---- log.* (structured timestamped logger) ----
fn log_emit(level: &str, msg_h: usize) -> f64 {
    let (y, m, d, hh, mm, ss) = civil_from_epoch_secs(now_secs());
    let msg = str_arg(msg_h);
    println!("[{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}] [{level}] {msg}");
    1.0
}
#[no_mangle] pub extern "C" fn zeng_rt_log_info(msg_h: usize) -> f64 { log_emit("INFO", msg_h) }
#[no_mangle] pub extern "C" fn zeng_rt_log_warn(msg_h: usize) -> f64 { log_emit("WARN", msg_h) }
#[no_mangle] pub extern "C" fn zeng_rt_log_error(msg_h: usize) -> f64 { log_emit("ERROR", msg_h) }

// ---- v0.11.0 Math, Stat, Calc, Vec, Sys, FS ----
fn erf_approx(x: f64) -> f64 {
    // Abramowitz & Stegun formula 7.1.26 (|error| < 1.5e-7)
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-ax * ax).exp();
    sign * y
}

#[no_mangle]
pub extern "C" fn zeng_rt_math_norm_pdf(x: f64, mu: f64, sigma: f64) -> f64 {
    if sigma <= 0.0 {
        return 0.0;
    }
    let z = (x - mu) / sigma;
    (-0.5 * z * z).exp() / (sigma * (2.0 * std::f64::consts::PI).sqrt())
}

#[no_mangle]
pub extern "C" fn zeng_rt_math_norm_cdf(x: f64, mu: f64, sigma: f64) -> f64 {
    if sigma <= 0.0 {
        return if x >= mu { 1.0 } else { 0.0 };
    }
    0.5 * (1.0 + erf_approx((x - mu) / (sigma * std::f64::consts::SQRT_2)))
}

#[no_mangle]
pub extern "C" fn zeng_rt_stat_cov(xs_h: usize, ys_h: usize) -> f64 {
    if xs_h == 0 || ys_h == 0 {
        return 0.0;
    }
    let xs = unsafe { &*(xs_h as *const Vec<f64>) };
    let ys = unsafe { &*(ys_h as *const Vec<f64>) };
    let n = xs.len().min(ys.len());
    if n == 0 {
        return 0.0;
    }
    let mx = xs[..n].iter().sum::<f64>() / n as f64;
    let my = ys[..n].iter().sum::<f64>() / n as f64;
    xs[..n]
        .iter()
        .zip(ys[..n].iter())
        .map(|(x, y)| (x - mx) * (y - my))
        .sum::<f64>()
        / n as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_stat_corr(xs_h: usize, ys_h: usize) -> f64 {
    if xs_h == 0 || ys_h == 0 {
        return 0.0;
    }
    let xs = unsafe { &*(xs_h as *const Vec<f64>) };
    let ys = unsafe { &*(ys_h as *const Vec<f64>) };
    let n = xs.len().min(ys.len());
    if n == 0 {
        return 0.0;
    }
    let mx = xs[..n].iter().sum::<f64>() / n as f64;
    let my = ys[..n].iter().sum::<f64>() / n as f64;
    let mut num = 0.0;
    let mut dx2 = 0.0;
    let mut dy2 = 0.0;
    for i in 0..n {
        let dx = xs[i] - mx;
        let dy = ys[i] - my;
        num += dx * dy;
        dx2 += dx * dx;
        dy2 += dy * dy;
    }
    let denom = (dx2 * dy2).sqrt();
    if denom <= 1e-15 { 0.0 } else { num / denom }
}

#[no_mangle]
pub extern "C" fn zeng_rt_stat_linreg_slope(xs_h: usize, ys_h: usize) -> f64 {
    if xs_h == 0 || ys_h == 0 {
        return 0.0;
    }
    let xs = unsafe { &*(xs_h as *const Vec<f64>) };
    let ys = unsafe { &*(ys_h as *const Vec<f64>) };
    let n = xs.len().min(ys.len());
    if n == 0 {
        return 0.0;
    }
    let mx = xs[..n].iter().sum::<f64>() / n as f64;
    let my = ys[..n].iter().sum::<f64>() / n as f64;
    let mut num = 0.0;
    let mut den = 0.0;
    for i in 0..n {
        let dx = xs[i] - mx;
        num += dx * (ys[i] - my);
        den += dx * dx;
    }
    if den.abs() <= 1e-15 { 0.0 } else { num / den }
}

#[no_mangle]
pub extern "C" fn zeng_rt_stat_linreg_intercept(xs_h: usize, ys_h: usize) -> f64 {
    if xs_h == 0 || ys_h == 0 {
        return 0.0;
    }
    let xs = unsafe { &*(xs_h as *const Vec<f64>) };
    let ys = unsafe { &*(ys_h as *const Vec<f64>) };
    let n = xs.len().min(ys.len());
    if n == 0 {
        return 0.0;
    }
    let mx = xs[..n].iter().sum::<f64>() / n as f64;
    let my = ys[..n].iter().sum::<f64>() / n as f64;
    my - zeng_rt_stat_linreg_slope(xs_h, ys_h) * mx
}

#[no_mangle]
pub extern "C" fn zeng_rt_stat_zscore(xs_h: usize, val: f64) -> f64 {
    if xs_h == 0 {
        return 0.0;
    }
    let xs = unsafe { &*(xs_h as *const Vec<f64>) };
    if xs.is_empty() {
        return 0.0;
    }
    let m = xs.iter().sum::<f64>() / xs.len() as f64;
    let v = xs.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / xs.len() as f64;
    let s = v.sqrt();
    if s <= 1e-15 { 0.0 } else { (val - m) / s }
}

#[no_mangle]
pub extern "C" fn zeng_rt_stat_rms(xs_h: usize) -> f64 {
    if xs_h == 0 {
        return 0.0;
    }
    let xs = unsafe { &*(xs_h as *const Vec<f64>) };
    if xs.is_empty() {
        return 0.0;
    }
    (xs.iter().map(|x| x * x).sum::<f64>() / xs.len() as f64).sqrt()
}

#[no_mangle]
pub extern "C" fn zeng_rt_calc_simpson(fn_ptr: usize, a: f64, b: f64, n: f64) -> f64 {
    if fn_ptr == 0 {
        return 0.0;
    }
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    let mut steps = if n <= 0.0 { 100usize } else { (n.round() as usize).max(2) };
    if steps % 2 != 0 {
        steps += 1;
    }
    let h = (b - a) / steps as f64;
    let mut sum = f(a) + f(b);
    for i in 1..steps {
        let x = a + i as f64 * h;
        sum += if i % 2 == 0 { 2.0 } else { 4.0 } * f(x);
    }
    sum * h / 3.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_calc_bisect(fn_ptr: usize, a: f64, b: f64) -> f64 {
    if fn_ptr == 0 {
        return f64::NAN;
    }
    let f: extern "C" fn(f64) -> f64 = unsafe { std::mem::transmute(fn_ptr) };
    let mut lo = a;
    let mut hi = b;
    let mut flo = f(lo);
    let fhi = f(hi);
    if flo.abs() <= 1e-12 {
        return lo;
    }
    if fhi.abs() <= 1e-12 {
        return hi;
    }
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        let fmid = f(mid);
        if fmid.abs() <= 1e-12 || (hi - lo).abs() <= 1e-12 {
            return mid;
        }
        if (flo < 0.0 && fmid < 0.0) || (flo > 0.0 && fmid > 0.0) {
            lo = mid;
            flo = fmid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

#[no_mangle] pub extern "C" fn zeng_rt_vec_len2(x: f64, y: f64) -> f64 { (x * x + y * y).sqrt() }
#[no_mangle] pub extern "C" fn zeng_rt_vec_len3(x: f64, y: f64, z: f64) -> f64 { (x * x + y * y + z * z).sqrt() }
#[no_mangle] pub extern "C" fn zeng_rt_vec_dot2(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 { x1 * x2 + y1 * y2 }
#[no_mangle] pub extern "C" fn zeng_rt_vec_dot3(x1: f64, y1: f64, z1: f64, x2: f64, y2: f64, z2: f64) -> f64 { x1 * x2 + y1 * y2 + z1 * z2 }
#[no_mangle] pub extern "C" fn zeng_rt_vec_dist2(x1: f64, y1: f64, x2: f64, y2: f64) -> f64 { ((x2 - x1).powi(2) + (y2 - y1).powi(2)).sqrt() }
#[no_mangle] pub extern "C" fn zeng_rt_vec_dist3(x1: f64, y1: f64, z1: f64, x2: f64, y2: f64, z2: f64) -> f64 { ((x2 - x1).powi(2) + (y2 - y1).powi(2) + (z2 - z1).powi(2)).sqrt() }
#[no_mangle] pub extern "C" fn zeng_rt_vec_angle2(x: f64, y: f64) -> f64 { y.atan2(x) }

#[no_mangle]
pub extern "C" fn zeng_rt_sys_exec(cmd_h: usize) -> usize {
    let cmd = str_arg(cmd_h);
    if cmd.trim().is_empty() {
        return new_str(String::new());
    }
    let out = if cfg!(windows) {
        std::process::Command::new("cmd")
            .args(["/C", &cmd])
            .output()
    } else {
        std::process::Command::new("sh")
            .args(["-c", &cmd])
            .output()
    };
    match out {
        Ok(o) => new_str(String::from_utf8_lossy(&o.stdout).trim_end().to_string()),
        Err(_) => new_str(String::new()),
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_sys_argc() -> f64 {
    std::env::args().count() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_sys_arg(idx: f64) -> usize {
    if idx < 0.0 || idx.is_nan() {
        return new_str(String::new());
    }
    let i = idx as usize;
    let s = std::env::args().nth(i).unwrap_or_default();
    new_str(s)
}

#[no_mangle]
pub extern "C" fn zeng_rt_sys_exec_code(cmd_h: usize) -> f64 {
    let cmd = str_arg(cmd_h);
    if cmd.trim().is_empty() {
        return -1.0;
    }
    let status = if cfg!(windows) {
        std::process::Command::new("cmd")
            .args(["/C", &cmd])
            .status()
    } else {
        std::process::Command::new("sh")
            .args(["-c", &cmd])
            .status()
    };
    match status {
        Ok(s) => s.code().unwrap_or(-1) as f64,
        Err(_) => -1.0,
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_fs_list_dir(dir_h: usize) -> usize {
    let dir = str_arg(dir_h);
    let target = if dir.trim().is_empty() { "." } else { dir.trim() };
    let mut names = Vec::new();
    if let Ok(entries) = std::fs::read_dir(target) {
        for e in entries.flatten() {
            names.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    crate::arc::arc_register_str_list(names)
}

// ---- M2 Closure-capturing list higher-order ops ----
#[no_mangle]
pub extern "C" fn zeng_rt_list_map_cl(h: usize, cl_h: usize) -> usize {
    if h == 0 || cl_h == 0 {
        return crate::arc::arc_register_num_list(Vec::new());
    }
    let fp = crate::runtime::zeng_rt_closure_fn(cl_h);
    if fp == 0 {
        return crate::arc::arc_register_num_list(Vec::new());
    }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(usize, f64) -> f64 = unsafe { std::mem::transmute(fp) };
    let out: Vec<f64> = l.iter().map(|&x| f(cl_h, x)).collect();
    crate::arc::arc_register_num_list(out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_filter_cl(h: usize, cl_h: usize) -> usize {
    if h == 0 || cl_h == 0 {
        return crate::arc::arc_register_num_list(Vec::new());
    }
    let fp = crate::runtime::zeng_rt_closure_fn(cl_h);
    if fp == 0 {
        return crate::arc::arc_register_num_list(Vec::new());
    }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(usize, f64) -> f64 = unsafe { std::mem::transmute(fp) };
    let out: Vec<f64> = l.iter().copied().filter(|&x| f(cl_h, x) != 0.0).collect();
    crate::arc::arc_register_num_list(out)
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_reduce_cl(h: usize, cl_h: usize, init: f64) -> f64 {
    if h == 0 || cl_h == 0 {
        return init;
    }
    let fp = crate::runtime::zeng_rt_closure_fn(cl_h);
    if fp == 0 {
        return init;
    }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(usize, f64, f64) -> f64 = unsafe { std::mem::transmute(fp) };
    let mut acc = init;
    for &x in l {
        acc = f(cl_h, acc, x);
    }
    acc
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_find_cl(h: usize, cl_h: usize) -> f64 {
    if h == 0 || cl_h == 0 {
        return crate::runtime::zeng_rt_null_f64();
    }
    let fp = crate::runtime::zeng_rt_closure_fn(cl_h);
    if fp == 0 {
        return crate::runtime::zeng_rt_null_f64();
    }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(usize, f64) -> f64 = unsafe { std::mem::transmute(fp) };
    for &x in l {
        if f(cl_h, x) != 0.0 {
            return x;
        }
    }
    crate::runtime::zeng_rt_null_f64()
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_some_cl(h: usize, cl_h: usize) -> f64 {
    if h == 0 || cl_h == 0 {
        return 0.0;
    }
    let fp = crate::runtime::zeng_rt_closure_fn(cl_h);
    if fp == 0 {
        return 0.0;
    }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(usize, f64) -> f64 = unsafe { std::mem::transmute(fp) };
    if l.iter().any(|&x| f(cl_h, x) != 0.0) { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_list_every_cl(h: usize, cl_h: usize) -> f64 {
    if h == 0 || cl_h == 0 {
        return 1.0;
    }
    let fp = crate::runtime::zeng_rt_closure_fn(cl_h);
    if fp == 0 {
        return 1.0;
    }
    let l = unsafe { &*(h as *const Vec<f64>) };
    let f: extern "C" fn(usize, f64) -> f64 = unsafe { std::mem::transmute(fp) };
    if l.iter().all(|&x| f(cl_h, x) != 0.0) { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod sort_tests {
    use super::sort_f64_slice;

    fn assert_matches_total_cmp(input: Vec<f64>) {
        let mut expected = input.clone();
        expected.sort_unstable_by(f64::total_cmp);
        let mut actual = input;
        sort_f64_slice(&mut actual);
        assert_eq!(actual.len(), expected.len());
        for (i, (a, e)) in actual.iter().zip(expected.iter()).enumerate() {
            assert_eq!(
                a.to_bits(),
                e.to_bits(),
                "mismatch at index {i}: actual={a:?} ({:#x}) expected={e:?} ({:#x})",
                a.to_bits(),
                e.to_bits()
            );
        }
    }

    #[test]
    fn sort_edge_cases_small() {
        assert_matches_total_cmp(vec![]);
        assert_matches_total_cmp(vec![42.0]);
        assert_matches_total_cmp(vec![7.0, 7.0, 7.0]);
        assert_matches_total_cmp(vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_matches_total_cmp(vec![5.0, 4.0, 3.0, 2.0, 1.0]);
        assert_matches_total_cmp(vec![
            f64::NAN,
            f64::INFINITY,
            1.5,
            0.0,
            -0.0,
            -1.5,
            f64::NEG_INFINITY,
            -f64::NAN,
        ]);
    }

    #[test]
    fn sort_radix_large_and_specials() {
        // Already sorted (>= 2048)
        let sorted: Vec<f64> = (0..3000).map(|i| i as f64).collect();
        assert_matches_total_cmp(sorted);
        // All equal (>= 2048)
        assert_matches_total_cmp(vec![123.456; 3000]);
        // Pseudo-random full-range floats with negatives, subnormals, infinities, NaNs
        let mut s: i64 = 42;
        let mut data: Vec<f64> = (0..10_000)
            .map(|i| {
                s = (s.wrapping_mul(1664525).wrapping_add(1013904223)) % 2147483647;
                if i % 997 == 0 {
                    f64::NAN
                } else if i % 991 == 0 {
                    -f64::NAN
                } else if i % 503 == 0 {
                    f64::INFINITY
                } else if i % 509 == 0 {
                    f64::NEG_INFINITY
                } else if i % 251 == 0 {
                    -0.0
                } else if i % 257 == 0 {
                    0.0
                } else {
                    (s as f64) / 137.0 - 7_837_531.5
                }
            })
            .collect();
        let copy = data.clone();
        assert_matches_total_cmp(copy);
        // Re-check reverse order (triggers all passes)
        data.sort_unstable_by(|a, b| b.total_cmp(a));
        assert_matches_total_cmp(data);
    }

    #[test]
    fn sort_radix_odd_and_even_pass_counts() {
        // Values differing only in 1 byte (odd passes = 1)
        let mut s: u64 = 1;
        let one_byte: Vec<f64> = (0..4096)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
                ((s >> 56) as u8) as f64
            })
            .collect();
        assert_matches_total_cmp(one_byte);

        // Values differing in 2 bytes (even passes = 2)
        let two_bytes: Vec<f64> = (0..4096)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
                f64::from_bits(0x4000_0000_0000_0000 | ((s >> 48) & 0xFFFF))
            })
            .collect();
        assert_matches_total_cmp(two_bytes);
    }
}
