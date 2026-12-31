use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default, Clone, Debug)]
pub struct SharedWinState {
    pub nums: HashMap<String, f64>,
    pub texts: HashMap<String, String>,
    pub bools: HashMap<String, bool>,
    pub lists: HashMap<String, Vec<f64>>,
    pub str_lists: HashMap<String, Vec<String>>,
}

#[derive(Clone, Debug)]
pub enum WinProgress {
    Const(f64),
    Var(String),
}

#[derive(Clone, Debug)]
pub enum WinWidget {
    Theme(String),
    Heading(String),
    Label(String),
    Badge(String),
    Code(String),
    Spacer(f64),
    Input {
        placeholder: String,
        bind: String,
    },
    Textarea {
        placeholder: String,
        bind: String,
    },
    Checkbox {
        label: String,
        bind: String,
    },
    Select {
        label: String,
        options: Vec<String>,
        bind: String,
    },
    Radio {
        label: String,
        value: String,
        bind: String,
    },
    Slider {
        label: String,
        min: f64,
        max: f64,
        bind: String,
    },
    Progress(WinProgress),
    Chart {
        title: String,
        data: String,
    },
    Separator,
    Row(Vec<WinWidget>),
    Col(Vec<WinWidget>),
    Card {
        title: String,
        children: Vec<WinWidget>,
    },
    Scroll {
        height: f64,
        children: Vec<WinWidget>,
    },
    Tabs {
        bind: String,
        tabs: Vec<(String, Vec<WinWidget>)>,
    },
    If {
        var: String,
        eq: Option<String>,
        then_widgets: Vec<WinWidget>,
        else_widgets: Vec<WinWidget>,
    },
    Button {
        label: String,
    },
    MenuBar(Vec<(String, Vec<WinWidget>)>),
    ContextMenu {
        label: String,
        items: Vec<WinWidget>,
    },
    For {
        var: String,
        list: String,
        body: Vec<WinWidget>,
    },
    Table {
        headers: Vec<String>,
        rows_var: String,
        height: f64,
    },
    Canvas {
        width: f64,
        height: f64,
        cmds_var: String,
    },
    Shortcut {
        key: String,
    },
}

#[derive(Clone, Debug)]
pub struct WinSpec {
    pub title: String,
    pub width: f64,
    pub height: f64,
    pub widgets: Vec<WinWidget>,
    pub init_state: SharedWinState,
}

// ---- Minimal length-prefixed binary codec for WinSpec (zero external deps) ----
fn enc_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn enc_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn enc_bool(out: &mut Vec<u8>, v: bool) {
    out.push(if v { 1 } else { 0 });
}
fn enc_str(out: &mut Vec<u8>, s: &str) {
    enc_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}
fn enc_opt_str(out: &mut Vec<u8>, s: &Option<String>) {
    match s {
        Some(v) => {
            out.push(1);
            enc_str(out, v);
        }
        None => out.push(0),
    }
}
fn enc_widgets(out: &mut Vec<u8>, ws: &[WinWidget]) {
    enc_u32(out, ws.len() as u32);
    for w in ws {
        match w {
            WinWidget::Theme(s) => { out.push(1); enc_str(out, s); }
            WinWidget::Heading(s) => { out.push(2); enc_str(out, s); }
            WinWidget::Label(s) => { out.push(3); enc_str(out, s); }
            WinWidget::Badge(s) => { out.push(4); enc_str(out, s); }
            WinWidget::Code(s) => { out.push(5); enc_str(out, s); }
            WinWidget::Spacer(h) => { out.push(6); enc_f64(out, *h); }
            WinWidget::Input { placeholder, bind } => { out.push(7); enc_str(out, placeholder); enc_str(out, bind); }
            WinWidget::Textarea { placeholder, bind } => { out.push(8); enc_str(out, placeholder); enc_str(out, bind); }
            WinWidget::Checkbox { label, bind } => { out.push(9); enc_str(out, label); enc_str(out, bind); }
            WinWidget::Select { label, options, bind } => {
                out.push(10);
                enc_str(out, label);
                enc_u32(out, options.len() as u32);
                for o in options { enc_str(out, o); }
                enc_str(out, bind);
            }
            WinWidget::Radio { label, value, bind } => { out.push(11); enc_str(out, label); enc_str(out, value); enc_str(out, bind); }
            WinWidget::Slider { label, min, max, bind } => { out.push(12); enc_str(out, label); enc_f64(out, *min); enc_f64(out, *max); enc_str(out, bind); }
            WinWidget::Progress(p) => {
                out.push(13);
                match p {
                    WinProgress::Const(v) => { out.push(0); enc_f64(out, *v); }
                    WinProgress::Var(n) => { out.push(1); enc_str(out, n); }
                }
            }
            WinWidget::Chart { title, data } => { out.push(14); enc_str(out, title); enc_str(out, data); }
            WinWidget::Separator => { out.push(15); }
            WinWidget::Row(inner) => { out.push(16); enc_widgets(out, inner); }
            WinWidget::Col(inner) => { out.push(17); enc_widgets(out, inner); }
            WinWidget::Card { title, children } => { out.push(18); enc_str(out, title); enc_widgets(out, children); }
            WinWidget::Scroll { height, children } => { out.push(19); enc_f64(out, *height); enc_widgets(out, children); }
            WinWidget::Tabs { bind, tabs } => {
                out.push(20);
                enc_str(out, bind);
                enc_u32(out, tabs.len() as u32);
                for (tname, children) in tabs {
                    enc_str(out, tname);
                    enc_widgets(out, children);
                }
            }
            WinWidget::If { var, eq, then_widgets, else_widgets } => {
                out.push(21);
                enc_str(out, var);
                enc_opt_str(out, eq);
                enc_widgets(out, then_widgets);
                enc_widgets(out, else_widgets);
            }
            WinWidget::Button { label } => { out.push(22); enc_str(out, label); }
            WinWidget::MenuBar(menus) => {
                out.push(23);
                enc_u32(out, menus.len() as u32);
                for (mtitle, items) in menus {
                    enc_str(out, mtitle);
                    enc_widgets(out, items);
                }
            }
            WinWidget::ContextMenu { label, items } => {
                out.push(24);
                enc_str(out, label);
                enc_widgets(out, items);
            }
            WinWidget::For { var, list, body } => {
                out.push(25);
                enc_str(out, var);
                enc_str(out, list);
                enc_widgets(out, body);
            }
            WinWidget::Table { headers, rows_var, height } => {
                out.push(26);
                enc_u32(out, headers.len() as u32);
                for h in headers { enc_str(out, h); }
                enc_str(out, rows_var);
                enc_f64(out, *height);
            }
            WinWidget::Canvas { width, height, cmds_var } => {
                out.push(27);
                enc_f64(out, *width);
                enc_f64(out, *height);
                enc_str(out, cmds_var);
            }
            WinWidget::Shortcut { key } => {
                out.push(28);
                enc_str(out, key);
            }
        }
    }
}

