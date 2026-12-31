/*
 * Zheng (臻) 1.0.2 — Zero-Rust Pure-C99/C11 Intrusive-ARC Runtime
 * Single-header, lock-free atomic reference counting (no global HashMap/Mutex).
 * Compatible with MSVC (cl.exe /O2 /utf-8) and GCC/Clang (-O3 -std=c11).
 */
#ifndef BRAITER_C99_RT_H
#define BRAITER_C99_RT_H

#ifndef _CRT_SECURE_NO_WARNINGS
#define _CRT_SECURE_NO_WARNINGS
#endif

#include <ctype.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#ifdef _WIN32
#if !defined(WIN32_LEAN_AND_MEAN) && !defined(__TINYC__)
#define WIN32_LEAN_AND_MEAN
#endif
#ifdef ZG_NEED_HTTP
#include <winsock2.h>
#include <ws2tcpip.h>
#endif
#include <windows.h>
#ifndef __TINYC__
#include <shellapi.h>
#else
#ifndef CP_UTF8
#define CP_UTF8 65001
#endif
WINBASEAPI int WINAPI WideCharToMultiByte(UINT, DWORD, LPCWSTR, int, LPSTR, int, LPCSTR, LPBOOL);
WINBASEAPI int WINAPI MultiByteToWideChar(UINT, DWORD, LPCSTR, int, LPWSTR, int);
WINBASEAPI BOOL WINAPI SetConsoleOutputCP(UINT);
WINBASEAPI BOOL WINAPI SetConsoleCP(UINT);
#endif
#else
#include <dirent.h>
#include <dlfcn.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <unistd.h>
#endif

#ifndef M_PI
#define M_PI 3.14159265358979323846
#endif

/* ---- Branch-prediction hints & cold-path attributes ---- */
#if defined(__GNUC__) || defined(__clang__)
#define ZG_LIKELY(x)   __builtin_expect(!!(x), 1)
#define ZG_UNLIKELY(x) __builtin_expect(!!(x), 0)
#define ZG_NOINLINE    __attribute__((noinline, cold))
#elif defined(_MSC_VER)
#define ZG_LIKELY(x)   (x)
#define ZG_UNLIKELY(x) (x)
#define ZG_NOINLINE    __declspec(noinline)
#else
#define ZG_LIKELY(x)   (x)
#define ZG_UNLIKELY(x) (x)
#define ZG_NOINLINE
#endif

/* ---- Checked Allocators (overflow & OOM protection) ---- */
static ZG_NOINLINE void zg_oom_abort(const char *ctx, size_t bytes) {
    fprintf(stderr, "[ZHENG MEMORY SAFETY] Allocation failed (%s, %zu bytes)\n", ctx, bytes);
    exit(137);
}
static inline void *zg_xmalloc(size_t n) {
    void *p = malloc(n);
    if (ZG_UNLIKELY(!p && n > 0)) zg_oom_abort("malloc", n);
    return p;
}
static inline void *zg_xcalloc(size_t count, size_t elem_size) {
    if (ZG_UNLIKELY(elem_size != 0 && count > SIZE_MAX / elem_size)) {
        zg_oom_abort("calloc-overflow", count);
    }
    void *p = calloc(count, elem_size);
    if (ZG_UNLIKELY(!p && count > 0 && elem_size > 0)) zg_oom_abort("calloc", count * elem_size);
    return p;
}
static inline void *zg_xrealloc_arr(void *ptr, size_t count, size_t elem_size) {
    if (ZG_UNLIKELY(elem_size != 0 && count > SIZE_MAX / elem_size)) {
        zg_oom_abort("realloc-overflow", count);
    }
    size_t total = count * elem_size;
    void *p = realloc(ptr, total);
    if (ZG_UNLIKELY(!p && total > 0)) zg_oom_abort("realloc", total);
    return p;
}

/* ---- TinyCC compatibility ---- */
#ifdef __TINYC__
#ifndef __restrict
#define __restrict restrict
#endif
#endif

/* ---- Portable lock-free 64-bit atomics (non-volatile fast path by default) ---- */
#ifdef ZG_MULTITHREADED
typedef volatile int64_t zg_rc_t;
#ifdef _MSC_VER
#include <intrin.h>
static inline int64_t zg_atomic_inc(zg_rc_t *p) { return _InterlockedIncrement64(p); }
static inline int64_t zg_atomic_dec(zg_rc_t *p) { return _InterlockedDecrement64(p); }
static inline int64_t zg_atomic_load(zg_rc_t *p) { return _InterlockedCompareExchange64(p, 0, 0); }
static inline void zg_atomic_store(zg_rc_t *p, int64_t v) { _InterlockedExchange64(p, v); }
#elif defined(__TINYC__)
static inline int64_t zg_atomic_inc(zg_rc_t *p) {
    int64_t d = 1;
    __asm__ __volatile__("lock xaddq %0, (%1)" : "+r"(d) : "r"(p) : "memory");
    return d + 1;
}
static inline int64_t zg_atomic_dec(zg_rc_t *p) {
    int64_t d = -1;
    __asm__ __volatile__("lock xaddq %0, (%1)" : "+r"(d) : "r"(p) : "memory");
    return d - 1;
}
static inline int64_t zg_atomic_load(zg_rc_t *p) {
    int64_t v;
    __asm__ __volatile__("movq (%1), %0" : "=r"(v) : "r"(p) : "memory");
    return v;
}
static inline void zg_atomic_store(zg_rc_t *p, int64_t v) {
    __asm__ __volatile__("xchgq %0, (%1)" : "+r"(v) : "r"(p) : "memory");
}
#else
static inline int64_t zg_atomic_inc(zg_rc_t *p) { return __atomic_add_fetch(p, 1, __ATOMIC_ACQ_REL); }
static inline int64_t zg_atomic_dec(zg_rc_t *p) { return __atomic_sub_fetch(p, 1, __ATOMIC_ACQ_REL); }
static inline int64_t zg_atomic_load(zg_rc_t *p) { return __atomic_load_n(p, __ATOMIC_ACQUIRE); }
static inline void zg_atomic_store(zg_rc_t *p, int64_t v) { __atomic_store_n(p, v, __ATOMIC_RELEASE); }
#endif
#else
typedef int64_t zg_rc_t;
static inline int64_t zg_atomic_inc(zg_rc_t *p) { return ++(*p); }
static inline int64_t zg_atomic_dec(zg_rc_t *p) { return --(*p); }
static inline int64_t zg_atomic_load(zg_rc_t *p) { return *p; }
static inline void zg_atomic_store(zg_rc_t *p, int64_t v) { *p = v; }
#endif

/* ---- Intrusive ARC header (embedded at offset 0 of every heap object) ---- */
typedef enum {
    ZG_KIND_STR = 1,
    ZG_KIND_LIST = 2,
    ZG_KIND_SLIST = 3,
    ZG_KIND_MAP = 4,
    ZG_KIND_SMAP = 5,
    ZG_KIND_WEAK = 6,
    ZG_KIND_STRUCT = 7,
    ZG_KIND_BLIST = 8
} ZgKind;

#define ZG_FLAG_IMMORTAL 1u
#define ZG_FLAG_ASCII    2u
#define ZG_FLAG_NONASCII 4u

typedef struct ZgArc {
    zg_rc_t strong;
    zg_rc_t weak; /* +1 implicit weak while strong > 0 */
    uint16_t kind;
    uint8_t alive;
    uint8_t flags;
} ZgArc;

typedef struct ZgStr {
    ZgArc arc;
    size_t len;   /* UTF-8 byte length */
    char *data;   /* points to sso[] when len < 24, otherwise heap or static literal */
    char sso[24]; /* inline SSO buffer: zero extra malloc for short strings */
} ZgStr;

#define ZG_STR_POOL_CAP 256
static ZgStr *g_zg_str_pool[ZG_STR_POOL_CAP];
static int g_zg_str_pool_len = 0;

static inline ZgStr *zg_str_alloc_node(void) {
#ifndef ZG_MULTITHREADED
    if (ZG_LIKELY(g_zg_str_pool_len > 0)) {
        return g_zg_str_pool[--g_zg_str_pool_len];
    }
#endif
    return (ZgStr *)zg_xmalloc(sizeof(ZgStr));
}

static inline void zg_str_free_node(ZgStr *s) {
#ifndef ZG_MULTITHREADED
    if (ZG_LIKELY(g_zg_str_pool_len < ZG_STR_POOL_CAP)) {
        g_zg_str_pool[g_zg_str_pool_len++] = s;
        return;
    }
#endif
    free(s);
}

typedef struct ZgList {
    ZgArc arc;
    size_t len;
    size_t cap;
    double *data;
} ZgList;

#define ZG_LIST_BUF_POOL_CAP 4
#define ZG_LIST_NODE_POOL_CAP 16
typedef struct ZgListBuf {
    double *data;
    size_t cap;
} ZgListBuf;
static ZgListBuf g_zg_list_buf_pool[ZG_LIST_BUF_POOL_CAP];
static int g_zg_list_buf_pool_len = 0;
static ZgList *g_zg_list_node_pool[ZG_LIST_NODE_POOL_CAP];
static int g_zg_list_node_pool_len = 0;

/* 1-byte compact list for bool / byte-range (0..255) integer arrays — fits in L2 cache! */
typedef struct ZgBList {
    ZgArc arc;
    size_t len;
    size_t cap;
    uint8_t *data;
} ZgBList;

typedef struct ZgBListBuf {
    uint8_t *data;
    size_t cap;
} ZgBListBuf;
static ZgBListBuf g_zg_blist_buf_pool[ZG_LIST_BUF_POOL_CAP];
static int g_zg_blist_buf_pool_len = 0;
static ZgBList *g_zg_blist_node_pool[ZG_LIST_NODE_POOL_CAP];
static int g_zg_blist_node_pool_len = 0;

typedef struct ZgSList {
    ZgArc arc;
    size_t len;
    size_t cap;
    ZgStr **data;
} ZgSList;

typedef struct ZgMapEntry {
    uint64_t hash;
    char *key;
    size_t key_len;
    double val;
    uint8_t state; /* 0 = empty, 1 = occupied, 2 = tombstone */
} ZgMapEntry;

typedef struct ZgMap {
    ZgArc arc;
    size_t len;
    size_t used; /* occupied + tombstones */
    size_t cap;  /* always 0 or power of 2 */
    ZgMapEntry *entries;
} ZgMap;

typedef struct ZgSMapEntry {
    uint64_t hash;
    char *key;
    size_t key_len;
    ZgStr *val;
    uint8_t state; /* 0 = empty, 1 = occupied, 2 = tombstone */
} ZgSMapEntry;

typedef struct ZgSMap {
    ZgArc arc;
    size_t len;
    size_t used; /* occupied + tombstones */
    size_t cap;  /* always 0 or power of 2 */
    ZgSMapEntry *entries;
} ZgSMap;

typedef struct ZgWeak {
    ZgArc arc;
    ZgArc *target;
} ZgWeak;

