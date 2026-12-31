//! Hardware-accelerated OpenGL 3D backend (`stage.renderer("gpu")`).
//! Uses native Win32 `opengl32` + `gdi32` + `user32` (zero extra crates/DLLs),
//! and gracefully falls back to the software rasterizer in headless mode or
//! when an OpenGL context cannot be created.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub enum GpuCmd {
    Clear([f32; 3]),
    Box {
        cx: f32,
        cy: f32,
        cz: f32,
        w: f32,
        h: f32,
        d: f32,
        rx: f32,
        ry: f32,
        rz: f32,
        color: [f32; 3],
    },
    Sphere {
        cx: f32,
        cy: f32,
        cz: f32,
        r: f32,
        color: [f32; 3],
    },
}

static USE_GPU: AtomicBool = AtomicBool::new(false);
static GPU_ACTIVE: AtomicBool = AtomicBool::new(false);
static LAST_CMD_COUNT: AtomicUsize = AtomicUsize::new(0);
static GPU_QUEUE: Mutex<Vec<GpuCmd>> = Mutex::new(Vec::new());
static GPU_CAM: Mutex<[f32; 6]> = Mutex::new([0.0, 2.0, 6.0, 0.0, 0.0, 0.0]);
static GPU_LIGHT: Mutex<[f32; 4]> = Mutex::new([0.4, 0.8, 0.5, 0.3]);

pub fn is_gpu_mode() -> bool {
    USE_GPU.load(Ordering::Relaxed)
}

pub fn set_gpu_camera(x: f64, y: f64, z: f64, tx: f64, ty: f64, tz: f64) {
    if let Ok(mut c) = GPU_CAM.lock() {
        *c = [x as f32, y as f32, z as f32, tx as f32, ty as f32, tz as f32];
    }
}

pub fn set_gpu_light(dx: f64, dy: f64, dz: f64, ambient: f64) {
    if let Ok(mut l) = GPU_LIGHT.lock() {
        *l = [dx as f32, dy as f32, dz as f32, ambient as f32];
    }
}

pub fn clear_gpu_queue() {
    if let Ok(mut q) = GPU_QUEUE.lock() {
        q.clear();
    }
}

pub fn push_gpu_cmd(cmd: GpuCmd) {
    if !is_gpu_mode() {
        return;
    }
    if let Ok(mut q) = GPU_QUEUE.lock() {
        q.push(cmd);
        LAST_CMD_COUNT.store(q.len(), Ordering::Relaxed);
    }
}

pub fn last_gpu_cmd_count() -> usize {
    LAST_CMD_COUNT.load(Ordering::Relaxed)
}

fn str_from_h(h: usize) -> String {
    if h == 0 {
        String::new()
    } else {
        unsafe { (*(h as *const String)).clone() }
    }
}

