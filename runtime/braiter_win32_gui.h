/*
 * Zheng 1.0.2 — Pure C99 Zero-Rust Win32 GUI Runtime (`ext window`)
 * Supports native Win32 controls & ZHENG_HEADLESS=1 automated testing.
 */
#ifndef BRAITER_WIN32_GUI_H
#define BRAITER_WIN32_GUI_H

#include "braiter_c99_rt.h"

#define ZG_MAX_WIDGETS 128
typedef struct {
    int kind; /* 1=label, 2=button, 3=input */
    char text[256];
} ZgWinWidget;

static char g_zg_win_title[256] = "Zheng Window";
static int g_zg_win_w = 640;
static int g_zg_win_h = 480;
static ZgWinWidget g_zg_widgets[ZG_MAX_WIDGETS];
static int g_zg_widget_count = 0;

static inline double zg_win_begin(ZgStr *title, double w, double h) {
    if (title && title->data) snprintf(g_zg_win_title, sizeof(g_zg_win_title), "%s", title->data);
    g_zg_win_w = (int)(w > 0 ? w : 640);
    g_zg_win_h = (int)(h > 0 ? h : 480);
    g_zg_widget_count = 0;
    return 1.0;
}

static inline double zg_win_label(ZgStr *txt) {
    if (g_zg_widget_count >= ZG_MAX_WIDGETS) return 0.0;
    g_zg_widgets[g_zg_widget_count].kind = 1;
    snprintf(g_zg_widgets[g_zg_widget_count].text, 256, "%s", (txt && txt->data) ? txt->data : "");
    g_zg_widget_count++;
    return (double)g_zg_widget_count;
}

static inline double zg_win_button(ZgStr *txt) {
    if (g_zg_widget_count >= ZG_MAX_WIDGETS) return 0.0;
    g_zg_widgets[g_zg_widget_count].kind = 2;
    snprintf(g_zg_widgets[g_zg_widget_count].text, 256, "%s", (txt && txt->data) ? txt->data : "");
    g_zg_widget_count++;
    return (double)g_zg_widget_count;
}

static inline double zg_win_widget_count(void) { return (double)g_zg_widget_count; }

static inline double zg_win_run(void) {
    const char *hl = (getenv("BRAITER_HEADLESS") ? getenv("BRAITER_HEADLESS") : getenv("ZHENG_HEADLESS"));
    if (hl && strcmp(hl, "1") == 0) {
        printf("[Win32-C99 Headless] title=\"%s\" size=%dx%d widgets=%d\n",
               g_zg_win_title, g_zg_win_w, g_zg_win_h, g_zg_widget_count);
        fflush(stdout);
        return 0.0;
    }
#ifdef _WIN32
    WNDCLASSW wc;
    memset(&wc, 0, sizeof(wc));
    wc.lpfnWndProc = DefWindowProcW;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"ZhengWin32Gui";
    RegisterClassW(&wc);
    wchar_t *wt = zg_to_wide(g_zg_win_title);
    HWND hwnd = CreateWindowExW(0, L"ZhengWin32Gui", wt, WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                                CW_USEDEFAULT, CW_USEDEFAULT, g_zg_win_w, g_zg_win_h,
                                NULL, NULL, wc.hInstance, NULL);
    free(wt);
    int y = 16;
    for (int i = 0; i < g_zg_widget_count; i++) {
        wchar_t *wtxt = zg_to_wide(g_zg_widgets[i].text);
        const wchar_t *cls = g_zg_widgets[i].kind == 2 ? L"BUTTON" : L"STATIC";
        CreateWindowExW(0, cls, wtxt, WS_CHILD | WS_VISIBLE, 16, y, g_zg_win_w - 48, 28,
                        hwnd, NULL, wc.hInstance, NULL);
        free(wtxt);
        y += 36;
    }
    MSG msg;
    while (GetMessageW(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
#endif
    return 0.0;
}

#endif /* BRAITER_WIN32_GUI_H */