static zg_rc_t g_zg_live_objects = 0;
static ZgSList *g_zg_argv = NULL;
static char g_zg_err_buf[2048];
static int g_zg_has_err = 0;
static uint64_t g_zg_rng = 0x9E3779B97F4A7C15ULL;

static inline void zg_arc_init(ZgArc *a, uint32_t kind) {
    a->strong = 1;
    a->weak = 1;
    a->kind = (uint16_t)kind;
    a->alive = 1;
    a->flags = 0;
    zg_atomic_inc(&g_zg_live_objects);
}

static inline void *zg_retain(void *ptr) {
    if (ZG_UNLIKELY(!ptr)) return NULL;
    ZgArc *a = (ZgArc *)ptr;
    if (ZG_UNLIKELY(a->flags & ZG_FLAG_IMMORTAL)) return ptr;
    if (ZG_LIKELY(a->alive)) zg_atomic_inc(&a->strong);
    return ptr;
}

static inline void zg_release(void *ptr);

static inline void zg_destroy_payload(ZgArc *a) {
    switch (a->kind) {
    case ZG_KIND_STR: {
        ZgStr *s = (ZgStr *)a;
        if (s->data && s->data != s->sso) free(s->data);
        s->data = NULL;
        s->len = 0;
        break;
    }
    case ZG_KIND_LIST: {
        ZgList *l = (ZgList *)a;
#ifndef ZG_MULTITHREADED
        if (l->data && l->cap >= 16 && g_zg_list_buf_pool_len < ZG_LIST_BUF_POOL_CAP) {
            g_zg_list_buf_pool[g_zg_list_buf_pool_len].data = l->data;
            g_zg_list_buf_pool[g_zg_list_buf_pool_len].cap = l->cap;
            g_zg_list_buf_pool_len++;
            l->data = NULL;
            l->len = 0;
            l->cap = 0;
            break;
        }
#endif
        free(l->data);
        l->data = NULL;
        l->len = 0;
        l->cap = 0;
        break;
    }
    case ZG_KIND_BLIST: {
        ZgBList *l = (ZgBList *)a;
#ifndef ZG_MULTITHREADED
        if (l->data && l->cap >= 16 && g_zg_blist_buf_pool_len < ZG_LIST_BUF_POOL_CAP) {
            g_zg_blist_buf_pool[g_zg_blist_buf_pool_len].data = l->data;
            g_zg_blist_buf_pool[g_zg_blist_buf_pool_len].cap = l->cap;
            g_zg_blist_buf_pool_len++;
            l->data = NULL;
            l->len = 0;
            l->cap = 0;
            break;
        }
#endif
        free(l->data);
        l->data = NULL;
        l->len = 0;
        l->cap = 0;
        break;
    }
    case ZG_KIND_SLIST: {
        ZgSList *l = (ZgSList *)a;
        for (size_t i = 0; i < l->len; i++) zg_release(l->data[i]);
        free(l->data);
        l->data = NULL;
        l->len = 0;
        l->cap = 0;
        break;
    }
    case ZG_KIND_MAP: {
        ZgMap *m = (ZgMap *)a;
        for (size_t i = 0; i < m->cap; i++) {
            if (m->entries[i].state == 1) free(m->entries[i].key);
        }
        free(m->entries);
        m->entries = NULL;
        m->len = 0;
        m->used = 0;
        m->cap = 0;
        break;
    }
    case ZG_KIND_SMAP: {
        ZgSMap *m = (ZgSMap *)a;
        for (size_t i = 0; i < m->cap; i++) {
            if (m->entries[i].state == 1) {
                free(m->entries[i].key);
                zg_release(m->entries[i].val);
            }
        }
        free(m->entries);
        m->entries = NULL;
        m->len = 0;
        m->used = 0;
        m->cap = 0;
        break;
    }
    default:
        break;
    }
}

static inline void zg_release(void *ptr) {
    if (ZG_UNLIKELY(!ptr)) return;
    ZgArc *a = (ZgArc *)ptr;
    if (ZG_UNLIKELY(a->flags & ZG_FLAG_IMMORTAL)) return;
    if (ZG_UNLIKELY(a->strong <= 0)) return;
    if (zg_atomic_dec(&a->strong) == 0) {
        a->alive = 0;
        zg_destroy_payload(a);
        zg_atomic_dec(&g_zg_live_objects);
        if (zg_atomic_dec(&a->weak) == 0) {
            if (a->kind == ZG_KIND_STR) {
                zg_str_free_node((ZgStr *)a);
#ifndef ZG_MULTITHREADED
            } else if (a->kind == ZG_KIND_LIST && g_zg_list_node_pool_len < ZG_LIST_NODE_POOL_CAP) {
                g_zg_list_node_pool[g_zg_list_node_pool_len++] = (ZgList *)a;
            } else if (a->kind == ZG_KIND_BLIST && g_zg_blist_node_pool_len < ZG_LIST_NODE_POOL_CAP) {
                g_zg_blist_node_pool[g_zg_blist_node_pool_len++] = (ZgBList *)a;
#endif
            } else {
                free(a);
            }
        }
    }
}

static inline double zg_strong_count(void *ptr) {
    if (!ptr) return 0.0;
    return (double)zg_atomic_load(&((ZgArc *)ptr)->strong);
}

static inline double zg_weak_count(void *ptr) {
    if (!ptr) return 0.0;
    int64_t w = zg_atomic_load(&((ZgArc *)ptr)->weak);
    int64_t s = zg_atomic_load(&((ZgArc *)ptr)->strong);
    int64_t user_w = s > 0 ? (w - 1) : w;
    return user_w > 0 ? (double)user_w : 0.0;
}

static inline double zg_live_count(void) {
    return (double)zg_atomic_load(&g_zg_live_objects);
}

static inline ZgWeak *zg_weak_new(void *target) {
    ZgWeak *w = (ZgWeak *)zg_xcalloc(1, sizeof(ZgWeak));
    zg_arc_init(&w->arc, ZG_KIND_WEAK);
    w->target = (ZgArc *)target;
    if (target) zg_atomic_inc(&((ZgArc *)target)->weak);
    return w;
}

static inline void *zg_weak_upgrade(ZgWeak *w) {
    if (!w || !w->target) return NULL;
    if (!w->target->alive || zg_atomic_load(&w->target->strong) <= 0) return NULL;
    zg_atomic_inc(&w->target->strong);
    return (void *)w->target;
}

static inline void zg_weak_free(ZgWeak *w) {
    if (!w) return;
    if (w->target) {
        if (zg_atomic_dec(&w->target->weak) == 0) {
            free(w->target);
        }
        w->target = NULL;
    }
    zg_atomic_dec(&g_zg_live_objects);
    free(w);
}

/* ---- Error handling (try / catch / throw) ---- */
static inline void zg_throw_cstr(const char *msg) {
    if (!msg) msg = "RuntimeError";
    snprintf(g_zg_err_buf, sizeof(g_zg_err_buf), "%s", msg);
    g_zg_has_err = 1;
}
static inline int zg_has_err(void) { return g_zg_has_err; }
static inline double zg_checked_div(double a, double b) {
    if (b == 0.0) { zg_throw_cstr("ZeroDivisionError: division by zero"); return 0.0; }
    return a / b;
}

/* ---- Strings ---- */
static inline ZgStr *zg_str_from_len(const char *src, size_t len) {
    ZgStr *s = zg_str_alloc_node();
    zg_arc_init(&s->arc, ZG_KIND_STR);
    s->len = len;
    s->data = (len < sizeof(s->sso)) ? s->sso : (char *)zg_xmalloc(len + 1);
    if (len > 0 && src) memcpy(s->data, src, len);
    s->data[len] = '\0';
    return s;
}

static inline ZgStr *zg_str_lit(const char *cstr) {
    if (!cstr) return zg_str_from_len("", 0);
    return zg_str_from_len(cstr, strlen(cstr));
}

static inline void zg_throw(ZgStr *s) {
    zg_throw_cstr(s && s->data ? s->data : "RuntimeError");
}

static inline ZgStr *zg_take_err(void) {
    g_zg_has_err = 0;
    ZgStr *s = zg_str_lit(g_zg_err_buf);
    g_zg_err_buf[0] = '\0';
    return s;
}

static inline uint8_t zg_str_check_ascii(ZgStr *s) {
    if (ZG_UNLIKELY(!s || !s->data)) return ZG_FLAG_ASCII;
    if (ZG_LIKELY(s->arc.flags & ZG_FLAG_ASCII)) return ZG_FLAG_ASCII;
    if (s->arc.flags & ZG_FLAG_NONASCII) return 0;
    for (size_t i = 0; i < s->len; i++) {
        if ((unsigned char)s->data[i] >= 0x80) {
            s->arc.flags |= ZG_FLAG_NONASCII;
            return 0;
        }
    }
    s->arc.flags |= ZG_FLAG_ASCII;
    return ZG_FLAG_ASCII;
}

static inline ZgStr *zg_str_concat(ZgStr *a, ZgStr *b) {
    const char *pa = (a && a->data) ? a->data : "";
    const char *pb = (b && b->data) ? b->data : "";
    size_t la = a ? a->len : 0;
    size_t lb = b ? b->len : 0;
    ZgStr *s = zg_str_alloc_node();
    zg_arc_init(&s->arc, ZG_KIND_STR);
    s->len = la + lb;
    s->data = (s->len < sizeof(s->sso)) ? s->sso : (char *)zg_xmalloc(s->len + 1);
    if (la > 0) memcpy(s->data, pa, la);
    if (lb > 0) memcpy(s->data + la, pb, lb);
    s->data[s->len] = '\0';
    if (a && b) {
        if ((a->arc.flags & ZG_FLAG_ASCII) && (b->arc.flags & ZG_FLAG_ASCII)) {
            s->arc.flags |= ZG_FLAG_ASCII;
        } else if ((a->arc.flags & ZG_FLAG_NONASCII) || (b->arc.flags & ZG_FLAG_NONASCII)) {
            s->arc.flags |= ZG_FLAG_NONASCII;
        }
    }
    return s;
}

static inline double zg_str_eq(ZgStr *a, ZgStr *b) {
    if (a == b) return 1.0;
    const char *pa = (a && a->data) ? a->data : "";
    const char *pb = (b && b->data) ? b->data : "";
    size_t la = a ? a->len : 0;
    size_t lb = b ? b->len : 0;
    if (la != lb) return 0.0;
    return (memcmp(pa, pb, la) == 0) ? 1.0 : 0.0;
}

static inline double zg_str_byte_len(ZgStr *s) { return s ? (double)s->len : 0.0; }

static inline size_t zg_utf8_char_offset(const char *s, size_t len, size_t char_idx) {
    size_t i = 0, c = 0;
    while (i < len && c < char_idx) {
        unsigned char b = (unsigned char)s[i];
        if ((b & 0x80) == 0) i += 1;
        else if ((b & 0xE0) == 0xC0) i += 2;
        else if ((b & 0xF0) == 0xE0) i += 3;
        else i += 4;
        if (i > len) i = len;
        c++;
    }
    return i;
}

