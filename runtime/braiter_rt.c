#include <ctype.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#ifdef _WIN32
#include <windows.h>
#endif

typedef struct {
    double *data;
    int64_t len;
    int64_t cap;
} ZengList;

typedef struct {
    char *data;
    size_t len;
} ZengStr;

static int zeng_rng_seeded = 0;

double zeng_random_range(double lo, double hi) {
    if (!zeng_rng_seeded) {
        srand((unsigned int)time(NULL));
        zeng_rng_seeded = 1;
    }
    if (hi < lo) {
        double tmp = lo;
        lo = hi;
        hi = tmp;
    }
    if (floor(lo) == lo && floor(hi) == hi) {
        int64_t ilo = (int64_t)lo;
        int64_t ihi = (int64_t)hi;
        int64_t span = ihi - ilo + 1;
        if (span <= 0) {
            return lo;
        }
        return (double)(ilo + (rand() % span));
    }
    double r = (double)rand() / (double)RAND_MAX;
    return lo + r * (hi - lo);
}

double zeng_input_num(const char *prompt) {
    if (prompt != NULL && prompt[0] != '\0') {
        fputs(prompt, stdout);
        fflush(stdout);
    }
    char buf[256];
    if (fgets(buf, sizeof(buf), stdin) == NULL) {
        return NAN;
    }
    char *start = buf;
    while (*start != '\0' && isspace((unsigned char)*start)) {
        start++;
    }
    if (*start == '\0') {
        return NAN;
    }
    char *end = NULL;
    double val = strtod(start, &end);
    if (end == start) {
        return NAN;
    }
    while (*end != '\0' && isspace((unsigned char)*end)) {
        end++;
    }
    if (*end != '\0') {
        return NAN;
    }
    return val;
}

void zeng_list_add_f64(ZengList *list, double value) {
    if (list == NULL) {
        return;
    }
    if (list->len >= list->cap) {
        int64_t new_cap = (list->cap == 0) ? 8 : list->cap * 2;
        double *new_data = (double *)realloc(list->data, (size_t)new_cap * sizeof(double));
        if (new_data == NULL) {
            return;
        }
        list->data = new_data;
        list->cap = new_cap;
    }
    list->data[list->len++] = value;
}

double zeng_list_len(const ZengList *list) {
    if (list == NULL) {
        return 0.0;
    }
    return (double)list->len;
}

void zeng_list_free(ZengList *list) {
    if (list == NULL) {
        return;
    }
    free(list->data);
    list->data = NULL;
    list->len = 0;
    list->cap = 0;
}

/* ---- Cranelift native object/AOT runtime (zeng_rt_*) ---- */

void zeng_rt_print_str(const uint8_t *ptr, size_t len) {
    if (ptr == NULL || len == 0) {
        return;
    }
    fwrite(ptr, 1, len, stdout);
}

void zeng_rt_print_num(double val) {
    if (isnan(val)) {
        fputs("NaN", stdout);
    } else if (isinf(val)) {
        fputs(val > 0 ? "inf" : "-inf", stdout);
    } else if (val == 0.0) {
        fputs("0", stdout);
    } else if (floor(val) == val && fabs(val) < 1e15) {
        printf("%lld", (long long)val);
    } else {
        printf("%.15g", val);
    }
}

void zeng_rt_println(void) {
    fputc('\n', stdout);
    fflush(stdout);
}

double zeng_rt_random_range(double lo, double hi) {
    return zeng_random_range(lo, hi);
}

double zeng_rt_fmod(double a, double b) { return fmod(a, b); }
double zeng_rt_math_sqrt(double x) { return sqrt(x); }
double zeng_rt_math_abs(double x) { return fabs(x); }
double zeng_rt_math_floor(double x) { return floor(x); }
double zeng_rt_math_ceil(double x) { return ceil(x); }
double zeng_rt_math_pow(double a, double b) { return pow(a, b); }
double zeng_rt_math_max(double a, double b) { return fmax(a, b); }
double zeng_rt_math_min(double a, double b) { return fmin(a, b); }

double zeng_rt_input_num(const uint8_t *prompt_ptr, size_t prompt_len) {
    if (prompt_ptr != NULL && prompt_len > 0) {
        fwrite(prompt_ptr, 1, prompt_len, stdout);
        fflush(stdout);
    }
    return zeng_input_num(NULL);
}

size_t zeng_rt_list_new(void) {
    ZengList *list = (ZengList *)calloc(1, sizeof(ZengList));
    return (size_t)list;
}

void zeng_rt_list_add(size_t handle, double val) {
    if (handle == 0) {
        return;
    }
    zeng_list_add_f64((ZengList *)handle, val);
}

double zeng_rt_list_len(size_t handle) {
    if (handle == 0) {
        return 0.0;
    }
    return zeng_list_len((const ZengList *)handle);
}

void zeng_rt_list_free(size_t handle) {
    if (handle == 0) {
        return;
    }
    ZengList *list = (ZengList *)handle;
    zeng_list_free(list);
    free(list);
}

double zeng_rt_list_get(size_t handle, double idx) {
    if (handle == 0 || isnan(idx) || idx < 0.0) {
        return 0.0;
    }
    ZengList *list = (ZengList *)handle;
    int64_t i = (int64_t)idx;
    if (i < 0 || i >= list->len) {
        return 0.0;
    }
    return list->data[i];
}

void zeng_rt_list_set(size_t handle, double idx, double val) {
    if (handle == 0 || isnan(idx) || idx < 0.0) {
        return;
    }
    ZengList *list = (ZengList *)handle;
    int64_t i = (int64_t)idx;
    if (i < 0 || i >= list->len) {
        return;
    }
    list->data[i] = val;
}

double zeng_rt_list_pop(size_t handle) {
    if (handle == 0) return 0.0;
    ZengList *list = (ZengList *)handle;
    if (list->len <= 0) return 0.0;
    return list->data[--list->len];
}

double zeng_rt_list_contains(size_t handle, double val) {
    if (handle == 0) return 0.0;
    const ZengList *list = (const ZengList *)handle;
    for (int64_t i = 0; i < list->len; i++) {
        if (list->data[i] == val) return 1.0;
    }
    return 0.0;
}

void zeng_rt_list_clear(size_t handle) {
    if (handle == 0) return;
    ((ZengList *)handle)->len = 0;
}

size_t zeng_rt_str_from_utf8(const uint8_t *ptr, size_t len);

size_t zeng_rt_str_trim(size_t handle) {
    if (handle == 0) return zeng_rt_str_from_utf8(NULL, 0);
    const ZengStr *s = (const ZengStr *)handle;
    size_t start = 0;
    size_t end = s->len;
    while (start < end && isspace((unsigned char)s->data[start])) start++;
    while (end > start && isspace((unsigned char)s->data[end - 1])) end--;
    return zeng_rt_str_from_utf8((const uint8_t *)(s->data + start), end - start);
}

size_t zeng_rt_str_replace(size_t handle, size_t old_h, size_t new_h) {
    if (handle == 0) return zeng_rt_str_from_utf8(NULL, 0);
    const ZengStr *s = (const ZengStr *)handle;
    const char *old_s = (old_h == 0) ? "" : ((const ZengStr *)old_h)->data;
    size_t old_len = (old_h == 0) ? 0 : ((const ZengStr *)old_h)->len;
    const char *new_s = (new_h == 0) ? "" : ((const ZengStr *)new_h)->data;
    size_t new_len = (new_h == 0) ? 0 : ((const ZengStr *)new_h)->len;
    if (old_len == 0) return zeng_rt_str_from_utf8((const uint8_t *)s->data, s->len);

    size_t count = 0;
    const char *pos = s->data;
    while ((pos = strstr(pos, old_s)) != NULL) { count++; pos += old_len; }
    size_t out_len = s->len - count * old_len + count * new_len;
    char *buf = (char *)malloc(out_len + 1);
    if (!buf) return zeng_rt_str_from_utf8(NULL, 0);
    char *dst = buf;
    const char *cur = s->data;
    while ((pos = strstr(cur, old_s)) != NULL) {
        size_t chunk = (size_t)(pos - cur);
        memcpy(dst, cur, chunk);
        dst += chunk;
        memcpy(dst, new_s, new_len);
        dst += new_len;
        cur = pos + old_len;
    }
    strcpy(dst, cur);
    size_t out = zeng_rt_str_from_utf8((const uint8_t *)buf, out_len);
    free(buf);
    return out;
}

double zeng_rt_str_starts_with(size_t handle, size_t prefix_h) {
    if (handle == 0 || prefix_h == 0) return 0.0;
    const ZengStr *s = (const ZengStr *)handle;
    const ZengStr *p = (const ZengStr *)prefix_h;
    if (p->len > s->len) return 0.0;
    return (memcmp(s->data, p->data, p->len) == 0) ? 1.0 : 0.0;
}

double zeng_rt_str_ends_with(size_t handle, size_t suffix_h) {
    if (handle == 0 || suffix_h == 0) return 0.0;
    const ZengStr *s = (const ZengStr *)handle;
    const ZengStr *p = (const ZengStr *)suffix_h;
    if (p->len > s->len) return 0.0;
    return (memcmp(s->data + (s->len - p->len), p->data, p->len) == 0) ? 1.0 : 0.0;
}

size_t zeng_rt_str_from_utf8(const uint8_t *ptr, size_t len) {
    ZengStr *s = (ZengStr *)malloc(sizeof(ZengStr));
    if (s == NULL) {
        return 0;
    }
    s->data = (char *)malloc(len + 1);
    if (s->data == NULL) {
        free(s);
        return 0;
    }
    if (ptr != NULL && len > 0) {
        memcpy(s->data, ptr, len);
    }
    s->data[len] = '\0';
    s->len = len;
    return (size_t)s;
}

void zeng_rt_print_str_handle(size_t handle) {
    if (handle == 0) {
        return;
    }
    ZengStr *s = (ZengStr *)handle;
    if (s->data != NULL && s->len > 0) {
        fwrite(s->data, 1, s->len, stdout);
    }
}