#[no_mangle]
pub extern "C" fn zeng_rt_stage_renderer(mode_h: usize) -> f64 {
    let mode = str_from_h(mode_h).to_ascii_lowercase();
    let gpu = mode == "gpu" || mode == "opengl" || mode == "gl";
    USE_GPU.store(gpu, Ordering::Relaxed);
    if !gpu {
        GPU_ACTIVE.store(false, Ordering::Relaxed);
    }
    if gpu { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_stage_gpu_active() -> f64 {
    if GPU_ACTIVE.load(Ordering::Relaxed) { 1.0 } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn zeng_rt_stage_gpu_cmd_count() -> f64 {
    LAST_CMD_COUNT.load(Ordering::Relaxed) as f64
}

#[cfg(windows)]
mod gl_win32 {
    use super::*;
    use std::ffi::c_void;
    use std::ptr;

    #[link(name = "opengl32")]
    extern "system" {
        fn wglCreateContext(hdc: *mut c_void) -> *mut c_void;
        fn wglMakeCurrent(hdc: *mut c_void, hglrc: *mut c_void) -> i32;
        fn wglDeleteContext(hglrc: *mut c_void) -> i32;
        fn glViewport(x: i32, y: i32, w: i32, h: i32);
        fn glClearColor(r: f32, g: f32, b: f32, a: f32);
        fn glClear(mask: u32);
        fn glEnable(cap: u32);
        fn glMatrixMode(mode: u32);
        fn glLoadIdentity();
        fn glFrustum(l: f64, r: f64, b: f64, t: f64, n: f64, f: f64);
        fn glTranslatef(x: f32, y: f32, z: f32);
        fn glRotatef(angle: f32, x: f32, y: f32, z: f32);
        fn glScalef(x: f32, y: f32, z: f32);
        fn glPushMatrix();
        fn glPopMatrix();
        fn glColor3f(r: f32, g: f32, b: f32);
        fn glNormal3f(x: f32, y: f32, z: f32);
        fn glVertex3f(x: f32, y: f32, z: f32);
        fn glBegin(mode: u32);
        fn glEnd();
        fn glLightfv(light: u32, pname: u32, params: *const f32);
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn ChoosePixelFormat(hdc: *mut c_void, ppfd: *const PixelFormatDescriptor) -> i32;
        fn SetPixelFormat(hdc: *mut c_void, fmt: i32, ppfd: *const PixelFormatDescriptor) -> i32;
        fn SwapBuffers(hdc: *mut c_void) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetDC(hwnd: *mut c_void) -> *mut c_void;
        fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
    }

    #[repr(C)]
    struct PixelFormatDescriptor {
        n_size: u16,
        n_version: u16,
        dw_flags: u32,
        i_pixel_type: u8,
        c_color_bits: u8,
        c_red_bits: u8,
        c_red_shift: u8,
        c_green_bits: u8,
        c_green_shift: u8,
        c_blue_bits: u8,
        c_blue_shift: u8,
        c_alpha_bits: u8,
        c_alpha_shift: u8,
        c_accum_bits: u8,
        c_accum_red_bits: u8,
        c_accum_green_bits: u8,
        c_accum_blue_bits: u8,
        c_accum_alpha_bits: u8,
        c_depth_bits: u8,
        c_stencil_bits: u8,
        c_aux_buffers: u8,
        i_layer_type: u8,
        b_reserved: u8,
        dw_layer_mask: u32,
        dw_visible_mask: u32,
        dw_damage_mask: u32,
    }

    unsafe fn draw_unit_box() {
        const GL_QUADS: u32 = 0x0007;
        glBegin(GL_QUADS);
        // Front (+Z)
        glNormal3f(0.0, 0.0, 1.0);
        glVertex3f(-0.5, -0.5, 0.5); glVertex3f(0.5, -0.5, 0.5);
        glVertex3f(0.5, 0.5, 0.5); glVertex3f(-0.5, 0.5, 0.5);
        // Back (-Z)
        glNormal3f(0.0, 0.0, -1.0);
        glVertex3f(-0.5, -0.5, -0.5); glVertex3f(-0.5, 0.5, -0.5);
        glVertex3f(0.5, 0.5, -0.5); glVertex3f(0.5, -0.5, -0.5);
        // Top (+Y)
        glNormal3f(0.0, 1.0, 0.0);
        glVertex3f(-0.5, 0.5, -0.5); glVertex3f(-0.5, 0.5, 0.5);
        glVertex3f(0.5, 0.5, 0.5); glVertex3f(0.5, 0.5, -0.5);
        // Bottom (-Y)
        glNormal3f(0.0, -1.0, 0.0);
        glVertex3f(-0.5, -0.5, -0.5); glVertex3f(0.5, -0.5, -0.5);
        glVertex3f(0.5, -0.5, 0.5); glVertex3f(-0.5, -0.5, 0.5);
        // Right (+X)
        glNormal3f(1.0, 0.0, 0.0);
        glVertex3f(0.5, -0.5, -0.5); glVertex3f(0.5, 0.5, -0.5);
        glVertex3f(0.5, 0.5, 0.5); glVertex3f(0.5, -0.5, 0.5);
        // Left (-X)
        glNormal3f(-1.0, 0.0, 0.0);
        glVertex3f(-0.5, -0.5, -0.5); glVertex3f(-0.5, -0.5, 0.5);
        glVertex3f(-0.5, 0.5, 0.5); glVertex3f(-0.5, 0.5, -0.5);
        glEnd();
    }

    pub fn try_render_on_hwnd(hwnd: isize, width: usize, height: usize) -> bool {
        if hwnd == 0 || width == 0 || height == 0 {
            return false;
        }
        unsafe {
            let hdc = GetDC(hwnd as *mut c_void);
            if hdc.is_null() {
                return false;
            }
            let pfd = PixelFormatDescriptor {
                n_size: std::mem::size_of::<PixelFormatDescriptor>() as u16,
                n_version: 1,
                dw_flags: 0x00000004 | 0x00000020 | 0x00000001, // DRAW_TO_WINDOW | SUPPORT_OPENGL | DOUBLEBUFFER
                i_pixel_type: 0, // PFD_TYPE_RGBA
                c_color_bits: 32,
                c_red_bits: 0, c_red_shift: 0,
                c_green_bits: 0, c_green_shift: 0,
                c_blue_bits: 0, c_blue_shift: 0,
                c_alpha_bits: 0, c_alpha_shift: 0,
                c_accum_bits: 0, c_accum_red_bits: 0, c_accum_green_bits: 0, c_accum_blue_bits: 0, c_accum_alpha_bits: 0,
                c_depth_bits: 24,
                c_stencil_bits: 8,
                c_aux_buffers: 0,
                i_layer_type: 0,
                b_reserved: 0,
                dw_layer_mask: 0,
                dw_visible_mask: 0,
                dw_damage_mask: 0,
            };
            let pf = ChoosePixelFormat(hdc, &pfd);
            if pf == 0 || SetPixelFormat(hdc, pf, &pfd) == 0 {
                ReleaseDC(hwnd as *mut c_void, hdc);
                return false;
            }
            let hglrc = wglCreateContext(hdc);
            if hglrc.is_null() {
                ReleaseDC(hwnd as *mut c_void, hdc);
                return false;
            }
            wglMakeCurrent(hdc, hglrc);
            GPU_ACTIVE.store(true, Ordering::Relaxed);

            const GL_DEPTH_TEST: u32 = 0x0B71;
            const GL_LIGHTING: u32 = 0x0B50;
            const GL_LIGHT0: u32 = 0x4000;
            const GL_COLOR_MATERIAL: u32 = 0x0B57;
            const GL_PROJECTION: u32 = 0x1701;
            const GL_MODELVIEW: u32 = 0x1700;
            const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
            const GL_DEPTH_BUFFER_BIT: u32 = 0x0100;
            const GL_POSITION: u32 = 0x1203;
            const GL_AMBIENT: u32 = 0x1200;

            glViewport(0, 0, width as i32, height as i32);
            glEnable(GL_DEPTH_TEST);
            glEnable(GL_LIGHTING);
            glEnable(GL_LIGHT0);
            glEnable(GL_COLOR_MATERIAL);

            let aspect = width as f64 / height.max(1) as f64;
            let near = 0.1_f64;
            let top = near * (30.0_f64.to_radians()).tan();
            let right = top * aspect;
            glMatrixMode(GL_PROJECTION);
            glLoadIdentity();
            glFrustum(-right, right, -top, top, near, 500.0);

            glMatrixMode(GL_MODELVIEW);
            glLoadIdentity();
            let cam = GPU_CAM.lock().map(|c| *c).unwrap_or([0.0, 2.0, 6.0, 0.0, 0.0, 0.0]);
            glTranslatef(-cam[0], -cam[1], -cam[2]);
            let light = GPU_LIGHT.lock().map(|l| *l).unwrap_or([0.4, 0.8, 0.5, 0.3]);
            let lpos = [light[0], light[1], light[2], 0.0_f32];
            let lamb = [light[3], light[3], light[3], 1.0_f32];
            glLightfv(GL_LIGHT0, GL_POSITION, lpos.as_ptr());
            glLightfv(GL_LIGHT0, GL_AMBIENT, lamb.as_ptr());

            let cmds = GPU_QUEUE.lock().map(|q| q.clone()).unwrap_or_default();
            glClearColor(0.06, 0.09, 0.16, 1.0);
            glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
            for cmd in cmds {
                match cmd {
                    GpuCmd::Clear(c) => {
                        glClearColor(c[0], c[1], c[2], 1.0);
                        glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
                    }
                    GpuCmd::Box { cx, cy, cz, w, h, d, rx, ry, rz, color } => {
                        glPushMatrix();
                        glTranslatef(cx, cy, cz);
                        glRotatef(ry.to_degrees(), 0.0, 1.0, 0.0);
                        glRotatef(rx.to_degrees(), 1.0, 0.0, 0.0);
                        glRotatef(rz.to_degrees(), 0.0, 0.0, 1.0);
                        glScalef(w, h, d);
                        glColor3f(color[0], color[1], color[2]);
                        draw_unit_box();
                        glPopMatrix();
                    }
                    GpuCmd::Sphere { cx, cy, cz, r, color } => {
                        glPushMatrix();
                        glTranslatef(cx, cy, cz);
                        glScalef(r * 2.0, r * 2.0, r * 2.0);
                        glColor3f(color[0], color[1], color[2]);
                        draw_unit_box();
                        glPopMatrix();
                    }
                }
            }
            SwapBuffers(hdc);
            wglMakeCurrent(ptr::null_mut(), ptr::null_mut());
            wglDeleteContext(hglrc);
            ReleaseDC(hwnd as *mut c_void, hdc);
            true
        }
    }
}

pub fn flush_gpu_frame(hwnd: isize, width: usize, height: usize) -> bool {
    if !is_gpu_mode() {
        return false;
    }
    #[cfg(windows)]
    {
        return gl_win32::try_render_on_hwnd(hwnd, width, height);
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, width, height);
        false
    }
}