static inline double zg_str_len(ZgStr *s) {
    if (ZG_UNLIKELY(!s || !s->data)) return 0.0;
    if (ZG_LIKELY(s->arc.flags & ZG_FLAG_ASCII)) return (double)s->len;
    size_t i = 0, c = 0;
    while (i < s->len) {
        unsigned char b = (unsigned char)s->data[i];
        if ((b & 0xC0) != 0x80) c++;
        i++;
    }
    if (c == s->len) s->arc.flags |= ZG_FLAG_ASCII;
    else s->arc.flags |= ZG_FLAG_NONASCII;
    return (double)c;
}

static inline ZgStr *zg_str_char_at(ZgStr *s, double idx_d) {
    if (!s || !s->data || idx_d < 0) return zg_str_from_len("", 0);
    size_t idx = (size_t)idx_d;
    size_t start = zg_utf8_char_offset(s->data, s->len, idx);
    if (start >= s->len) return zg_str_from_len("", 0);
    size_t end = zg_utf8_char_offset(s->data, s->len, idx + 1);
    return zg_str_from_len(s->data + start, end - start);
}

static inline ZgStr *zg_str_slice(ZgStr *s, double a_d, double b_d) {
    if (!s || !s->data) return zg_str_from_len("", 0);
    int64_t total = (int64_t)zg_str_len(s);
    int64_t a = (int64_t)a_d;
    int64_t b = (int64_t)b_d;
    if (a < 0) a = total + a;
    if (b < 0) b = total + b;
    if (a < 0) a = 0;
    if (b > total) b = total;
    if (b <= a) return zg_str_from_len("", 0);
    size_t sa = zg_utf8_char_offset(s->data, s->len, (size_t)a);
    size_t sb = zg_utf8_char_offset(s->data, s->len, (size_t)b);
    return zg_str_from_len(s->data + sa, sb - sa);
}

static inline double zg_str_index_of(ZgStr *hay, ZgStr *needle) {
    if (!hay || !hay->data || !needle || !needle->data) return -1.0;
    if (needle->len == 0) return 0.0;
    const char *p = strstr(hay->data, needle->data);
    if (!p) return -1.0;
    size_t byte_off = (size_t)(p - hay->data);
    size_t c = 0;
    for (size_t i = 0; i < byte_off; i++) {
        if (((unsigned char)hay->data[i] & 0xC0) != 0x80) c++;
    }
    return (double)c;
}

static inline double zg_str_last_index_of(ZgStr *hay, ZgStr *needle) {
    if (!hay || !hay->data || !needle || !needle->data) return -1.0;
    if (needle->len == 0) return zg_str_len(hay);
    const char *last = NULL;
    const char *p = hay->data;
    while ((p = strstr(p, needle->data)) != NULL) { last = p; p += 1; }
    if (!last) return -1.0;
    size_t byte_off = (size_t)(last - hay->data);
    size_t c = 0;
    for (size_t i = 0; i < byte_off; i++) {
        if (((unsigned char)hay->data[i] & 0xC0) != 0x80) c++;
    }
    return (double)c;
}

static inline double zg_str_contains(ZgStr *h, ZgStr *n) {
    if (!h || !h->data || !n || !n->data) return 0.0;
    return strstr(h->data, n->data) ? 1.0 : 0.0;
}

static inline double zg_str_starts_with(ZgStr *h, ZgStr *p) {
    if (!h || !p || p->len > h->len) return 0.0;
    return memcmp(h->data, p->data, p->len) == 0 ? 1.0 : 0.0;
}

static inline double zg_str_ends_with(ZgStr *h, ZgStr *p) {
    if (!h || !p || p->len > h->len) return 0.0;
    return memcmp(h->data + (h->len - p->len), p->data, p->len) == 0 ? 1.0 : 0.0;
}

static inline ZgStr *zg_str_upper(ZgStr *s) {
    if (!s) return zg_str_from_len("", 0);
    ZgStr *o = zg_str_from_len(s->data, s->len);
    for (size_t i = 0; i < o->len; i++) o->data[i] = (char)toupper((unsigned char)o->data[i]);
    return o;
}

static inline ZgStr *zg_str_lower(ZgStr *s) {
    if (!s) return zg_str_from_len("", 0);
    ZgStr *o = zg_str_from_len(s->data, s->len);
    for (size_t i = 0; i < o->len; i++) o->data[i] = (char)tolower((unsigned char)o->data[i]);
    return o;
}

static inline ZgStr *zg_str_trim(ZgStr *s) {
    if (!s || !s->data) return zg_str_from_len("", 0);
    size_t a = 0, b = s->len;
    while (a < b && isspace((unsigned char)s->data[a])) a++;
    while (b > a && isspace((unsigned char)s->data[b - 1])) b--;
    return zg_str_from_len(s->data + a, b - a);
}

static inline ZgStr *zg_str_replace(ZgStr *s, ZgStr *old_s, ZgStr *new_s) {
    if (!s || !s->data) return zg_str_from_len("", 0);
    if (!old_s || old_s->len == 0) return zg_str_from_len(s->data, s->len);
    const char *rep = (new_s && new_s->data) ? new_s->data : "";
    size_t rlen = new_s ? new_s->len : 0;
    size_t cap = s->len + 32;
    size_t len = 0;
    char *buf = (char *)zg_xmalloc(cap);
    const char *p = s->data;
    const char *end = s->data + s->len;
    while (p < end) {
        const char *hit = strstr(p, old_s->data);
        if (!hit) {
            size_t tail = (size_t)(end - p);
            while (len + tail + 1 > cap) { cap *= 2; buf = (char *)zg_xrealloc_arr(buf, cap, 1); }
            memcpy(buf + len, p, tail);
            len += tail;
            break;
        }
        size_t pre = (size_t)(hit - p);
        while (len + pre + rlen + 1 > cap) { cap *= 2; buf = (char *)zg_xrealloc_arr(buf, cap, 1); }
        if (pre > 0) memcpy(buf + len, p, pre);
        len += pre;
        if (rlen > 0) memcpy(buf + len, rep, rlen);
        len += rlen;
        p = hit + old_s->len;
    }
    ZgStr *out = zg_str_from_len(buf, len);
    free(buf);
    return out;
}

static inline ZgStr *zg_str_repeat(ZgStr *s, double n_d) {
    if (!s || n_d <= 0) return zg_str_from_len("", 0);
    size_t n = (size_t)n_d;
    size_t total = s->len * n;
    ZgStr *o = zg_str_alloc_node();
    zg_arc_init(&o->arc, ZG_KIND_STR);
    o->len = total;
    o->data = (total < sizeof(o->sso)) ? o->sso : (char *)zg_xmalloc(total + 1);
    for (size_t i = 0; i < n; i++) memcpy(o->data + i * s->len, s->data, s->len);
    o->data[total] = '\0';
    return o;
}

static const char ZG_DIGITS2[201] =
    "0001020304050607080910111213141516171819"
    "2021222324252627282930313233343536373839"
    "4041424344454647484950515253545556575859"
    "6061626364656667686970717273747576777879"
    "8081828384858687888990919293949596979899";

static inline char *zg_fmt_int64_rev(char *end, int64_t n) {
    char *p = end;
    int neg = 0;
    uint64_t u;
    if (ZG_UNLIKELY(n < 0)) {
        neg = 1;
        u = (uint64_t)(-(n + 1)) + 1ULL;
    } else {
        u = (uint64_t)n;
    }
    while (u >= 100ULL) {
        uint64_t idx = (u % 100ULL) * 2ULL;
        u /= 100ULL;
        p -= 2;
        p[0] = ZG_DIGITS2[idx];
        p[1] = ZG_DIGITS2[idx + 1];
    }
    if (u >= 10ULL) {
        uint64_t idx = u * 2ULL;
        p -= 2;
        p[0] = ZG_DIGITS2[idx];
        p[1] = ZG_DIGITS2[idx + 1];
    } else {
        *--p = (char)('0' + u);
    }
    if (ZG_UNLIKELY(neg)) *--p = '-';
    return p;
}

static inline ZgStr *zg_num_to_str(double v) {
    if (ZG_LIKELY(floor(v) == v && fabs(v) < 9e15)) {
        char buf[32];
        char *end = buf + sizeof(buf);
        char *p = zg_fmt_int64_rev(end, (int64_t)v);
        ZgStr *s = zg_str_from_len(p, (size_t)(end - p));
        s->arc.flags |= ZG_FLAG_ASCII;
        return s;
    }
    char buf[64];
    int n = snprintf(buf, sizeof(buf), "%.10g", v);
    ZgStr *s = zg_str_from_len(buf, n > 0 ? (size_t)n : 0);
    s->arc.flags |= ZG_FLAG_ASCII;
    return s;
}

/* Fused single-allocation concatenation of a string and a number (zero temporary ZgStr) */
static inline ZgStr *zg_str_concat_num(ZgStr *a, double v) {
    char nbuf[64];
    const char *np;
    size_t nlen;
    if (ZG_LIKELY(floor(v) == v && fabs(v) < 9e15)) {
        char *end = nbuf + sizeof(nbuf);
        char *p = zg_fmt_int64_rev(end, (int64_t)v);
        np = p;
        nlen = (size_t)(end - p);
    } else {
        int n = snprintf(nbuf, sizeof(nbuf), "%.10g", v);
        np = nbuf;
        nlen = n > 0 ? (size_t)n : 0;
    }
    const char *pa = (a && a->data) ? a->data : "";
    size_t la = a ? a->len : 0;
    size_t total = la + nlen;
    ZgStr *s = zg_str_alloc_node();
    zg_arc_init(&s->arc, ZG_KIND_STR);
    s->len = total;
    s->data = (total < sizeof(s->sso)) ? s->sso : (char *)zg_xmalloc(total + 1);
    if (la > 0) memcpy(s->data, pa, la);
    if (nlen > 0) memcpy(s->data + la, np, nlen);
    s->data[total] = '\0';
    if (ZG_LIKELY(!a || zg_str_check_ascii(a))) s->arc.flags |= ZG_FLAG_ASCII;
    else s->arc.flags |= ZG_FLAG_NONASCII;
    return s;
}

/* Fused single-allocation concatenation of a string and an int64_t (skips FP check) */
static inline ZgStr *zg_str_concat_i64(ZgStr *a, int64_t v) {
    char nbuf[32];
    char *end = nbuf + sizeof(nbuf);
    char *p = zg_fmt_int64_rev(end, v);
    size_t nlen = (size_t)(end - p);
    const char *pa = (a && a->data) ? a->data : "";
    size_t la = a ? a->len : 0;
    size_t total = la + nlen;
    ZgStr *s = zg_str_alloc_node();
    zg_arc_init(&s->arc, ZG_KIND_STR);
    s->len = total;
    s->data = (total < sizeof(s->sso)) ? s->sso : (char *)zg_xmalloc(total + 1);
    if (la > 0) memcpy(s->data, pa, la);
    if (nlen > 0) memcpy(s->data + la, p, nlen);
    s->data[total] = '\0';
    if (ZG_LIKELY(!a || zg_str_check_ascii(a))) s->arc.flags |= ZG_FLAG_ASCII;
    else s->arc.flags |= ZG_FLAG_NONASCII;
    return s;
}

