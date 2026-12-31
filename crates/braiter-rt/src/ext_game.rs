use minifb::{Key, MouseButton, MouseMode, Window, WindowOptions};
use std::collections::HashSet;
use std::time::Instant;

/// Compact 8x8 ASCII bitmap font (uppercase A-Z, digits 0-9, common symbols; lowercase maps to uppercase).
fn glyph_8x8(ch: char) -> [u8; 8] {
    match ch.to_ascii_uppercase() {
        'A' => [0x18, 0x3C, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x00],
        'B' => [0x7C, 0x66, 0x66, 0x7C, 0x66, 0x66, 0x7C, 0x00],
        'C' => [0x3C, 0x66, 0x60, 0x60, 0x60, 0x66, 0x3C, 0x00],
        'D' => [0x78, 0x6C, 0x66, 0x66, 0x66, 0x6C, 0x78, 0x00],
        'E' => [0x7E, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x7E, 0x00],
        'F' => [0x7E, 0x60, 0x60, 0x7C, 0x60, 0x60, 0x60, 0x00],
        'G' => [0x3C, 0x66, 0x60, 0x6E, 0x66, 0x66, 0x3E, 0x00],
        'H' => [0x66, 0x66, 0x66, 0x7E, 0x66, 0x66, 0x66, 0x00],
        'I' => [0x3C, 0x18, 0x18, 0x18, 0x18, 0x18, 0x3C, 0x00],
        'J' => [0x1E, 0x0C, 0x0C, 0x0C, 0x6C, 0x6C, 0x38, 0x00],
        'K' => [0x66, 0x6C, 0x78, 0x70, 0x78, 0x6C, 0x66, 0x00],
        'L' => [0x60, 0x60, 0x60, 0x60, 0x60, 0x60, 0x7E, 0x00],
        'M' => [0x63, 0x77, 0x7F, 0x6B, 0x63, 0x63, 0x63, 0x00],
        'N' => [0x66, 0x76, 0x7E, 0x7E, 0x6E, 0x66, 0x66, 0x00],
        'O' => [0x3C, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        'P' => [0x7C, 0x66, 0x66, 0x7C, 0x60, 0x60, 0x60, 0x00],
        'Q' => [0x3C, 0x66, 0x66, 0x66, 0x6E, 0x3C, 0x0E, 0x00],
        'R' => [0x7C, 0x66, 0x66, 0x7C, 0x78, 0x6C, 0x66, 0x00],
        'S' => [0x3E, 0x60, 0x60, 0x3C, 0x06, 0x06, 0x7C, 0x00],
        'T' => [0x7E, 0x18, 0x18, 0x18, 0x18, 0x18, 0x18, 0x00],
        'U' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x00],
        'V' => [0x66, 0x66, 0x66, 0x66, 0x66, 0x3C, 0x18, 0x00],
        'W' => [0x63, 0x63, 0x63, 0x6B, 0x7F, 0x77, 0x63, 0x00],
        'X' => [0x66, 0x66, 0x3C, 0x18, 0x3C, 0x66, 0x66, 0x00],
        'Y' => [0x66, 0x66, 0x66, 0x3C, 0x18, 0x18, 0x18, 0x00],
        'Z' => [0x7E, 0x06, 0x0C, 0x18, 0x30, 0x60, 0x7E, 0x00],
        '0' => [0x3C, 0x66, 0x6E, 0x76, 0x66, 0x66, 0x3C, 0x00],
        '1' => [0x18, 0x38, 0x18, 0x18, 0x18, 0x18, 0x7E, 0x00],
        '2' => [0x3C, 0x66, 0x06, 0x1C, 0x30, 0x60, 0x7E, 0x00],
        '3' => [0x3C, 0x66, 0x06, 0x1C, 0x06, 0x66, 0x3C, 0x00],
        '4' => [0x0C, 0x1C, 0x3C, 0x6C, 0x7E, 0x0C, 0x0C, 0x00],
        '5' => [0x7E, 0x60, 0x7C, 0x06, 0x06, 0x66, 0x3C, 0x00],
        '6' => [0x1C, 0x30, 0x60, 0x7C, 0x66, 0x66, 0x3C, 0x00],
        '7' => [0x7E, 0x06, 0x0C, 0x18, 0x30, 0x30, 0x30, 0x00],
        '8' => [0x3C, 0x66, 0x66, 0x3C, 0x66, 0x66, 0x3C, 0x00],
        '9' => [0x3C, 0x66, 0x66, 0x3E, 0x06, 0x0C, 0x38, 0x00],
        ':' => [0x00, 0x18, 0x18, 0x00, 0x18, 0x18, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x18, 0x18, 0x30, 0x00],
        '!' => [0x18, 0x18, 0x18, 0x18, 0x18, 0x00, 0x18, 0x00],
        '?' => [0x3C, 0x66, 0x06, 0x0C, 0x18, 0x00, 0x18, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x7E, 0x00, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x18, 0x18, 0x7E, 0x18, 0x18, 0x00, 0x00],
        '=' => [0x00, 0x00, 0x7E, 0x00, 0x7E, 0x00, 0x00, 0x00],
        '/' => [0x06, 0x0C, 0x18, 0x30, 0x60, 0x40, 0x00, 0x00],
        '(' => [0x0C, 0x18, 0x30, 0x30, 0x30, 0x18, 0x0C, 0x00],
        ')' => [0x30, 0x18, 0x0C, 0x0C, 0x0C, 0x18, 0x30, 0x00],
        '[' => [0x3C, 0x30, 0x30, 0x30, 0x30, 0x30, 0x3C, 0x00],
        ']' => [0x3C, 0x0C, 0x0C, 0x0C, 0x0C, 0x0C, 0x3C, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7E, 0x00],
        '%' => [0x62, 0x64, 0x08, 0x10, 0x26, 0x46, 0x00, 0x00],
        '#' => [0x36, 0x36, 0x7F, 0x36, 0x7F, 0x36, 0x36, 0x00],
        '*' => [0x00, 0x66, 0x3C, 0x7E, 0x3C, 0x66, 0x00, 0x00],
        ' ' => [0x00; 8],
        _ => [0x7E, 0x42, 0x5A, 0x42, 0x5A, 0x42, 0x7E, 0x00],
    }
}