struct Dec<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> Dec<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.pos + n > self.buf.len() {
            return None;
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> { Some(self.take(1)?[0]) }
    fn bool(&mut self) -> Option<bool> { Some(self.u8()? != 0) }
    fn u32(&mut self) -> Option<u32> { Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?)) }
    fn f64(&mut self) -> Option<f64> { Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?)) }
    fn str(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        std::str::from_utf8(self.take(len)?).ok().map(|s| s.to_string())
    }
    fn opt_str(&mut self) -> Option<Option<String>> {
        if self.bool()? { Some(Some(self.str()?)) } else { Some(None) }
    }
    fn widgets(&mut self) -> Option<Vec<WinWidget>> {
        let count = self.u32()? as usize;
        let mut out = Vec::with_capacity(count.min(1024));
        for _ in 0..count {
            let tag = self.u8()?;
            let w = match tag {
                1 => WinWidget::Theme(self.str()?),
                2 => WinWidget::Heading(self.str()?),
                3 => WinWidget::Label(self.str()?),
                4 => WinWidget::Badge(self.str()?),
                5 => WinWidget::Code(self.str()?),
                6 => WinWidget::Spacer(self.f64()?),
                7 => WinWidget::Input { placeholder: self.str()?, bind: self.str()? },
                8 => WinWidget::Textarea { placeholder: self.str()?, bind: self.str()? },
                9 => WinWidget::Checkbox { label: self.str()?, bind: self.str()? },
                10 => {
                    let label = self.str()?;
                    let n = self.u32()? as usize;
                    let mut options = Vec::with_capacity(n.min(1024));
                    for _ in 0..n { options.push(self.str()?); }
                    let bind = self.str()?;
                    WinWidget::Select { label, options, bind }
                }
                11 => WinWidget::Radio { label: self.str()?, value: self.str()?, bind: self.str()? },
                12 => WinWidget::Slider { label: self.str()?, min: self.f64()?, max: self.f64()?, bind: self.str()? },
                13 => {
                    let p = if self.u8()? == 0 {
                        WinProgress::Const(self.f64()?)
                    } else {
                        WinProgress::Var(self.str()?)
                    };
                    WinWidget::Progress(p)
                }
                14 => WinWidget::Chart { title: self.str()?, data: self.str()? },
                15 => WinWidget::Separator,
                16 => WinWidget::Row(self.widgets()?),
                17 => WinWidget::Col(self.widgets()?),
                18 => WinWidget::Card { title: self.str()?, children: self.widgets()? },
                19 => WinWidget::Scroll { height: self.f64()?, children: self.widgets()? },
                20 => {
                    let bind = self.str()?;
                    let n = self.u32()? as usize;
                    let mut tabs = Vec::with_capacity(n.min(256));
                    for _ in 0..n {
                        tabs.push((self.str()?, self.widgets()?));
                    }
                    WinWidget::Tabs { bind, tabs }
                }
                21 => WinWidget::If {
                    var: self.str()?,
                    eq: self.opt_str()?,
                    then_widgets: self.widgets()?,
                    else_widgets: self.widgets()?,
                },
                22 => WinWidget::Button { label: self.str()? },
                23 => {
                    let n = self.u32()? as usize;
                    let mut menus = Vec::with_capacity(n.min(64));
                    for _ in 0..n {
                        menus.push((self.str()?, self.widgets()?));
                    }
                    WinWidget::MenuBar(menus)
                }
                24 => WinWidget::ContextMenu { label: self.str()?, items: self.widgets()? },
                25 => WinWidget::For { var: self.str()?, list: self.str()?, body: self.widgets()? },
                26 => {
                    let n = self.u32()? as usize;
                    let mut headers = Vec::with_capacity(n.min(128));
                    for _ in 0..n { headers.push(self.str()?); }
                    let rows_var = self.str()?;
                    let height = self.f64()?;
                    WinWidget::Table { headers, rows_var, height }
                }
                27 => WinWidget::Canvas { width: self.f64()?, height: self.f64()?, cmds_var: self.str()? },
                28 => WinWidget::Shortcut { key: self.str()? },
                _ => return None,
            };
            out.push(w);
        }
        Some(out)
    }
}

impl WinSpec {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"ZWIN");
        enc_u32(&mut out, 2);
        enc_str(&mut out, &self.title);
        enc_f64(&mut out, self.width);
        enc_f64(&mut out, self.height);
        enc_widgets(&mut out, &self.widgets);
        // init_state
        enc_u32(&mut out, self.init_state.nums.len() as u32);
        for (k, v) in &self.init_state.nums { enc_str(&mut out, k); enc_f64(&mut out, *v); }
        enc_u32(&mut out, self.init_state.texts.len() as u32);
        for (k, v) in &self.init_state.texts { enc_str(&mut out, k); enc_str(&mut out, v); }
        enc_u32(&mut out, self.init_state.bools.len() as u32);
        for (k, v) in &self.init_state.bools { enc_str(&mut out, k); enc_bool(&mut out, *v); }
        enc_u32(&mut out, self.init_state.lists.len() as u32);
        for (k, vs) in &self.init_state.lists {
            enc_str(&mut out, k);
            enc_u32(&mut out, vs.len() as u32);
            for v in vs { enc_f64(&mut out, *v); }
        }
        enc_u32(&mut out, self.init_state.str_lists.len() as u32);
        for (k, vs) in &self.init_state.str_lists {
            enc_str(&mut out, k);
            enc_u32(&mut out, vs.len() as u32);
            for v in vs { enc_str(&mut out, v); }
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut d = Dec { buf: bytes, pos: 0 };
        if d.take(4)? != b"ZWIN" { return None; }
        let ver = d.u32()?;
        let title = d.str()?;
        let width = d.f64()?;
        let height = d.f64()?;
        let widgets = d.widgets()?;
        let mut init_state = SharedWinState::default();
        let n_nums = d.u32()? as usize;
        for _ in 0..n_nums { init_state.nums.insert(d.str()?, d.f64()?); }
        let n_texts = d.u32()? as usize;
        for _ in 0..n_texts { init_state.texts.insert(d.str()?, d.str()?); }
        let n_bools = d.u32()? as usize;
        for _ in 0..n_bools { init_state.bools.insert(d.str()?, d.bool()?); }
        let n_lists = d.u32()? as usize;
        for _ in 0..n_lists {
            let k = d.str()?;
            let len = d.u32()? as usize;
            let mut vs = Vec::with_capacity(len.min(65536));
            for _ in 0..len { vs.push(d.f64()?); }
            init_state.lists.insert(k, vs);
        }
        if ver >= 2 {
            let n_slists = d.u32()? as usize;
            for _ in 0..n_slists {
                let k = d.str()?;
                let len = d.u32()? as usize;
                let mut vs = Vec::with_capacity(len.min(65536));
                for _ in 0..len { vs.push(d.str()?); }
                init_state.str_lists.insert(k, vs);
            }
        }
        Some(Self { title, width, height, widgets, init_state })
    }
}