static inline double zg_str_to_num(ZgStr *s) {
    if (!s || !s->data) return NAN;
    char *end = NULL;
    double v = strtod(s->data, &end);
    return (end == s->data) ? NAN : v;
}

/* ---- Numeric list (ZgList) with node/buffer pooling & cold grow path ---- */
static inline ZgList *zg_list_new(void) {
    ZgList *l;
#ifndef ZG_MULTITHREADED
    if (ZG_LIKELY(g_zg_list_node_pool_len > 0)) {
        l = g_zg_list_node_pool[--g_zg_list_node_pool_len];
    } else
#endif
    {
        l = (ZgList *)zg_xmalloc(sizeof(ZgList));
    }
    zg_arc_init(&l->arc, ZG_KIND_LIST);
    l->len = 0;
#ifndef ZG_MULTITHREADED
    if (ZG_LIKELY(g_zg_list_buf_pool_len > 0)) {
        ZgListBuf buf = g_zg_list_buf_pool[--g_zg_list_buf_pool_len];
        l->data = buf.data;
        l->cap = buf.cap;
        return l;
    }
#endif
    l->cap = 0;
    l->data = NULL;
    return l;
}
static ZG_NOINLINE void zg_list_add_grow(ZgList *l) {
    l->cap = l->cap == 0 ? 16 : l->cap * 2;
    l->data = (double *)zg_xrealloc_arr(l->data, l->cap, sizeof(double));
}
static inline void zg_list_reserve(ZgList *l, double cap_d) {
    if (ZG_UNLIKELY(!l || cap_d <= 0.0)) return;
    size_t want = (size_t)cap_d;
    if (want > l->cap) {
        l->data = (double *)zg_xrealloc_arr(l->data, want, sizeof(double));
        l->cap = want;
    }
}
static inline void zg_list_add(ZgList *l, double v) {
    if (ZG_UNLIKELY(!l)) return;
    if (ZG_UNLIKELY(l->len >= l->cap)) zg_list_add_grow(l);
    l->data[l->len++] = v;
}
static inline double zg_list_pop(ZgList *l) {
    if (ZG_UNLIKELY(!l || l->len == 0)) return 0.0;
    return l->data[--l->len];
}
static inline double zg_list_get(ZgList *l, double idx_d) {
    size_t i = (size_t)(int64_t)idx_d;
    if (ZG_LIKELY(l && i < l->len)) return l->data[i];
    return 0.0;
}
static ZG_NOINLINE void zg_list_set_grow(ZgList *l, int64_t i, double v) {
    if (!l || i < 0) return;
    size_t need = (size_t)i + 1;
    if (need > l->cap) {
        size_t ncap = l->cap == 0 ? 16 : l->cap;
        while (ncap < need) ncap *= 2;
        l->data = (double *)zg_xrealloc_arr(l->data, ncap, sizeof(double));
        l->cap = ncap;
    }
    while (l->len < (size_t)i) l->data[l->len++] = 0.0;
    l->data[i] = v;
    l->len = need;
}
static inline void zg_list_set(ZgList *l, double idx_d, double v) {
    size_t i = (size_t)(int64_t)idx_d;
    if (ZG_LIKELY(l && i < l->len)) {
        l->data[i] = v;
        return;
    }
    zg_list_set_grow(l, (int64_t)idx_d, v);
}
static inline double zg_list_get_i(ZgList *l, int64_t idx) {
    size_t i = (size_t)idx;
    if (ZG_LIKELY(l && i < l->len)) return l->data[i];
    return 0.0;
}
static inline void zg_list_set_i(ZgList *l, int64_t idx, double v) {
    size_t i = (size_t)idx;
    if (ZG_LIKELY(l && i < l->len)) {
        l->data[i] = v;
        return;
    }
    zg_list_set_grow(l, idx, v);
}
static inline void zg_list_fill(ZgList *l, int64_t count, double val) {
    if (ZG_UNLIKELY(!l || count <= 0)) return;
    size_t n = (size_t)count;
    size_t need = l->len + n;
    if (need > l->cap) {
        size_t ncap = l->cap == 0 ? 16 : l->cap;
        while (ncap < need) ncap *= 2;
        l->data = (double *)zg_xrealloc_arr(l->data, ncap, sizeof(double));
        l->cap = ncap;
    }
    double *dst = l->data + l->len;
    for (size_t i = 0; i < n; i++) dst[i] = val;
    l->len = need;
}
static inline double zg_list_len(ZgList *l) { return l ? (double)l->len : 0.0; }
static inline void zg_list_clear(ZgList *l) { if (l) l->len = 0; }
static inline double zg_list_contains(ZgList *l, double v) {
    if (!l) return 0.0;
    for (size_t i = 0; i < l->len; i++) if (l->data[i] == v) return 1.0;
    return 0.0;
}
static inline double zg_list_index_of(ZgList *l, double v) {
    if (!l) return -1.0;
    for (size_t i = 0; i < l->len; i++) if (l->data[i] == v) return (double)i;
    return -1.0;
}
static inline void zg_list_reverse(ZgList *l) {
    if (!l || l->len < 2) return;
    for (size_t i = 0; i < l->len / 2; i++) {
        double t = l->data[i]; l->data[i] = l->data[l->len - 1 - i]; l->data[l->len - 1 - i] = t;
    }
}
/* ---- IEEE-754 total-order hybrid sort (Insertion / Introsort / 8-bit Skip-Pass LSD Radix) ---- */
static inline uint64_t zg_f64_to_sortable(double d) {
    uint64_t u;
    memcpy(&u, &d, 8);
    uint64_t mask = (uint64_t)(-(int64_t)(u >> 63)) | 0x8000000000000000ULL;
    return u ^ mask;
}
static inline double zg_sortable_to_f64(uint64_t u) {
    uint64_t mask = ((u >> 63) - 1ULL) | 0x8000000000000000ULL;
    u ^= mask;
    double d;
    memcpy(&d, &u, 8);
    return d;
}
static inline uint64_t zg_load_u64(const void *base, size_t idx) {
    uint64_t u;
    memcpy(&u, (const uint8_t *)base + idx * 8, 8);
    return u;
}
static inline void zg_store_u64(void *base, size_t idx, uint64_t u) {
    memcpy((uint8_t *)base + idx * 8, &u, 8);
}
static inline void zg_sort_f64_insertion(double *a, size_t n) {
    for (size_t i = 1; i < n; i++) {
        double key = a[i];
        uint64_t key_u = zg_f64_to_sortable(key);
        size_t j = i;
        while (j > 0 && zg_f64_to_sortable(a[j - 1]) > key_u) {
            a[j] = a[j - 1];
            j--;
        }
        a[j] = key;
    }
}
static inline void zg_sort_f64_sift_down(double *a, size_t root, size_t n) {
    double val = a[root];
    uint64_t val_u = zg_f64_to_sortable(val);
    for (;;) {
        size_t child = root * 2 + 1;
        if (child >= n) break;
        uint64_t child_u = zg_f64_to_sortable(a[child]);
        if (child + 1 < n) {
            uint64_t right_u = zg_f64_to_sortable(a[child + 1]);
            if (right_u > child_u) {
                child++;
                child_u = right_u;
            }
        }
        if (val_u >= child_u) break;
        a[root] = a[child];
        root = child;
    }
    a[root] = val;
}
static ZG_NOINLINE void zg_sort_f64_heap(double *a, size_t n) {
    if (n < 2) return;
    for (size_t i = n / 2; i > 0; i--) {
        zg_sort_f64_sift_down(a, i - 1, n);
    }
    for (size_t end = n - 1; end > 0; end--) {
        double t = a[0]; a[0] = a[end]; a[end] = t;
        zg_sort_f64_sift_down(a, 0, end);
    }
}
static ZG_NOINLINE void zg_sort_f64_intro(double *a, size_t n, int depth) {
    while (n > 24) {
        if (ZG_UNLIKELY(depth <= 0)) {
            zg_sort_f64_heap(a, n);
            return;
        }
        depth--;
        size_t mid = n >> 1;
        size_t hi = n - 1;
        uint64_t u0 = zg_f64_to_sortable(a[0]);
        uint64_t um = zg_f64_to_sortable(a[mid]);
        uint64_t uh = zg_f64_to_sortable(a[hi]);
        if (u0 > um) { double t = a[0]; a[0] = a[mid]; a[mid] = t; uint64_t tu = u0; u0 = um; um = tu; }
        if (um > uh) { double t = a[mid]; a[mid] = a[hi]; a[hi] = t; uint64_t tu = um; um = uh; uh = tu; }
        if (u0 > um) { double t = a[0]; a[0] = a[mid]; a[mid] = t; um = u0; }
        uint64_t pivot = um;
        size_t i = 0, j = hi;
        for (;;) {
            while (zg_f64_to_sortable(a[i]) < pivot) i++;
            while (zg_f64_to_sortable(a[j]) > pivot) j--;
            if (i >= j) break;
            double t = a[i]; a[i] = a[j]; a[j] = t;
            i++;
            j--;
        }
        size_t left = j + 1;
        size_t right = n - left;
        if (left < right) {
            zg_sort_f64_intro(a, left, depth);
            a += left;
            n = right;
        } else {
            zg_sort_f64_intro(a + left, right, depth);
            n = left;
        }
    }
    zg_sort_f64_insertion(a, n);
}
static ZG_NOINLINE void zg_sort_f64_radix(double *d, size_t n) {
    size_t hist[8][256];
    memset(hist, 0, sizeof(hist));
    uint64_t prev = 0;
    int sorted = 1;
    for (size_t i = 0; i < n; i++) {
        uint64_t u = zg_f64_to_sortable(d[i]);
        if (u < prev) sorted = 0;
        prev = u;
        hist[0][u & 0xFF]++;
        hist[1][(u >> 8) & 0xFF]++;
        hist[2][(u >> 16) & 0xFF]++;
        hist[3][(u >> 24) & 0xFF]++;
        hist[4][(u >> 32) & 0xFF]++;
        hist[5][(u >> 40) & 0xFF]++;
        hist[6][(u >> 48) & 0xFF]++;
        hist[7][(u >> 56) & 0xFF]++;
    }
    if (sorted) return;
    int passes[8];
    int n_passes = 0;
    for (int p = 0; p < 8; p++) {
        size_t *h = hist[p];
        int skip = 0;
        size_t sum = 0;
        for (int b = 0; b < 256; b++) {
            size_t c = h[b];
            if (c == n) { skip = 1; break; }
            h[b] = sum;
            sum += c;
        }
        if (!skip) passes[n_passes++] = p;
    }
    if (n_passes == 0) return;
    uint64_t *tmp = (uint64_t *)malloc(n * sizeof(uint64_t));
    if (ZG_UNLIKELY(!tmp)) {
        zg_sort_f64_intro(d, n, 64);
        return;
    }
    for (int k = 0; k < n_passes; k++) {
        int p = passes[k];
        int shift = p * 8;
        size_t *cnt = hist[p];
        if (k == 0) {
            for (size_t i = 0; i < n; i++) {
                uint64_t u = zg_f64_to_sortable(d[i]);
                tmp[cnt[(u >> shift) & 0xFF]++] = u;
            }
        } else if (k & 1) {
            if (k == n_passes - 1) {
                for (size_t i = 0; i < n; i++) {
                    uint64_t u = tmp[i];
                    d[cnt[(u >> shift) & 0xFF]++] = zg_sortable_to_f64(u);
                }
            } else {
                for (size_t i = 0; i < n; i++) {
                    uint64_t u = tmp[i];
                    zg_store_u64(d, cnt[(u >> shift) & 0xFF]++, u);
                }
            }
        } else {
            for (size_t i = 0; i < n; i++) {
                uint64_t u = zg_load_u64(d, i);
                tmp[cnt[(u >> shift) & 0xFF]++] = u;
            }
        }
    }
    if (n_passes & 1) {
        for (size_t i = 0; i < n; i++) {
            d[i] = zg_sortable_to_f64(tmp[i]);
        }
    }
    free(tmp);
}
static inline void zg_list_sort(ZgList *l) {
    if (ZG_UNLIKELY(!l || l->len <= 1)) return;
    if (l->len <= 32) {
        zg_sort_f64_insertion(l->data, l->len);
    } else if (l->len < 2048) {
        zg_sort_f64_intro(l->data, l->len, 64);
    } else {
        zg_sort_f64_radix(l->data, l->len);
    }
}

