/*
 * Zheng 1.0.2 — Pure C99 Zero-Rust HTTP/1.1 Server Runtime (Zscript)
 * Windows Winsock2 & POSIX Sockets. Optional TLS via -DZG_ENABLE_TLS.
 */
#ifndef BRAITER_HTTP_RT_H
#define BRAITER_HTTP_RT_H

#ifndef ZG_NEED_HTTP
#define ZG_NEED_HTTP 1
#endif
#include "braiter_c99_rt.h"

#ifdef _WIN32
typedef SOCKET zg_sock_t;
#define ZG_INVALID_SOCK INVALID_SOCKET
#define zg_close_sock closesocket
#else
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sys/socket.h>
typedef int zg_sock_t;
#define ZG_INVALID_SOCK (-1)
#define zg_close_sock close
#endif

typedef ZgStr *(*ZgRouteFn)(void);

typedef struct {
    char method[16];
    char path[256];
    ZgRouteFn fn;
} ZgHttpRoute;

#define ZG_MAX_ROUTES 128
static ZgHttpRoute g_zg_routes[ZG_MAX_ROUTES];
static int g_zg_route_count = 0;

static char g_zg_req_method[16];
static char g_zg_req_path[256];
static char g_zg_req_query[512];
static char g_zg_req_body[16384];
static int g_zg_res_status = 200;
static char g_zg_res_type[128] = "text/plain; charset=utf-8";

static inline void zg_http_clear(void) { g_zg_route_count = 0; }

static inline void zg_http_route(const char *method, const char *path, ZgRouteFn fn) {
    if (g_zg_route_count >= ZG_MAX_ROUTES) return;
    snprintf(g_zg_routes[g_zg_route_count].method, 16, "%s", method ? method : "GET");
    snprintf(g_zg_routes[g_zg_route_count].path, 256, "%s", path ? path : "/");
    g_zg_routes[g_zg_route_count].fn = fn;
    g_zg_route_count++;
}

static inline ZgStr *zg_req_method(void) { return zg_str_lit(g_zg_req_method); }
static inline ZgStr *zg_req_path(void) { return zg_str_lit(g_zg_req_path); }
static inline ZgStr *zg_req_body(void) { return zg_str_lit(g_zg_req_body); }

static inline ZgStr *zg_req_query(ZgStr *key) {
    if (!key || !key->data || g_zg_req_query[0] == '\0') return zg_str_lit("");
    char pat[160];
    snprintf(pat, sizeof(pat), "%s=", key->data);
    size_t plen = strlen(pat);
    const char *p = g_zg_req_query;
    while (*p) {
        if (strncmp(p, pat, plen) == 0) {
            const char *vs = p + plen;
            const char *ve = strchr(vs, '&');
            size_t vl = ve ? (size_t)(ve - vs) : strlen(vs);
            return zg_str_from_len(vs, vl);
        }
        const char *amp = strchr(p, '&');
        if (!amp) break;
        p = amp + 1;
    }
    return zg_str_lit("");
}

static inline double zg_res_status(double code) { g_zg_res_status = (int)code; return code; }
static inline double zg_res_type(ZgStr *ct) {
    if (ct && ct->data) snprintf(g_zg_res_type, sizeof(g_zg_res_type), "%s", ct->data);
    return 1.0;
}