pub struct GameState {
    pub width: usize,
    pub height: usize,
    pub buffer: Vec<u32>,
    pub zbuffer: Vec<f32>,
    pub keys_down: HashSet<String>,
    pub prev_keys_down: HashSet<String>,
    pub mouse_x: f64,
    pub mouse_y: f64,
    pub mouse_down: bool,
    pub prev_mouse_down: bool,
    pub mouse_right_down: bool,
    pub fps: f64,
    pub elapsed: f64,
    // 3D camera & light state
    pub cam_x: f64,
    pub cam_y: f64,
    pub cam_z: f64,
    pub cam_yaw: f64,
    pub cam_pitch: f64,
    pub fov: f64,
    pub light_dir: (f64, f64, f64),
    pub ambient: f64,
    // M6 telemetry & planar shadows
    pub shadow_enabled: bool,
    pub shadow_plane_y: f64,
    pub culled_count: usize,
    pub drawn_triangles: usize,
}

impl GameState {
    pub fn new(width: usize, height: usize) -> Self {
        let len = width * height;
        let ld = Self::normalize((0.45, 0.78, -0.43));
        Self {
            width,
            height,
            buffer: vec![0xFF0B_1020; len],
            zbuffer: vec![f32::INFINITY; len],
            keys_down: HashSet::new(),
            prev_keys_down: HashSet::new(),
            mouse_x: 0.0,
            mouse_y: 0.0,
            mouse_down: false,
            prev_mouse_down: false,
            mouse_right_down: false,
            fps: 60.0,
            elapsed: 0.0,
            cam_x: 0.0,
            cam_y: 2.0,
            cam_z: -6.0,
            cam_yaw: 0.0,
            cam_pitch: 0.18,
            fov: (width as f64) * 0.65,
            light_dir: ld,
            ambient: 0.28,
            shadow_enabled: false,
            shadow_plane_y: 0.0,
            culled_count: 0,
            drawn_triangles: 0,
        }
    }

    fn normalize(v: (f64, f64, f64)) -> (f64, f64, f64) {
        let l = (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt();
        if l < 1e-9 {
            (0.0, 1.0, 0.0)
        } else {
            (v.0 / l, v.1 / l, v.2 / l)
        }
    }

    pub fn parse_hex_color(s: &str) -> u32 {
        let trimmed = s.trim().trim_start_matches('#');
        if trimmed.len() == 6 {
            u32::from_str_radix(trimmed, 16)
                .map(|c| 0xFF00_0000 | c)
                .unwrap_or(0xFFFF_FFFF)
        } else if trimmed.len() == 3 {
            let cs: Vec<char> = trimmed.chars().collect();
            let expanded = format!(
                "{}{}{}{}{}{}",
                cs[0], cs[0], cs[1], cs[1], cs[2], cs[2]
            );
            u32::from_str_radix(&expanded, 16)
                .map(|c| 0xFF00_0000 | c)
                .unwrap_or(0xFFFF_FFFF)
        } else {
            0xFFFF_FFFF
        }
    }

    #[inline]
    pub fn put_pixel(&mut self, x: i32, y: i32, color: u32) {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height {
            self.buffer[y as usize * self.width + x as usize] = color;
        }
    }

    #[inline]
    pub fn put_pixel_z(&mut self, x: i32, y: i32, z: f32, color: u32) {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height && z > 0.05 {
            let idx = y as usize * self.width + x as usize;
            if z < self.zbuffer[idx] {
                self.zbuffer[idx] = z;
                self.buffer[idx] = color;
            }
        }
    }

    pub fn clear(&mut self, color: u32) {
        self.buffer.fill(color);
        self.zbuffer.fill(f32::INFINITY);
        self.culled_count = 0;
        self.drawn_triangles = 0;
    }

    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, color: u32) {
        let x0 = x.round() as i32;
        let y0 = y.round() as i32;
        let x1 = (x + w).round() as i32;
        let y1 = (y + h).round() as i32;
        for py in y0.max(0)..y1.min(self.height as i32) {
            for px in x0.max(0)..x1.min(self.width as i32) {
                self.buffer[py as usize * self.width + px as usize] = color;
            }
        }
    }

    pub fn round_rect(&mut self, x: f64, y: f64, w: f64, h: f64, radius: f64, color: u32) {
        let r = radius.max(0.0).min(w.min(h) * 0.5);
        let x0 = x.floor() as i32;
        let y0 = y.floor() as i32;
        let x1 = (x + w).ceil() as i32;
        let y1 = (y + h).ceil() as i32;
        let r2 = r * r;
        for py in y0.max(0)..y1.min(self.height as i32) {
            for px in x0.max(0)..x1.min(self.width as i32) {
                let fx = px as f64 + 0.5;
                let fy = py as f64 + 0.5;
                if fx < x || fx > x + w || fy < y || fy > y + h {
                    continue;
                }
                let cx = if fx < x + r {
                    x + r
                } else if fx > x + w - r {
                    x + w - r
                } else {
                    fx
                };
                let cy = if fy < y + r {
                    y + r
                } else if fy > y + h - r {
                    y + h - r
                } else {
                    fy
                };
                let dx = fx - cx;
                let dy = fy - cy;
                if dx * dx + dy * dy <= r2 {
                    self.put_pixel(px, py, color);
                }
            }
        }
    }

    pub fn rect_outline(&mut self, x: f64, y: f64, w: f64, h: f64, color: u32) {
        self.line(x, y, x + w, y, color);
        self.line(x + w, y, x + w, y + h, color);
        self.line(x + w, y + h, x, y + h, color);
        self.line(x, y + h, x, y, color);
    }