/* ---- 1-byte compact bool/byte list (ZgBList) with L2-friendly pooling & memset fill ---- */
static inline ZgBList *zg_blist_new(void) {
    ZgBList *l;
#ifndef ZG_MULTITHREADED
    if (ZG_LIKELY(g_zg_blist_node_pool_len > 0)) {
        l = g_zg_blist_node_pool[--g_zg_blist_node_pool_len];
    } else
#endif
    {
        l = (ZgBList *)zg_xmalloc(sizeof(ZgBList));
    }
    zg_arc_init(&l->arc, ZG_KIND_BLIST);
    l->len = 0;
#ifndef ZG_MULTITHREADED
    if (ZG_LIKELY(g_zg_blist_buf_pool_len > 0)) {
        ZgBListBuf buf = g_zg_blist_buf_pool[--g_zg_blist_buf_pool_len];
        l->data = buf.data;
        l->cap = buf.cap;
        return l;
    }
#endif
    l->cap = 0;
    l->data = NULL;
    return l;
}
static ZG_NOINLINE void zg_blist_add_grow(ZgBList *l) {
    l->cap = l->cap == 0 ? 32 : l->cap * 2;
    l->data = (uint8_t *)zg_xrealloc_arr(l->data, l->cap, 1);
}
static inline void zg_blist_reserve(ZgBList *l, double cap_d) {
    if (ZG_UNLIKELY(!l || cap_d <= 0.0)) return;
    size_t want = (size_t)cap_d;
    if (want > l->cap) {
        l->data = (uint8_t *)zg_xrealloc_arr(l->data, want, 1);
        l->cap = want;
    }
}
static inline void zg_blist_add(ZgBList *l, int64_t v) {
    if (ZG_UNLIKELY(!l)) return;
    if (ZG_UNLIKELY(l->len >= l->cap)) zg_blist_add_grow(l);
    l->data[l->len++] = (uint8_t)v;
}
static inline void zg_blist_fill(ZgBList *l, int64_t count, uint8_t val) {
    if (ZG_UNLIKELY(!l || count <= 0)) return;
    size_t n = (size_t)count;
    size_t need = l->len + n;
    if (need > l->cap) {
        size_t ncap = l->cap == 0 ? 32 : l->cap;
        while (ncap < need) ncap *= 2;
        l->data = (uint8_t *)zg_xrealloc_arr(l->data, ncap, 1);
        l->cap = ncap;
    }
    memset(l->data + l->len, val, n);
    l->len = need;
}
static inline int64_t zg_blist_pop(ZgBList *l) {
    if (ZG_UNLIKELY(!l || l->len == 0)) return 0;
    return (int64_t)l->data[--l->len];
}
static inline int64_t zg_blist_get_i(ZgBList *l, int64_t idx) {
    size_t i = (size_t)idx;
    if (ZG_LIKELY(l && i < l->len)) return (int64_t)l->data[i];
    return 0;
}
static ZG_NOINLINE void zg_blist_set_grow(ZgBList *l, int64_t i, uint8_t v) {
    if (!l || i < 0) return;
    size_t need = (size_t)i + 1;
    if (need > l->cap) {
        size_t ncap = l->cap == 0 ? 32 : l->cap;
        while (ncap < need) ncap *= 2;
        l->data = (uint8_t *)zg_xrealloc_arr(l->data, ncap, 1);
        l->cap = ncap;
    }
    if ((size_t)i > l->len) memset(l->data + l->len, 0, (size_t)i - l->len);
    l->data[i] = v;
    l->len = need;
}
static inline void zg_blist_set_i(ZgBList *l, int64_t idx, int64_t v) {
    size_t i = (size_t)idx;
    if (ZG_LIKELY(l && i < l->len)) {
        l->data[i] = (uint8_t)v;
        return;
    }
    zg_blist_set_grow(l, idx, (uint8_t)v);
}
static inline double zg_blist_get(ZgBList *l, double idx_d) {
    return (double)zg_blist_get_i(l, (int64_t)idx_d);
}
static inline void zg_blist_set(ZgBList *l, double idx_d, double v) {
    zg_blist_set_i(l, (int64_t)idx_d, (int64_t)v);
}
static inline double zg_blist_len(ZgBList *l) { return l ? (double)l->len : 0.0; }
static inline void zg_blist_clear(ZgBList *l) { if (l) l->len = 0; }
static inline void zg_blist_sort(ZgBList *l) {
    if (ZG_UNLIKELY(!l || l->len <= 1)) return;
    size_t cnt[256];
    memset(cnt, 0, sizeof(cnt));
    uint8_t *d = l->data;
    size_t n = l->len;
    for (size_t i = 0; i < n; i++) cnt[d[i]]++;
    size_t pos = 0;
    for (int b = 0; b < 256; b++) {
        size_t c = cnt[b];
        if (c > 0) {
            memset(d + pos, b, c);
            pos += c;
        }
    }
}

/* ---- String list (ZgSList) ---- */
static inline ZgSList *zg_slist_new(void) {
    ZgSList *l = (ZgSList *)zg_xcalloc(1, sizeof(ZgSList));
    zg_arc_init(&l->arc, ZG_KIND_SLIST);
    return l;
}
static inline void zg_slist_add(ZgSList *l, ZgStr *s) {
    if (!l) return;
    if (l->len >= l->cap) {
        l->cap = l->cap == 0 ? 16 : l->cap * 2;
        l->data = (ZgStr **)zg_xrealloc_arr(l->data, l->cap, sizeof(ZgStr *));
    }
    l->data[l->len++] = (ZgStr *)zg_retain(s ? s : zg_str_lit(""));
}
static inline ZgStr *zg_slist_pop(ZgSList *l) {
    if (!l || l->len == 0) return zg_str_lit("");
    return l->data[--l->len]; /* transfer ownership */
}
static inline ZgStr *zg_slist_get(ZgSList *l, double idx_d) {
    if (!l) return zg_str_lit("");
    int64_t i = (int64_t)idx_d;
    if (i < 0 || (size_t)i >= l->len) return zg_str_lit("");
    return (ZgStr *)zg_retain(l->data[i]);
}
static inline void zg_slist_set(ZgSList *l, double idx_d, ZgStr *s) {
    if (!l) return;
    int64_t i = (int64_t)idx_d;
    if (i < 0) return;
    while ((size_t)i >= l->len) zg_slist_add(l, zg_str_lit(""));
    ZgStr *old = l->data[i];
    l->data[i] = (ZgStr *)zg_retain(s ? s : zg_str_lit(""));
    zg_release(old);
}
static inline double zg_slist_len(ZgSList *l) { return l ? (double)l->len : 0.0; }
static inline void zg_slist_clear(ZgSList *l) {
    if (!l) return;
    for (size_t i = 0; i < l->len; i++) zg_release(l->data[i]);
    l->len = 0;
}
static inline double zg_slist_contains(ZgSList *l, ZgStr *s) {
    if (!l) return 0.0;
    for (size_t i = 0; i < l->len; i++) if (zg_str_eq(l->data[i], s) != 0.0) return 1.0;
    return 0.0;
}
static inline double zg_slist_index_of(ZgSList *l, ZgStr *s) {
    if (!l) return -1.0;
    for (size_t i = 0; i < l->len; i++) if (zg_str_eq(l->data[i], s) != 0.0) return (double)i;
    return -1.0;
}
static inline ZgStr *zg_slist_join(ZgSList *l, ZgStr *sep) {
    if (!l || l->len == 0) return zg_str_lit("");
    const char *sp = (sep && sep->data) ? sep->data : "";
    size_t slen = sep ? sep->len : 0;
    size_t total = 0;
    for (size_t i = 0; i < l->len; i++) {
        total += l->data[i] ? l->data[i]->len : 0;
        if (i + 1 < l->len) total += slen;
    }
    char *buf = (char *)zg_xmalloc(total + 1);
    size_t o = 0;
    for (size_t i = 0; i < l->len; i++) {
        if (l->data[i] && l->data[i]->len > 0) {
            memcpy(buf + o, l->data[i]->data, l->data[i]->len);
            o += l->data[i]->len;
        }
        if (i + 1 < l->len && slen > 0) {
            memcpy(buf + o, sp, slen);
            o += slen;
        }
    }
    buf[o] = '\0';
    ZgStr *res = zg_str_from_len(buf, o);
    free(buf);
    return res;
}
static inline ZgSList *zg_str_split(ZgStr *s, ZgStr *sep) {
    ZgSList *out = zg_slist_new();
    if (!s || !s->data) return out;
    if (!sep || sep->len == 0) {
        size_t n = (size_t)zg_str_len(s);
        for (size_t i = 0; i < n; i++) zg_slist_add(out, zg_str_char_at(s, (double)i));
        return out;
    }
    const char *p = s->data;
    const char *end = s->data + s->len;
    while (p <= end) {
        const char *hit = strstr(p, sep->data);
        if (!hit) {
            zg_slist_add(out, zg_str_from_len(p, (size_t)(end - p)));
            break;
        }
        zg_slist_add(out, zg_str_from_len(p, (size_t)(hit - p)));
        p = hit + sep->len;
    }
    return out;
}

/* ---- Open-Addressing Hash Maps (FNV-1a 64-bit, O(1) average lookup) ---- */
static inline uint64_t zg_hash_bytes(const char *s, size_t len) {
    uint64_t h = 14695981039346656037ULL;
    for (size_t i = 0; i < len; i++) {
        h ^= (uint64_t)(unsigned char)s[i];
        h *= 1099511628211ULL;
    }
    return h;
}
static inline char *zg_dup_bytes(const char *s, size_t len) {
    char *c = (char *)zg_xmalloc(len + 1);
    if (len > 0 && s) memcpy(c, s, len);
    c[len] = '\0';
    return c;
}
static inline char *zg_dup_cstr(const char *s) {
    if (!s) s = "";
    return zg_dup_bytes(s, strlen(s));
}

