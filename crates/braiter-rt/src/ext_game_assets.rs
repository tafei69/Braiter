use crate::ext_game::{is_game_headless, str_from_handle, with_game, GameState};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
pub struct TextureData {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>, // 0xAARRGGBB
}

#[derive(Clone)]
pub struct Mesh3D {
    pub positions: Vec<[f64; 3]>,
    pub uvs: Vec<[f64; 2]>,
    pub indices: Vec<[usize; 3]>,
    pub center: [f64; 3],
    pub bounding_radius: f64,
}

static TEXTURES: OnceLock<Mutex<Vec<TextureData>>> = OnceLock::new();
static MODELS: OnceLock<Mutex<Vec<Mesh3D>>> = OnceLock::new();
static AUDIO_LOG: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn tex_store() -> &'static Mutex<Vec<TextureData>> {
    TEXTURES.get_or_init(|| Mutex::new(Vec::new()))
}
fn model_store() -> &'static Mutex<Vec<Mesh3D>> {
    MODELS.get_or_init(|| Mutex::new(Vec::new()))
}
fn audio_log() -> &'static Mutex<Vec<String>> {
    AUDIO_LOG.get_or_init(|| Mutex::new(Vec::new()))
}

// ---- CJK TrueType Font Rasterizer (fontdue) ----
struct FontCache {
    font: Option<fontdue::Font>,
    glyphs: HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>,
}

static FONT_CACHE: OnceLock<Mutex<FontCache>> = OnceLock::new();

fn load_system_cjk_font() -> Option<fontdue::Font> {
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
        let fonts = std::path::Path::new(&windir).join("Fonts");
        for name in ["msjh.ttc", "msyh.ttc", "simhei.ttf", "mingliu.ttc", "kaiu.ttf"] {
            candidates.push(fonts.join(name));
        }
    }
    #[cfg(target_os = "macos")]
    {
        candidates.push("/System/Library/Fonts/PingFang.ttc".into());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        candidates.push("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".into());
        candidates.push("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc".into());
    }
    for p in candidates {
        if let Ok(bytes) = std::fs::read(&p) {
            if let Ok(font) = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()) {
                return Some(font);
            }
        }
    }
    None
}