void zeng_rt_str_free(size_t handle) {
    if (handle == 0) {
        return;
    }
    ZengStr *s = (ZengStr *)handle;
    free(s->data);
    free(s);
}

size_t zeng_rt_str_concat(size_t a, size_t b) {
    const char *sa = (a == 0) ? "" : ((const ZengStr *)a)->data;
    size_t la = (a == 0) ? 0 : ((const ZengStr *)a)->len;
    const char *sb = (b == 0) ? "" : ((const ZengStr *)b)->data;
    size_t lb = (b == 0) ? 0 : ((const ZengStr *)b)->len;
    ZengStr *res = (ZengStr *)malloc(sizeof(ZengStr));
    if (res == NULL) return 0;
    res->data = (char *)malloc(la + lb + 1);
    if (res->data == NULL) { free(res); return 0; }
    if (la > 0) memcpy(res->data, sa, la);
    if (lb > 0) memcpy(res->data + la, sb, lb);
    res->data[la + lb] = '\0';
    res->len = la + lb;
    return (size_t)res;
}

int8_t zeng_rt_str_eq(size_t a, size_t b) {
    const char *sa = (a == 0) ? "" : ((const ZengStr *)a)->data;
    size_t la = (a == 0) ? 0 : ((const ZengStr *)a)->len;
    const char *sb = (b == 0) ? "" : ((const ZengStr *)b)->data;
    size_t lb = (b == 0) ? 0 : ((const ZengStr *)b)->len;
    if (la != lb) return 0;
    return (la == 0 || memcmp(sa, sb, la) == 0) ? 1 : 0;
}

double zeng_rt_str_len(size_t handle) {
    if (handle == 0) return 0.0;
    const ZengStr *s = (const ZengStr *)handle;
    size_t count = 0;
    for (size_t i = 0; i < s->len; i++) {
        if ((((unsigned char)s->data[i]) & 0xC0) != 0x80) count++;
    }
    return (double)count;
}

size_t zeng_rt_str_upper(size_t handle) {
    if (handle == 0) return zeng_rt_str_from_utf8(NULL, 0);
    const ZengStr *s = (const ZengStr *)handle;
    size_t out = zeng_rt_str_from_utf8((const uint8_t *)s->data, s->len);
    ZengStr *res = (ZengStr *)out;
    if (res != NULL) {
        for (size_t i = 0; i < res->len; i++) {
            if ((unsigned char)res->data[i] < 128)
                res->data[i] = (char)toupper((unsigned char)res->data[i]);
        }
    }
    return out;
}

size_t zeng_rt_str_lower(size_t handle) {
    if (handle == 0) return zeng_rt_str_from_utf8(NULL, 0);
    const ZengStr *s = (const ZengStr *)handle;
    size_t out = zeng_rt_str_from_utf8((const uint8_t *)s->data, s->len);
    ZengStr *res = (ZengStr *)out;
    if (res != NULL) {
        for (size_t i = 0; i < res->len; i++) {
            if ((unsigned char)res->data[i] < 128)
                res->data[i] = (char)tolower((unsigned char)res->data[i]);
        }
    }
    return out;
}

double zeng_rt_str_contains(size_t haystack, size_t needle) {
    const char *h = (haystack == 0) ? "" : ((const ZengStr *)haystack)->data;
    const char *n = (needle == 0) ? "" : ((const ZengStr *)needle)->data;
    return (strstr(h, n) != NULL) ? 1.0 : 0.0;
}

static FILE *zeng_fopen_utf8(const char *path, const char *mode) {
#ifdef _WIN32
    int wplen = MultiByteToWideChar(CP_UTF8, 0, path, -1, NULL, 0);
    int wmlen = MultiByteToWideChar(CP_UTF8, 0, mode, -1, NULL, 0);
    if (wplen <= 0 || wmlen <= 0) return NULL;
    wchar_t *wpath = (wchar_t *)malloc((size_t)wplen * sizeof(wchar_t));
    wchar_t *wmode = (wchar_t *)malloc((size_t)wmlen * sizeof(wchar_t));
    if (!wpath || !wmode) { free(wpath); free(wmode); return NULL; }
    MultiByteToWideChar(CP_UTF8, 0, path, -1, wpath, wplen);
    MultiByteToWideChar(CP_UTF8, 0, mode, -1, wmode, wmlen);
    FILE *fp = _wfopen(wpath, wmode);
    free(wpath);
    free(wmode);
    return fp;
#else
    return fopen(path, mode);
#endif
}

double zeng_rt_fs_write_text(size_t path_handle, size_t content_handle) {
    if (path_handle == 0) return 0.0;
    const ZengStr *p = (const ZengStr *)path_handle;
    const char *c_data = (content_handle == 0) ? "" : ((const ZengStr *)content_handle)->data;
    size_t c_len = (content_handle == 0) ? 0 : ((const ZengStr *)content_handle)->len;
    FILE *fp = zeng_fopen_utf8(p->data, "wb");
    if (!fp) return 0.0;
    size_t written = (c_len == 0) ? 0 : fwrite(c_data, 1, c_len, fp);
    fclose(fp);
    return (written == c_len) ? 1.0 : 0.0;
}

size_t zeng_rt_fs_read_text(size_t path_handle) {
    if (path_handle == 0) return zeng_rt_str_from_utf8(NULL, 0);
    const ZengStr *p = (const ZengStr *)path_handle;
    FILE *fp = zeng_fopen_utf8(p->data, "rb");
    if (!fp) return zeng_rt_str_from_utf8(NULL, 0);
    fseek(fp, 0, SEEK_END);
    long sz = ftell(fp);
    if (sz < 0) sz = 0;
    fseek(fp, 0, SEEK_SET);
    char *buf = (char *)malloc((size_t)sz + 1);
    if (!buf) { fclose(fp); return zeng_rt_str_from_utf8(NULL, 0); }
    size_t n = (sz > 0) ? fread(buf, 1, (size_t)sz, fp) : 0;
    fclose(fp);
    size_t out = zeng_rt_str_from_utf8((const uint8_t *)buf, n);
    free(buf);
    return out;
}

double zeng_rt_time_now(void) {
    return (double)time(NULL);
}

typedef struct {
    double *fields;
    int64_t len;
} ZengStruct;

size_t zeng_rt_struct_new(int64_t num_fields) {
    int64_t n = (num_fields < 0) ? 0 : num_fields;
    ZengStruct *s = (ZengStruct *)malloc(sizeof(ZengStruct));
    if (!s) return 0;
    s->fields = (n > 0) ? (double *)calloc((size_t)n, sizeof(double)) : NULL;
    s->len = n;
    return (size_t)s;
}

double zeng_rt_struct_get(size_t handle, int64_t idx) {
    if (handle == 0 || idx < 0) return 0.0;
    ZengStruct *s = (ZengStruct *)handle;
    if (idx >= s->len) return 0.0;
    return s->fields[idx];
}

void zeng_rt_struct_set(size_t handle, int64_t idx, double val) {
    if (handle == 0 || idx < 0) return;
    ZengStruct *s = (ZengStruct *)handle;
    if (idx >= s->len) return;
    s->fields[idx] = val;
}

void zeng_rt_struct_free(size_t handle) {
    if (handle == 0) return;
    ZengStruct *s = (ZengStruct *)handle;
    free(s->fields);
    free(s);
}

typedef struct {
    char *key;
    double val;
} ZengMapEntry;

typedef struct {
    ZengMapEntry *entries;
    int64_t len;
    int64_t cap;
} ZengMap;

size_t zeng_rt_map_new(void) {
    return (size_t)calloc(1, sizeof(ZengMap));
}

static int64_t zeng_map_find(const ZengMap *m, const char *key) {
    for (int64_t i = 0; i < m->len; i++) {
        if (strcmp(m->entries[i].key, key) == 0) return i;
    }
    return -1;
}

void zeng_rt_map_set(size_t handle, size_t key_handle, double val) {
    if (handle == 0 || key_handle == 0) return;
    ZengMap *m = (ZengMap *)handle;
    const ZengStr *k = (const ZengStr *)key_handle;
    int64_t idx = zeng_map_find(m, k->data);
    if (idx >= 0) { m->entries[idx].val = val; return; }
    if (m->len >= m->cap) {
        int64_t nc = (m->cap == 0) ? 8 : m->cap * 2;
        ZengMapEntry *ne = (ZengMapEntry *)realloc(m->entries, (size_t)nc * sizeof(ZengMapEntry));
        if (!ne) return;
        m->entries = ne;
        m->cap = nc;
    }
    char *dup = (char *)malloc(k->len + 1);
    if (!dup) return;
    memcpy(dup, k->data, k->len + 1);
    m->entries[m->len].key = dup;
    m->entries[m->len].val = val;
    m->len++;
}

double zeng_rt_map_get(size_t handle, size_t key_handle) {
    if (handle == 0 || key_handle == 0) return 0.0;
    const ZengMap *m = (const ZengMap *)handle;
    const ZengStr *k = (const ZengStr *)key_handle;
    int64_t idx = zeng_map_find(m, k->data);
    return (idx >= 0) ? m->entries[idx].val : 0.0;
}

double zeng_rt_map_has(size_t handle, size_t key_handle) {
    if (handle == 0 || key_handle == 0) return 0.0;
    const ZengMap *m = (const ZengMap *)handle;
    const ZengStr *k = (const ZengStr *)key_handle;
    return (zeng_map_find(m, k->data) >= 0) ? 1.0 : 0.0;
}

void zeng_rt_map_remove(size_t handle, size_t key_handle) {
    if (handle == 0 || key_handle == 0) return;
    ZengMap *m = (ZengMap *)handle;
    const ZengStr *k = (const ZengStr *)key_handle;
    int64_t idx = zeng_map_find(m, k->data);
    if (idx < 0) return;
    free(m->entries[idx].key);
    m->entries[idx] = m->entries[m->len - 1];
    m->len--;
}