static inline ZgMap *zg_map_new(void) {
    ZgMap *m = (ZgMap *)zg_xcalloc(1, sizeof(ZgMap));
    zg_arc_init(&m->arc, ZG_KIND_MAP);
    return m;
}
static ZG_NOINLINE void zg_map_rehash(ZgMap *m, size_t new_cap) {
    ZgMapEntry *old = m->entries;
    size_t old_cap = m->cap;
    ZgMapEntry *ne = (ZgMapEntry *)zg_xcalloc(new_cap, sizeof(ZgMapEntry));
    size_t mask = new_cap - 1;
    for (size_t i = 0; i < old_cap; i++) {
        if (old[i].state == 1) {
            size_t slot = (size_t)old[i].hash & mask;
            while (ne[slot].state == 1) slot = (slot + 1) & mask;
            ne[slot] = old[i];
        }
    }
    free(old);
    m->entries = ne;
    m->cap = new_cap;
    m->used = m->len;
}
static inline void zg_map_set(ZgMap *m, ZgStr *k, double v) {
    if (ZG_UNLIKELY(!m || !k || !k->data)) return;
    if (ZG_UNLIKELY(m->cap == 0)) zg_map_rehash(m, 16);
    else if (ZG_UNLIKELY((m->used + 1) * 10 >= m->cap * 7)) {
        size_t next = (m->len * 10 >= m->cap * 5) ? m->cap * 2 : m->cap;
        zg_map_rehash(m, next);
    }
    size_t klen = k->len;
    uint64_t h = zg_hash_bytes(k->data, klen);
    size_t mask = m->cap - 1;
    size_t slot = (size_t)h & mask;
    size_t tomb = (size_t)-1;
    for (;;) {
        ZgMapEntry *e = &m->entries[slot];
        if (e->state == 0) {
            size_t dst = (tomb != (size_t)-1) ? tomb : slot;
            if (tomb == (size_t)-1) m->used++;
            m->entries[dst].hash = h;
            m->entries[dst].key = zg_dup_bytes(k->data, klen);
            m->entries[dst].key_len = klen;
            m->entries[dst].val = v;
            m->entries[dst].state = 1;
            m->len++;
            return;
        }
        if (e->state == 1 && e->hash == h && e->key_len == klen &&
            (klen == 0 || memcmp(e->key, k->data, klen) == 0)) {
            e->val = v;
            return;
        }
        if (e->state == 2 && tomb == (size_t)-1) tomb = slot;
        slot = (slot + 1) & mask;
    }
}
static inline ZgMapEntry *zg_map_find(ZgMap *m, ZgStr *k) {
    if (ZG_UNLIKELY(!m || m->len == 0 || m->cap == 0 || !k || !k->data)) return NULL;
    size_t klen = k->len;
    uint64_t h = zg_hash_bytes(k->data, klen);
    size_t mask = m->cap - 1;
    size_t slot = (size_t)h & mask;
    for (;;) {
        ZgMapEntry *e = &m->entries[slot];
        if (e->state == 0) return NULL;
        if (e->state == 1 && e->hash == h && e->key_len == klen &&
            (klen == 0 || memcmp(e->key, k->data, klen) == 0)) {
            return e;
        }
        slot = (slot + 1) & mask;
    }
}
static inline double zg_map_get(ZgMap *m, ZgStr *k) {
    ZgMapEntry *e = zg_map_find(m, k);
    return e ? e->val : 0.0;
}
static inline double zg_map_has(ZgMap *m, ZgStr *k) {
    return zg_map_find(m, k) ? 1.0 : 0.0;
}
static inline void zg_map_remove(ZgMap *m, ZgStr *k) {
    ZgMapEntry *e = zg_map_find(m, k);
    if (e) {
        free(e->key);
        e->key = NULL;
        e->key_len = 0;
        e->val = 0.0;
        e->state = 2;
        m->len--;
    }
}
static inline double zg_map_len(ZgMap *m) { return m ? (double)m->len : 0.0; }
static inline void zg_map_clear(ZgMap *m) {
    if (!m || m->cap == 0) return;
    for (size_t i = 0; i < m->cap; i++) {
        if (m->entries[i].state == 1) free(m->entries[i].key);
    }
    memset(m->entries, 0, m->cap * sizeof(ZgMapEntry));
    m->len = 0;
    m->used = 0;
}
static inline ZgSList *zg_map_keys(ZgMap *m) {
    ZgSList *out = zg_slist_new();
    if (!m) return out;
    for (size_t i = 0; i < m->cap; i++) {
        if (m->entries[i].state == 1) {
            ZgStr *ks = zg_str_from_len(m->entries[i].key, m->entries[i].key_len);
            zg_slist_add(out, ks);
            zg_release(ks);
        }
    }
    return out;
}

static inline ZgSMap *zg_smap_new(void) {
    ZgSMap *m = (ZgSMap *)zg_xcalloc(1, sizeof(ZgSMap));
    zg_arc_init(&m->arc, ZG_KIND_SMAP);
    return m;
}
static ZG_NOINLINE void zg_smap_rehash(ZgSMap *m, size_t new_cap) {
    ZgSMapEntry *old = m->entries;
    size_t old_cap = m->cap;
    ZgSMapEntry *ne = (ZgSMapEntry *)zg_xcalloc(new_cap, sizeof(ZgSMapEntry));
    size_t mask = new_cap - 1;
    for (size_t i = 0; i < old_cap; i++) {
        if (old[i].state == 1) {
            size_t slot = (size_t)old[i].hash & mask;
            while (ne[slot].state == 1) slot = (slot + 1) & mask;
            ne[slot] = old[i];
        }
    }
    free(old);
    m->entries = ne;
    m->cap = new_cap;
    m->used = m->len;
}
static inline void zg_smap_set(ZgSMap *m, ZgStr *k, ZgStr *v) {
    if (ZG_UNLIKELY(!m || !k || !k->data)) return;
    if (ZG_UNLIKELY(m->cap == 0)) zg_smap_rehash(m, 16);
    else if (ZG_UNLIKELY((m->used + 1) * 10 >= m->cap * 7)) {
        size_t next = (m->len * 10 >= m->cap * 5) ? m->cap * 2 : m->cap;
        zg_smap_rehash(m, next);
    }
    size_t klen = k->len;
    uint64_t h = zg_hash_bytes(k->data, klen);
    size_t mask = m->cap - 1;
    size_t slot = (size_t)h & mask;
    size_t tomb = (size_t)-1;
    for (;;) {
        ZgSMapEntry *e = &m->entries[slot];
        if (e->state == 0) {
            size_t dst = (tomb != (size_t)-1) ? tomb : slot;
            if (tomb == (size_t)-1) m->used++;
            m->entries[dst].hash = h;
            m->entries[dst].key = zg_dup_bytes(k->data, klen);
            m->entries[dst].key_len = klen;
            m->entries[dst].val = (ZgStr *)zg_retain(v ? v : zg_str_lit(""));
            m->entries[dst].state = 1;
            m->len++;
            return;
        }
        if (e->state == 1 && e->hash == h && e->key_len == klen &&
            (klen == 0 || memcmp(e->key, k->data, klen) == 0)) {
            ZgStr *old = e->val;
            e->val = (ZgStr *)zg_retain(v ? v : zg_str_lit(""));
            zg_release(old);
            return;
        }
        if (e->state == 2 && tomb == (size_t)-1) tomb = slot;
        slot = (slot + 1) & mask;
    }
}
static inline ZgSMapEntry *zg_smap_find(ZgSMap *m, ZgStr *k) {
    if (ZG_UNLIKELY(!m || m->len == 0 || m->cap == 0 || !k || !k->data)) return NULL;
    size_t klen = k->len;
    uint64_t h = zg_hash_bytes(k->data, klen);
    size_t mask = m->cap - 1;
    size_t slot = (size_t)h & mask;
    for (;;) {
        ZgSMapEntry *e = &m->entries[slot];
        if (e->state == 0) return NULL;
        if (e->state == 1 && e->hash == h && e->key_len == klen &&
            (klen == 0 || memcmp(e->key, k->data, klen) == 0)) {
            return e;
        }
        slot = (slot + 1) & mask;
    }
}
static inline ZgStr *zg_smap_get(ZgSMap *m, ZgStr *k) {
    ZgSMapEntry *e = zg_smap_find(m, k);
    return e ? (ZgStr *)zg_retain(e->val) : zg_str_lit("");
}
static inline double zg_smap_has(ZgSMap *m, ZgStr *k) {
    return zg_smap_find(m, k) ? 1.0 : 0.0;
}
static inline void zg_smap_remove(ZgSMap *m, ZgStr *k) {
    ZgSMapEntry *e = zg_smap_find(m, k);
    if (e) {
        free(e->key);
        zg_release(e->val);
        e->key = NULL;
        e->key_len = 0;
        e->val = NULL;
        e->state = 2;
        m->len--;
    }
}
static inline double zg_smap_len(ZgSMap *m) { return m ? (double)m->len : 0.0; }
static inline void zg_smap_clear(ZgSMap *m) {
    if (!m || m->cap == 0) return;
    for (size_t i = 0; i < m->cap; i++) {
        if (m->entries[i].state == 1) {
            free(m->entries[i].key);
            zg_release(m->entries[i].val);
        }
    }
    memset(m->entries, 0, m->cap * sizeof(ZgSMapEntry));
    m->len = 0;
    m->used = 0;
}
static inline ZgSList *zg_smap_keys(ZgSMap *m) {
    ZgSList *out = zg_slist_new();
    if (!m) return out;
    for (size_t i = 0; i < m->cap; i++) {
        if (m->entries[i].state == 1) {
            ZgStr *ks = zg_str_from_len(m->entries[i].key, m->entries[i].key_len);
            zg_slist_add(out, ks);
            zg_release(ks);
        }
    }
    return out;
}

/* ---- UTF-8 Console, Output & Assertions ---- */
static inline void zg_print_str(ZgStr *s) {
    if (s && s->data && s->len > 0) fwrite(s->data, 1, s->len, stdout);
}
static inline void zg_print_num(double v) {
    if (floor(v) == v && fabs(v) < 1e15) printf("%.0f", v);
    else printf("%.10g", v);
}
static inline void zg_println(void) { putchar('\n'); fflush(stdout); }
static inline void zg_assert(double cond) {
    if (cond == 0.0 || isnan(cond)) { fprintf(stderr, "[ASSERTION FAILED]\n"); exit(1); }
}
static inline void zg_assert_eq(double a, double b) {
    if (fabs(a - b) > 1e-9) { fprintf(stderr, "[ASSERTION FAILED] %g != %g\n", a, b); exit(1); }
}
static inline void zg_assert_ne(double a, double b) {
    if (fabs(a - b) <= 1e-9) { fprintf(stderr, "[ASSERTION FAILED] %g == %g\n", a, b); exit(1); }
}