static inline void zg_http_handle_client(zg_sock_t client) {
    char buf[20000];
    int got = recv(client, buf, (int)sizeof(buf) - 1, 0);
    if (got <= 0) { zg_close_sock(client); return; }
    buf[got] = '\0';

    g_zg_req_method[0] = '\0';
    g_zg_req_path[0] = '\0';
    g_zg_req_query[0] = '\0';
    g_zg_req_body[0] = '\0';
    g_zg_res_status = 200;
    snprintf(g_zg_res_type, sizeof(g_zg_res_type), "text/plain; charset=utf-8");

    char target[512] = "/";
    sscanf(buf, "%15s %511s", g_zg_req_method, target);
    char *qmark = strchr(target, '?');
    if (qmark) {
        *qmark = '\0';
        snprintf(g_zg_req_query, sizeof(g_zg_req_query), "%s", qmark + 1);
    }
    snprintf(g_zg_req_path, sizeof(g_zg_req_path), "%s", target);
    char *body_sep = strstr(buf, "\r\n\r\n");
    if (body_sep) snprintf(g_zg_req_body, sizeof(g_zg_req_body), "%s", body_sep + 4);

    ZgStr *resp = NULL;
    for (int i = 0; i < g_zg_route_count; i++) {
        if (strcmp(g_zg_routes[i].method, g_zg_req_method) == 0 &&
            strcmp(g_zg_routes[i].path, g_zg_req_path) == 0) {
            resp = g_zg_routes[i].fn();
            break;
        }
    }
    if (!resp) {
        g_zg_res_status = 404;
        resp = zg_str_lit("Not Found");
    }
    const char *reason = g_zg_res_status == 200 ? "OK" : (g_zg_res_status == 404 ? "Not Found" : "Response");
    char hdr[512];
    int hlen = snprintf(hdr, sizeof(hdr),
        "HTTP/1.1 %d %s\r\nContent-Type: %s\r\nContent-Length: %zu\r\nConnection: close\r\n\r\n",
        g_zg_res_status, reason, g_zg_res_type, resp->len);
    send(client, hdr, hlen, 0);
    if (resp->len > 0) send(client, resp->data, (int)resp->len, 0);
    zg_close_sock(client);
}

static inline double zg_http_serve(double port_d) {
#ifdef _WIN32
    WSADATA wsa;
    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0) return 0.0;
#endif
    int req_port = (int)port_d;
    const char *max_env = (getenv("BRAITER_HTTP_MAX_REQ") ? getenv("BRAITER_HTTP_MAX_REQ") : getenv("ZHENG_HTTP_MAX_REQ"));
    int max_req = (max_env && max_env[0]) ? atoi(max_env) : 0;
    const char *port_file = (getenv("BRAITER_HTTP_PORT_FILE") ? getenv("BRAITER_HTTP_PORT_FILE") : getenv("ZHENG_HTTP_PORT_FILE"));

    zg_sock_t srv = socket(AF_INET, SOCK_STREAM, 0);
    if (srv == ZG_INVALID_SOCK) return 0.0;
    int opt = 1;
    setsockopt(srv, SOL_SOCKET, SO_REUSEADDR, (const char *)&opt, sizeof(opt));

    struct sockaddr_in addr;
    memset(&addr, 0, sizeof(addr));
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    addr.sin_port = htons((uint16_t)(req_port > 0 ? req_port : 0));

    if (bind(srv, (struct sockaddr *)&addr, sizeof(addr)) != 0 || listen(srv, 32) != 0) {
        zg_close_sock(srv);
        return 0.0;
    }
    struct sockaddr_in bound;
    socklen_t blen = (socklen_t)sizeof(bound);
    int actual_port = req_port;
    if (getsockname(srv, (struct sockaddr *)&bound, &blen) == 0) {
        actual_port = ntohs(bound.sin_port);
    }
    if (port_file && port_file[0]) {
        FILE *pf = fopen(port_file, "wb");
        if (pf) { fprintf(pf, "%d", actual_port); fclose(pf); }
    }
    printf("[Zscript-C99] listening on http://127.0.0.1:%d\n", actual_port);
    fflush(stdout);

    int handled = 0;
    for (;;) {
        zg_sock_t cli = accept(srv, NULL, NULL);
        if (cli == ZG_INVALID_SOCK) break;
        zg_http_handle_client(cli);
        handled++;
        if (max_req > 0 && handled >= max_req) break;
    }
    zg_close_sock(srv);
#ifdef _WIN32
    WSACleanup();
#endif
    return 1.0;
}

#endif /* BRAITER_HTTP_RT_H */