double zeng_rt_map_len(size_t handle) {
    if (handle == 0) return 0.0;
    return (double)((const ZengMap *)handle)->len;
}

void zeng_rt_map_free(size_t handle) {
    if (handle == 0) return;
    ZengMap *m = (ZengMap *)handle;
    for (int64_t i = 0; i < m->len; i++) free(m->entries[i].key);
    free(m->entries);
    free(m);
}

void zeng_rt_http_clear(void) {}
void zeng_rt_http_register(const uint8_t *mp, size_t ml, const uint8_t *pp, size_t pl, size_t hp) {
    (void)mp; (void)ml; (void)pp; (void)pl; (void)hp;
}
void zeng_rt_http_serve(int64_t port) {
    (void)port;
    fputs("[Zscript] use `zheng run` to launch the built-in HTTP server.\n", stdout);
}

/* ---- v0.7.0 Extended Math, Statistics, Numerical Calculus & System/FS ---- */

#include <errno.h>

static double zeng_rt_fact_inner(double n) {
    if (n < 0.0) return NAN;
    if (n == 0.0 || n == 1.0) return 1.0;
    if (floor(n) == n && n <= 170.0) {
        double res = 1.0;
        for (int64_t i = 2; i <= (int64_t)n; i++) res *= (double)i;
        return res;
    }
    return tgamma(n + 1.0);
}

double zeng_rt_math_fact(double n) { return zeng_rt_fact_inner(n); }
double zeng_rt_math_comb(double n, double k) {
    if (k < 0.0 || k > n) return 0.0;
    return zeng_rt_fact_inner(n) / (zeng_rt_fact_inner(k) * zeng_rt_fact_inner(n - k));
}
double zeng_rt_math_perm(double n, double k) {
    if (k < 0.0 || k > n) return 0.0;
    return zeng_rt_fact_inner(n) / zeng_rt_fact_inner(n - k);
}
double zeng_rt_math_gcd(double a, double b) {
    int64_t x = llabs((int64_t)a);
    int64_t y = llabs((int64_t)b);
    while (y != 0) { int64_t t = y; y = x % y; x = t; }
    return (double)x;
}
double zeng_rt_math_lcm(double a, double b) {
    double g = zeng_rt_math_gcd(a, b);
    if (g == 0.0) return 0.0;
    return fabs(a * b) / g;
}
double zeng_rt_math_clamp(double x, double lo, double hi) {
    if (x < lo) return lo;
    if (x > hi) return hi;
    return x;
}
double zeng_rt_math_lerp(double a, double b, double t) { return a + (b - a) * t; }
double zeng_rt_math_deg(double rad) { return rad * (180.0 / 3.14159265358979323846); }
double zeng_rt_math_rad(double deg) { return deg * (3.14159265358979323846 / 180.0); }
double zeng_rt_math_sin(double x) { return sin(x); }
double zeng_rt_math_cos(double x) { return cos(x); }
double zeng_rt_math_tan(double x) { return tan(x); }
double zeng_rt_math_asin(double x) { return asin(x); }
double zeng_rt_math_acos(double x) { return acos(x); }
double zeng_rt_math_atan(double x) { return atan(x); }
double zeng_rt_math_atan2(double y, double x) { return atan2(y, x); }
double zeng_rt_math_log(double x) { return log10(x); }
double zeng_rt_math_ln(double x) { return log(x); }
double zeng_rt_math_log2(double x) { return log2(x); }
double zeng_rt_math_exp(double x) { return exp(x); }
double zeng_rt_math_round(double x) { return round(x); }
double zeng_rt_math_sign(double x) { return (x > 0.0) ? 1.0 : ((x < 0.0) ? -1.0 : 0.0); }

static int zeng_cmp_f64(const void *a, const void *b) {
    double da = *(const double *)a;
    double db = *(const double *)b;
    return (da > db) - (da < db);
}

double zeng_rt_stat_sum(size_t handle) {
    if (handle == 0) return 0.0;
    const ZengList *l = (const ZengList *)handle;
    double s = 0.0;
    for (int64_t i = 0; i < l->len; i++) s += l->data[i];
    return s;
}
double zeng_rt_stat_mean(size_t handle) {
    if (handle == 0) return 0.0;
    const ZengList *l = (const ZengList *)handle;
    if (l->len == 0) return 0.0;
    return zeng_rt_stat_sum(handle) / (double)l->len;
}
double zeng_rt_stat_median(size_t handle) {
    if (handle == 0) return 0.0;
    const ZengList *l = (const ZengList *)handle;
    if (l->len == 0) return 0.0;
    double *copy = (double *)malloc((size_t)l->len * sizeof(double));
    if (!copy) return 0.0;
    memcpy(copy, l->data, (size_t)l->len * sizeof(double));
    qsort(copy, (size_t)l->len, sizeof(double), zeng_cmp_f64);
    double med = (l->len % 2 == 1) ? copy[l->len / 2] : 0.5 * (copy[l->len / 2 - 1] + copy[l->len / 2]);
    free(copy);
    return med;
}
double zeng_rt_stat_mode(size_t handle) {
    if (handle == 0) return 0.0;
    const ZengList *l = (const ZengList *)handle;
    if (l->len == 0) return 0.0;
    double best = l->data[0];
    int64_t best_c = 0;
    for (int64_t i = 0; i < l->len; i++) {
        int64_t c = 0;
        for (int64_t j = 0; j < l->len; j++) if (l->data[j] == l->data[i]) c++;
        if (c > best_c) { best_c = c; best = l->data[i]; }
    }
    return best;
}
double zeng_rt_stat_variance(size_t handle) {
    if (handle == 0) return 0.0;
    const ZengList *l = (const ZengList *)handle;
    if (l->len == 0) return 0.0;
    double m = zeng_rt_stat_mean(handle);
    double acc = 0.0;
    for (int64_t i = 0; i < l->len; i++) { double d = l->data[i] - m; acc += d * d; }
    return acc / (double)l->len;
}
double zeng_rt_stat_stdev(size_t handle) { return sqrt(zeng_rt_stat_variance(handle)); }
double zeng_rt_stat_min(size_t handle) {
    if (handle == 0) return 0.0;
    const ZengList *l = (const ZengList *)handle;
    if (l->len == 0) return 0.0;
    double m = l->data[0];
    for (int64_t i = 1; i < l->len; i++) if (l->data[i] < m) m = l->data[i];
    return m;
}
double zeng_rt_stat_max(size_t handle) {
    if (handle == 0) return 0.0;
    const ZengList *l = (const ZengList *)handle;
    if (l->len == 0) return 0.0;
    double m = l->data[0];
    for (int64_t i = 1; i < l->len; i++) if (l->data[i] > m) m = l->data[i];
    return m;
}
double zeng_rt_stat_range(size_t handle) { return zeng_rt_stat_max(handle) - zeng_rt_stat_min(handle); }
double zeng_rt_stat_percentile(size_t handle, double p) {
    if (handle == 0) return 0.0;
    const ZengList *l = (const ZengList *)handle;
    if (l->len == 0) return 0.0;
    double *copy = (double *)malloc((size_t)l->len * sizeof(double));
    if (!copy) return 0.0;
    memcpy(copy, l->data, (size_t)l->len * sizeof(double));
    qsort(copy, (size_t)l->len, sizeof(double), zeng_cmp_f64);
    double clamped = zeng_rt_math_clamp(p, 0.0, 100.0) / 100.0;
    double pos = clamped * (double)(l->len - 1);
    int64_t lo = (int64_t)floor(pos);
    int64_t hi = (int64_t)ceil(pos);
    double res = copy[lo] + (copy[hi] - copy[lo]) * (pos - (double)lo);
    free(copy);
    return res;
}

typedef double (*ZengMathFn)(double);
double zeng_rt_calc_diff(size_t fn_ptr, double x) {
    if (fn_ptr == 0) return NAN;
    ZengMathFn f = (ZengMathFn)fn_ptr;
    double h = 1e-6;
    return (f(x + h) - f(x - h)) / (2.0 * h);
}
double zeng_rt_calc_diff2(size_t fn_ptr, double x) {
    if (fn_ptr == 0) return NAN;
    ZengMathFn f = (ZengMathFn)fn_ptr;
    double h = 1e-4;
    return (f(x + h) - 2.0 * f(x) + f(x - h)) / (h * h);
}
double zeng_rt_calc_integrate(size_t fn_ptr, double a, double b) {
    if (fn_ptr == 0) return NAN;
    ZengMathFn f = (ZengMathFn)fn_ptr;
    int n = 1000;
    double h = (b - a) / (double)n;
    double sum = f(a) + f(b);
    for (int i = 1; i < n; i++) {
        double coef = (i % 2 == 0) ? 2.0 : 4.0;
        sum += coef * f(a + (double)i * h);
    }
    return sum * h / 3.0;
}
double zeng_rt_calc_root(size_t fn_ptr, double guess) {
    if (fn_ptr == 0) return NAN;
    ZengMathFn f = (ZengMathFn)fn_ptr;
    double x = guess;
    for (int i = 0; i < 64; i++) {
        double fx = f(x);
        if (fabs(fx) < 1e-12) return x;
        double dfx = zeng_rt_calc_diff(fn_ptr, x);
        if (fabs(dfx) < 1e-12) break;
        x -= fx / dfx;
    }
    return x;
}
double zeng_rt_calc_limit(size_t fn_ptr, double x) {
    if (fn_ptr == 0) return NAN;
    ZengMathFn f = (ZengMathFn)fn_ptr;
    double h = 1e-6;
    return 0.5 * (f(x + h) + f(x - h));
}