/* ---- UTF-8 File I/O (Chinese path safe on Windows) ---- */
#ifdef _WIN32
static inline wchar_t *zg_to_wide(const char *utf8) {
    if (!utf8) utf8 = "";
    int n = MultiByteToWideChar(CP_UTF8, 0, utf8, -1, NULL, 0);
    wchar_t *w = (wchar_t *)zg_xmalloc((size_t)n * sizeof(wchar_t));
    MultiByteToWideChar(CP_UTF8, 0, utf8, -1, w, n);
    return w;
}
static inline ZgStr *zg_from_wide(const wchar_t *w) {
    if (!w) return zg_str_lit("");
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    if (n <= 1) return zg_str_lit("");
    char *u = (char *)zg_xmalloc((size_t)n);
    WideCharToMultiByte(CP_UTF8, 0, w, -1, u, n, NULL, NULL);
    ZgStr *s = zg_str_from_len(u, (size_t)(n - 1));
    free(u);
    return s;
}
static inline FILE *zg_fopen_utf8(const char *path, const char *mode) {
    wchar_t *wp = zg_to_wide(path);
    wchar_t *wm = zg_to_wide(mode);
    FILE *fp = _wfopen(wp, wm);
    free(wp); free(wm);
    return fp;
}
#else
static inline FILE *zg_fopen_utf8(const char *path, const char *mode) { return fopen(path, mode); }
#endif

static inline ZgStr *zg_fs_read_text(ZgStr *path) {
    if (!path || !path->data) return zg_str_lit("");
    FILE *fp = zg_fopen_utf8(path->data, "rb");
    if (!fp) return zg_str_lit("");
    fseek(fp, 0, SEEK_END);
    long sz = ftell(fp);
    fseek(fp, 0, SEEK_SET);
    if (sz <= 0) { fclose(fp); return zg_str_lit(""); }
    char *buf = (char *)zg_xmalloc((size_t)sz + 1);
    size_t got = fread(buf, 1, (size_t)sz, fp);
    fclose(fp);
    size_t start = 0;
    if (got >= 3 && (unsigned char)buf[0] == 0xEF && (unsigned char)buf[1] == 0xBB && (unsigned char)buf[2] == 0xBF) start = 3;
    ZgStr *res = zg_str_from_len(buf + start, got - start);
    free(buf);
    return res;
}
static inline double zg_fs_write_text(ZgStr *path, ZgStr *content) {
    if (!path || !path->data) return 0.0;
    FILE *fp = zg_fopen_utf8(path->data, "wb");
    if (!fp) return 0.0;
    if (content && content->data && content->len > 0) fwrite(content->data, 1, content->len, fp);
    fclose(fp);
    return 1.0;
}
static inline double zg_fs_append_text(ZgStr *path, ZgStr *content) {
    if (!path || !path->data) return 0.0;
    FILE *fp = zg_fopen_utf8(path->data, "ab");
    if (!fp) return 0.0;
    if (content && content->data && content->len > 0) fwrite(content->data, 1, content->len, fp);
    fclose(fp);
    return 1.0;
}
static inline double zg_fs_exists(ZgStr *path) {
    if (!path || !path->data) return 0.0;
    FILE *fp = zg_fopen_utf8(path->data, "rb");
    if (!fp) return 0.0;
    fclose(fp);
    return 1.0;
}
static inline double zg_fs_delete(ZgStr *path) {
    if (!path || !path->data) return 0.0;
#ifdef _WIN32
    wchar_t *wp = zg_to_wide(path->data);
    BOOL ok = DeleteFileW(wp);
    free(wp);
    return ok ? 1.0 : 0.0;
#else
    return remove(path->data) == 0 ? 1.0 : 0.0;
#endif
}
static inline double zg_fs_mkdir(ZgStr *path) {
    if (!path || !path->data) return 0.0;
#ifdef _WIN32
    wchar_t *wp = zg_to_wide(path->data);
    BOOL ok = CreateDirectoryW(wp, NULL);
    DWORD err = GetLastError();
    free(wp);
    return (ok || err == ERROR_ALREADY_EXISTS) ? 1.0 : 0.0;
#else
    return mkdir(path->data, 0755) == 0 ? 1.0 : 0.0;
#endif
}

/* ---- CLI args, Init, Sys & High-Res Time ---- */
static inline void zg_init(int argc, char **argv) {
#ifdef _WIN32
    SetConsoleOutputCP(65001);
    SetConsoleCP(65001);
    g_zg_argv = zg_slist_new();
    int wargc = 0;
#ifdef __TINYC__
    typedef LPWSTR * (WINAPI *zg_cmd_to_argv_fn)(LPCWSTR, int *);
    HMODULE sh = LoadLibraryA("shell32.dll");
    zg_cmd_to_argv_fn fn_argv = sh ? (zg_cmd_to_argv_fn)GetProcAddress(sh, "CommandLineToArgvW") : NULL;
    LPWSTR *wargv = fn_argv ? fn_argv(GetCommandLineW(), &wargc) : NULL;
#else
    LPWSTR *wargv = CommandLineToArgvW(GetCommandLineW(), &wargc);
#endif
    if (wargv) {
        for (int i = 0; i < wargc; i++) zg_slist_add(g_zg_argv, zg_from_wide(wargv[i]));
        LocalFree(wargv);
    } else {
        for (int i = 0; i < argc; i++) zg_slist_add(g_zg_argv, zg_str_lit(argv[i]));
    }
#else
    g_zg_argv = zg_slist_new();
    for (int i = 0; i < argc; i++) zg_slist_add(g_zg_argv, zg_str_lit(argv[i]));
#endif
}
static inline double zg_sys_argc(void) { return g_zg_argv ? (double)g_zg_argv->len : 0.0; }
static inline ZgStr *zg_sys_arg(double i) { return zg_slist_get(g_zg_argv, i); }
static inline ZgStr *zg_sys_os(void) {
#ifdef _WIN32
    return zg_str_lit("windows");
#elif __APPLE__
    return zg_str_lit("macos");
#else
    return zg_str_lit("linux");
#endif
}
static inline ZgStr *zg_sys_cwd(void) {
#ifdef _WIN32
    wchar_t buf[1024];
    DWORD n = GetCurrentDirectoryW(1024, buf);
    return n > 0 ? zg_from_wide(buf) : zg_str_lit("");
#else
    char buf[1024];
    return getcwd(buf, sizeof(buf)) ? zg_str_lit(buf) : zg_str_lit("");
#endif
}
static inline ZgStr *zg_sys_env(ZgStr *k) {
    if (!k || !k->data) return zg_str_lit("");
#ifdef _WIN32
    wchar_t *wk = zg_to_wide(k->data);
    DWORD n = GetEnvironmentVariableW(wk, NULL, 0);
    if (n == 0) { free(wk); return zg_str_lit(""); }
    wchar_t *buf = (wchar_t *)zg_xmalloc((size_t)n * sizeof(wchar_t));
    GetEnvironmentVariableW(wk, buf, n);
    free(wk);
    ZgStr *res = zg_from_wide(buf);
    free(buf);
    return res;
#else
    const char *v = getenv(k->data);
    return zg_str_lit(v ? v : "");
#endif
}
static inline void zg_sys_sleep(double ms) {
#ifdef _WIN32
    if (ms > 0) Sleep((DWORD)ms);
#else
    if (ms > 0) usleep((useconds_t)(ms * 1000.0));
#endif
}
static inline double zg_sys_exec_code(ZgStr *cmd) {
    if (!cmd || !cmd->data) return -1.0;
#ifdef _WIN32
    wchar_t *wcmd = zg_to_wide(cmd->data);
    int rc = _wsystem(wcmd);
    free(wcmd);
    return (double)rc;
#else
    return (double)system(cmd->data);
#endif
}
static inline ZgStr *zg_sys_exec(ZgStr *cmd) {
    if (!cmd || !cmd->data) return zg_str_lit("");
#ifdef _WIN32
    wchar_t *wcmd = zg_to_wide(cmd->data);
    FILE *fp = _wpopen(wcmd, L"r");
    free(wcmd);
#else
    FILE *fp = popen(cmd->data, "r");
#endif
    if (!fp) return zg_str_lit("");
    size_t cap = 4096, len = 0;
    char *buf = (char *)zg_xmalloc(cap);
    size_t n;
    while ((n = fread(buf + len, 1, cap - len - 1, fp)) > 0) {
        len += n;
        if (len + 1 >= cap) { cap *= 2; buf = (char *)zg_xrealloc_arr(buf, cap, 1); }
    }
#ifdef _WIN32
    _pclose(fp);
#else
    pclose(fp);
#endif
    while (len > 0 && (buf[len - 1] == '\n' || buf[len - 1] == '\r')) len--;
    ZgStr *res = zg_str_from_len(buf, len);
    free(buf);
    return res;
}

static inline double zg_time_now(void) { return (double)time(NULL); }
static inline double zg_time_ms(void) {
#ifdef _WIN32
    static LARGE_INTEGER freq = {0};
    LARGE_INTEGER now;
    if (freq.QuadPart == 0) QueryPerformanceFrequency(&freq);
    QueryPerformanceCounter(&now);
    return ((double)now.QuadPart * 1000.0) / (double)freq.QuadPart;
#else
    struct timeval tv;
    gettimeofday(&tv, NULL);
    return (double)tv.tv_sec * 1000.0 + (double)tv.tv_usec / 1000.0;
#endif
}

