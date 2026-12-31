/*
 * Zheng 1.0.2 — Pure C99 Zero-Rust OpenGL 3D Game Runtime (`ext game`)
 * Native Win32 OpenGL (opengl32 + gdi32 + user32) + ZHENG_HEADLESS=1 mode.
 */
#ifndef BRAITER_GL_GAME_H
#define BRAITER_GL_GAME_H

#include "braiter_c99_rt.h"

#ifdef _WIN32
#include <GL/gl.h>
#endif

static char g_zg_game_title[256] = "Zheng Game";
static int g_zg_game_w = 800;
static int g_zg_game_h = 600;
static int g_zg_game_cmds = 0;

typedef double (*ZgGameStartFn)(void);
typedef double (*ZgGameUpdateFn)(double);
typedef double (*ZgGameDrawFn)(void);

static inline void zg_parse_hex_rgb(ZgStr *hex, float *r, float *g, float *b) {
    *r = 0.2f; *g = 0.6f; *b = 0.9f;
    if (!hex || !hex->data) return;
    const char *s = hex->data;
    if (s[0] == '#') s++;
    unsigned int val = 0;
    if (sscanf(s, "%x", &val) == 1) {
        *r = (float)((val >> 16) & 0xFF) / 255.0f;
        *g = (float)((val >> 8) & 0xFF) / 255.0f;
        *b = (float)(val & 0xFF) / 255.0f;
    }
}

static inline double zg_game_begin(ZgStr *title, double w, double h) {
    if (title && title->data) snprintf(g_zg_game_title, sizeof(g_zg_game_title), "%s", title->data);
    g_zg_game_w = (int)(w > 0 ? w : 800);
    g_zg_game_h = (int)(h > 0 ? h : 600);
    g_zg_game_cmds = 0;
    return 1.0;
}

static inline double zg_game_clear(ZgStr *hex) {
    g_zg_game_cmds++;
#ifdef _WIN32
    const char *hl = (getenv("BRAITER_HEADLESS") ? getenv("BRAITER_HEADLESS") : getenv("ZHENG_HEADLESS"));
    if (!hl || strcmp(hl, "1") != 0) {
        float r, g, b; zg_parse_hex_rgb(hex, &r, &g, &b);
        glClearColor(r, g, b, 1.0f);
        glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT);
    }
#else
    (void)hex;
#endif
    return 1.0;
}

static inline double zg_game_cube(double cx, double cy, double cz, double sz, double ry, ZgStr *hex) {
    g_zg_game_cmds++;
#ifdef _WIN32
    const char *hl = (getenv("BRAITER_HEADLESS") ? getenv("BRAITER_HEADLESS") : getenv("ZHENG_HEADLESS"));
    if (!hl || strcmp(hl, "1") != 0) {
        float r, g, b; zg_parse_hex_rgb(hex, &r, &g, &b);
        glPushMatrix();
        glTranslated(cx, cy, cz);
        glRotated(ry * 57.2957795, 0.0, 1.0, 0.0);
        glScaled(sz, sz, sz);
        glColor3f(r, g, b);
        glBegin(GL_QUADS);
        glNormal3f(0, 0, 1); glVertex3f(-0.5f, -0.5f, 0.5f); glVertex3f(0.5f, -0.5f, 0.5f); glVertex3f(0.5f, 0.5f, 0.5f); glVertex3f(-0.5f, 0.5f, 0.5f);
        glNormal3f(0, 0, -1); glVertex3f(-0.5f, -0.5f, -0.5f); glVertex3f(-0.5f, 0.5f, -0.5f); glVertex3f(0.5f, 0.5f, -0.5f); glVertex3f(0.5f, -0.5f, -0.5f);
        glEnd();
        glPopMatrix();
    }
#else
    (void)cx; (void)cy; (void)cz; (void)sz; (void)ry; (void)hex;
#endif
    return 1.0;
}

static inline double zg_game_cmd_count(void) { return (double)g_zg_game_cmds; }

static inline double zg_game_run(ZgGameStartFn on_start, ZgGameUpdateFn on_update, ZgGameDrawFn on_draw) {
    g_zg_game_cmds = 0;
    if (on_start) on_start();
    const char *hl = (getenv("BRAITER_HEADLESS") ? getenv("BRAITER_HEADLESS") : getenv("ZHENG_HEADLESS"));
    if (hl && strcmp(hl, "1") == 0) {
        for (int f = 0; f < 2; f++) {
            if (on_update) on_update(1.0 / 60.0);
            if (on_draw) on_draw();
        }
        printf("[Game-GL-C99 Headless] title=\"%s\" size=%dx%d cmds=%d\n",
               g_zg_game_title, g_zg_game_w, g_zg_game_h, g_zg_game_cmds);
        fflush(stdout);
        return 0.0;
    }
#ifdef _WIN32
    WNDCLASSW wc;
    memset(&wc, 0, sizeof(wc));
    wc.lpfnWndProc = DefWindowProcW;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"ZhengGLGame";
    RegisterClassW(&wc);
    wchar_t *wt = zg_to_wide(g_zg_game_title);
    HWND hwnd = CreateWindowExW(0, L"ZhengGLGame", wt, WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                                CW_USEDEFAULT, CW_USEDEFAULT, g_zg_game_w, g_zg_game_h,
                                NULL, NULL, wc.hInstance, NULL);
    free(wt);
    HDC hdc = GetDC(hwnd);
    PIXELFORMATDESCRIPTOR pfd;
    memset(&pfd, 0, sizeof(pfd));
    pfd.nSize = sizeof(pfd);
    pfd.nVersion = 1;
    pfd.dwFlags = PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER;
    pfd.iPixelType = PFD_TYPE_RGBA;
    pfd.cColorBits = 32;
    pfd.cDepthBits = 24;
    int pf = ChoosePixelFormat(hdc, &pfd);
    SetPixelFormat(hdc, pf, &pfd);
    HGLRC rc = wglCreateContext(hdc);
    wglMakeCurrent(hdc, rc);
    glEnable(GL_DEPTH_TEST);
    if (on_update) on_update(1.0 / 60.0);
    if (on_draw) on_draw();
    SwapBuffers(hdc);
    wglMakeCurrent(NULL, NULL);
    wglDeleteContext(rc);
    ReleaseDC(hwnd, hdc);
    DestroyWindow(hwnd);
#endif
    return 0.0;
}

#endif /* BRAITER_GL_GAME_H */