void zeng_rt_sys_sleep(double ms) {
#ifdef _WIN32
    if (ms > 0.0) Sleep((DWORD)ms);
#else
    (void)ms;
#endif
}
size_t zeng_rt_sys_env(size_t key_h) {
    if (key_h == 0) return zeng_rt_str_from_utf8(NULL, 0);
    const ZengStr *k = (const ZengStr *)key_h;
    const char *v = getenv(k->data);
    if (!v) return zeng_rt_str_from_utf8(NULL, 0);
    return zeng_rt_str_from_utf8((const uint8_t *)v, strlen(v));
}
size_t zeng_rt_sys_os(void) {
#ifdef _WIN32
    const char *s = "windows";
#elif __APPLE__
    const char *s = "macos";
#else
    const char *s = "linux";
#endif
    return zeng_rt_str_from_utf8((const uint8_t *)s, strlen(s));
}
size_t zeng_rt_sys_cwd(void) {
#ifdef _WIN32
    wchar_t buf[1024];
    DWORD len = GetCurrentDirectoryW(1024, buf);
    if (len == 0) return zeng_rt_str_from_utf8(NULL, 0);
    int ulen = WideCharToMultiByte(CP_UTF8, 0, buf, (int)len, NULL, 0, NULL, NULL);
    char *out = (char *)malloc((size_t)ulen + 1);
    if (!out) return zeng_rt_str_from_utf8(NULL, 0);
    WideCharToMultiByte(CP_UTF8, 0, buf, (int)len, out, ulen, NULL, NULL);
    size_t h = zeng_rt_str_from_utf8((const uint8_t *)out, (size_t)ulen);
    free(out);
    return h;
#else
    return zeng_rt_str_from_utf8(NULL, 0);
#endif
}
double zeng_rt_fs_exists(size_t path_h) {
    if (path_h == 0) return 0.0;
    const ZengStr *p = (const ZengStr *)path_h;
    FILE *fp = zeng_fopen_utf8(p->data, "rb");
    if (!fp) return 0.0;
    fclose(fp);
    return 1.0;
}
double zeng_rt_fs_delete(size_t path_h) {
    if (path_h == 0) return 0.0;
    const ZengStr *p = (const ZengStr *)path_h;
#ifdef _WIN32
    int wlen = MultiByteToWideChar(CP_UTF8, 0, p->data, -1, NULL, 0);
    wchar_t *wp = (wchar_t *)malloc((size_t)wlen * sizeof(wchar_t));
    if (!wp) return 0.0;
    MultiByteToWideChar(CP_UTF8, 0, p->data, -1, wp, wlen);
    int ok = DeleteFileW(wp);
    free(wp);
    return ok ? 1.0 : 0.0;
#else
    return (remove(p->data) == 0) ? 1.0 : 0.0;
#endif
}
double zeng_rt_fs_append_text(size_t path_h, size_t content_h) {
    if (path_h == 0) return 0.0;
    const ZengStr *p = (const ZengStr *)path_h;
    const char *c_data = (content_h == 0) ? "" : ((const ZengStr *)content_h)->data;
    size_t c_len = (content_h == 0) ? 0 : ((const ZengStr *)content_h)->len;
    FILE *fp = zeng_fopen_utf8(p->data, "ab");
    if (!fp) return 0.0;
    size_t w = (c_len == 0) ? 0 : fwrite(c_data, 1, c_len, fp);
    fclose(fp);
    return (w == c_len) ? 1.0 : 0.0;
}
double zeng_rt_fs_mkdir(size_t path_h) {
    if (path_h == 0) return 0.0;
#ifdef _WIN32
    const ZengStr *p = (const ZengStr *)path_h;
    int wlen = MultiByteToWideChar(CP_UTF8, 0, p->data, -1, NULL, 0);
    wchar_t *wp = (wchar_t *)malloc((size_t)wlen * sizeof(wchar_t));
    if (!wp) return 0.0;
    MultiByteToWideChar(CP_UTF8, 0, p->data, -1, wp, wlen);
    int ok = CreateDirectoryW(wp, NULL);
    free(wp);
    return (ok || GetLastError() == ERROR_ALREADY_EXISTS) ? 1.0 : 0.0;
#else
    (void)path_h; return 0.0;
#endif
}

/* ---- Stubs for JIT-only GUI/Game extensions (ext window / ext game.2d / ext game.3d) ---- */
double zeng_rt_win_get_num(size_t k) { (void)k; return 0.0; }
void zeng_rt_win_set_num(size_t k, double v) { (void)k; (void)v; }
size_t zeng_rt_win_get_text(size_t k) { (void)k; return zeng_rt_str_from_utf8(NULL, 0); }
void zeng_rt_win_set_text(size_t k, size_t v) { (void)k; (void)v; }
void zeng_rt_draw_clear(size_t c) { (void)c; }
void zeng_rt_draw_rect(double x, double y, double w, double h, size_t c) { (void)x;(void)y;(void)w;(void)h;(void)c; }
void zeng_rt_draw_rect_outline(double x, double y, double w, double h, size_t c) { (void)x;(void)y;(void)w;(void)h;(void)c; }
void zeng_rt_draw_circle(double x, double y, double r, size_t c) { (void)x;(void)y;(void)r;(void)c; }
void zeng_rt_draw_line(double x0, double y0, double x1, double y1, size_t c) { (void)x0;(void)y0;(void)x1;(void)y1;(void)c; }
void zeng_rt_draw_triangle(double x0, double y0, double x1, double y1, double x2, double y2, size_t c) { (void)x0;(void)y0;(void)x1;(void)y1;(void)x2;(void)y2;(void)c; }
double zeng_rt_hit_rect(double ax, double ay, double aw, double ah, double bx, double by, double bw, double bh) {
    return (ax < bx + bw && ax + aw > bx && ay < by + bh && ay + ah > by) ? 1.0 : 0.0;
}
double zeng_rt_hit_circle(double ax, double ay, double ar, double bx, double by, double br) {
    double dx = ax - bx, dy = ay - by;
    return (dx * dx + dy * dy <= (ar + br) * (ar + br)) ? 1.0 : 0.0;
}
double zeng_rt_key_down(size_t k) { (void)k; return 0.0; }
double zeng_rt_mouse_x(void) { return 0.0; }
double zeng_rt_mouse_y(void) { return 0.0; }
double zeng_rt_mouse_down(void) { return 0.0; }
void zeng_rt_camera_set(double x, double y, double z, double yaw, double pitch) { (void)x;(void)y;(void)z;(void)yaw;(void)pitch; }
void zeng_rt_draw3d_clear(size_t c) { (void)c; }
void zeng_rt_draw3d_grid(double s, double st, size_t c) { (void)s;(void)st;(void)c; }
void zeng_rt_draw3d_cube(double cx, double cy, double cz, double s, double ry, size_t c) { (void)cx;(void)cy;(void)cz;(void)s;(void)ry;(void)c; }
void zeng_rt_draw3d_pyramid(double cx, double cy, double cz, double s, double ry, size_t c) { (void)cx;(void)cy;(void)cz;(void)s;(void)ry;(void)c; }
void zeng_rt_draw3d_sphere(double cx, double cy, double cz, double r, size_t c) { (void)cx;(void)cy;(void)cz;(void)r;(void)c; }
void zeng_rt_draw3d_line(double x0, double y0, double z0, double x1, double y1, double z1, size_t c) { (void)x0;(void)y0;(void)z0;(void)x1;(void)y1;(void)z1;(void)c; }