/* ---- Math, Stat & Vec helpers ---- */
static inline double zg_random(double lo, double hi) {
    uint64_t x = g_zg_rng;
    x ^= x << 13; x ^= x >> 7; x ^= x << 17;
    g_zg_rng = x;
    double t = (double)(x & 0xFFFFFFFFULL) / 4294967295.0;
    return lo + t * (hi - lo);
}
static inline double zg_math_fact(double n_d) {
    int n = (int)n_d;
    double r = 1.0;
    for (int i = 2; i <= n && i <= 170; i++) r *= (double)i;
    return r;
}
static inline double zg_math_clamp(double x, double lo, double hi) { return x < lo ? lo : (x > hi ? hi : x); }
static inline double zg_math_lerp(double a, double b, double t) { return a + (b - a) * t; }
static inline double zg_math_deg(double r) { return r * (180.0 / M_PI); }
static inline double zg_math_rad(double d) { return d * (M_PI / 180.0); }
static inline double zg_math_sign(double x) { return x > 0.0 ? 1.0 : (x < 0.0 ? -1.0 : 0.0); }
static inline double zg_math_gcd(double a, double b) {
    int64_t x = llabs((int64_t)a), y = llabs((int64_t)b);
    while (y != 0) { int64_t t = y; y = x % y; x = t; }
    return (double)x;
}
static inline double zg_math_lcm(double a, double b) {
    double g = zg_math_gcd(a, b);
    return g == 0.0 ? 0.0 : fabs(a * b) / g;
}
static inline double zg_stat_sum(ZgList *l) {
    double s = 0.0;
    if (l) for (size_t i = 0; i < l->len; i++) s += l->data[i];
    return s;
}
static inline double zg_stat_mean(ZgList *l) { return (!l || l->len == 0) ? 0.0 : zg_stat_sum(l) / (double)l->len; }
static inline double zg_stat_min(ZgList *l) {
    if (!l || l->len == 0) return 0.0;
    double m = l->data[0];
    for (size_t i = 1; i < l->len; i++) if (l->data[i] < m) m = l->data[i];
    return m;
}
static inline double zg_stat_max(ZgList *l) {
    if (!l || l->len == 0) return 0.0;
    double m = l->data[0];
    for (size_t i = 1; i < l->len; i++) if (l->data[i] > m) m = l->data[i];
    return m;
}
static inline double zg_vec_len2(double x, double y) { return sqrt(x * x + y * y); }
static inline double zg_vec_len3(double x, double y, double z) { return sqrt(x * x + y * y + z * z); }
static inline double zg_vec_dot2(double ax, double ay, double bx, double by) { return ax * bx + ay * by; }
static inline double zg_vec_dot3(double ax, double ay, double az, double bx, double by, double bz) { return ax * bx + ay * by + az * bz; }
static inline double zg_vec_dist2(double ax, double ay, double bx, double by) { return sqrt((ax - bx) * (ax - bx) + (ay - by) * (ay - by)); }
static inline double zg_vec_dist3(double ax, double ay, double az, double bx, double by, double bz) { return sqrt((ax - bx) * (ax - bx) + (ay - by) * (ay - by) + (az - bz) * (az - bz)); }

/* ---- Native C FFI (`ext ffi`): LoadLibraryW/GetProcAddress (Win) & dlopen/dlsym (POSIX) ---- */
typedef struct {
    void *ptr;
    size_t len;
} ZgFfiAlloc;

#define ZG_FFI_MAX 256
static void *g_zg_ffi_libs[ZG_FFI_MAX];
static int g_zg_ffi_lib_next = 1;
static void *g_zg_ffi_syms[ZG_FFI_MAX];
static int g_zg_ffi_sym_next = 1;
static ZgFfiAlloc g_zg_ffi_allocs[ZG_FFI_MAX];
static int g_zg_ffi_alloc_next = 1;

static inline double zg_ffi_open(ZgStr *path) {
    if (!path || !path->data || g_zg_ffi_lib_next >= ZG_FFI_MAX) return 0.0;
#ifdef _WIN32
    wchar_t *wp = zg_to_wide(path->data);
    void *h = (void *)LoadLibraryW(wp);
    free(wp);
#else
    void *h = dlopen(path->data, RTLD_NOW);
#endif
    if (!h) return 0.0;
    int id = g_zg_ffi_lib_next++;
    g_zg_ffi_libs[id] = h;
    return (double)id;
}

static inline double zg_ffi_close(double lib_id) {
    int id = (int)lib_id;
    if (id <= 0 || id >= ZG_FFI_MAX || !g_zg_ffi_libs[id]) return 0.0;
#ifdef _WIN32
    FreeLibrary((HMODULE)g_zg_ffi_libs[id]);
#else
    dlclose(g_zg_ffi_libs[id]);
#endif
    g_zg_ffi_libs[id] = NULL;
    return 1.0;
}

static inline double zg_ffi_sym(double lib_id, ZgStr *name) {
    int id = (int)lib_id;
    if (id <= 0 || id >= ZG_FFI_MAX || !g_zg_ffi_libs[id] || !name || !name->data || g_zg_ffi_sym_next >= ZG_FFI_MAX) return 0.0;
#ifdef _WIN32
    void *s = (void *)GetProcAddress((HMODULE)g_zg_ffi_libs[id], name->data);
#else
    void *s = dlsym(g_zg_ffi_libs[id], name->data);
#endif
    if (!s) return 0.0;
    int sid = g_zg_ffi_sym_next++;
    g_zg_ffi_syms[sid] = s;
    return (double)sid;
}

static inline double zg_ffi_alloc(double bytes) {
    if (g_zg_ffi_alloc_next >= ZG_FFI_MAX) return 0.0;
    size_t len = bytes < 1.0 ? 1 : (size_t)bytes;
    void *p = zg_xcalloc(1, len);
    if (!p) return 0.0;
    int id = g_zg_ffi_alloc_next++;
    g_zg_ffi_allocs[id].ptr = p;
    g_zg_ffi_allocs[id].len = len;
    return (double)id;
}

static inline double zg_ffi_free(double ptr_id) {
    int id = (int)ptr_id;
    if (id <= 0 || id >= ZG_FFI_MAX || !g_zg_ffi_allocs[id].ptr) return 0.0;
    free(g_zg_ffi_allocs[id].ptr);
    g_zg_ffi_allocs[id].ptr = NULL;
    g_zg_ffi_allocs[id].len = 0;
    return 1.0;
}

static inline double zg_ffi_write_text(double ptr_id, ZgStr *s) {
    int id = (int)ptr_id;
    if (id <= 0 || id >= ZG_FFI_MAX || !g_zg_ffi_allocs[id].ptr || !s || !s->data) return 0.0;
    size_t cap = g_zg_ffi_allocs[id].len;
    if (cap == 0) return 0.0;
    size_t n = s->len < cap - 1 ? s->len : cap - 1;
    memcpy(g_zg_ffi_allocs[id].ptr, s->data, n);
    ((char *)g_zg_ffi_allocs[id].ptr)[n] = '\0';
    return (double)n;
}

static inline ZgStr *zg_ffi_read_text(double ptr_id) {
    int id = (int)ptr_id;
    if (id <= 0 || id >= ZG_FFI_MAX || !g_zg_ffi_allocs[id].ptr) return zg_str_lit("");
    return zg_str_lit((const char *)g_zg_ffi_allocs[id].ptr);
}

static inline double zg_ffi_call_num(double fn_id, ZgStr *sig, double a0, double a1, double a2, double a3, ZgStr *s0, ZgStr *s1) {
    int id = (int)fn_id;
    if (id <= 0 || id >= ZG_FFI_MAX || !g_zg_ffi_syms[id] || !sig || !sig->data) return 0.0;
    void *fn = g_zg_ffi_syms[id];
    const char *sg = sig->data;
    const char *cs0 = (s0 && s0->data) ? s0->data : "";
    const char *cs1 = (s1 && s1->data) ? s1->data : "";
    if (strcmp(sg, "->i") == 0) return (double)((int64_t (*)(void))fn)();
    if (strcmp(sg, "->u") == 0) return (double)((uint64_t (*)(void))fn)();
    if (strcmp(sg, "->d") == 0) return ((double (*)(void))fn)();
    if (strcmp(sg, "->v") == 0) { ((void (*)(void))fn)(); return 0.0; }
    if (strcmp(sg, "i->i") == 0) return (double)((int64_t (*)(int64_t))fn)((int64_t)a0);
    if (strcmp(sg, "ii->i") == 0) return (double)((int64_t (*)(int64_t, int64_t))fn)((int64_t)a0, (int64_t)a1);
    if (strcmp(sg, "iii->i") == 0) return (double)((int64_t (*)(int64_t, int64_t, int64_t))fn)((int64_t)a0, (int64_t)a1, (int64_t)a2);
    if (strcmp(sg, "iiii->i") == 0) return (double)((int64_t (*)(int64_t, int64_t, int64_t, int64_t))fn)((int64_t)a0, (int64_t)a1, (int64_t)a2, (int64_t)a3);
    if (strcmp(sg, "d->d") == 0) return ((double (*)(double))fn)(a0);
    if (strcmp(sg, "dd->d") == 0) return ((double (*)(double, double))fn)(a0, a1);
    if (strcmp(sg, "s->i") == 0) return (double)((int64_t (*)(const char *))fn)(cs0);
    if (strcmp(sg, "ss->i") == 0) return (double)((int64_t (*)(const char *, const char *))fn)(cs0, cs1);
    if (strcmp(sg, "p->i") == 0) {
        int pid = (int)a0;
        void *p = (pid > 0 && pid < ZG_FFI_MAX) ? g_zg_ffi_allocs[pid].ptr : NULL;
        return (double)((int64_t (*)(void *))fn)(p);
    }
    if (strcmp(sg, "i->v") == 0) { ((void (*)(int64_t))fn)((int64_t)a0); return 0.0; }
    if (strcmp(sg, "s->v") == 0) { ((void (*)(const char *))fn)(cs0); return 0.0; }
    if (strcmp(sg, "ss->v") == 0) { ((void (*)(const char *, const char *))fn)(cs0, cs1); return 0.0; }
    return 0.0;
}

static inline ZgStr *zg_ffi_call_text(double fn_id, ZgStr *sig, double a0, double a1, ZgStr *s0, ZgStr *s1) {
    (void)a0; (void)a1; (void)s1;
    int id = (int)fn_id;
    if (id <= 0 || id >= ZG_FFI_MAX || !g_zg_ffi_syms[id] || !sig || !sig->data) return zg_str_lit("");
    void *fn = g_zg_ffi_syms[id];
    const char *sg = sig->data;
    const char *cs0 = (s0 && s0->data) ? s0->data : "";
    if (strcmp(sg, "s->s") == 0) {
        const char *res = ((const char *(*)(const char *))fn)(cs0);
        return zg_str_lit(res ? res : "");
    }
    if (strcmp(sg, "->s") == 0) {
        const char *res = ((const char *(*)(void))fn)();
        return zg_str_lit(res ? res : "");
    }
    return zg_str_lit("");
}

/* ---- Optional stdio helpers for self-hosted LSP ---- */
static inline ZgStr *zg_sys_read_line(void) {
    char buf[8192];
    if (!fgets(buf, sizeof(buf), stdin)) return zg_str_lit("__ZHENG_EOF__");
    size_t n = strlen(buf);
    while (n > 0 && (buf[n - 1] == '\n' || buf[n - 1] == '\r')) buf[--n] = '\0';
    return zg_str_from_len(buf, n);
}
static inline ZgStr *zg_sys_read_exact(double n_d) {
    size_t n = n_d < 0 ? 0 : (size_t)n_d;
    if (n == 0) return zg_str_lit("");
    char *buf = (char *)zg_xmalloc(n + 1);
    size_t got = fread(buf, 1, n, stdin);
    buf[got] = '\0';
    ZgStr *s = zg_str_from_len(buf, got);
    free(buf);
    return s;
}
static inline void zg_sys_print_raw(ZgStr *s) {
    if (s && s->data && s->len > 0) fwrite(s->data, 1, s->len, stdout);
    fflush(stdout);
}

/* ---- Optional TLS/HTTPS hook (compile with -DZG_ENABLE_TLS -lssl -lcrypto) ---- */
#ifdef ZG_ENABLE_TLS
#include <openssl/ssl.h>
#include <openssl/err.h>
static inline double zg_tls_available(void) { return 1.0; }
#else
static inline double zg_tls_available(void) { return 0.0; }
#endif

#endif /* BRAITER_C99_RT_H */