/// Global bridge so Cranelift JIT/AOT callbacks and the eframe UI thread share live state.
static ACTIVE_WIN: Mutex<Option<Arc<Mutex<SharedWinState>>>> = Mutex::new(None);
static REGISTERED_CBS: Mutex<Option<HashMap<usize, extern "C" fn()>>> = Mutex::new(None);
static TEST_WIN_HEADLESS: Mutex<bool> = Mutex::new(false);

pub fn set_headless_mode(headless: bool) {
    if let Ok(mut g) = TEST_WIN_HEADLESS.lock() {
        *g = headless;
    }
}

fn is_headless() -> bool {
    (std::env::var("BRAITER_HEADLESS").or_else(|_| std::env::var("ZHENG_HEADLESS")).as_deref() == Ok("1"))
        || TEST_WIN_HEADLESS.lock().map(|g| *g).unwrap_or(false)
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_clear_cbs() {
    if let Ok(mut g) = REGISTERED_CBS.lock() {
        *g = Some(HashMap::new());
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_register_cb(id: u64, fn_ptr: usize) {
    if fn_ptr == 0 {
        return;
    }
    let f: extern "C" fn() = unsafe { std::mem::transmute(fn_ptr) };
    if let Ok(mut g) = REGISTERED_CBS.lock() {
        g.get_or_insert_with(HashMap::new).insert(id as usize, f);
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_launch_spec(spec_ptr: *const u8, spec_len: usize) -> i32 {
    if spec_ptr.is_null() || spec_len == 0 {
        eprintln!("Invalid window spec pointer");
        return 1;
    }
    let bytes = unsafe { std::slice::from_raw_parts(spec_ptr, spec_len) };
    let Some(spec) = WinSpec::decode(bytes) else {
        eprintln!("Failed to decode window spec");
        return 1;
    };
    let callbacks = REGISTERED_CBS
        .lock()
        .ok()
        .and_then(|mut g| g.take())
        .unwrap_or_default();
    match run_window_app(
        &spec.title,
        spec.width,
        spec.height,
        &spec.widgets,
        spec.init_state,
        callbacks,
    ) {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_reset() {
    let state = Arc::new(Mutex::new(SharedWinState::default()));
    if let Ok(mut g) = ACTIVE_WIN.lock() {
        *g = Some(state);
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_set_num(key_h: usize, val: f64) {
    if key_h == 0 {
        return;
    }
    let k = unsafe { (*(key_h as *const String)).clone() };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(mut s) = state.lock() {
            s.nums.insert(k.clone(), val);
            if let Some(b) = s.bools.get_mut(&k) {
                *b = val != 0.0;
            }
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_get_num(key_h: usize) -> f64 {
    if key_h == 0 {
        return 0.0;
    }
    let k = unsafe { (*(key_h as *const String)).as_str() };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(s) = state.lock() {
            return s.nums.get(k).copied().unwrap_or(0.0);
        }
    }
    0.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_set_bool(key_h: usize, val: f64) {
    if key_h == 0 {
        return;
    }
    let k = unsafe { (*(key_h as *const String)).clone() };
    let b = val != 0.0;
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(mut s) = state.lock() {
            s.bools.insert(k.clone(), b);
            s.nums.insert(k, if b { 1.0 } else { 0.0 });
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_get_bool(key_h: usize) -> f64 {
    if key_h == 0 {
        return 0.0;
    }
    let k = unsafe { (*(key_h as *const String)).as_str() };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(s) = state.lock() {
            return if s.bools.get(k).copied().unwrap_or(false) {
                1.0
            } else {
                0.0
            };
        }
    }
    0.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_list_push(key_h: usize, val: f64) {
    if key_h == 0 {
        return;
    }
    let k = unsafe { (*(key_h as *const String)).clone() };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(mut s) = state.lock() {
            s.lists.entry(k).or_default().push(val);
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_list_clear(key_h: usize) {
    if key_h == 0 {
        return;
    }
    let k = unsafe { (*(key_h as *const String)).clone() };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(mut s) = state.lock() {
            s.lists.entry(k).or_default().clear();
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_list_len(key_h: usize) -> f64 {
    if key_h == 0 {
        return 0.0;
    }
    let k = unsafe { (*(key_h as *const String)).as_str() };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(s) = state.lock() {
            return s.lists.get(k).map(|v| v.len() as f64).unwrap_or(0.0);
        }
    }
    0.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_set_slist(key_h: usize, slist_h: usize) {
    if key_h == 0 {
        return;
    }
    let k = unsafe { (*(key_h as *const String)).clone() };
    let vals = if slist_h == 0 {
        Vec::new()
    } else {
        unsafe { (*(slist_h as *const Vec<String>)).clone() }
    };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(mut s) = state.lock() {
            s.str_lists.insert(k, vals);
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_slist_push(key_h: usize, val_h: usize) {
    if key_h == 0 {
        return;
    }
    let k = unsafe { (*(key_h as *const String)).clone() };
    let v = if val_h == 0 {
        String::new()
    } else {
        unsafe { (*(val_h as *const String)).clone() }
    };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(mut s) = state.lock() {
            s.str_lists.entry(k).or_default().push(v);
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_slist_clear(key_h: usize) {
    if key_h == 0 {
        return;
    }
    let k = unsafe { (*(key_h as *const String)).clone() };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(mut s) = state.lock() {
            s.str_lists.entry(k).or_default().clear();
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_slist_len(key_h: usize) -> f64 {
    if key_h == 0 {
        return 0.0;
    }
    let k = unsafe { (*(key_h as *const String)).as_str() };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(s) = state.lock() {
            return s.str_lists.get(k).map(|v| v.len() as f64).unwrap_or(0.0);
        }
    }
    0.0
}

// ---- M6 Native File Dialogs & Clipboard (with headless safety) ----
static MOCK_CLIPBOARD: Mutex<String> = Mutex::new(String::new());

fn win_str(h: usize) -> String {
    if h == 0 {
        String::new()
    } else {
        unsafe { (*(h as *const String)).clone() }
    }
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
#[repr(C)]
#[allow(non_snake_case)]
struct OpenFileNameW {
    lStructSize: u32,
    hwndOwner: usize,
    hInstance: usize,
    lpstrFilter: *const u16,
    lpstrCustomFilter: *mut u16,
    nMaxCustFilter: u32,
    nFilterIndex: u32,
    lpstrFile: *mut u16,
    nMaxFile: u32,
    lpstrFileTitle: *mut u16,
    nMaxFileTitle: u32,
    lpstrInitialDir: *const u16,
    lpstrTitle: *const u16,
    Flags: u32,
    nFileOffset: u16,
    nFileExtension: u16,
    lpstrDefExt: *const u16,
    lCustData: isize,
    lpfnHook: usize,
    lpTemplateName: *const u16,
    pvReserved: usize,
    dwReserved: u32,
    FlagsEx: u32,
}

#[cfg(windows)]
#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
    fn GetSaveFileNameW(lpofn: *mut OpenFileNameW) -> i32;
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: usize, text: *const u16, caption: *const u16, utype: u32) -> i32;
    fn OpenClipboard(hwnd: usize) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(format: u32) -> usize;
    fn SetClipboardData(format: u32, hmem: usize) -> usize;
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(uflags: u32, dwbytes: usize) -> usize;
    fn GlobalLock(hmem: usize) -> *mut u8;
    fn GlobalUnlock(hmem: usize) -> i32;
}

#[no_mangle]
pub extern "C" fn zeng_rt_dialog_open_file(title_h: usize, filter_h: usize) -> usize {
    if is_headless() {
        let mock = std::env::var("BRAITER_DIALOG_MOCK").or_else(|_| std::env::var("ZHENG_DIALOG_MOCK")).unwrap_or_default();
        return crate::arc::arc_register_str(mock);
    }
    #[cfg(windows)]
    {
        let title = to_wide_null(&win_str(title_h));
        let filter_raw = win_str(filter_h);
        let filter_spec = if filter_raw.is_empty() {
            "All Files\0*.*\0\0".to_string()
        } else {
            format!("{} ({})\0{}\0All Files\0*.*\0\0", filter_raw, filter_raw, filter_raw)
        };
        let filter: Vec<u16> = filter_spec.encode_utf16().collect();
        let mut file_buf = vec![0u16; 1024];
        let mut ofn = OpenFileNameW {
            lStructSize: std::mem::size_of::<OpenFileNameW>() as u32,
            hwndOwner: 0,
            hInstance: 0,
            lpstrFilter: filter.as_ptr(),
            lpstrCustomFilter: std::ptr::null_mut(),
            nMaxCustFilter: 0,
            nFilterIndex: 1,
            lpstrFile: file_buf.as_mut_ptr(),
            nMaxFile: file_buf.len() as u32,
            lpstrFileTitle: std::ptr::null_mut(),
            nMaxFileTitle: 0,
            lpstrInitialDir: std::ptr::null(),
            lpstrTitle: title.as_ptr(),
            Flags: 0x00080000 | 0x00001000 | 0x00000800, // EXPLORER | FILEMUSTEXIST | PATHMUSTEXIST
            nFileOffset: 0,
            nFileExtension: 0,
            lpstrDefExt: std::ptr::null(),
            lCustData: 0,
            lpfnHook: 0,
            lpTemplateName: std::ptr::null(),
            pvReserved: 0,
            dwReserved: 0,
            FlagsEx: 0,
        };
        let res = unsafe { GetOpenFileNameW(&mut ofn) };
        if res != 0 {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let path = String::from_utf16_lossy(&file_buf[..end]);
            return crate::arc::arc_register_str(path);
        }
        return crate::arc::arc_register_str(String::new());
    }
    #[cfg(not(windows))]
    {
        let _ = (title_h, filter_h);
        crate::arc::arc_register_str(String::new())
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_dialog_save_file(title_h: usize, default_h: usize) -> usize {
    if is_headless() {
        let mock = std::env::var("BRAITER_DIALOG_MOCK").or_else(|_| std::env::var("ZHENG_DIALOG_MOCK")).unwrap_or_default();
        return crate::arc::arc_register_str(mock);
    }
    #[cfg(windows)]
    {
        let title = to_wide_null(&win_str(title_h));
        let default_name = win_str(default_h);
        let filter: Vec<u16> = "All Files\0*.*\0\0".encode_utf16().collect();
        let mut file_buf = vec![0u16; 1024];
        for (i, u) in default_name.encode_utf16().take(1023).enumerate() {
            file_buf[i] = u;
        }
        let mut ofn = OpenFileNameW {
            lStructSize: std::mem::size_of::<OpenFileNameW>() as u32,
            hwndOwner: 0,
            hInstance: 0,
            lpstrFilter: filter.as_ptr(),
            lpstrCustomFilter: std::ptr::null_mut(),
            nMaxCustFilter: 0,
            nFilterIndex: 1,
            lpstrFile: file_buf.as_mut_ptr(),
            nMaxFile: file_buf.len() as u32,
            lpstrFileTitle: std::ptr::null_mut(),
            nMaxFileTitle: 0,
            lpstrInitialDir: std::ptr::null(),
            lpstrTitle: title.as_ptr(),
            Flags: 0x00080000 | 0x00000002 | 0x00000800, // EXPLORER | OVERWRITEPROMPT | PATHMUSTEXIST
            nFileOffset: 0,
            nFileExtension: 0,
            lpstrDefExt: std::ptr::null(),
            lCustData: 0,
            lpfnHook: 0,
            lpTemplateName: std::ptr::null(),
            pvReserved: 0,
            dwReserved: 0,
            FlagsEx: 0,
        };
        let res = unsafe { GetSaveFileNameW(&mut ofn) };
        if res != 0 {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
            let path = String::from_utf16_lossy(&file_buf[..end]);
            return crate::arc::arc_register_str(path);
        }
        return crate::arc::arc_register_str(String::new());
    }
    #[cfg(not(windows))]
    {
        let _ = (title_h, default_h);
        crate::arc::arc_register_str(String::new())
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_dialog_message(title_h: usize, body_h: usize) -> f64 {
    if is_headless() {
        return 1.0;
    }
    #[cfg(windows)]
    {
        let title = to_wide_null(&win_str(title_h));
        let body = to_wide_null(&win_str(body_h));
        let r = unsafe { MessageBoxW(0, body.as_ptr(), title.as_ptr(), 0x40) }; // MB_ICONINFORMATION
        return r as f64;
    }
    #[cfg(not(windows))]
    {
        let _ = (title_h, body_h);
        1.0
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_clipboard_set(text_h: usize) -> f64 {
    let text = win_str(text_h);
    if let Ok(mut m) = MOCK_CLIPBOARD.lock() {
        *m = text.clone();
    }
    if is_headless() {
        return 1.0;
    }
    #[cfg(windows)]
    unsafe {
        if OpenClipboard(0) == 0 {
            return 0.0;
        }
        EmptyClipboard();
        let wide = to_wide_null(&text);
        let bytes = wide.len() * 2;
        let hmem = GlobalAlloc(0x0002, bytes); // GMEM_MOVEABLE
        if hmem != 0 {
            let ptr = GlobalLock(hmem) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(hmem);
                SetClipboardData(13, hmem); // CF_UNICODETEXT
            }
        }
        CloseClipboard();
        return 1.0;
    }
    #[cfg(not(windows))]
    {
        1.0
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_clipboard_get() -> usize {
    if is_headless() {
        let s = MOCK_CLIPBOARD.lock().map(|m| m.clone()).unwrap_or_default();
        return crate::arc::arc_register_str(s);
    }
    #[cfg(windows)]
    unsafe {
        if OpenClipboard(0) == 0 {
            return crate::arc::arc_register_str(String::new());
        }
        let h = GetClipboardData(13); // CF_UNICODETEXT
        let out = if h != 0 {
            let ptr = GlobalLock(h) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 1_048_576 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let s = String::from_utf16_lossy(slice);
                GlobalUnlock(h);
                s
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        CloseClipboard();
        return crate::arc::arc_register_str(out);
    }
    #[cfg(not(windows))]
    {
        let s = MOCK_CLIPBOARD.lock().map(|m| m.clone()).unwrap_or_default();
        crate::arc::arc_register_str(s)
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_set_text(key_h: usize, val_h: usize) {
    if key_h == 0 {
        return;
    }
    let k = unsafe { (*(key_h as *const String)).clone() };
    let v = if val_h == 0 {
        String::new()
    } else {
        unsafe { (*(val_h as *const String)).clone() }
    };
    if let Ok(Some(state)) = ACTIVE_WIN.lock().map(|g| g.clone()) {
        if let Ok(mut s) = state.lock() {
            s.texts.insert(k, v);
        }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_win_get_text(key_h: usize) -> usize {
    let val = if key_h == 0 {
        String::new()
    } else {
        let k = unsafe { (*(key_h as *const String)).as_str() };
        ACTIVE_WIN
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .and_then(|st| st.lock().ok().and_then(|s| s.texts.get(k).cloned()))
            .unwrap_or_default()
    };
    Box::into_raw(Box::new(val)) as usize
}

pub fn interpolate_state(template: &str, state: &SharedWinState) -> String {
    let mut out = String::new();
    let mut chars = template.chars();
    while let Some(c) = chars.next() {
        if c == '{' {
            let mut key = String::new();
            for ic in chars.by_ref() {
                if ic == '}' {
                    break;
                }
                key.push(ic);
            }
            let k = key.trim();
            if let Some(base) = k.strip_suffix(".length()") {
                let b = base.trim();
                if let Some(list) = state.lists.get(b) {
                    out.push_str(&list.len().to_string());
                    continue;
                } else if let Some(slist) = state.str_lists.get(b) {
                    out.push_str(&slist.len().to_string());
                    continue;
                } else if let Some(t) = state.texts.get(b) {
                    out.push_str(&t.chars().count().to_string());
                    continue;
                }
            }
            if let Some(v) = state.texts.get(k) {
                out.push_str(v);
            } else if let Some(&b) = state.bools.get(k) {
                out.push_str(if b { "true" } else { "false" });
            } else if let Some(&v) = state.nums.get(k) {
                out.push_str(&crate::runtime::format_num(v));
            } else if let Some(list) = state.lists.get(k) {
                out.push_str(&format!("{} items", list.len()));
            } else if let Some(slist) = state.str_lists.get(k) {
                out.push_str(&format!("{} items", slist.len()));
            } else {
                out.push('{');
                out.push_str(k);
                out.push('}');
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn count_buttons(widgets: &[WinWidget]) -> usize {
    let mut n = 0;
    for w in widgets {
        match w {
            WinWidget::Button { .. } | WinWidget::Shortcut { .. } => n += 1,
            WinWidget::MenuBar(menus) => {
                for (_, items) in menus {
                    n += count_buttons(items);
                }
            }
            WinWidget::ContextMenu { items, .. } => {
                n += count_buttons(items);
            }
            WinWidget::Row(inner)
            | WinWidget::Col(inner)
            | WinWidget::Card { children: inner, .. }
            | WinWidget::Scroll { children: inner, .. } => n += count_buttons(inner),
            WinWidget::Tabs { tabs, .. } => {
                for (_, tw) in tabs {
                    n += count_buttons(tw);
                }
            }
            WinWidget::If {
                then_widgets,
                else_widgets,
                ..
            } => {
                n += count_buttons(then_widgets);
                n += count_buttons(else_widgets);
            }
            _ => {}
        }
    }
    n
}

fn eval_if(state: &SharedWinState, var: &str, eq: &Option<String>) -> bool {
    if let Some(target) = eq {
        if let Some(t) = state.texts.get(var) {
            return t == target;
        }
        if let Some(&b) = state.bools.get(var) {
            return (if b { "true" } else { "false" }) == target.as_str();
        }
        if let Some(&v) = state.nums.get(var) {
            return crate::runtime::format_num(v) == *target;
        }
        false
    } else if let Some(&b) = state.bools.get(var) {
        b
    } else if let Some(&v) = state.nums.get(var) {
        v != 0.0
    } else if let Some(t) = state.texts.get(var) {
        !t.is_empty()
    } else {
        false
    }
}

struct ZhengEguiApp {
    widgets: Vec<WinWidget>,
    state: Arc<Mutex<SharedWinState>>,
    callbacks: HashMap<usize, extern "C" fn()>,
    next_cb: usize,
}

impl ZhengEguiApp {
    fn render_chart(&self, ui: &mut eframe::egui::Ui, title: &str, data_var: &str) {
        use eframe::egui::{pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke};

        let (display_title, points) = self
            .state
            .lock()
            .map(|s| {
                (
                    interpolate_state(title, &s),
                    s.lists.get(data_var).cloned().unwrap_or_default(),
                )
            })
            .unwrap_or_else(|_| (title.to_string(), Vec::new()));

        if !display_title.is_empty() {
            ui.strong(display_title);
        }

        let desired = vec2(ui.available_width().max(260.0), 150.0);
        let (rect, _resp) = ui.allocate_painter(desired, Sense::hover());
        let painter = ui.painter_at(rect.rect);
        let bounds = rect.rect;

        painter.rect_filled(bounds, 8.0, Color32::from_rgb(15, 23, 42));
        painter.rect_stroke(
            bounds,
            8.0,
            Stroke::new(1.0, Color32::from_rgb(51, 65, 85)),
            eframe::egui::StrokeKind::Inside,
        );

        let pad_l = 42.0;
        let pad_r = 16.0;
        let pad_t = 16.0;
        let pad_b = 22.0;
        let plot = Rect::from_min_max(
            pos2(bounds.min.x + pad_l, bounds.min.y + pad_t),
            pos2(bounds.max.x - pad_r, bounds.max.y - pad_b),
        );

        for i in 0..=4 {
            let t = i as f32 / 4.0;
            let y = plot.min.y + t * plot.height();
            painter.line_segment(
                [pos2(plot.min.x, y), pos2(plot.max.x, y)],
                Stroke::new(1.0, Color32::from_rgb(30, 41, 59)),
            );
        }

        if points.is_empty() {
            painter.text(
                plot.center(),
                Align2::CENTER_CENTER,
                "No data yet",
                FontId::proportional(13.0),
                Color32::from_rgb(148, 163, 184),
            );
            return;
        }

        let mut min_v = points.iter().copied().fold(f64::INFINITY, f64::min);
        let mut max_v = points.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if (max_v - min_v).abs() < 1e-6 {
            min_v -= 5.0;
            max_v += 5.0;
        }
        let span = max_v - min_v;

        painter.text(
            pos2(bounds.min.x + 6.0, plot.min.y),
            Align2::LEFT_CENTER,
            crate::runtime::format_num(max_v),
            FontId::monospace(10.0),
            Color32::from_rgb(148, 163, 184),
        );
        painter.text(
            pos2(bounds.min.x + 6.0, plot.max.y),
            Align2::LEFT_CENTER,
            crate::runtime::format_num(min_v),
            FontId::monospace(10.0),
            Color32::from_rgb(148, 163, 184),
        );

        let denom = (points.len().saturating_sub(1)).max(1) as f32;
        let screen_pts: Vec<eframe::egui::Pos2> = points
            .iter()
            .enumerate()
            .map(|(i, &val)| {
                let x = if points.len() == 1 {
                    plot.center().x
                } else {
                    plot.min.x + (i as f32 / denom) * plot.width()
                };
                let norm = ((val - min_v) / span) as f32;
                let y = plot.max.y - norm * plot.height();
                pos2(x, y)
            })
            .collect();

        if screen_pts.len() >= 2 {
            painter.add(eframe::egui::Shape::line(
                screen_pts.clone(),
                Stroke::new(2.2, Color32::from_rgb(56, 189, 248)),
            ));
        }
        for p in screen_pts {
            painter.circle_filled(p, 3.5, Color32::from_rgb(125, 211, 252));
        }
    }

    fn render_widgets(&mut self, ui: &mut eframe::egui::Ui, widgets: &[WinWidget]) {
        for w in widgets {
            match w {
                WinWidget::Theme(mode) => {
                    if mode == "light" {
                        ui.ctx().set_visuals(eframe::egui::Visuals::light());
                    } else {
                        ui.ctx().set_visuals(eframe::egui::Visuals::dark());
                    }
                }
                WinWidget::Heading(text) => {
                    let display = self
                        .state
                        .lock()
                        .map(|s| interpolate_state(text, &s))
                        .unwrap_or_default();
                    ui.heading(display);
                }
                WinWidget::Label(text) => {
                    let display = self
                        .state
                        .lock()
                        .map(|s| interpolate_state(text, &s))
                        .unwrap_or_default();
                    ui.label(display);
                }
                WinWidget::Badge(text) => {
                    let display = self
                        .state
                        .lock()
                        .map(|s| interpolate_state(text, &s))
                        .unwrap_or_default();
                    eframe::egui::Frame::new()
                        .fill(eframe::egui::Color32::from_rgb(30, 64, 175))
                        .corner_radius(10.0)
                        .inner_margin(eframe::egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.label(
                                eframe::egui::RichText::new(display)
                                    .color(eframe::egui::Color32::WHITE)
                                    .small()
                                    .strong(),
                            );
                        });
                }
                WinWidget::Code(text) => {
                    let display = self
                        .state
                        .lock()
                        .map(|s| interpolate_state(text, &s))
                        .unwrap_or_default();
                    ui.code(display);
                }
                WinWidget::Spacer(h) => {
                    ui.add_space(*h as f32);
                }
                WinWidget::Input { placeholder, bind } => {
                    let mut buf = self
                        .state
                        .lock()
                        .ok()
                        .and_then(|s| s.texts.get(bind).cloned())
                        .unwrap_or_default();
                    let resp = ui.add(
                        eframe::egui::TextEdit::singleline(&mut buf).hint_text(placeholder),
                    );
                    if resp.changed() {
                        if let Ok(mut s) = self.state.lock() {
                            s.texts.insert(bind.clone(), buf);
                        }
                    }
                }
                WinWidget::Textarea { placeholder, bind } => {
                    let mut buf = self
                        .state
                        .lock()
                        .ok()
                        .and_then(|s| s.texts.get(bind).cloned())
                        .unwrap_or_default();
                    let resp = ui.add(
                        eframe::egui::TextEdit::multiline(&mut buf)
                            .hint_text(placeholder)
                            .desired_rows(4)
                            .desired_width(f32::INFINITY),
                    );
                    if resp.changed() {
                        if let Ok(mut s) = self.state.lock() {
                            s.texts.insert(bind.clone(), buf);
                        }
                    }
                }
                WinWidget::Select {
                    label,
                    options,
                    bind,
                } => {
                    let mut current = self
                        .state
                        .lock()
                        .ok()
                        .and_then(|s| s.texts.get(bind).cloned())
                        .unwrap_or_else(|| options.first().cloned().unwrap_or_default());
                    let before = current.clone();
                    eframe::egui::ComboBox::from_label(label)
                        .selected_text(&current)
                        .show_ui(ui, |ui| {
                            for opt in options {
                                ui.selectable_value(&mut current, opt.clone(), opt);
                            }
                        });
                    if current != before {
                        if let Ok(mut s) = self.state.lock() {
                            s.texts.insert(bind.clone(), current);
                        }
                    }
                }
                WinWidget::Radio { label, value, bind } => {
                    let mut current = self
                        .state
                        .lock()
                        .ok()
                        .and_then(|s| s.texts.get(bind).cloned())
                        .unwrap_or_default();
                    if ui.radio_value(&mut current, value.clone(), label).changed() {
                        if let Ok(mut s) = self.state.lock() {
                            s.texts.insert(bind.clone(), current);
                        }
                    }
                }
                WinWidget::Checkbox { label, bind } => {
                    let mut checked = self
                        .state
                        .lock()
                        .ok()
                        .and_then(|s| s.bools.get(bind).copied())
                        .unwrap_or(false);
                    if ui.checkbox(&mut checked, label).changed() {
                        if let Ok(mut s) = self.state.lock() {
                            s.bools.insert(bind.clone(), checked);
                            s.nums.insert(bind.clone(), if checked { 1.0 } else { 0.0 });
                        }
                    }
                }
                WinWidget::Slider {
                    label,
                    min,
                    max,
                    bind,
                } => {
                    let mut val = self
                        .state
                        .lock()
                        .ok()
                        .and_then(|s| s.nums.get(bind).copied())
                        .unwrap_or(*min);
                    if ui
                        .add(eframe::egui::Slider::new(&mut val, *min..=*max).text(label))
                        .changed()
                    {
                        if let Ok(mut s) = self.state.lock() {
                            s.nums.insert(bind.clone(), val);
                        }
                    }
                }
                WinWidget::Progress(prog) => {
                    let frac = match prog {
                        WinProgress::Const(v) => (*v as f32).clamp(0.0, 1.0),
                        WinProgress::Var(name) => self
                            .state
                            .lock()
                            .ok()
                            .and_then(|s| s.nums.get(name).copied())
                            .map(|v| (v / 100.0) as f32)
                            .unwrap_or(0.0)
                            .clamp(0.0, 1.0),
                    };
                    ui.add(eframe::egui::ProgressBar::new(frac).show_percentage());
                }
                WinWidget::Chart { title, data } => {
                    self.render_chart(ui, title, data);
                }
                WinWidget::Separator => {
                    ui.separator();
                }
                WinWidget::Row(inner) => {
                    ui.horizontal(|ui| {
                        self.render_widgets(ui, inner);
                    });
                }
                WinWidget::Col(inner) => {
                    ui.vertical(|ui| {
                        self.render_widgets(ui, inner);
                    });
                }
                WinWidget::Card { title, children } => {
                    let disp_title = self
                        .state
                        .lock()
                        .map(|s| interpolate_state(title, &s))
                        .unwrap_or_default();
                    eframe::egui::Frame::group(ui.style())
                        .corner_radius(8.0)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            if !disp_title.is_empty() {
                                ui.strong(disp_title);
                                ui.separator();
                            }
                            self.render_widgets(ui, children);
                        });
                }
                WinWidget::Scroll { height, children } => {
                    eframe::egui::ScrollArea::vertical()
                        .max_height(*height as f32)
                        .show(ui, |ui| {
                            self.render_widgets(ui, children);
                        });
                }
                WinWidget::Tabs { bind, tabs } => {
                    let mut active = self
                        .state
                        .lock()
                        .ok()
                        .and_then(|s| s.texts.get(bind).cloned())
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| {
                            tabs.first().map(|(n, _)| n.clone()).unwrap_or_default()
                        });
                    ui.horizontal(|ui| {
                        for (tab_name, _) in tabs {
                            let selected = active == *tab_name;
                            if ui.selectable_label(selected, tab_name).clicked() {
                                active = tab_name.clone();
                                if let Ok(mut s) = self.state.lock() {
                                    s.texts.insert(bind.clone(), active.clone());
                                }
                            }
                        }
                    });
                    ui.separator();
                    for (tab_name, children) in tabs {
                        if *tab_name == active {
                            self.render_widgets(ui, children);
                        } else {
                            self.next_cb += count_buttons(children);
                        }
                    }
                }
                WinWidget::If {
                    var,
                    eq,
                    then_widgets,
                    else_widgets,
                } => {
                    let cond = self
                        .state
                        .lock()
                        .map(|s| eval_if(&s, var, eq))
                        .unwrap_or(false);
                    if cond {
                        self.render_widgets(ui, then_widgets);
                        self.next_cb += count_buttons(else_widgets);
                    } else {
                        self.next_cb += count_buttons(then_widgets);
                        self.render_widgets(ui, else_widgets);
                    }
                }
                WinWidget::Button { label } => {
                    let cb_id = self.next_cb;
                    self.next_cb += 1;
                    if ui.button(label).clicked() {
                        if let Some(&cb) = self.callbacks.get(&cb_id) {
                            cb();
                        }
                    }
                }
                WinWidget::MenuBar(menus) => {
                    eframe::egui::MenuBar::new().ui(ui, |ui| {
                        for (title, items) in menus {
                            ui.menu_button(title, |ui| {
                                self.render_widgets(ui, items);
                            });
                        }
                    });
                }
                WinWidget::ContextMenu { label, items } => {
                    let resp = ui.add(
                        eframe::egui::Label::new(
                            eframe::egui::RichText::new(label)
                                .color(eframe::egui::Color32::from_rgb(148, 163, 184)),
                        )
                        .sense(eframe::egui::Sense::click()),
                    );
                    resp.context_menu(|ui| {
                        self.render_widgets(ui, items);
                    });
                }
                WinWidget::For { var, list, body } => {
                    let items: Vec<String> = self
                        .state
                        .lock()
                        .map(|s| {
                            if let Some(sl) = s.str_lists.get(list) {
                                sl.clone()
                            } else if let Some(nl) = s.lists.get(list) {
                                nl.iter().map(|v| crate::runtime::format_num(*v)).collect()
                            } else {
                                Vec::new()
                            }
                        })
                        .unwrap_or_default();
                    for (idx, val) in items.iter().enumerate() {
                        if let Ok(mut s) = self.state.lock() {
                            s.texts.insert(var.clone(), val.clone());
                            s.nums.insert("index".to_string(), idx as f64);
                        }
                        self.render_widgets(ui, body);
                    }
                }
                WinWidget::Table {
                    headers,
                    rows_var,
                    height,
                } => {
                    let rows: Vec<String> = self
                        .state
                        .lock()
                        .map(|s| {
                            if let Some(sl) = s.str_lists.get(rows_var) {
                                sl.clone()
                            } else if let Some(nl) = s.lists.get(rows_var) {
                                nl.iter().map(|v| crate::runtime::format_num(*v)).collect()
                            } else {
                                Vec::new()
                            }
                        })
                        .unwrap_or_default();
                    let col_count = headers.len().max(1);
                    if !headers.is_empty() {
                        ui.horizontal(|ui| {
                            for h in headers {
                                ui.strong(format!("{h:14}"));
                            }
                        });
                        ui.separator();
                    }
                    let row_h = 22.0_f32;
                    let total = rows.len();
                    eframe::egui::ScrollArea::vertical()
                        .max_height((*height as f32).max(80.0))
                        .auto_shrink([false, false])
                        .show_rows(ui, row_h, total, |ui, range| {
                            for ri in range {
                                let line = &rows[ri];
                                let parts: Vec<&str> = line.split('|').collect();
                                let bg = if ri % 2 == 0 {
                                    eframe::egui::Color32::from_rgb(15, 23, 42)
                                } else {
                                    eframe::egui::Color32::from_rgb(24, 34, 52)
                                };
                                eframe::egui::Frame::new().fill(bg).show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        for ci in 0..col_count {
                                            let cell = parts.get(ci).copied().unwrap_or("");
                                            ui.monospace(format!("{cell:14}"));
                                        }
                                    });
                                });
                            }
                        });
                }
                WinWidget::Canvas {
                    width,
                    height,
                    cmds_var,
                } => {
                    use eframe::egui::{pos2, vec2, Align2, Color32, FontId, Sense, Stroke};
                    let cmds = self
                        .state
                        .lock()
                        .ok()
                        .and_then(|s| s.str_lists.get(cmds_var).cloned())
                        .unwrap_or_default();
                    let (rect, _) = ui.allocate_painter(
                        vec2((*width as f32).max(60.0), (*height as f32).max(60.0)),
                        Sense::hover(),
                    );
                    let painter = ui.painter_at(rect.rect);
                    let orig = rect.rect.min;
                    painter.rect_filled(rect.rect, 6.0, Color32::from_rgb(15, 23, 42));
                    let parse_hex = |hx: &str| -> Color32 {
                        let t = hx.trim().trim_start_matches('#');
                        if t.len() == 6 {
                            let v = u32::from_str_radix(t, 16).unwrap_or(0x38bdf8);
                            Color32::from_rgb(((v >> 16) & 255) as u8, ((v >> 8) & 255) as u8, (v & 255) as u8)
                        } else {
                            Color32::from_rgb(56, 189, 248)
                        }
                    };
                    for cmd in &cmds {
                        let Some((kind, rest)) = cmd.split_once(':') else { continue };
                        let p: Vec<&str> = rest.split(',').collect();
                        match kind.trim() {
                            "rect" if p.len() >= 5 => {
                                let x = p[0].trim().parse::<f32>().unwrap_or(0.0);
                                let y = p[1].trim().parse::<f32>().unwrap_or(0.0);
                                let w = p[2].trim().parse::<f32>().unwrap_or(20.0);
                                let h = p[3].trim().parse::<f32>().unwrap_or(20.0);
                                let col = parse_hex(p[4]);
                                let r = eframe::egui::Rect::from_min_size(pos2(orig.x + x, orig.y + y), vec2(w, h));
                                painter.rect_filled(r, 2.0, col);
                            }
                            "circle" if p.len() >= 4 => {
                                let cx = p[0].trim().parse::<f32>().unwrap_or(0.0);
                                let cy = p[1].trim().parse::<f32>().unwrap_or(0.0);
                                let r = p[2].trim().parse::<f32>().unwrap_or(10.0);
                                painter.circle_filled(pos2(orig.x + cx, orig.y + cy), r, parse_hex(p[3]));
                            }
                            "line" if p.len() >= 5 => {
                                let x0 = p[0].trim().parse::<f32>().unwrap_or(0.0);
                                let y0 = p[1].trim().parse::<f32>().unwrap_or(0.0);
                                let x1 = p[2].trim().parse::<f32>().unwrap_or(0.0);
                                let y1 = p[3].trim().parse::<f32>().unwrap_or(0.0);
                                painter.line_segment([pos2(orig.x + x0, orig.y + y0), pos2(orig.x + x1, orig.y + y1)], Stroke::new(2.0, parse_hex(p[4])));
                            }
                            "text" if p.len() >= 4 => {
                                let x = p[0].trim().parse::<f32>().unwrap_or(0.0);
                                let y = p[1].trim().parse::<f32>().unwrap_or(0.0);
                                let msg = p[2].trim();
                                painter.text(pos2(orig.x + x, orig.y + y), Align2::LEFT_TOP, msg, FontId::proportional(13.0), parse_hex(p[3]));
                            }
                            _ => {}
                        }
                    }
                }
                WinWidget::Shortcut { key } => {
                    let cb_id = self.next_cb;
                    self.next_cb += 1;
                    let fired = shortcut_triggered(ui.ctx(), key);
                    if fired {
                        if let Some(&cb) = self.callbacks.get(&cb_id) {
                            cb();
                        }
                    }
                }
            }
        }
    }
}

fn shortcut_triggered(ctx: &eframe::egui::Context, spec: &str) -> bool {
    use eframe::egui::Key;
    let upper = spec.trim().to_ascii_uppercase();
    let need_ctrl = upper.contains("CTRL+") || upper.contains("CMD+");
    let key_part = upper.rsplit('+').next().unwrap_or("").trim();
    let key = match key_part {
        "A" => Key::A, "B" => Key::B, "C" => Key::C, "D" => Key::D,
        "E" => Key::E, "F" => Key::F, "G" => Key::G, "H" => Key::H,
        "I" => Key::I, "J" => Key::J, "K" => Key::K, "L" => Key::L,
        "M" => Key::M, "N" => Key::N, "O" => Key::O, "P" => Key::P,
        "Q" => Key::Q, "R" => Key::R, "S" => Key::S, "T" => Key::T,
        "U" => Key::U, "V" => Key::V, "W" => Key::W, "X" => Key::X,
        "Y" => Key::Y, "Z" => Key::Z,
        "ENTER" => Key::Enter, "ESCAPE" | "ESC" => Key::Escape, "DELETE" | "DEL" => Key::Delete,
        "F1" => Key::F1, "F2" => Key::F2, "F3" => Key::F3, "F4" => Key::F4,
        "F5" => Key::F5, "F6" => Key::F6, "F7" => Key::F7, "F8" => Key::F8,
        "F9" => Key::F9, "F10" => Key::F10, "F11" => Key::F11, "F12" => Key::F12,
        _ => return false,
    };
    ctx.input(|i| {
        if need_ctrl {
            i.modifiers.ctrl && i.key_pressed(key)
        } else {
            i.key_pressed(key)
        }
    })
}

impl eframe::App for ZhengEguiApp {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        self.next_cb = 0;
        let widgets = self.widgets.clone();
        ui.vertical(|ui| {
            ui.add_space(6.0);
            self.render_widgets(ui, &widgets);
        });
    }
}

fn install_cjk_fonts(ctx: &eframe::egui::Context) {
    use eframe::egui::{FontData, FontDefinitions, FontFamily};
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(custom) = std::env::var("BRAITER_FONT").or_else(|_| std::env::var("ZHENG_FONT")) {
        let t = custom.trim();
        if !t.is_empty() {
            candidates.push(std::path::PathBuf::from(t));
        }
    }
    #[cfg(windows)]
    {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
        let fonts_dir = std::path::Path::new(&windir).join("Fonts");
        for name in [
            "msjh.ttc",
            "NotoSansTC-VF.ttf",
            "msyh.ttc",
            "mingliu.ttc",
            "simhei.ttf",
            "kaiu.ttf",
            "simsun.ttc",
        ] {
            candidates.push(fonts_dir.join(name));
        }
    }
    #[cfg(target_os = "macos")]
    {
        for p in [
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Medium.ttc",
        ] {
            candidates.push(std::path::PathBuf::from(p));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for p in [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        ] {
            candidates.push(std::path::PathBuf::from(p));
        }
    }

    for path in candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            let mut fonts = FontDefinitions::default();
            fonts
                .font_data
                .insert("zheng_cjk".to_owned(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "zheng_cjk".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("zheng_cjk".to_owned());
            ctx.set_fonts(fonts);
            return;
        }
    }
}

pub fn run_window_app(
    title: &str,
    width: f64,
    height: f64,
    widgets: &[WinWidget],
    init_state: SharedWinState,
    callbacks: HashMap<usize, extern "C" fn()>,
) -> Result<SharedWinState, String> {
    let state = Arc::new(Mutex::new(init_state));
    if let Ok(mut g) = ACTIVE_WIN.lock() {
        *g = Some(state.clone());
    }

    if is_headless() {
        let mut keys: Vec<usize> = callbacks.keys().copied().collect();
        keys.sort();
        for k in keys {
            if let Some(&cb) = callbacks.get(&k) {
                cb();
            }
        }
        let final_state = state.lock().map(|s| s.clone()).unwrap_or_default();
        return Ok(final_state);
    }

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([width as f32, height as f32])
            .with_title(title),
        ..Default::default()
    };
    let app_widgets = widgets.to_vec();
    let app_state = state.clone();
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            install_cjk_fonts(&cc.egui_ctx);
            Ok(Box::new(ZhengEguiApp {
                widgets: app_widgets,
                state: app_state,
                callbacks,
                next_cb: 0,
            }))
        }),
    )
    .map_err(|e| format!("eframe window error: {e}"))?;

    let final_state = state.lock().map(|s| s.clone()).unwrap_or_default();
    Ok(final_state)
}