/* ---- Conversion, JSON & Zscript HTTP/store stubs for native .exe linking ---- */
size_t zeng_rt_num_to_str(double v) {
    char buf[64];
    if (floor(v) == v && fabs(v) < 1e15) {
        snprintf(buf, sizeof(buf), "%.0f", v);
    } else {
        snprintf(buf, sizeof(buf), "%.6g", v);
    }
    return zeng_rt_str_from_utf8(buf, strlen(buf));
}
double zeng_rt_str_to_num(size_t h) {
    if (h == 0) return NAN;
    const ZengStr *s = (const ZengStr *)h;
    char *end = NULL;
    double v = strtod(s->data, &end);
    return (end == s->data) ? NAN : v;
}
size_t zeng_rt_json_quote(size_t h) {
    const char *src = (h == 0) ? "" : ((const ZengStr *)h)->data;
    size_t len = (h == 0) ? 0 : ((const ZengStr *)h)->len;
    char *buf = (char *)malloc(len * 2 + 3);
    if (!buf) return zeng_rt_str_from_utf8("\"\"", 2);
    size_t o = 0;
    buf[o++] = '"';
    for (size_t i = 0; i < len; i++) {
        char c = src[i];
        if (c == '"' || c == '\\') { buf[o++] = '\\'; buf[o++] = c; }
        else if (c == '\n') { buf[o++] = '\\'; buf[o++] = 'n'; }
        else if (c == '\r') { buf[o++] = '\\'; buf[o++] = 'r'; }
        else if (c == '\t') { buf[o++] = '\\'; buf[o++] = 't'; }
        else buf[o++] = c;
    }
    buf[o++] = '"';
    size_t res = zeng_rt_str_from_utf8(buf, o);
    free(buf);
    return res;
}
void zeng_rt_http_set_cors(double e) { (void)e; }
void zeng_rt_http_add_static(size_t p, size_t d) { (void)p; (void)d; }
void zeng_rt_http_add_before(size_t fn) { (void)fn; }
size_t zeng_rt_req_method(void) { return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_req_path(void) { return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_req_body(void) { return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_req_param(size_t k) { (void)k; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_req_query(size_t k) { (void)k; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_req_query_or(size_t k, size_t d) { (void)k; return d ? d : zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_req_header(size_t k) { (void)k; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_req_cookie(size_t k) { (void)k; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_req_json(size_t k) { (void)k; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_req_json_or(size_t k, size_t d) { (void)k; return d ? d : zeng_rt_str_from_utf8("", 0); }
double zeng_rt_res_status(double c) { return c; }
double zeng_rt_res_header(size_t k, size_t v) { (void)k; (void)v; return 1.0; }
double zeng_rt_res_cookie(size_t k, size_t v) { (void)k; (void)v; return 1.0; }
size_t zeng_rt_res_ok(size_t b) { return b; }
size_t zeng_rt_res_html(size_t b) { return b; }
size_t zeng_rt_res_json(size_t b) { return b; }
size_t zeng_rt_res_file(size_t p) { (void)p; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_res_redirect(size_t u) { (void)u; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_res_error(double c, size_t m) { (void)c; (void)m; return zeng_rt_str_from_utf8("", 0); }
void zeng_rt_store_reset(void) {}
double zeng_rt_store_set(size_t k, size_t v) { (void)k; (void)v; return 1.0; }
size_t zeng_rt_store_get(size_t k) { (void)k; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_store_get_or(size_t k, size_t d) { (void)k; return d ? d : zeng_rt_str_from_utf8("", 0); }
double zeng_rt_store_has(size_t k) { (void)k; return 0.0; }
double zeng_rt_store_del(size_t k) { (void)k; return 0.0; }
double zeng_rt_store_inc(size_t k) { (void)k; return 0.0; }
double zeng_rt_store_dec(size_t k) { (void)k; return 0.0; }
double zeng_rt_store_push(size_t l, size_t v) { (void)l; (void)v; return 0.0; }
size_t zeng_rt_store_all_json(size_t l) { (void)l; return zeng_rt_str_from_utf8("[]", 2); }
double zeng_rt_store_count(size_t l) { (void)l; return 0.0; }
double zeng_rt_store_remove_at(size_t l, double i) { (void)l; (void)i; return -1.0; }
double zeng_rt_store_clear(size_t l) { (void)l; return 0.0; }
double zeng_rt_store_save(size_t p) { (void)p; return 0.0; }
double zeng_rt_store_load(size_t p) { (void)p; return 0.0; }

/* ---- v0.10.0 JS-parity stubs for native .exe linking ---- */
void zeng_rt_throw(size_t m) { (void)m; }
signed char zeng_rt_has_err(void) { return 0; }
size_t zeng_rt_take_err(void) { return zeng_rt_str_from_utf8("", 0); }
void zeng_rt_clear_err(void) {}
size_t zeng_rt_typeof_str(size_t k) { return k ? k : zeng_rt_str_from_utf8("any", 3); }
void zeng_rt_timer_spawn(double rep, double ms, size_t fn) { (void)rep; (void)ms; (void)fn; }
size_t zeng_rt_req_form(size_t k) { (void)k; return zeng_rt_str_from_utf8("", 0); }
double zeng_rt_math_cbrt(double x) { return cbrt(x); }
double zeng_rt_math_hypot(double x, double y) { return hypot(x, y); }
double zeng_rt_math_sinh(double x) { return sinh(x); }
double zeng_rt_math_cosh(double x) { return cosh(x); }
double zeng_rt_math_tanh(double x) { return tanh(x); }
double zeng_rt_math_trunc(double x) { return trunc(x); }
size_t zeng_rt_str_slice(size_t h, double a, double b) { (void)a; (void)b; return h ? h : zeng_rt_str_from_utf8("", 0); }
double zeng_rt_str_index_of(size_t h, size_t s) { (void)h; (void)s; return -1.0; }
double zeng_rt_str_last_index_of(size_t h, size_t s) { (void)h; (void)s; return -1.0; }
size_t zeng_rt_str_repeat(size_t h, double n) { (void)n; return h ? h : zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_str_pad_start(size_t h, double n, size_t f) { (void)n; (void)f; return h ? h : zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_str_pad_end(size_t h, double n, size_t f) { (void)n; (void)f; return h ? h : zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_str_char_at(size_t h, double i) { (void)h; (void)i; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_str_replace_all(size_t h, size_t o, size_t n) { return zeng_rt_str_replace(h, o, n); }
size_t zeng_rt_str_split(size_t h, size_t s) { (void)h; (void)s; return 0; }
double zeng_rt_list_sort(size_t h) { return zeng_rt_list_len(h); }
double zeng_rt_list_reverse(size_t h) { return zeng_rt_list_len(h); }
size_t zeng_rt_list_slice(size_t h, double a, double b) { (void)a; (void)b; return h ? h : zeng_rt_list_new(); }
double zeng_rt_list_index_of(size_t h, double v) { (void)h; (void)v; return -1.0; }
double zeng_rt_list_shift(size_t h) { (void)h; return NAN; }
double zeng_rt_list_unshift(size_t h, double v) { zeng_rt_list_add(h, v); return zeng_rt_list_len(h); }
double zeng_rt_list_first(size_t h) { return zeng_rt_list_get(h, 0); }
double zeng_rt_list_last(size_t h) { double n = zeng_rt_list_len(h); return n > 0 ? zeng_rt_list_get(h, n - 1) : NAN; }
size_t zeng_rt_list_join(size_t h, size_t s) { (void)h; (void)s; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_list_map(size_t h, size_t f) { (void)h; (void)f; return zeng_rt_list_new(); }
size_t zeng_rt_list_filter(size_t h, size_t f) { (void)h; (void)f; return zeng_rt_list_new(); }
double zeng_rt_list_reduce(size_t h, size_t f, double init) { (void)h; (void)f; return init; }
double zeng_rt_list_find(size_t h, size_t f) { (void)h; (void)f; return NAN; }
double zeng_rt_list_some(size_t h, size_t f) { (void)h; (void)f; return 0.0; }
double zeng_rt_list_every(size_t h, size_t f) { (void)h; (void)f; return 1.0; }
size_t zeng_rt_slist_new(void) { return 0; }
void zeng_rt_slist_add(size_t h, size_t v) { (void)h; (void)v; }
size_t zeng_rt_slist_pop(size_t h) { (void)h; return zeng_rt_str_from_utf8("", 0); }
double zeng_rt_slist_len(size_t h) { (void)h; return 0.0; }
size_t zeng_rt_slist_get(size_t h, double i) { (void)h; (void)i; return zeng_rt_str_from_utf8("", 0); }
void zeng_rt_slist_set(size_t h, double i, size_t v) { (void)h; (void)i; (void)v; }
double zeng_rt_slist_contains(size_t h, size_t v) { (void)h; (void)v; return 0.0; }
double zeng_rt_slist_index_of(size_t h, size_t v) { (void)h; (void)v; return -1.0; }
double zeng_rt_slist_reverse(size_t h) { (void)h; return 0.0; }
double zeng_rt_slist_sort(size_t h) { (void)h; return 0.0; }
size_t zeng_rt_slist_join(size_t h, size_t s) { (void)h; (void)s; return zeng_rt_str_from_utf8("", 0); }
void zeng_rt_slist_clear(size_t h) { (void)h; }
void zeng_rt_slist_free(size_t h) { (void)h; }
void zeng_rt_map_clear(size_t h) { (void)h; }
double zeng_rt_regex_test(size_t p, size_t t) { (void)p; (void)t; return 0.0; }
size_t zeng_rt_regex_find(size_t p, size_t t) { (void)p; (void)t; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_regex_replace(size_t p, size_t t, size_t r) { (void)p; (void)r; return t ? t : zeng_rt_str_from_utf8("", 0); }
double zeng_rt_regex_count(size_t p, size_t t) { (void)p; (void)t; return 0.0; }
size_t zeng_rt_crypto_uuid(void) { return zeng_rt_str_from_utf8("00000000-0000-4000-8000-000000000000", 36); }
size_t zeng_rt_crypto_sha256(size_t h) { (void)h; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_crypto_hmac(size_t k, size_t m) { (void)k; (void)m; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_crypto_token(double n) { (void)n; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_crypto_b64_enc(size_t h) { (void)h; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_crypto_b64_dec(size_t h) { (void)h; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_auth_sign(size_t p, size_t s) { (void)p; (void)s; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_auth_verify(size_t t, size_t s) { (void)t; (void)s; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_auth_hash_pw(size_t p) { (void)p; return zeng_rt_str_from_utf8("", 0); }
double zeng_rt_auth_verify_pw(size_t p, size_t s) { (void)p; (void)s; return 0.0; }
size_t zeng_rt_http_client_req(size_t m, size_t u, size_t b) { (void)m; (void)u; (void)b; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_json_get(size_t j, size_t p) { (void)j; (void)p; return zeng_rt_str_from_utf8("", 0); }
double zeng_rt_json_has(size_t j, size_t p) { (void)j; (void)p; return 0.0; }
double zeng_rt_json_valid(size_t j) { (void)j; return 0.0; }
size_t zeng_rt_json_pretty(size_t j) { return j ? j : zeng_rt_str_from_utf8("", 0); }
double zeng_rt_time_ms(void) { return zeng_rt_time_now() * 1000.0; }
size_t zeng_rt_time_iso(void) { return zeng_rt_str_from_utf8("", 0); }
double zeng_rt_time_year(void) { return 2026.0; }
double zeng_rt_time_month(void) { return 1.0; }
double zeng_rt_time_day(void) { return 1.0; }
double zeng_rt_time_hour(void) { return 0.0; }
double zeng_rt_time_minute(void) { return 0.0; }
double zeng_rt_time_second(void) { return 0.0; }
size_t zeng_rt_time_format(size_t f) { return f ? f : zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_url_encode(size_t h) { return h ? h : zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_url_decode(size_t h) { return h ? h : zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_path_join(size_t a, size_t b) { (void)a; return b ? b : zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_path_ext(size_t h) { (void)h; return zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_path_name(size_t h) { return h ? h : zeng_rt_str_from_utf8("", 0); }
size_t zeng_rt_path_dir(size_t h) { (void)h; return zeng_rt_str_from_utf8("", 0); }
double zeng_rt_log_info(size_t m) { zeng_rt_print_str_handle(m); zeng_rt_println(); return 1.0; }
double zeng_rt_log_warn(size_t m) { zeng_rt_print_str_handle(m); zeng_rt_println(); return 1.0; }
double zeng_rt_log_error(size_t m) { zeng_rt_print_str_handle(m); zeng_rt_println(); return 1.0; }

/* ---- v0.11.0 Math, Stat, Calc, Vec, Sys, FS + Window/Game stubs ---- */
static double zeng_erf_approx(double x) {
    double sign = (x < 0.0) ? -1.0 : 1.0;
    double ax = fabs(x);
    double t = 1.0 / (1.0 + 0.3275911 * ax);
    double y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-ax * ax);
    return sign * y;
}

double zeng_rt_math_norm_pdf(double x, double mu, double sigma) {
    if (sigma <= 0.0) return 0.0;
    double z = (x - mu) / sigma;
    return exp(-0.5 * z * z) / (sigma * sqrt(2.0 * 3.14159265358979323846));
}

double zeng_rt_math_norm_cdf(double x, double mu, double sigma) {
    if (sigma <= 0.0) return (x >= mu) ? 1.0 : 0.0;
    return 0.5 * (1.0 + zeng_erf_approx((x - mu) / (sigma * sqrt(2.0))));
}

double zeng_rt_stat_cov(size_t xh, size_t yh) {
    if (!xh || !yh) return 0.0;
    const ZengList *xs = (const ZengList *)xh;
    const ZengList *ys = (const ZengList *)yh;
    int64_t n = (xs->len < ys->len) ? xs->len : ys->len;
    if (n <= 0) return 0.0;
    double mx = 0.0, my = 0.0, sum = 0.0;
    for (int64_t i = 0; i < n; i++) { mx += xs->data[i]; my += ys->data[i]; }
    mx /= (double)n; my /= (double)n;
    for (int64_t i = 0; i < n; i++) sum += (xs->data[i] - mx) * (ys->data[i] - my);
    return sum / (double)n;
}

double zeng_rt_stat_corr(size_t xh, size_t yh) {
    if (!xh || !yh) return 0.0;
    const ZengList *xs = (const ZengList *)xh;
    const ZengList *ys = (const ZengList *)yh;
    int64_t n = (xs->len < ys->len) ? xs->len : ys->len;
    if (n <= 0) return 0.0;
    double mx = 0.0, my = 0.0, num = 0.0, dx2 = 0.0, dy2 = 0.0;
    for (int64_t i = 0; i < n; i++) { mx += xs->data[i]; my += ys->data[i]; }
    mx /= (double)n; my /= (double)n;
    for (int64_t i = 0; i < n; i++) {
        double dx = xs->data[i] - mx;
        double dy = ys->data[i] - my;
        num += dx * dy; dx2 += dx * dx; dy2 += dy * dy;
    }
    double den = sqrt(dx2 * dy2);
    return (den <= 1e-15) ? 0.0 : (num / den);
}

double zeng_rt_stat_linreg_slope(size_t xh, size_t yh) {
    if (!xh || !yh) return 0.0;
    const ZengList *xs = (const ZengList *)xh;
    const ZengList *ys = (const ZengList *)yh;
    int64_t n = (xs->len < ys->len) ? xs->len : ys->len;
    if (n <= 0) return 0.0;
    double mx = 0.0, my = 0.0, num = 0.0, den = 0.0;
    for (int64_t i = 0; i < n; i++) { mx += xs->data[i]; my += ys->data[i]; }
    mx /= (double)n; my /= (double)n;
    for (int64_t i = 0; i < n; i++) {
        double dx = xs->data[i] - mx;
        num += dx * (ys->data[i] - my);
        den += dx * dx;
    }
    return (fabs(den) <= 1e-15) ? 0.0 : (num / den);
}

double zeng_rt_stat_linreg_intercept(size_t xh, size_t yh) {
    if (!xh || !yh) return 0.0;
    const ZengList *xs = (const ZengList *)xh;
    const ZengList *ys = (const ZengList *)yh;
    int64_t n = (xs->len < ys->len) ? xs->len : ys->len;
    if (n <= 0) return 0.0;
    double mx = 0.0, my = 0.0;
    for (int64_t i = 0; i < n; i++) { mx += xs->data[i]; my += ys->data[i]; }
    mx /= (double)n; my /= (double)n;
    return my - zeng_rt_stat_linreg_slope(xh, yh) * mx;
}

double zeng_rt_stat_zscore(size_t xh, double val) {
    if (!xh) return 0.0;
    const ZengList *xs = (const ZengList *)xh;
    if (xs->len <= 0) return 0.0;
    double m = 0.0, v = 0.0;
    for (int64_t i = 0; i < xs->len; i++) m += xs->data[i];
    m /= (double)xs->len;
    for (int64_t i = 0; i < xs->len; i++) { double d = xs->data[i] - m; v += d * d; }
    double s = sqrt(v / (double)xs->len);
    return (s <= 1e-15) ? 0.0 : ((val - m) / s);
}

double zeng_rt_stat_rms(size_t xh) {
    if (!xh) return 0.0;
    const ZengList *xs = (const ZengList *)xh;
    if (xs->len <= 0) return 0.0;
    double s2 = 0.0;
    for (int64_t i = 0; i < xs->len; i++) s2 += xs->data[i] * xs->data[i];
    return sqrt(s2 / (double)xs->len);
}

double zeng_rt_calc_simpson(size_t fn_ptr, double a, double b, double n) {
    if (!fn_ptr) return 0.0;
    double (*f)(double) = (double (*)(double))fn_ptr;
    int64_t steps = (n <= 0.0) ? 100 : (int64_t)llround(n);
    if (steps < 2) steps = 2;
    if (steps % 2 != 0) steps++;
    double h = (b - a) / (double)steps;
    double sum = f(a) + f(b);
    for (int64_t i = 1; i < steps; i++) {
        double x = a + (double)i * h;
        sum += ((i % 2 == 0) ? 2.0 : 4.0) * f(x);
    }
    return sum * h / 3.0;
}

double zeng_rt_calc_bisect(size_t fn_ptr, double a, double b) {
    if (!fn_ptr) return NAN;
    double (*f)(double) = (double (*)(double))fn_ptr;
    double lo = a, hi = b;
    double flo = f(lo), fhi = f(hi);
    if (fabs(flo) <= 1e-12) return lo;
    if (fabs(fhi) <= 1e-12) return hi;
    for (int i = 0; i < 80; i++) {
        double mid = 0.5 * (lo + hi);
        double fmid = f(mid);
        if (fabs(fmid) <= 1e-12 || fabs(hi - lo) <= 1e-12) return mid;
        if ((flo < 0.0 && fmid < 0.0) || (flo > 0.0 && fmid > 0.0)) {
            lo = mid; flo = fmid;
        } else {
            hi = mid;
        }
    }
    return 0.5 * (lo + hi);
}

double zeng_rt_vec_len2(double x, double y) { return sqrt(x * x + y * y); }
double zeng_rt_vec_len3(double x, double y, double z) { return sqrt(x * x + y * y + z * z); }
double zeng_rt_vec_dot2(double x1, double y1, double x2, double y2) { return x1 * x2 + y1 * y2; }
double zeng_rt_vec_dot3(double x1, double y1, double z1, double x2, double y2, double z2) { return x1 * x2 + y1 * y2 + z1 * z2; }
double zeng_rt_vec_dist2(double x1, double y1, double x2, double y2) { double dx = x2 - x1, dy = y2 - y1; return sqrt(dx * dx + dy * dy); }
double zeng_rt_vec_dist3(double x1, double y1, double z1, double x2, double y2, double z2) { double dx = x2 - x1, dy = y2 - y1, dz = z2 - z1; return sqrt(dx * dx + dy * dy + dz * dz); }
double zeng_rt_vec_angle2(double x, double y) { return atan2(y, x); }

size_t zeng_rt_sys_exec(size_t cmd_h) {
    if (!cmd_h) return zeng_rt_str_from_utf8("", 0);
    const ZengStr *cs = (const ZengStr *)cmd_h;
    if (!cs || !cs->data || cs->len == 0) return zeng_rt_str_from_utf8("", 0);
    char *cmd = (char *)malloc(cs->len + 1);
    if (!cmd) return zeng_rt_str_from_utf8("", 0);
    memcpy(cmd, cs->data, cs->len);
    cmd[cs->len] = '\0';
    FILE *fp = popen(cmd, "r");
    free(cmd);
    if (!fp) return zeng_rt_str_from_utf8("", 0);
    size_t cap = 256, len = 0;
    char *buf = (char *)malloc(cap);
    if (!buf) { pclose(fp); return zeng_rt_str_from_utf8("", 0); }
    int ch;
    while ((ch = fgetc(fp)) != EOF) {
        if (len + 1 >= cap) {
            cap *= 2;
            char *nb = (char *)realloc(buf, cap);
            if (!nb) break;
            buf = nb;
        }
        buf[len++] = (char)ch;
    }
    pclose(fp);
    while (len > 0 && (buf[len - 1] == '\n' || buf[len - 1] == '\r')) len--;
    size_t out = zeng_rt_str_from_utf8((const uint8_t *)buf, len);
    free(buf);
    return out;
}

size_t zeng_rt_fs_list_dir(size_t dir_h) { (void)dir_h; return 0; }

/* v0.11.0 window & game stubs for native .exe linking */
void zeng_rt_win_set_bool(size_t k, double v) { (void)k; (void)v; }
double zeng_rt_win_get_bool(size_t k) { (void)k; return 0.0; }
void zeng_rt_win_list_push(size_t k, double v) { (void)k; (void)v; }
void zeng_rt_win_list_clear(size_t k) { (void)k; }
double zeng_rt_win_list_len(size_t k) { (void)k; return 0.0; }
void zeng_rt_draw_text(double x, double y, size_t t, double s, size_t c) { (void)x; (void)y; (void)t; (void)s; (void)c; }
void zeng_rt_draw_circle_outline(double x, double y, double r, size_t c) { (void)x; (void)y; (void)r; (void)c; }
void zeng_rt_draw_round_rect(double x, double y, double w, double h, double r, size_t c) { (void)x; (void)y; (void)w; (void)h; (void)r; (void)c; }
void zeng_rt_draw_ellipse(double x, double y, double rx, double ry, size_t c) { (void)x; (void)y; (void)rx; (void)ry; (void)c; }
void zeng_rt_draw_pixel(double x, double y, size_t c) { (void)x; (void)y; (void)c; }
double zeng_rt_key_pressed(size_t k) { (void)k; return 0.0; }
double zeng_rt_key_released(size_t k) { (void)k; return 0.0; }
double zeng_rt_mouse_clicked(void) { return 0.0; }
double zeng_rt_mouse_right_down(void) { return 0.0; }
double zeng_rt_hit_point_rect(double px, double py, double x, double y, double w, double h) { (void)px; (void)py; (void)x; (void)y; (void)w; (void)h; return 0.0; }
double zeng_rt_hit_point_circle(double px, double py, double cx, double cy, double r) { (void)px; (void)py; (void)cx; (void)cy; (void)r; return 0.0; }
double zeng_rt_stage_width(void) { return 0.0; }
double zeng_rt_stage_height(void) { return 0.0; }
double zeng_rt_stage_fps(void) { return 60.0; }
double zeng_rt_stage_time(void) { return 0.0; }
void zeng_rt_draw3d_box(double cx, double cy, double cz, double w, double h, double d, double rx, double ry, double rz, size_t c) { (void)cx; (void)cy; (void)cz; (void)w; (void)h; (void)d; (void)rx; (void)ry; (void)rz; (void)c; }
void zeng_rt_draw3d_cylinder(double cx, double cy, double cz, double r, double h, size_t c) { (void)cx; (void)cy; (void)cz; (void)r; (void)h; (void)c; }
void zeng_rt_draw3d_cone(double cx, double cy, double cz, double r, double h, size_t c) { (void)cx; (void)cy; (void)cz; (void)r; (void)h; (void)c; }
void zeng_rt_draw3d_plane(double cx, double cy, double cz, double w, double d, size_t c) { (void)cx; (void)cy; (void)cz; (void)w; (void)d; (void)c; }
void zeng_rt_camera_look_at(double x, double y, double z, double tx, double ty, double tz) { (void)x; (void)y; (void)z; (void)tx; (void)ty; (void)tz; }
void zeng_rt_camera_fov(double deg) { (void)deg; }
void zeng_rt_light_set(double dx, double dy, double dz, double amb) { (void)dx; (void)dy; (void)dz; (void)amb; }
double zeng_rt_hit3d_box(double ax, double ay, double az, double aw, double ah, double ad, double bx, double by, double bz, double bw, double bh, double bd) { (void)ax; (void)ay; (void)az; (void)aw; (void)ah; (void)ad; (void)bx; (void)by; (void)bz; (void)bw; (void)bh; (void)bd; return 0.0; }
double zeng_rt_hit3d_sphere(double ax, double ay, double az, double ar, double bx, double by, double bz, double br) { (void)ax; (void)ay; (void)az; (void)ar; (void)bx; (void)by; (void)bz; (void)br; return 0.0; }

/* v0.12.0 2D <-> 3D fusion stubs */
double zeng_rt_camera_project_x(double x, double y, double z) { (void)x; (void)y; (void)z; return -10000.0; }
double zeng_rt_camera_project_y(double x, double y, double z) { (void)x; (void)y; (void)z; return -10000.0; }
double zeng_rt_camera_project_visible(double x, double y, double z) { (void)x; (void)y; (void)z; return 0.0; }
void zeng_rt_draw_billboard(double x, double y, double z, double s, size_t c) { (void)x; (void)y; (void)z; (void)s; (void)c; }
void zeng_rt_draw_label3d(double x, double y, double z, size_t t, double s, size_t c) { (void)x; (void)y; (void)z; (void)t; (void)s; (void)c; }

/* M1 unified AOT/JIT entrypoints (stubs for gcc fallback) */
void zeng_rt_win_reset(void) {}
void zeng_rt_win_clear_cbs(void) {}
void zeng_rt_win_register_cb(uint64_t id, size_t fn) { (void)id; (void)fn; }
int32_t zeng_rt_win_launch_spec(const uint8_t *p, size_t len) { (void)p; (void)len; return 0; }
int32_t zeng_rt_game_run(size_t t, double w, double h, size_t s, size_t u, size_t d) { (void)t; (void)w; (void)h; (void)s; (void)u; (void)d; return 0; }

/* M2 stubs for gcc fallback */
size_t zeng_rt_struct_get_ptr(size_t h, int64_t i) { (void)h; (void)i; return 0; }
void zeng_rt_struct_set_ptr(size_t h, int64_t i, size_t v) { (void)h; (void)i; (void)v; }
size_t zeng_rt_plist_new(void) { return 0; }
void zeng_rt_plist_add(size_t h, size_t v) { (void)h; (void)v; }
size_t zeng_rt_plist_get(size_t h, double i) { (void)h; (void)i; return 0; }
void zeng_rt_plist_set(size_t h, double i, size_t v) { (void)h; (void)i; (void)v; }
size_t zeng_rt_plist_pop(size_t h) { (void)h; return 0; }
double zeng_rt_plist_len(size_t h) { (void)h; return 0.0; }
void zeng_rt_plist_clear(size_t h) { (void)h; }
void zeng_rt_plist_free(size_t h) { (void)h; }
size_t zeng_rt_pmap_new(void) { return 0; }
void zeng_rt_pmap_set(size_t h, size_t k, size_t v) { (void)h; (void)k; (void)v; }
size_t zeng_rt_pmap_get(size_t h, size_t k) { (void)h; (void)k; return 0; }
double zeng_rt_pmap_has(size_t h, size_t k) { (void)h; (void)k; return 0.0; }
void zeng_rt_pmap_remove(size_t h, size_t k) { (void)h; (void)k; }
double zeng_rt_pmap_len(size_t h) { (void)h; return 0.0; }
void zeng_rt_pmap_clear(size_t h) { (void)h; }
size_t zeng_rt_pmap_keys(size_t h) { (void)h; return 0; }
void zeng_rt_pmap_free(size_t h) { (void)h; }
size_t zeng_rt_map_keys(size_t h) { (void)h; return 0; }
size_t zeng_rt_enum_new(int64_t t, int64_t n) { (void)t; (void)n; return 0; }
int64_t zeng_rt_enum_tag(size_t h) { (void)h; return -1; }
void zeng_rt_enum_set_f64(size_t h, int64_t i, double v) { (void)h; (void)i; (void)v; }
double zeng_rt_enum_get_f64(size_t h, int64_t i) { (void)h; (void)i; return 0.0; }
void zeng_rt_enum_set_ptr(size_t h, int64_t i, size_t v) { (void)h; (void)i; (void)v; }
size_t zeng_rt_enum_get_ptr(size_t h, int64_t i) { (void)h; (void)i; return 0; }
void zeng_rt_enum_free(size_t h) { (void)h; }
size_t zeng_rt_closure_new(size_t fp, int64_t n) { (void)fp; (void)n; return 0; }
size_t zeng_rt_closure_fn(size_t h) { (void)h; return 0; }
void zeng_rt_closure_env_set_f64(size_t h, int64_t i, double v) { (void)h; (void)i; (void)v; }
double zeng_rt_closure_env_get_f64(size_t h, int64_t i) { (void)h; (void)i; return 0.0; }
void zeng_rt_closure_env_set_ptr(size_t h, int64_t i, size_t v) { (void)h; (void)i; (void)v; }
size_t zeng_rt_closure_env_get_ptr(size_t h, int64_t i) { (void)h; (void)i; return 0; }
void zeng_rt_closure_free(size_t h) { (void)h; }
size_t zeng_rt_list_map_cl(size_t h, size_t c) { (void)h; (void)c; return 0; }
size_t zeng_rt_list_filter_cl(size_t h, size_t c) { (void)h; (void)c; return 0; }
double zeng_rt_list_reduce_cl(size_t h, size_t c, double init) { (void)h; (void)c; return init; }
double zeng_rt_list_find_cl(size_t h, size_t c) { (void)h; (void)c; return NAN; }
double zeng_rt_list_some_cl(size_t h, size_t c) { (void)h; (void)c; return 0.0; }
double zeng_rt_list_every_cl(size_t h, size_t c) { (void)h; (void)c; return 1.0; }
double zeng_rt_null_f64(void) { return NAN; }
signed char zeng_rt_is_null_f64(double v) { return isnan(v) ? 1 : 0; }

/* M3 ARC & Stack Trace stubs for gcc fallback */
void zeng_rt_arc_retain(size_t h) { (void)h; }
void zeng_rt_arc_release(size_t h) { (void)h; }
size_t zeng_rt_weak_new(size_t t) { return t; }
size_t zeng_rt_weak_upgrade(size_t w) { return w; }
void zeng_rt_weak_free(size_t w) { (void)w; }
double zeng_rt_arc_strong_count(size_t h) { (void)h; return 0.0; }
double zeng_rt_arc_weak_count(size_t h) { (void)h; return 0.0; }
double zeng_rt_arc_live_count(void) { return 0.0; }
void zeng_rt_trace_push(const uint8_t *f, size_t fl, const uint8_t *fi, size_t fil, int64_t l, int64_t c) { (void)f; (void)fl; (void)fi; (void)fil; (void)l; (void)c; }
void zeng_rt_trace_set_loc(int64_t l, int64_t c) { (void)l; (void)c; }
void zeng_rt_trace_pop(void) {}
void zeng_rt_trace_clear(void) {}
size_t zeng_rt_trace_format(void) { return 0; }
void zeng_rt_runtime_error(const uint8_t *m, size_t ml) { (void)m; (void)ml; }
void zeng_rt_runtime_error_h(size_t h) { (void)h; }
double zeng_rt_checked_div(double a, double b) { return b == 0.0 ? 0.0 : a / b; }
double zeng_rt_checked_mod(double a, double b) { return b == 0.0 ? 0.0 : fmod(a, b); }
size_t zeng_rt_check_non_null(size_t h, const uint8_t *f, size_t fl) { (void)f; (void)fl; return h; }
int32_t zeng_rt_check_uncaught_at_exit(void) { return 0; }

/* M5 Concurrency & Production Stdlib stubs for gcc fallback */
size_t zeng_rt_task_spawn_f64(size_t c) { (void)c; return 0; }
size_t zeng_rt_task_spawn_ptr(size_t c) { (void)c; return 0; }
double zeng_rt_task_await_f64(size_t t) { (void)t; return 0.0; }
size_t zeng_rt_task_await_ptr(size_t t) { (void)t; return 0; }
size_t zeng_rt_chan_new(void) { return 0; }
void zeng_rt_chan_send_f64(size_t c, double v) { (void)c; (void)v; }
void zeng_rt_chan_send_ptr(size_t c, size_t v) { (void)c; (void)v; }
double zeng_rt_chan_recv_f64(size_t c) { (void)c; return 0.0; }
size_t zeng_rt_chan_recv_ptr(size_t c) { (void)c; return 0; }
double zeng_rt_chan_try_recv_f64(size_t c) { (void)c; return NAN; }
size_t zeng_rt_chan_try_recv_ptr(size_t c) { (void)c; return 0; }
void zeng_rt_chan_close(size_t c) { (void)c; }
void zeng_rt_chan_free(size_t c) { (void)c; }
size_t zeng_rt_mutex_new_f64(double v) { (void)v; return 0; }
size_t zeng_rt_mutex_new_ptr(size_t v) { (void)v; return 0; }
double zeng_rt_mutex_get_f64(size_t m) { (void)m; return 0.0; }
size_t zeng_rt_mutex_get_ptr(size_t m) { (void)m; return 0; }
void zeng_rt_mutex_set_f64(size_t m, double v) { (void)m; (void)v; }
void zeng_rt_mutex_set_ptr(size_t m, size_t v) { (void)m; (void)v; }
double zeng_rt_mutex_update_f64(size_t m, size_t c) { (void)m; (void)c; return 0.0; }
void zeng_rt_mutex_free(size_t m) { (void)m; }
size_t zeng_rt_http_request(size_t m, size_t u, size_t b, size_t h) { (void)m; (void)u; (void)b; (void)h; return 0; }
double zeng_rt_http_last_status(void) { return 0.0; }
size_t zeng_rt_ws_connect(size_t u) { (void)u; return 0; }
double zeng_rt_ws_send(size_t h, size_t m) { (void)h; (void)m; return 0.0; }
size_t zeng_rt_ws_recv(size_t h) { (void)h; return 0; }
void zeng_rt_ws_close(size_t h) { (void)h; }
double zeng_rt_ws_start_echo_server(double p) { (void)p; return 0.0; }
size_t zeng_rt_db_open(size_t p) { (void)p; return 0; }
double zeng_rt_db_exec(size_t h, size_t s) { (void)h; (void)s; return -1.0; }
double zeng_rt_db_exec_params(size_t h, size_t s, size_t p) { (void)h; (void)s; (void)p; return -1.0; }
size_t zeng_rt_db_query_json(size_t h, size_t s) { (void)h; (void)s; return 0; }
size_t zeng_rt_db_query_params_json(size_t h, size_t s, size_t p) { (void)h; (void)s; (void)p; return 0; }
size_t zeng_rt_db_query_scalar(size_t h, size_t s) { (void)h; (void)s; return 0; }
double zeng_rt_db_query_num(size_t h, size_t s) { (void)h; (void)s; return 0.0; }
double zeng_rt_db_begin(size_t h) { (void)h; return 0.0; }
double zeng_rt_db_commit(size_t h) { (void)h; return 0.0; }
double zeng_rt_db_rollback(size_t h) { (void)h; return 0.0; }
void zeng_rt_db_close(size_t h) { (void)h; }
size_t zeng_rt_bytes_new(void) { return 0; }
size_t zeng_rt_bytes_from_text(size_t s) { (void)s; return 0; }
size_t zeng_rt_bytes_to_text(size_t h) { (void)h; return 0; }
size_t zeng_rt_bytes_to_hex(size_t h) { (void)h; return 0; }
size_t zeng_rt_bytes_from_hex(size_t s) { (void)s; return 0; }
size_t zeng_rt_bytes_read_file(size_t p) { (void)p; return 0; }
double zeng_rt_bytes_write_file(size_t p, size_t h) { (void)p; (void)h; return 0.0; }
double zeng_rt_bytes_len(size_t h) { (void)h; return 0.0; }
double zeng_rt_bytes_get(size_t h, double i) { (void)h; (void)i; return 0.0; }
void zeng_rt_bytes_set(size_t h, double i, double v) { (void)h; (void)i; (void)v; }
void zeng_rt_bytes_push(size_t h, double v) { (void)h; (void)v; }
size_t zeng_rt_bytes_concat(size_t a, size_t b) { (void)a; (void)b; return 0; }
size_t zeng_rt_bytes_slice(size_t h, double s, double e) { (void)h; (void)s; (void)e; return 0; }
void zeng_rt_bytes_free(size_t h) { (void)h; }
size_t zeng_rt_fs_open_read(size_t p) { (void)p; return 0; }
size_t zeng_rt_fs_open_write(size_t p) { (void)p; return 0; }
size_t zeng_rt_fs_read_chunk(size_t h, double n) { (void)h; (void)n; return 0; }
double zeng_rt_fs_write_chunk(size_t h, size_t b) { (void)h; (void)b; return 0.0; }
void zeng_rt_fs_close(size_t h) { (void)h; }
size_t zeng_rt_csv_parse_json(size_t s) { (void)s; return 0; }
double zeng_rt_csv_row_count(size_t s) { (void)s; return 0.0; }
size_t zeng_rt_csv_read_file_json(size_t p) { (void)p; return 0; }
size_t zeng_rt_toml_get(size_t s, size_t k) { (void)s; (void)k; return 0; }
size_t zeng_rt_toml_to_json(size_t s) { (void)s; return 0; }
double zeng_rt_zip_create(size_t p) { (void)p; return 0.0; }
double zeng_rt_zip_add_text(size_t z, size_t e, size_t c) { (void)z; (void)e; (void)c; return 0.0; }
size_t zeng_rt_zip_read_text(size_t z, size_t e) { (void)z; (void)e; return 0; }
size_t zeng_rt_zip_list(size_t z) { (void)z; return 0; }
size_t zeng_rt_process_run(size_t c) { (void)c; return 0; }
double zeng_rt_process_pid(void) { return 0.0; }
void zeng_rt_process_exit(double c) { exit((int)c); }

/* ---- M6 stubs: ext window pro & ext game assets ---- */
void zeng_rt_win_set_slist(size_t k, size_t l) { (void)k; (void)l; }
void zeng_rt_win_slist_push(size_t k, size_t v) { (void)k; (void)v; }
void zeng_rt_win_slist_clear(size_t k) { (void)k; }
double zeng_rt_win_slist_len(size_t k) { (void)k; return 0.0; }
size_t zeng_rt_dialog_open_file(size_t t, size_t f) { (void)t; (void)f; return 0; }
size_t zeng_rt_dialog_save_file(size_t t, size_t d) { (void)t; (void)d; return 0; }
double zeng_rt_dialog_message(size_t t, size_t b) { (void)t; (void)b; return 1.0; }
size_t zeng_rt_clipboard_get(void) { return 0; }
double zeng_rt_clipboard_set(size_t t) { (void)t; return 0.0; }
double zeng_rt_texture_load(size_t p) { (void)p; return 0.0; }
double zeng_rt_texture_create_checker(double w, double h, size_t a, size_t b) { (void)w; (void)h; (void)a; (void)b; return 0.0; }
double zeng_rt_texture_width(double id) { (void)id; return 0.0; }
double zeng_rt_texture_height(double id) { (void)id; return 0.0; }
void zeng_rt_draw_sprite(double id, double x, double y, double w, double h) { (void)id; (void)x; (void)y; (void)w; (void)h; }
void zeng_rt_draw_sprite_region(double id, double sx, double sy, double sw, double sh, double dx, double dy, double dw, double dh) { (void)id;(void)sx;(void)sy;(void)sw;(void)sh;(void)dx;(void)dy;(void)dw;(void)dh; }
double zeng_rt_audio_play(size_t p) { (void)p; return 0.0; }
double zeng_rt_audio_play_bgm(size_t p) { (void)p; return 0.0; }
double zeng_rt_audio_stop(void) { return 1.0; }
double zeng_rt_audio_tone(double f, double ms) { (void)f; (void)ms; return 1.0; }
double zeng_rt_model_load(size_t p) { (void)p; return 0.0; }
double zeng_rt_model_vertex_count(double id) { (void)id; return 0.0; }
double zeng_rt_model_triangle_count(double id) { (void)id; return 0.0; }
void zeng_rt_draw_shadow_enable(double e) { (void)e; }
void zeng_rt_draw_shadow_plane(double y) { (void)y; }
double zeng_rt_stage_culled_count(void) { return 0.0; }
double zeng_rt_stage_drawn_triangles(void) { return 0.0; }
void zeng_rt_draw_model(double id, double cx, double cy, double cz, double s, double rx, double ry, double rz, size_t c) { (void)id;(void)cx;(void)cy;(void)cz;(void)s;(void)rx;(void)ry;(void)rz;(void)c; }
void zeng_rt_draw_model_textured(double id, double tid, double cx, double cy, double cz, double s, double rx, double ry, double rz) { (void)id;(void)tid;(void)cx;(void)cy;(void)cz;(void)s;(void)rx;(void)ry;(void)rz; }
void zeng_rt_draw_box_textured(double tid, double cx, double cy, double cz, double w, double h, double d, double rx, double ry, double rz) { (void)tid;(void)cx;(void)cy;(void)cz;(void)w;(void)h;(void)d;(void)rx;(void)ry;(void)rz; }
double zeng_rt_sys_argc(void) { return 0.0; }
size_t zeng_rt_sys_arg(double i) { (void)i; return 0; }
double zeng_rt_sys_exec_code(size_t c) { (void)c; return -1.0; }