    pub fn circle(&mut self, cx: f64, cy: f64, r: f64, color: u32) {
        let ri = r.ceil() as i32;
        let cxi = cx.round() as i32;
        let cyi = cy.round() as i32;
        let r2 = r * r;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if (dx * dx + dy * dy) as f64 <= r2 {
                    self.put_pixel(cxi + dx, cyi + dy, color);
                }
            }
        }
    }

    pub fn circle_outline(&mut self, cx: f64, cy: f64, r: f64, color: u32) {
        let steps = ((2.0 * std::f64::consts::PI * r.max(4.0)).ceil() as usize).clamp(24, 512);
        for i in 0..steps {
            let a = (i as f64 / steps as f64) * std::f64::consts::TAU;
            let px = (cx + a.cos() * r).round() as i32;
            let py = (cy + a.sin() * r).round() as i32;
            self.put_pixel(px, py, color);
        }
    }

    pub fn ellipse(&mut self, cx: f64, cy: f64, rx: f64, ry: f64, color: u32) {
        if rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let rxi = rx.ceil() as i32;
        let ryi = ry.ceil() as i32;
        let cxi = cx.round() as i32;
        let cyi = cy.round() as i32;
        for dy in -ryi..=ryi {
            for dx in -rxi..=rxi {
                let nx = dx as f64 / rx;
                let ny = dy as f64 / ry;
                if nx * nx + ny * ny <= 1.0 {
                    self.put_pixel(cxi + dx, cyi + dy, color);
                }
            }
        }
    }

    pub fn draw_text(&mut self, x: f64, y: f64, text: &str, scale: f64, color: u32) {
        let s = scale.round().max(1.0) as i32;
        let mut cursor_x = x.round() as i32;
        let start_x = cursor_x;
        let mut cursor_y = y.round() as i32;
        for ch in text.chars() {
            if ch == '\n' {
                cursor_x = start_x;
                cursor_y += 9 * s;
                continue;
            }
            if !ch.is_ascii() {
                if let Some(adv) = crate::ext_game_assets::draw_cjk_glyph(self, cursor_x, cursor_y, ch, (10 * s) as f32, color) {
                    cursor_x += adv;
                    continue;
                }
            }
            let glyph = glyph_8x8(ch);
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..8 {
                    if (bits & (0x80 >> col)) != 0 {
                        for sy in 0..s {
                            for sx in 0..s {
                                self.put_pixel(
                                    cursor_x + col * s + sx,
                                    cursor_y + row as i32 * s + sy,
                                    color,
                                );
                            }
                        }
                    }
                }
            }
            cursor_x += 8 * s;
        }
    }

    pub fn line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, color: u32) {
        let mut ix0 = x0.round() as i32;
        let mut iy0 = y0.round() as i32;
        let ix1 = x1.round() as i32;
        let iy1 = y1.round() as i32;
        let dx = (ix1 - ix0).abs();
        let sx = if ix0 < ix1 { 1 } else { -1 };
        let dy = -(iy1 - iy0).abs();
        let sy = if iy0 < iy1 { 1 } else { -1 };
        let mut err = dx + dy;
        let mut steps = 0;
        let max_steps = (self.width + self.height) as i32 * 4;
        loop {
            self.put_pixel(ix0, iy0, color);
            if ix0 == ix1 && iy0 == iy1 || steps > max_steps {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                ix0 += sx;
            }
            if e2 <= dx {
                err += dx;
                iy0 += sy;
            }
            steps += 1;
        }
    }

    pub fn triangle(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, x2: f64, y2: f64, color: u32) {
        let min_x = x0.min(x1).min(x2).floor().max(0.0) as i32;
        let max_x = x0.max(x1).max(x2).ceil().min(self.width as f64 - 1.0) as i32;
        let min_y = y0.min(y1).min(y2).floor().max(0.0) as i32;
        let max_y = y0.max(y1).max(y2).ceil().min(self.height as f64 - 1.0) as i32;
        let edge = |ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64| {
            (px - ax) * (by - ay) - (py - ay) * (bx - ax)
        };
        let area = edge(x0, y0, x1, y1, x2, y2);
        if area.abs() < 1e-6 {
            return;
        }
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let fx = px as f64 + 0.5;
                let fy = py as f64 + 0.5;
                let w0 = edge(x1, y1, x2, y2, fx, fy);
                let w1 = edge(x2, y2, x0, y0, fx, fy);
                let w2 = edge(x0, y0, x1, y1, fx, fy);
                if (area > 0.0 && w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0)
                    || (area < 0.0 && w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0)
                {
                    self.put_pixel(px, py, color);
                }
            }
        }
    }

    // ---- 3D perspective camera, lighting & Z-buffered rasterizer ----

    pub(crate) fn project(&self, wx: f64, wy: f64, wz: f64) -> Option<(f64, f64, f64)> {
        let dx = wx - self.cam_x;
        let dy = wy - self.cam_y;
        let dz = wz - self.cam_z;
        let cy = (-self.cam_yaw).cos();
        let sy = (-self.cam_yaw).sin();
        let rx = dx * cy + dz * sy;
        let rz = -dx * sy + dz * cy;
        let cp = (-self.cam_pitch).cos();
        let sp = (-self.cam_pitch).sin();
        let ry = dy * cp - rz * sp;
        let rz2 = dy * sp + rz * cp;
        if rz2 <= 0.15 {
            return None;
        }
        let scale = self.fov / rz2;
        let sx = self.width as f64 * 0.5 + rx * scale;
        let sy_px = self.height as f64 * 0.5 - ry * scale;
        Some((sx, sy_px, rz2))
    }

    pub fn camera_look_at(&mut self, x: f64, y: f64, z: f64, tx: f64, ty: f64, tz: f64) {
        self.cam_x = x;
        self.cam_y = y;
        self.cam_z = z;
        let dx = tx - x;
        let dy = ty - y;
        let dz = tz - z;
        let horiz = (dx * dx + dz * dz).sqrt().max(1e-9);
        self.cam_yaw = dx.atan2(dz);
        self.cam_pitch = (-dy).atan2(horiz);
    }

    pub fn camera_fov(&mut self, deg: f64) {
        let clamped = deg.clamp(20.0, 140.0);
        self.fov = (self.width as f64 * 0.5) / (clamped.to_radians() * 0.5).tan();
    }

    pub fn light_set(&mut self, dx: f64, dy: f64, dz: f64, ambient: f64) {
        self.light_dir = Self::normalize((dx, dy, dz));
        self.ambient = ambient.clamp(0.05, 0.95);
    }

    pub(crate) fn compute_light(&self, nx: f64, ny: f64, nz: f64) -> f64 {
        let n = Self::normalize((nx, ny, nz));
        let dot = (n.0 * self.light_dir.0 + n.1 * self.light_dir.1 + n.2 * self.light_dir.2).max(0.0);
        (self.ambient + (1.0 - self.ambient) * dot).clamp(0.15, 1.0)
    }

    pub(crate) fn shade_color(color: u32, factor: f64) -> u32 {
        let f = factor.clamp(0.12, 1.0);
        let r = (((color >> 16) & 0xFF) as f64 * f).min(255.0) as u32;
        let g = (((color >> 8) & 0xFF) as f64 * f).min(255.0) as u32;
        let b = ((color & 0xFF) as f64 * f).min(255.0) as u32;
        0xFF00_0000 | (r << 16) | (g << 8) | b
    }

    fn shade_color_spec(color: u32, diff: f64, spec: f64) -> u32 {
        let r = ((((color >> 16) & 0xFF) as f64 * diff) + spec * 255.0).min(255.0) as u32;
        let g = ((((color >> 8) & 0xFF) as f64 * diff) + spec * 255.0).min(255.0) as u32;
        let b = (((color & 0xFF) as f64 * diff) + spec * 255.0).min(255.0) as u32;
        0xFF00_0000 | (r << 16) | (g << 8) | b
    }

    fn triangle_z(
        &mut self,
        a: (f64, f64, f64),
        b: (f64, f64, f64),
        c: (f64, f64, f64),
        color: u32,
    ) {
        let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
        let max_x = a.0.max(b.0).max(c.0).ceil().min(self.width as f64 - 1.0) as i32;
        let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
        let max_y = a.1.max(b.1).max(c.1).ceil().min(self.height as f64 - 1.0) as i32;
        let edge = |ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64| {
            (px - ax) * (by - ay) - (py - ay) * (bx - ax)
        };
        let area = edge(a.0, a.1, b.0, b.1, c.0, c.1);
        if area.abs() < 1e-6 {
            return;
        }
        let inv_area = 1.0 / area;
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let fx = px as f64 + 0.5;
                let fy = py as f64 + 0.5;
                let w0 = edge(b.0, b.1, c.0, c.1, fx, fy);
                let w1 = edge(c.0, c.1, a.0, a.1, fx, fy);
                let w2 = edge(a.0, a.1, b.0, b.1, fx, fy);
                if (area > 0.0 && w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0)
                    || (area < 0.0 && w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0)
                {
                    let b0 = w0 * inv_area;
                    let b1 = w1 * inv_area;
                    let b2 = w2 * inv_area;
                    let z = b0 * a.2 + b1 * b.2 + b2 * c.2;
                    self.put_pixel_z(px, py, z as f32, color);
                }
            }
        }
    }

    fn line_z(&mut self, a: (f64, f64, f64), b: (f64, f64, f64), color: u32) {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let steps = dx.abs().max(dy.abs()).ceil() as i32;
        if steps <= 0 {
            self.put_pixel_z(a.0.round() as i32, a.1.round() as i32, (a.2 - 0.02) as f32, color);
            return;
        }
        let clamped = steps.min(((self.width + self.height) * 2) as i32);
        for i in 0..=clamped {
            let t = i as f64 / clamped as f64;
            let px = (a.0 + dx * t).round() as i32;
            let py = (a.1 + dy * t).round() as i32;
            let z = a.2 + (b.2 - a.2) * t - 0.02;
            self.put_pixel_z(px, py, z as f32, color);
        }
    }

    fn face_normal(p0: (f64, f64, f64), p1: (f64, f64, f64), p2: (f64, f64, f64)) -> (f64, f64, f64) {
        let ux = p1.0 - p0.0;
        let uy = p1.1 - p0.1;
        let uz = p1.2 - p0.2;
        let vx = p2.0 - p0.0;
        let vy = p2.1 - p0.1;
        let vz = p2.2 - p0.2;
        (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx)
    }

    fn draw_lit_tri_z(
        &mut self,
        p0: (f64, f64, f64),
        p1: (f64, f64, f64),
        p2: (f64, f64, f64),
        base_color: u32,
        wire_color: Option<u32>,
    ) {
        if let (Some(a), Some(b), Some(c)) = (
            self.project(p0.0, p0.1, p0.2),
            self.project(p1.0, p1.1, p1.2),
            self.project(p2.0, p2.1, p2.2),
        ) {
            let (nx, ny, nz) = Self::face_normal(p0, p1, p2);
            // Two-sided lighting so inside/outside winding both shade crisply
            let l1 = self.compute_light(nx, ny, nz);
            let l2 = self.compute_light(-nx, -ny, -nz);
            let col = Self::shade_color(base_color, l1.max(l2 * 0.85));
            self.triangle_z(a, b, c, col);
            if let Some(wc) = wire_color {
                self.line_z(a, b, wc);
                self.line_z(b, c, wc);
                self.line_z(c, a, wc);
            }
        }
    }

    fn draw_lit_quad_z(&mut self, p: [(f64, f64, f64); 4], base_color: u32, wire: bool) {
        if let (Some(a), Some(b), Some(c), Some(d)) = (
            self.project(p[0].0, p[0].1, p[0].2),
            self.project(p[1].0, p[1].1, p[1].2),
            self.project(p[2].0, p[2].1, p[2].2),
            self.project(p[3].0, p[3].1, p[3].2),
        ) {
            let (nx, ny, nz) = Self::face_normal(p[0], p[1], p[2]);
            let l = self.compute_light(nx, ny, nz).max(self.compute_light(-nx, -ny, -nz) * 0.8);
            let col = Self::shade_color(base_color, l);
            self.triangle_z(a, b, c, col);
            self.triangle_z(a, c, d, col);
            if wire {
                let wc = Self::shade_color(0xFFFFFF, 0.35);
                self.line_z(a, b, wc);
                self.line_z(b, c, wc);
                self.line_z(c, d, wc);
                self.line_z(d, a, wc);
            }
        }
    }

    pub fn draw3d_line(&mut self, x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64, color: u32) {
        if let (Some(a), Some(b)) = (self.project(x0, y0, z0), self.project(x1, y1, z1)) {
            self.line_z(a, b, color);
        }
    }

    pub fn draw3d_grid(&mut self, size: f64, step: f64, color: u32) {
        let s = step.max(0.25);
        let n = (size / s).round() as i32;
        for i in -n..=n {
            let v = i as f64 * s;
            self.draw3d_line(v, 0.0, -size, v, 0.0, size, color);
            self.draw3d_line(-size, 0.0, v, size, 0.0, v, color);
        }
    }

    pub fn draw3d_plane(&mut self, cx: f64, cy: f64, cz: f64, w: f64, d: f64, color: u32) {
        let hw = w * 0.5;
        let hd = d * 0.5;
        self.draw_lit_quad_z(
            [
                (cx - hw, cy, cz - hd),
                (cx + hw, cy, cz - hd),
                (cx + hw, cy, cz + hd),
                (cx - hw, cy, cz + hd),
            ],
            color,
            true,
        );
    }

    pub(crate) fn rotate_xyz(p: (f64, f64, f64), rx: f64, ry: f64, rz: f64) -> (f64, f64, f64) {
        // Rotate X
        let (cx, sx) = (rx.cos(), rx.sin());
        let y1 = p.1 * cx - p.2 * sx;
        let z1 = p.1 * sx + p.2 * cx;
        let x1 = p.0;
        // Rotate Y
        let (cy, sy) = (ry.cos(), ry.sin());
        let x2 = x1 * cy + z1 * sy;
        let z2 = -x1 * sy + z1 * cy;
        let y2 = y1;
        // Rotate Z
        let (cz, sz) = (rz.cos(), rz.sin());
        (x2 * cz - y2 * sz, x2 * sz + y2 * cz, z2)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw3d_box(
        &mut self,
        cx: f64,
        cy: f64,
        cz: f64,
        w: f64,
        h: f64,
        d: f64,
        rx: f64,
        ry: f64,
        rz: f64,
        color: u32,
    ) {
        let (hw, hh, hd) = (w * 0.5, h * 0.5, d * 0.5);
        let local = [
            (-hw, -hh, -hd), (hw, -hh, -hd), (hw, hh, -hd), (-hw, hh, -hd),
            (-hw, -hh, hd),  (hw, -hh, hd),  (hw, hh, hd),  (-hw, hh, hd),
        ];
        let v: Vec<(f64, f64, f64)> = local
            .iter()
            .map(|&p| {
                let r = Self::rotate_xyz(p, rx, ry, rz);
                (cx + r.0, cy + r.1, cz + r.2)
            })
            .collect();
        let faces: [[usize; 4]; 6] = [
            [0, 1, 2, 3], // front
            [5, 4, 7, 6], // back
            [4, 0, 3, 7], // left
            [1, 5, 6, 2], // right
            [3, 2, 6, 7], // top
            [4, 5, 1, 0], // bottom
        ];
        for idx in faces {
            self.draw_lit_quad_z([v[idx[0]], v[idx[1]], v[idx[2]], v[idx[3]]], color, true);
        }
    }

    pub fn draw3d_cube(&mut self, cx: f64, cy: f64, cz: f64, size: f64, rot_y: f64, color: u32) {
        self.draw3d_box(cx, cy, cz, size, size, size, 0.0, rot_y, 0.0, color);
    }

    pub fn draw3d_pyramid(&mut self, cx: f64, cy: f64, cz: f64, size: f64, rot_y: f64, color: u32) {
        let h = size * 0.5;
        let cos_y = rot_y.cos();
        let sin_y = rot_y.sin();
        let rot = |lx: f64, ly: f64, lz: f64| {
            (cx + lx * cos_y + lz * sin_y, cy + ly, cz - lx * sin_y + lz * cos_y)
        };
        let b = [rot(-h, 0.0, -h), rot(h, 0.0, -h), rot(h, 0.0, h), rot(-h, 0.0, h)];
        let apex = rot(0.0, size, 0.0);
        let wire = Some(0xFFE2_E8F0);
        for i in 0..4 {
            let j = (i + 1) % 4;
            self.draw_lit_tri_z(b[i], b[j], apex, color, wire);
        }
        self.draw_lit_quad_z([b[3], b[2], b[1], b[0]], color, false);
    }

    pub fn draw3d_cylinder(&mut self, cx: f64, cy: f64, cz: f64, r: f64, h: f64, color: u32) {
        let segs = 16usize;
        let hh = h * 0.5;
        let mut bot = Vec::with_capacity(segs);
        let mut top = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = (i as f64 / segs as f64) * std::f64::consts::TAU;
            let px = cx + a.cos() * r;
            let pz = cz + a.sin() * r;
            bot.push((px, cy - hh, pz));
            top.push((px, cy + hh, pz));
        }
        let top_c = (cx, cy + hh, cz);
        let bot_c = (cx, cy - hh, cz);
        for i in 0..segs {
            let j = (i + 1) % segs;
            self.draw_lit_quad_z([bot[i], bot[j], top[j], top[i]], color, false);
            self.draw_lit_tri_z(top_c, top[i], top[j], color, None);
            self.draw_lit_tri_z(bot_c, bot[j], bot[i], color, None);
        }
    }

    pub fn draw3d_cone(&mut self, cx: f64, cy: f64, cz: f64, r: f64, h: f64, color: u32) {
        let segs = 16usize;
        let mut base = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = (i as f64 / segs as f64) * std::f64::consts::TAU;
            base.push((cx + a.cos() * r, cy, cz + a.sin() * r));
        }
        let apex = (cx, cy + h, cz);
        let base_c = (cx, cy, cz);
        for i in 0..segs {
            let j = (i + 1) % segs;
            self.draw_lit_tri_z(base[i], base[j], apex, color, None);
            self.draw_lit_tri_z(base_c, base[j], base[i], color, None);
        }
    }

    /// Per-pixel Z-buffered shaded sphere with diffuse + Blinn-Phong specular lighting.
    pub fn draw3d_sphere(&mut self, cx: f64, cy: f64, cz: f64, radius: f64, color: u32) {
        if let Some((sx, sy, depth)) = self.project(cx, cy, cz) {
            let sr = (radius * self.fov / depth).max(2.0);
            let ri = sr.ceil() as i32;
            let cxi = sx.round() as i32;
            let cyi = sy.round() as i32;
            let sr2 = sr * sr;
            let ld = self.light_dir;
            let amb = self.ambient;
            for dy in -ri..=ri {
                for dx in -ri..=ri {
                    let d2 = (dx * dx + dy * dy) as f64;
                    if d2 <= sr2 {
                        let nx = dx as f64 / sr;
                        let ny = -(dy as f64) / sr;
                        let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
                        // Light direction in screen-ish space (flipped z toward viewer)
                        let ndl = (nx * ld.0 + ny * ld.1 + nz * (-ld.2).abs().max(0.35)).max(0.0);
                        let diff = (amb + (1.0 - amb) * ndl).clamp(0.15, 1.0);
                        // Blinn-Phong specular highlight
                        let half = Self::normalize((ld.0, ld.1, 1.0));
                        let ndh = (nx * half.0 + ny * half.1 + nz * half.2).max(0.0);
                        let spec = ndh.powf(24.0) * 0.45;
                        let pz = (depth - nz * radius) as f32;
                        let col = Self::shade_color_spec(color, diff, spec);
                        self.put_pixel_z(cxi + dx, cyi + dy, pz, col);
                    }
                }
            }
        }
    }

    // ---- 2D <-> 3D fusion helpers ----

    pub fn project_x(&self, wx: f64, wy: f64, wz: f64) -> f64 {
        self.project(wx, wy, wz).map(|p| p.0).unwrap_or(-10000.0)
    }

    pub fn project_y(&self, wx: f64, wy: f64, wz: f64) -> f64 {
        self.project(wx, wy, wz).map(|p| p.1).unwrap_or(-10000.0)
    }

    pub fn project_visible(&self, wx: f64, wy: f64, wz: f64) -> bool {
        if let Some((sx, sy, _)) = self.project(wx, wy, wz) {
            sx >= 0.0 && sx < self.width as f64 && sy >= 0.0 && sy < self.height as f64
        } else {
            false
        }
    }

    /// Z-buffered 2D billboard disc placed in 3D space (distance-scaled & occluded by 3D geometry).
    pub fn draw_billboard(&mut self, wx: f64, wy: f64, wz: f64, size: f64, color: u32) {
        if let Some((sx, sy, depth)) = self.project(wx, wy, wz) {
            let sr = (size * self.fov / depth).clamp(2.0, 120.0);
            let ri = sr.ceil() as i32;
            let cxi = sx.round() as i32;
            let cyi = sy.round() as i32;
            let r2 = sr * sr;
            let z = depth as f32;
            for dy in -ri..=ri {
                for dx in -ri..=ri {
                    let d2 = (dx * dx + dy * dy) as f64;
                    if d2 <= r2 {
                        let edge = 1.0 - (d2 / r2).sqrt();
                        let col = if edge < 0.25 {
                            Self::shade_color(color, 1.0)
                        } else {
                            Self::shade_color(color, 0.72 + edge * 0.28)
                        };
                        self.put_pixel_z(cxi + dx, cyi + dy, z, col);
                    }
                }
            }
        }
    }

    /// Draws centered 2D bitmap text anchored to a 3D world coordinate.
    pub fn draw_label3d(&mut self, wx: f64, wy: f64, wz: f64, text: &str, scale: f64, color: u32) {
        if let Some((sx, sy, _)) = self.project(wx, wy, wz) {
            if sx < -200.0 || sx > self.width as f64 + 200.0 || sy < -80.0 || sy > self.height as f64 + 80.0 {
                return;
            }
            let s = scale.round().max(1.0);
            let tw = text.chars().count() as f64 * 8.0 * s;
            self.draw_text(sx - tw * 0.5, sy - 8.0 * s - 4.0, text, s, color);
        }
    }
}