#[inline]
fn blend_pixel(dst: u32, src: u32, alpha: u8) -> u32 {
    if alpha == 0 {
        return dst;
    }
    if alpha == 255 {
        return 0xFF00_0000 | (src & 0x00FF_FFFF);
    }
    let a = alpha as u32;
    let ia = 255 - a;
    let sr = (src >> 16) & 0xFF;
    let sg = (src >> 8) & 0xFF;
    let sb = src & 0xFF;
    let dr = (dst >> 16) & 0xFF;
    let dg = (dst >> 8) & 0xFF;
    let db = dst & 0xFF;
    let r = (sr * a + dr * ia) / 255;
    let g = (sg * a + dg * ia) / 255;
    let b = (sb * a + db * ia) / 255;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

pub(crate) fn draw_cjk_glyph(
    gs: &mut GameState,
    x: i32,
    y: i32,
    ch: char,
    px: f32,
    color: u32,
) -> Option<i32> {
    let size_key = px.round().clamp(8.0, 96.0) as u32;
    let cache_mutex = FONT_CACHE.get_or_init(|| {
        Mutex::new(FontCache {
            font: load_system_cjk_font(),
            glyphs: HashMap::new(),
        })
    });
    let mut cache = cache_mutex.lock().ok()?;
    let (metrics, bitmap) = if let Some(entry) = cache.glyphs.get(&(ch, size_key)) {
        entry.clone()
    } else {
        let font = cache.font.as_ref()?;
        let (m, bm) = font.rasterize(ch, size_key as f32);
        cache.glyphs.insert((ch, size_key), (m, bm.clone()));
        (m, bm)
    };
    let baseline = y + (size_key as f32 * 0.85) as i32;
    let gx0 = x + metrics.xmin;
    let gy0 = baseline - metrics.ymin - metrics.height as i32;
    for row in 0..metrics.height {
        for col in 0..metrics.width {
            let cov = bitmap[row * metrics.width + col];
            if cov > 0 {
                let px_i = gx0 + col as i32;
                let py_i = gy0 + row as i32;
                if px_i >= 0 && py_i >= 0 && (px_i as usize) < gs.width && (py_i as usize) < gs.height {
                    let idx = py_i as usize * gs.width + px_i as usize;
                    gs.buffer[idx] = blend_pixel(gs.buffer[idx], color, cov);
                }
            }
        }
    }
    Some(metrics.advance_width.ceil().max(4.0) as i32)
}

// ---- Texture & Sprite C-ABI ----
#[no_mangle]
pub extern "C" fn zeng_rt_texture_load(path_h: usize) -> f64 {
    let path = str_from_handle(path_h);
    let Ok(img) = image::open(&path) else {
        return 0.0;
    };
    let rgba = img.to_rgba8();
    let w = rgba.width() as usize;
    let h = rgba.height() as usize;
    let mut pixels = Vec::with_capacity(w * h);
    for p in rgba.pixels() {
        pixels.push(((p[3] as u32) << 24) | ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | (p[2] as u32));
    }
    let mut store = tex_store().lock().unwrap_or_else(|e| e.into_inner());
    store.push(TextureData { width: w, height: h, pixels });
    store.len() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_texture_create_checker(w: f64, h: f64, hex_a_h: usize, hex_b_h: usize) -> f64 {
    let wi = (w.round() as usize).clamp(2, 512);
    let hi = (h.round() as usize).clamp(2, 512);
    let ca = GameState::parse_hex_color(&str_from_handle(hex_a_h));
    let cb = GameState::parse_hex_color(&str_from_handle(hex_b_h));
    let cell = (wi.min(hi) / 8).max(1);
    let mut pixels = Vec::with_capacity(wi * hi);
    for y in 0..hi {
        for x in 0..wi {
            let pick = ((x / cell) + (y / cell)) % 2 == 0;
            pixels.push(if pick { ca } else { cb });
        }
    }
    let mut store = tex_store().lock().unwrap_or_else(|e| e.into_inner());
    store.push(TextureData { width: wi, height: hi, pixels });
    store.len() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_texture_width(id: f64) -> f64 {
    let idx = id.round() as isize - 1;
    if idx < 0 { return 0.0; }
    tex_store().lock().ok().and_then(|s| s.get(idx as usize).map(|t| t.width as f64)).unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_texture_height(id: f64) -> f64 {
    let idx = id.round() as isize - 1;
    if idx < 0 { return 0.0; }
    tex_store().lock().ok().and_then(|s| s.get(idx as usize).map(|t| t.height as f64)).unwrap_or(0.0)
}

fn get_texture(id: f64) -> Option<TextureData> {
    let idx = id.round() as isize - 1;
    if idx < 0 { return None; }
    tex_store().lock().ok()?.get(idx as usize).cloned()
}

#[no_mangle]
pub extern "C" fn zeng_rt_draw_sprite(tex_id: f64, x: f64, y: f64, w: f64, h: f64) {
    let Some(tex) = get_texture(tex_id) else { return };
    zeng_rt_draw_sprite_region(tex_id, 0.0, 0.0, tex.width as f64, tex.height as f64, x, y, w, h);
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn zeng_rt_draw_sprite_region(
    tex_id: f64,
    sx: f64, sy: f64, sw: f64, sh: f64,
    dx: f64, dy: f64, dw: f64, dh: f64,
) {
    let Some(tex) = get_texture(tex_id) else { return };
    let dwi = dw.round().max(1.0) as i32;
    let dhi = dh.round().max(1.0) as i32;
    let dxi = dx.round() as i32;
    let dyi = dy.round() as i32;
    with_game(|gs| {
        for py in 0..dhi {
            let ty = dyi + py;
            if ty < 0 || ty as usize >= gs.height { continue; }
            let v = (sy + (py as f64 / dhi as f64) * sh).clamp(0.0, (tex.height - 1) as f64) as usize;
            for px in 0..dwi {
                let tx = dxi + px;
                if tx < 0 || tx as usize >= gs.width { continue; }
                let u = (sx + (px as f64 / dwi as f64) * sw).clamp(0.0, (tex.width - 1) as f64) as usize;
                let sp = tex.pixels[v * tex.width + u];
                let alpha = ((sp >> 24) & 0xFF) as u8;
                if alpha > 0 {
                    let idx = ty as usize * gs.width + tx as usize;
                    gs.buffer[idx] = blend_pixel(gs.buffer[idx], sp, alpha);
                }
            }
        }
    }, ());
}

// ---- Audio (BGM / SFX / Synth Tone) ----
#[cfg(windows)]
#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(psz_sound: *const u16, hmod: usize, fdw_sound: u32) -> i32;
}

#[no_mangle]
pub extern "C" fn zeng_rt_audio_play(path_h: usize) -> f64 {
    let path = str_from_handle(path_h);
    audio_log().lock().unwrap_or_else(|e| e.into_inner()).push(format!("play:{path}"));
    if is_game_headless() { return 1.0; }
    #[cfg(windows)]
    {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let ok = unsafe { PlaySoundW(wide.as_ptr(), 0, 0x0002_0000 | 0x0001) }; // SND_FILENAME | SND_ASYNC
        return if ok != 0 { 1.0 } else { 0.0 };
    }
    #[cfg(not(windows))]
    { 1.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_audio_play_bgm(path_h: usize) -> f64 {
    let path = str_from_handle(path_h);
    audio_log().lock().unwrap_or_else(|e| e.into_inner()).push(format!("bgm:{path}"));
    if is_game_headless() { return 1.0; }
    #[cfg(windows)]
    {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let ok = unsafe { PlaySoundW(wide.as_ptr(), 0, 0x0002_0000 | 0x0001 | 0x0008) }; // FILENAME | ASYNC | LOOP
        return if ok != 0 { 1.0 } else { 0.0 };
    }
    #[cfg(not(windows))]
    { 1.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_audio_stop() -> f64 {
    audio_log().lock().unwrap_or_else(|e| e.into_inner()).push("stop".to_string());
    if is_game_headless() { return 1.0; }
    #[cfg(windows)]
    {
        unsafe { PlaySoundW(std::ptr::null(), 0, 0) };
    }
    1.0
}

#[no_mangle]
pub extern "C" fn zeng_rt_audio_tone(freq: f64, ms: f64) -> f64 {
    audio_log().lock().unwrap_or_else(|e| e.into_inner()).push(format!("tone:{freq}:{ms}"));
    if is_game_headless() { return 1.0; }
    #[cfg(windows)]
    {
        let sample_rate = 22050u32;
        let dur_ms = ms.clamp(10.0, 4000.0);
        let samples = ((sample_rate as f64) * dur_ms / 1000.0) as usize;
        let data_len = (samples * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_len as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        let f = freq.clamp(60.0, 4000.0);
        for i in 0..samples {
            let t = i as f64 / sample_rate as f64;
            let env = (1.0 - (i as f64 / samples as f64)).min(1.0);
            let s = (t * f * std::f64::consts::TAU).sin() * env * 12000.0;
            wav.extend_from_slice(&(s as i16).to_le_bytes());
        }
        let leaked = Box::leak(wav.into_boxed_slice());
        let ok = unsafe { PlaySoundW(leaked.as_ptr() as *const u16, 0, 0x0004 | 0x0001) }; // SND_MEMORY | SND_ASYNC
        return if ok != 0 { 1.0 } else { 0.0 };
    }
    #[cfg(not(windows))]
    {
        let _ = (freq, ms);
        1.0
    }
}

// ---- 3D OBJ & glTF 2.0 (.gltf / .glb) Loader ----
fn compute_bounds(positions: &[[f64; 3]]) -> ([f64; 3], f64) {
    if positions.is_empty() {
        return ([0.0, 0.0, 0.0], 1.0);
    }
    let mut sum = [0.0; 3];
    for p in positions {
        sum[0] += p[0]; sum[1] += p[1]; sum[2] += p[2];
    }
    let n = positions.len() as f64;
    let c = [sum[0] / n, sum[1] / n, sum[2] / n];
    let mut max_r2 = 0.0_f64;
    for p in positions {
        let dx = p[0] - c[0]; let dy = p[1] - c[1]; let dz = p[2] - c[2];
        max_r2 = max_r2.max(dx * dx + dy * dy + dz * dz);
    }
    (c, max_r2.sqrt().max(0.05))
}

fn parse_obj(src: &str) -> Option<Mesh3D> {
    let mut raw_pos: Vec<[f64; 3]> = Vec::new();
    let mut raw_uv: Vec<[f64; 2]> = Vec::new();
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut uvs: Vec<[f64; 2]> = Vec::new();
    let mut indices: Vec<[usize; 3]> = Vec::new();
    for line in src.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') { continue; }
        let parts: Vec<&str> = t.split_whitespace().collect();
        match parts[0] {
            "v" if parts.len() >= 4 => {
                let x = parts[1].parse::<f64>().unwrap_or(0.0);
                let y = parts[2].parse::<f64>().unwrap_or(0.0);
                let z = parts[3].parse::<f64>().unwrap_or(0.0);
                raw_pos.push([x, y, z]);
            }
            "vt" if parts.len() >= 3 => {
                let u = parts[1].parse::<f64>().unwrap_or(0.0);
                let v = parts[2].parse::<f64>().unwrap_or(0.0);
                raw_uv.push([u, v]);
            }
            "f" if parts.len() >= 4 => {
                let mut fverts = Vec::with_capacity(parts.len() - 1);
                for tok in &parts[1..] {
                    let mut sp = tok.split('/');
                    let vi_raw = sp.next().and_then(|s| s.parse::<isize>().ok()).unwrap_or(1);
                    let vi = if vi_raw < 0 {
                        (raw_pos.len() as isize + vi_raw).max(0) as usize
                    } else {
                        (vi_raw - 1).max(0) as usize
                    };
                    let uv = sp
                        .next()
                        .and_then(|s| if s.is_empty() { None } else { s.parse::<isize>().ok() })
                        .and_then(|ui| {
                            let idx = if ui < 0 { (raw_uv.len() as isize + ui) as usize } else { (ui - 1).max(0) as usize };
                            raw_uv.get(idx).copied()
                        })
                        .unwrap_or([0.0, 0.0]);
                    let pos = raw_pos.get(vi).copied().unwrap_or([0.0, 0.0, 0.0]);
                    let out_idx = positions.len();
                    positions.push(pos);
                    uvs.push(uv);
                    fverts.push(out_idx);
                }
                for i in 1..(fverts.len() - 1) {
                    indices.push([fverts[0], fverts[i], fverts[i + 1]]);
                }
            }
            _ => {}
        }
    }
    if indices.is_empty() {
        return None;
    }
    let (center, bounding_radius) = compute_bounds(&positions);
    Some(Mesh3D { positions, uvs, indices, center, bounding_radius })
}

// Lightweight glTF 2.0 (.gltf JSON + base64/external .bin, and .glb binary) loader without extra serde dep
fn decode_b64(input: &str) -> Vec<u8> {
    let lut = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        if chunk.len() < 2 { break; }
        let a = lut(chunk[0]).unwrap_or(0);
        let b = lut(chunk[1]).unwrap_or(0);
        out.push((a << 2) | (b >> 4));
        if chunk.len() > 2 && chunk[2] != b'=' {
            let c = lut(chunk[2]).unwrap_or(0);
            out.push((b << 4) | (c >> 2));
            if chunk.len() > 3 && chunk[3] != b'=' {
                let d = lut(chunk[3]).unwrap_or(0);
                out.push((c << 6) | d);
            }
        }
    }
    out
}

fn find_json_num(src: &str, key: &str) -> Option<usize> {
    let needle = format!("\"{key}\"");
    let pos = src.find(&needle)?;
    let rest = src[pos + needle.len()..].trim_start().strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().ok()
}

fn find_json_str(src: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = src.find(&needle)?;
    let rest = src[pos + needle.len()..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn extract_json_array_objects(src: &str, key: &str) -> Vec<String> {
    let needle = format!("\"{key}\"");
    let Some(pos) = src.find(&needle) else { return Vec::new() };
    let rest = &src[pos + needle.len()..];
    let Some(start) = rest.find('[') else { return Vec::new() };
    let bytes = rest[start..].as_bytes();
    let mut depth = 0i32;
    let mut obj_start: Option<usize> = None;
    let mut out = Vec::new();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'[' if depth == 0 => depth = 1,
            b'{' => {
                if depth == 1 { obj_start = Some(i); }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 1 {
                    if let Some(s) = obj_start.take() {
                        out.push(rest[start + s..start + i + 1].to_string());
                    }
                }
            }
            b']' if depth == 1 => break,
            _ => {}
        }
    }
    out
}

fn parse_gltf(json_str: &str, base_dir: Option<&std::path::Path>, glb_bin: Option<&[u8]>) -> Option<Mesh3D> {
    let bin_buf: Vec<u8> = if let Some(b) = glb_bin {
        b.to_vec()
    } else {
        let uri = find_json_str(json_str, "uri")?;
        if let Some(idx) = uri.find("base64,") {
            decode_b64(&uri[idx + 7..])
        } else {
            let p = base_dir?.join(&uri);
            std::fs::read(p).ok()?
        }
    };
    let buffer_views = extract_json_array_objects(json_str, "bufferViews");
    let accessors = extract_json_array_objects(json_str, "accessors");
    let pos_acc_idx = find_json_num(json_str, "POSITION")?;
    let uv_acc_idx = find_json_num(json_str, "TEXCOORD_0");
    let ind_acc_idx = find_json_num(json_str, "indices");

    let read_acc_slice = |ai: usize| -> Option<(usize, usize, usize, usize)> {
        let acc = accessors.get(ai)?;
        let bv_idx = find_json_num(acc, "bufferView")?;
        let count = find_json_num(acc, "count")?;
        let comp_type = find_json_num(acc, "componentType").unwrap_or(5126);
        let acc_off = find_json_num(acc, "byteOffset").unwrap_or(0);
        let bv = buffer_views.get(bv_idx)?;
        let bv_off = find_json_num(bv, "byteOffset").unwrap_or(0);
        Some((bv_off + acc_off, count, comp_type, find_json_num(bv, "byteLength").unwrap_or(bin_buf.len())))
    };

    let (poff, pcount, _, _) = read_acc_slice(pos_acc_idx)?;
    let mut positions = Vec::with_capacity(pcount);
    for i in 0..pcount {
        let o = poff + i * 12;
        if o + 12 > bin_buf.len() { break; }
        let x = f32::from_le_bytes(bin_buf[o..o + 4].try_into().ok()?) as f64;
        let y = f32::from_le_bytes(bin_buf[o + 4..o + 8].try_into().ok()?) as f64;
        let z = f32::from_le_bytes(bin_buf[o + 8..o + 12].try_into().ok()?) as f64;
        positions.push([x, y, z]);
    }
    let mut uvs = vec![[0.0, 0.0]; positions.len()];
    if let Some(ui) = uv_acc_idx {
        if let Some((uoff, ucount, _, _)) = read_acc_slice(ui) {
            for i in 0..ucount.min(uvs.len()) {
                let o = uoff + i * 8;
                if o + 8 <= bin_buf.len() {
                    let u = f32::from_le_bytes(bin_buf[o..o + 4].try_into().unwrap()) as f64;
                    let v = f32::from_le_bytes(bin_buf[o + 4..o + 8].try_into().unwrap()) as f64;
                    uvs[i] = [u, v];
                }
            }
        }
    }
    let mut indices = Vec::new();
    if let Some(ii) = ind_acc_idx {
        if let Some((ioff, icount, ctype, _)) = read_acc_slice(ii) {
            let mut raw = Vec::with_capacity(icount);
            for i in 0..icount {
                match ctype {
                    5121 => { if ioff + i < bin_buf.len() { raw.push(bin_buf[ioff + i] as usize); } }
                    5123 => {
                        let o = ioff + i * 2;
                        if o + 2 <= bin_buf.len() { raw.push(u16::from_le_bytes(bin_buf[o..o + 2].try_into().unwrap()) as usize); }
                    }
                    5125 => {
                        let o = ioff + i * 4;
                        if o + 4 <= bin_buf.len() { raw.push(u32::from_le_bytes(bin_buf[o..o + 4].try_into().unwrap()) as usize); }
                    }
                    _ => {}
                }
            }
            for tri in raw.chunks_exact(3) {
                indices.push([tri[0], tri[1], tri[2]]);
            }
        }
    } else {
        for i in (0..positions.len()).step_by(3) {
            if i + 2 < positions.len() { indices.push([i, i + 1, i + 2]); }
        }
    }
    if indices.is_empty() { return None; }
    let (center, bounding_radius) = compute_bounds(&positions);
    Some(Mesh3D { positions, uvs, indices, center, bounding_radius })
}

#[no_mangle]
pub extern "C" fn zeng_rt_model_load(path_h: usize) -> f64 {
    let path_str = str_from_handle(path_h);
    let path = std::path::Path::new(&path_str);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let mesh = match ext.as_str() {
        "obj" => std::fs::read_to_string(path).ok().and_then(|s| parse_obj(&s)),
        "gltf" => std::fs::read_to_string(path).ok().and_then(|s| parse_gltf(&s, path.parent(), None)),
        "glb" => std::fs::read(path).ok().and_then(|bytes| {
            if bytes.len() < 20 || &bytes[0..4] != b"glTF" { return None; }
            let json_len = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
            let json_end = 20 + json_len;
            if json_end > bytes.len() { return None; }
            let json_str = std::str::from_utf8(&bytes[20..json_end]).ok()?;
            let bin_slice = if json_end + 8 <= bytes.len() {
                let bin_len = u32::from_le_bytes(bytes[json_end..json_end + 4].try_into().ok()?) as usize;
                let bs = json_end + 8;
                bytes.get(bs..bs + bin_len)
            } else {
                None
            };
            parse_gltf(json_str, path.parent(), bin_slice)
        }),
        _ => None,
    };
    let Some(m) = mesh else { return 0.0 };
    let mut store = model_store().lock().unwrap_or_else(|e| e.into_inner());
    store.push(m);
    store.len() as f64
}

#[no_mangle]
pub extern "C" fn zeng_rt_model_vertex_count(id: f64) -> f64 {
    let idx = id.round() as isize - 1;
    if idx < 0 { return 0.0; }
    model_store().lock().ok().and_then(|s| s.get(idx as usize).map(|m| m.positions.len() as f64)).unwrap_or(0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_model_triangle_count(id: f64) -> f64 {
    let idx = id.round() as isize - 1;
    if idx < 0 { return 0.0; }
    model_store().lock().ok().and_then(|s| s.get(idx as usize).map(|m| m.indices.len() as f64)).unwrap_or(0.0)
}

// ---- Frustum Culling, Textured Rasterizer & Planar Shadows ----
fn sphere_visible_in_frustum(gs: &GameState, cx: f64, cy: f64, cz: f64, radius: f64) -> bool {
    let dx = cx - gs.cam_x;
    let dy = cy - gs.cam_y;
    let dz = cz - gs.cam_z;
    let cyaw = (-gs.cam_yaw).cos();
    let syaw = (-gs.cam_yaw).sin();
    let rx = dx * cyaw + dz * syaw;
    let rz = -dx * syaw + dz * cyaw;
    let cp = (-gs.cam_pitch).cos();
    let sp = (-gs.cam_pitch).sin();
    let ry = dy * cp - rz * sp;
    let rz2 = dy * sp + rz * cp;
    if rz2 + radius < 0.1 || rz2 - radius > 220.0 {
        return false;
    }
    let half_w = (gs.width as f64 * 0.5) / gs.fov.max(1.0);
    let half_h = (gs.height as f64 * 0.5) / gs.fov.max(1.0);
    if rx.abs() - radius > (rz2 + radius).max(0.1) * half_w * 1.15 {
        return false;
    }
    if ry.abs() - radius > (rz2 + radius).max(0.1) * half_h * 1.15 {
        return false;
    }
    true
}

fn draw_tri_z_textured(
    gs: &mut GameState,
    a: (f64, f64, f64),
    b: (f64, f64, f64),
    c: (f64, f64, f64),
    uva: [f64; 2],
    uvb: [f64; 2],
    uvc: [f64; 2],
    tex: &TextureData,
    light: f64,
) {
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(gs.width as f64 - 1.0) as i32;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(gs.height as f64 - 1.0) as i32;
    let edge = |ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64| {
        (px - ax) * (by - ay) - (py - ay) * (bx - ax)
    };
    let area = edge(a.0, a.1, b.0, b.1, c.0, c.1);
    if area.abs() < 1e-6 { return; }
    let inv_area = 1.0 / area;
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let fx = px as f64 + 0.5;
            let fy = py as f64 + 0.5;
            let w0 = edge(b.0, b.1, c.0, c.1, fx, fy) * inv_area;
            let w1 = edge(c.0, c.1, a.0, a.1, fx, fy) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let z = (w0 * a.2 + w1 * b.2 + w2 * c.2) as f32;
                let u = (w0 * uva[0] + w1 * uvb[0] + w2 * uvc[0]).rem_euclid(1.0);
                let v = (w0 * uva[1] + w1 * uvb[1] + w2 * uvc[1]).rem_euclid(1.0);
                let tx = (u * (tex.width - 1) as f64) as usize;
                let ty = (v * (tex.height - 1) as f64) as usize;
                let base = tex.pixels[ty * tex.width + tx];
                let shaded = GameState::shade_color(base, light);
                gs.put_pixel_z(px, py, z, shaded);
            }
        }
    }
    gs.drawn_triangles += 1;
}

fn draw_tri_z_flat(
    gs: &mut GameState,
    a: (f64, f64, f64),
    b: (f64, f64, f64),
    c: (f64, f64, f64),
    color: u32,
) {
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(gs.width as f64 - 1.0) as i32;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(gs.height as f64 - 1.0) as i32;
    let edge = |ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64| {
        (px - ax) * (by - ay) - (py - ay) * (bx - ax)
    };
    let area = edge(a.0, a.1, b.0, b.1, c.0, c.1);
    if area.abs() < 1e-6 { return; }
    let inv_area = 1.0 / area;
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let fx = px as f64 + 0.5;
            let fy = py as f64 + 0.5;
            let w0 = edge(b.0, b.1, c.0, c.1, fx, fy) * inv_area;
            let w1 = edge(c.0, c.1, a.0, a.1, fx, fy) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let z = (w0 * a.2 + w1 * b.2 + w2 * c.2) as f32;
                gs.put_pixel_z(px, py, z, color);
            }
        }
    }
    gs.drawn_triangles += 1;
}

fn project_shadow(gs: &GameState, p: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
    let ly = gs.light_dir.1.max(0.15);
    let t = (p.1 - gs.shadow_plane_y) / ly;
    if t < 0.0 { return None; }
    let sx = p.0 - gs.light_dir.0 * t;
    let sz = p.2 - gs.light_dir.2 * t;
    gs.project(sx, gs.shadow_plane_y + 0.02, sz)
}

fn face_norm(a: (f64, f64, f64), b: (f64, f64, f64), c: (f64, f64, f64)) -> (f64, f64, f64) {
    let ux = b.0 - a.0; let uy = b.1 - a.1; let uz = b.2 - a.2;
    let vx = c.0 - a.0; let vy = c.1 - a.1; let vz = c.2 - a.2;
    (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx)
}

#[no_mangle]
pub extern "C" fn zeng_rt_draw_shadow_enable(enabled: f64) {
    with_game(|gs| gs.shadow_enabled = enabled != 0.0, ());
}

#[no_mangle]
pub extern "C" fn zeng_rt_draw_shadow_plane(y: f64) {
    with_game(|gs| gs.shadow_plane_y = y, ());
}

#[no_mangle]
pub extern "C" fn zeng_rt_stage_culled_count() -> f64 {
    with_game(|gs| gs.culled_count as f64, 0.0)
}

#[no_mangle]
pub extern "C" fn zeng_rt_stage_drawn_triangles() -> f64 {
    with_game(|gs| gs.drawn_triangles as f64, 0.0)
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn zeng_rt_draw_model(
    id: f64,
    cx: f64, cy: f64, cz: f64,
    scale: f64,
    rx: f64, ry: f64, rz: f64,
    color_h: usize,
) {
    let idx = id.round() as isize - 1;
    if idx < 0 { return; }
    let Some(mesh) = model_store().lock().ok().and_then(|s| s.get(idx as usize).cloned()) else { return };
    let base_col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|gs| {
        let rc = GameState::rotate_xyz((mesh.center[0] * scale, mesh.center[1] * scale, mesh.center[2] * scale), rx, ry, rz);
        if !sphere_visible_in_frustum(gs, cx + rc.0, cy + rc.1, cz + rc.2, mesh.bounding_radius * scale.abs().max(0.01)) {
            gs.culled_count += 1;
            return;
        }
        let world: Vec<(f64, f64, f64)> = mesh.positions.iter().map(|p| {
            let r = GameState::rotate_xyz((p[0] * scale, p[1] * scale, p[2] * scale), rx, ry, rz);
            (cx + r.0, cy + r.1, cz + r.2)
        }).collect();
        for tri in &mesh.indices {
            let (p0, p1, p2) = (world[tri[0]], world[tri[1]], world[tri[2]]);
            if gs.shadow_enabled {
                if let (Some(sa), Some(sb), Some(sc)) = (project_shadow(gs, p0), project_shadow(gs, p1), project_shadow(gs, p2)) {
                    draw_tri_z_flat(gs, sa, sb, sc, 0xFF0A_0E18);
                }
            }
            if let (Some(a), Some(b), Some(c)) = (gs.project(p0.0, p0.1, p0.2), gs.project(p1.0, p1.1, p1.2), gs.project(p2.0, p2.1, p2.2)) {
                let (nx, ny, nz) = face_norm(p0, p1, p2);
                let l = gs.compute_light(nx, ny, nz).max(gs.compute_light(-nx, -ny, -nz) * 0.8);
                draw_tri_z_flat(gs, a, b, c, GameState::shade_color(base_col, l));
            }
        }
    }, ());
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn zeng_rt_draw_model_textured(
    id: f64,
    tex_id: f64,
    cx: f64, cy: f64, cz: f64,
    scale: f64,
    rx: f64, ry: f64, rz: f64,
) {
    let idx = id.round() as isize - 1;
    if idx < 0 { return; }
    let Some(mesh) = model_store().lock().ok().and_then(|s| s.get(idx as usize).cloned()) else { return };
    let Some(tex) = get_texture(tex_id) else { return };
    with_game(|gs| {
        let rc = GameState::rotate_xyz((mesh.center[0] * scale, mesh.center[1] * scale, mesh.center[2] * scale), rx, ry, rz);
        if !sphere_visible_in_frustum(gs, cx + rc.0, cy + rc.1, cz + rc.2, mesh.bounding_radius * scale.abs().max(0.01)) {
            gs.culled_count += 1;
            return;
        }
        let world: Vec<(f64, f64, f64)> = mesh.positions.iter().map(|p| {
            let r = GameState::rotate_xyz((p[0] * scale, p[1] * scale, p[2] * scale), rx, ry, rz);
            (cx + r.0, cy + r.1, cz + r.2)
        }).collect();
        for tri in &mesh.indices {
            let (p0, p1, p2) = (world[tri[0]], world[tri[1]], world[tri[2]]);
            if gs.shadow_enabled {
                if let (Some(sa), Some(sb), Some(sc)) = (project_shadow(gs, p0), project_shadow(gs, p1), project_shadow(gs, p2)) {
                    draw_tri_z_flat(gs, sa, sb, sc, 0xFF0A_0E18);
                }
            }
            if let (Some(a), Some(b), Some(c)) = (gs.project(p0.0, p0.1, p0.2), gs.project(p1.0, p1.1, p1.2), gs.project(p2.0, p2.1, p2.2)) {
                let (nx, ny, nz) = face_norm(p0, p1, p2);
                let l = gs.compute_light(nx, ny, nz).max(gs.compute_light(-nx, -ny, -nz) * 0.8);
                draw_tri_z_textured(gs, a, b, c, mesh.uvs[tri[0]], mesh.uvs[tri[1]], mesh.uvs[tri[2]], &tex, l);
            }
        }
    }, ());
}

#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn zeng_rt_draw_box_textured(
    tex_id: f64,
    cx: f64, cy: f64, cz: f64,
    w: f64, h: f64, d: f64,
    rx: f64, ry: f64, rz: f64,
) {
    let Some(tex) = get_texture(tex_id) else { return };
    with_game(|gs| {
        let rad = 0.5 * (w * w + h * h + d * d).sqrt();
        if !sphere_visible_in_frustum(gs, cx, cy, cz, rad) {
            gs.culled_count += 1;
            return;
        }
        let (hw, hh, hd) = (w * 0.5, h * 0.5, d * 0.5);
        let local = [
            (-hw, -hh, -hd), (hw, -hh, -hd), (hw, hh, -hd), (-hw, hh, -hd),
            (-hw, -hh, hd),  (hw, -hh, hd),  (hw, hh, hd),  (-hw, hh, hd),
        ];
        let v: Vec<(f64, f64, f64)> = local.iter().map(|&p| {
            let r = GameState::rotate_xyz(p, rx, ry, rz);
            (cx + r.0, cy + r.1, cz + r.2)
        }).collect();
        let faces: [[usize; 4]; 6] = [
            [0, 1, 2, 3], [5, 4, 7, 6], [4, 0, 3, 7],
            [1, 5, 6, 2], [3, 2, 6, 7], [4, 5, 1, 0],
        ];
        for f in faces {
            let (p0, p1, p2, p3) = (v[f[0]], v[f[1]], v[f[2]], v[f[3]]);
            if gs.shadow_enabled {
                if let (Some(sa), Some(sb), Some(sc), Some(sd)) = (
                    project_shadow(gs, p0), project_shadow(gs, p1), project_shadow(gs, p2), project_shadow(gs, p3),
                ) {
                    draw_tri_z_flat(gs, sa, sb, sc, 0xFF0A_0E18);
                    draw_tri_z_flat(gs, sa, sc, sd, 0xFF0A_0E18);
                }
            }
            if let (Some(a), Some(b), Some(c), Some(d)) = (
                gs.project(p0.0, p0.1, p0.2), gs.project(p1.0, p1.1, p1.2), gs.project(p2.0, p2.1, p2.2), gs.project(p3.0, p3.1, p3.2),
            ) {
                let (nx, ny, nz) = face_norm(p0, p1, p2);
                let l = gs.compute_light(nx, ny, nz).max(gs.compute_light(-nx, -ny, -nz) * 0.8);
                draw_tri_z_textured(gs, a, b, c, [0.0, 1.0], [1.0, 1.0], [1.0, 0.0], &tex, l);
                draw_tri_z_textured(gs, a, c, d, [0.0, 1.0], [1.0, 0.0], [0.0, 0.0], &tex, l);
            }
        }
    }, ());
}