thread_local! {
    static GAME_STATE: std::cell::RefCell<Option<GameState>> = const { std::cell::RefCell::new(None) };
    static TEST_GAME_FRAMES: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static LAST_NON_BG_PIXELS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn set_headless_frames(frames: Option<usize>) {
    TEST_GAME_FRAMES.with(|c| c.set(frames));
}

pub fn last_drawn_pixel_count() -> usize {
    LAST_NON_BG_PIXELS.with(|c| c.get())
}

pub(crate) fn with_game<R>(f: impl FnOnce(&mut GameState) -> R, default: R) -> R {
    GAME_STATE.with(|cell| {
        if let Ok(mut g) = cell.try_borrow_mut() {
            if let Some(ref mut gs) = *g {
                return f(gs);
            }
        }
        default
    })
}

pub(crate) fn is_game_headless() -> bool {
    TEST_GAME_FRAMES.with(|c| c.get()).is_some()
        || (std::env::var("BRAITER_HEADLESS").or_else(|_| std::env::var("ZHENG_HEADLESS")).as_deref() == Ok("1"))
}

pub(crate) fn str_from_handle(h: usize) -> String {
    if h == 0 {
        String::new()
    } else {
        unsafe { (*(h as *const String)).clone() }
    }
}

// ---- 2D drawing exports ----
#[no_mangle]
pub extern "C" fn zeng_rt_draw_clear(color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.clear(col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_rect(x: f64, y: f64, w: f64, h: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.rect(x, y, w, h, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_round_rect(x: f64, y: f64, w: f64, h: f64, r: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.round_rect(x, y, w, h, r, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_rect_outline(x: f64, y: f64, w: f64, h: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.rect_outline(x, y, w, h, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_circle(cx: f64, cy: f64, r: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.circle(cx, cy, r, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_circle_outline(cx: f64, cy: f64, r: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.circle_outline(cx, cy, r, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_ellipse(cx: f64, cy: f64, rx: f64, ry: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.ellipse(cx, cy, rx, ry, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_pixel(x: f64, y: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.put_pixel(x.round() as i32, y.round() as i32, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_text(x: f64, y: f64, text_h: usize, scale: f64, color_h: usize) {
    let text = str_from_handle(text_h);
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.draw_text(x, y, &text, scale, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_line(x0: f64, y0: f64, x1: f64, y1: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.line(x0, y0, x1, y1, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_triangle(x0: f64, y0: f64, x1: f64, y1: f64, x2: f64, y2: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.triangle(x0, y0, x1, y1, x2, y2, col), ());
}

// ---- Collision helpers (2D & 3D) ----
#[no_mangle]
pub extern "C" fn zeng_rt_hit_rect(ax: f64, ay: f64, aw: f64, ah: f64, bx: f64, by: f64, bw: f64, bh: f64) -> f64 {
    if ax < bx + bw && ax + aw > bx && ay < by + bh && ay + ah > by { 1.0 } else { 0.0 }
}
#[no_mangle]
pub extern "C" fn zeng_rt_hit_circle(ax: f64, ay: f64, ar: f64, bx: f64, by: f64, br: f64) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    if dx * dx + dy * dy <= (ar + br) * (ar + br) { 1.0 } else { 0.0 }
}
#[no_mangle]
pub extern "C" fn zeng_rt_hit_point_rect(px: f64, py: f64, x: f64, y: f64, w: f64, h: f64) -> f64 {
    if px >= x && px <= x + w && py >= y && py <= y + h { 1.0 } else { 0.0 }
}
#[no_mangle]
pub extern "C" fn zeng_rt_hit_point_circle(px: f64, py: f64, cx: f64, cy: f64, r: f64) -> f64 {
    let dx = px - cx;
    let dy = py - cy;
    if dx * dx + dy * dy <= r * r { 1.0 } else { 0.0 }
}
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn zeng_rt_hit3d_box(
    ax: f64, ay: f64, az: f64, aw: f64, ah: f64, ad: f64,
    bx: f64, by: f64, bz: f64, bw: f64, bh: f64, bd: f64,
) -> f64 {
    let ox = (ax - bx).abs() * 2.0 < (aw + bw);
    let oy = (ay - by).abs() * 2.0 < (ah + bh);
    let oz = (az - bz).abs() * 2.0 < (ad + bd);
    if ox && oy && oz { 1.0 } else { 0.0 }
}
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn zeng_rt_hit3d_sphere(
    ax: f64, ay: f64, az: f64, ar: f64,
    bx: f64, by: f64, bz: f64, br: f64,
) -> f64 {
    let dx = ax - bx;
    let dy = ay - by;
    let dz = az - bz;
    let rs = ar + br;
    if dx * dx + dy * dy + dz * dz <= rs * rs { 1.0 } else { 0.0 }
}

// ---- Input & Stage telemetry exports ----
#[no_mangle]
pub extern "C" fn zeng_rt_key_down(key_h: usize) -> f64 {
    let name = str_from_handle(key_h).to_lowercase();
    with_game(|g| if g.keys_down.contains(&name) { 1.0 } else { 0.0 }, 0.0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_key_pressed(key_h: usize) -> f64 {
    let name = str_from_handle(key_h).to_lowercase();
    with_game(
        |g| if g.keys_down.contains(&name) && !g.prev_keys_down.contains(&name) { 1.0 } else { 0.0 },
        0.0,
    )
}
#[no_mangle]
pub extern "C" fn zeng_rt_key_released(key_h: usize) -> f64 {
    let name = str_from_handle(key_h).to_lowercase();
    with_game(
        |g| if !g.keys_down.contains(&name) && g.prev_keys_down.contains(&name) { 1.0 } else { 0.0 },
        0.0,
    )
}
#[no_mangle]
pub extern "C" fn zeng_rt_mouse_x() -> f64 { with_game(|g| g.mouse_x, 0.0) }
#[no_mangle]
pub extern "C" fn zeng_rt_mouse_y() -> f64 { with_game(|g| g.mouse_y, 0.0) }
#[no_mangle]
pub extern "C" fn zeng_rt_mouse_down() -> f64 { with_game(|g| if g.mouse_down { 1.0 } else { 0.0 }, 0.0) }
#[no_mangle]
pub extern "C" fn zeng_rt_mouse_clicked() -> f64 {
    with_game(|g| if g.mouse_down && !g.prev_mouse_down { 1.0 } else { 0.0 }, 0.0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_mouse_right_down() -> f64 {
    with_game(|g| if g.mouse_right_down { 1.0 } else { 0.0 }, 0.0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_stage_width() -> f64 { with_game(|g| g.width as f64, 0.0) }
#[no_mangle]
pub extern "C" fn zeng_rt_stage_height() -> f64 { with_game(|g| g.height as f64, 0.0) }
#[no_mangle]
pub extern "C" fn zeng_rt_stage_fps() -> f64 { with_game(|g| g.fps, 60.0) }
#[no_mangle]
pub extern "C" fn zeng_rt_stage_time() -> f64 { with_game(|g| g.elapsed, 0.0) }

// ---- 3D camera, lighting & drawing exports ----
#[no_mangle]
pub extern "C" fn zeng_rt_camera_set(x: f64, y: f64, z: f64, yaw: f64, pitch: f64) {
    with_game(|g| {
        g.cam_x = x;
        g.cam_y = y;
        g.cam_z = z;
        g.cam_yaw = yaw;
        g.cam_pitch = pitch;
    }, ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_camera_look_at(x: f64, y: f64, z: f64, tx: f64, ty: f64, tz: f64) {
    crate::ext_game_gpu::set_gpu_camera(x, y, z, tx, ty, tz);
    with_game(|g| g.camera_look_at(x, y, z, tx, ty, tz), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_camera_fov(deg: f64) {
    with_game(|g| g.camera_fov(deg), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_camera_project_x(wx: f64, wy: f64, wz: f64) -> f64 {
    with_game(|g| g.project_x(wx, wy, wz), -10000.0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_camera_project_y(wx: f64, wy: f64, wz: f64) -> f64 {
    with_game(|g| g.project_y(wx, wy, wz), -10000.0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_camera_project_visible(wx: f64, wy: f64, wz: f64) -> f64 {
    with_game(|g| if g.project_visible(wx, wy, wz) { 1.0 } else { 0.0 }, 0.0)
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_billboard(wx: f64, wy: f64, wz: f64, size: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.draw_billboard(wx, wy, wz, size, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw_label3d(wx: f64, wy: f64, wz: f64, text_h: usize, scale: f64, color_h: usize) {
    let text = str_from_handle(text_h);
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.draw_label3d(wx, wy, wz, &text, scale, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_light_set(dx: f64, dy: f64, dz: f64, ambient: f64) {
    crate::ext_game_gpu::set_gpu_light(dx, dy, dz, ambient);
    with_game(|g| g.light_set(dx, dy, dz, ambient), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw3d_clear(color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    let r = ((col >> 16) & 0xFF) as f32 / 255.0;
    let g = ((col >> 8) & 0xFF) as f32 / 255.0;
    let b = (col & 0xFF) as f32 / 255.0;
    crate::ext_game_gpu::clear_gpu_queue();
    crate::ext_game_gpu::push_gpu_cmd(crate::ext_game_gpu::GpuCmd::Clear([r, g, b]));
    zeng_rt_draw_clear(color_h);
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw3d_grid(size: f64, step: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.draw3d_grid(size, step, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw3d_plane(cx: f64, cy: f64, cz: f64, w: f64, d: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.draw3d_plane(cx, cy, cz, w, d, col), ());
}
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn zeng_rt_draw3d_box(
    cx: f64, cy: f64, cz: f64,
    w: f64, h: f64, d: f64,
    rx: f64, ry: f64, rz: f64,
    color_h: usize,
) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    let cr = ((col >> 16) & 0xFF) as f32 / 255.0;
    let cg = ((col >> 8) & 0xFF) as f32 / 255.0;
    let cb = (col & 0xFF) as f32 / 255.0;
    crate::ext_game_gpu::push_gpu_cmd(crate::ext_game_gpu::GpuCmd::Box {
        cx: cx as f32, cy: cy as f32, cz: cz as f32,
        w: w as f32, h: h as f32, d: d as f32,
        rx: rx as f32, ry: ry as f32, rz: rz as f32,
        color: [cr, cg, cb],
    });
    with_game(|g| g.draw3d_box(cx, cy, cz, w, h, d, rx, ry, rz, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw3d_cube(cx: f64, cy: f64, cz: f64, size: f64, rot_y: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    let cr = ((col >> 16) & 0xFF) as f32 / 255.0;
    let cg = ((col >> 8) & 0xFF) as f32 / 255.0;
    let cb = (col & 0xFF) as f32 / 255.0;
    crate::ext_game_gpu::push_gpu_cmd(crate::ext_game_gpu::GpuCmd::Box {
        cx: cx as f32, cy: cy as f32, cz: cz as f32,
        w: size as f32, h: size as f32, d: size as f32,
        rx: 0.0, ry: rot_y as f32, rz: 0.0,
        color: [cr, cg, cb],
    });
    with_game(|g| g.draw3d_cube(cx, cy, cz, size, rot_y, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw3d_pyramid(cx: f64, cy: f64, cz: f64, size: f64, rot_y: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.draw3d_pyramid(cx, cy, cz, size, rot_y, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw3d_cylinder(cx: f64, cy: f64, cz: f64, r: f64, h: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.draw3d_cylinder(cx, cy, cz, r, h, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw3d_cone(cx: f64, cy: f64, cz: f64, r: f64, h: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.draw3d_cone(cx, cy, cz, r, h, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw3d_sphere(cx: f64, cy: f64, cz: f64, r: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    let cr = ((col >> 16) & 0xFF) as f32 / 255.0;
    let cg = ((col >> 8) & 0xFF) as f32 / 255.0;
    let cb = (col & 0xFF) as f32 / 255.0;
    crate::ext_game_gpu::push_gpu_cmd(crate::ext_game_gpu::GpuCmd::Sphere {
        cx: cx as f32, cy: cy as f32, cz: cz as f32,
        r: r as f32,
        color: [cr, cg, cb],
    });
    with_game(|g| g.draw3d_sphere(cx, cy, cz, r, col), ());
}
#[no_mangle]
pub extern "C" fn zeng_rt_draw3d_line(x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64, color_h: usize) {
    let col = GameState::parse_hex_color(&str_from_handle(color_h));
    with_game(|g| g.draw3d_line(x0, y0, z0, x1, y1, z1, col), ());
}

fn sync_keys(win: &Window, gs: &mut GameState) {
    gs.prev_keys_down = gs.keys_down.clone();
    gs.prev_mouse_down = gs.mouse_down;
    gs.keys_down.clear();
    let mapping: &[(Key, &str)] = &[
        (Key::Left, "left"), (Key::Right, "right"), (Key::Up, "up"), (Key::Down, "down"),
        (Key::W, "w"), (Key::A, "a"), (Key::S, "s"), (Key::D, "d"),
        (Key::Q, "q"), (Key::E, "e"), (Key::R, "r"), (Key::F, "f"),
        (Key::Space, "space"), (Key::Escape, "escape"), (Key::Enter, "enter"),
        (Key::Tab, "tab"), (Key::LeftShift, "shift"), (Key::RightShift, "shift"),
        (Key::Key0, "0"), (Key::Key1, "1"), (Key::Key2, "2"), (Key::Key3, "3"),
        (Key::Key4, "4"), (Key::Key5, "5"), (Key::Key6, "6"), (Key::Key7, "7"),
        (Key::Key8, "8"), (Key::Key9, "9"),
    ];
    for &(k, name) in mapping {
        if win.is_key_down(k) {
            gs.keys_down.insert(name.to_string());
        }
    }
    if let Some((mx, my)) = win.get_mouse_pos(MouseMode::Clamp) {
        gs.mouse_x = mx as f64;
        gs.mouse_y = my as f64;
    }
    gs.mouse_down = win.get_mouse_down(MouseButton::Left);
    gs.mouse_right_down = win.get_mouse_down(MouseButton::Right);
}

pub fn run_game_loop(
    title: &str,
    width: usize,
    height: usize,
    on_start: Option<extern "C" fn()>,
    on_update: Option<extern "C" fn(f64)>,
    on_draw: Option<extern "C" fn()>,
) -> Result<(), String> {
    let w = width.max(64);
    let h = height.max(64);
    GAME_STATE.with(|cell| {
        *cell.borrow_mut() = Some(GameState::new(w, h));
    });

    if let Some(f) = on_start {
        f();
    }

    let headless_frames = TEST_GAME_FRAMES
        .with(|c| c.get())
        .or_else(|| {
            if std::env::var("BRAITER_HEADLESS").or_else(|_| std::env::var("ZHENG_HEADLESS")).as_deref() == Ok("1") {
                Some(2)
            } else {
                None
            }
        });

    if let Some(frames) = headless_frames {
        for _ in 0..frames {
            with_game(|g| {
                g.elapsed += 1.0 / 60.0;
                g.fps = 60.0;
            }, ());
            if let Some(u) = on_update {
                u(1.0 / 60.0);
            }
            if let Some(d) = on_draw {
                d();
            }
        }
        let non_bg = with_game(
            |g| {
                let first = g.buffer.first().copied().unwrap_or(0);
                g.buffer.iter().filter(|&&px| px != first).count()
            },
            0,
        );
        LAST_NON_BG_PIXELS.with(|c| c.set(non_bg));
        return Ok(());
    }

    let mut window = Window::new(title, w, h, WindowOptions::default())
        .map_err(|e| format!("minifb window error: {e}"))?;
    window.set_target_fps(60);

    let mut last = Instant::now();
    while window.is_open() && !window.is_key_down(Key::Escape) {
        let now = Instant::now();
        let dt = (now - last).as_secs_f64().clamp(0.0001, 0.05);
        last = now;

        with_game(|g| {
            sync_keys(&window, g);
            g.elapsed += dt;
            g.fps = g.fps * 0.85 + (1.0 / dt) * 0.15;
        }, ());
        if let Some(u) = on_update {
            u(dt);
        }
        if let Some(d) = on_draw {
            d();
        }
        let used_gpu = if crate::ext_game_gpu::is_gpu_mode() {
            crate::ext_game_gpu::flush_gpu_frame(window.get_window_handle() as isize, w, h)
        } else {
            false
        };
        if !used_gpu {
            let res = with_game(|g| window.update_with_buffer(&g.buffer, g.width, g.height), Ok(()));
            if let Err(e) = res {
                return Err(format!("minifb buffer update error: {e}"));
            }
        } else {
            window.update();
        }
    }
    Ok(())
}

#[no_mangle]
pub extern "C" fn zeng_rt_game_run(
    title_h: usize,
    width: f64,
    height: f64,
    on_start: usize,
    on_update: usize,
    on_draw: usize,
) -> i32 {
    let title = str_from_handle(title_h);
    let start_fn: Option<extern "C" fn()> = if on_start != 0 {
        Some(unsafe { std::mem::transmute(on_start) })
    } else {
        None
    };
    let update_fn: Option<extern "C" fn(f64)> = if on_update != 0 {
        Some(unsafe { std::mem::transmute(on_update) })
    } else {
        None
    };
    let draw_fn: Option<extern "C" fn()> = if on_draw != 0 {
        Some(unsafe { std::mem::transmute(on_draw) })
    } else {
        None
    };
    match run_game_loop(&title, width as usize, height as usize, start_fn, update_fn, draw_fn) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}
