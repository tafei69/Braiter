# Braiter v1.0.2 — Web, script HTTPS, GUI, Game & CLI Reference

## 1. Web Frontend (`<!DOCTYPE web>`)

No `<>` angle brackets. Compiles to minimal HTML/CSS/JS with automatic XSS escaping.

- Page meta: `lang = "zh-TW"`, `title = "My App"`, `icon = "./favicon.ico"`, `meta(name = "description", content = "...")`, `css = "./style.css"`, `style{ .card { padding: 16px; } }`
- HTML5 tags & classes: `header:`, `nav:`, `main:`, `section:`, `footer:`, `div.card:`, `h1`–`h6`, `p`, `span`, `ul`, `li`, `a(href = "...")`, `button(onclick = { ... })`, `input(type = "text", placeholder = "...", bind = stateVar)`.
- JS/TS interop: `script{ ... }`, `script(type = "module"){ ... }`, `script{"./anim.js"}`.
- Reactivity & components:
  - `component Card(title: text): ... slot`
  - `computed avg = stat.mean(scores)`
  - `watch count -> { storage.set("c", count) }`
  - `on mount: ...`
  - `include "components/kpi.bag"`
- Dynamic bindings: `:class = { "active": isOn }`, `:style = { ... }`, `:disabled = loading`, `bind = var`.
- Built-in web APIs:
  - `chart(type = "line|bar|area|pie", data = xs, labels = names, height = 240, color = "#38bdf8", title = "...")`
  - `fetch.get(url) -> (data, err) { ... }` (also `post`/`put`/`delete`)
  - `ws chat "wss://...": on open / message(d) / close / error(e)`
  - `storage.get(k, def)` / `set(k, v)` / `remove(k)` / `clear()`
  - `theme.mode` / `theme.set(m)` / `theme.toggle()` · `net.online`
  - `router: route "/": ... route "*": ...` · `link(to = "/stats") "Stats"` · `nav.path` / `nav.go("/stats")`
- Control flow: `if`/`else`, `match`, `for item in list`, `for (item, idx) in list`, `for i in a, b, s`.
- Forbidden inside `<!DOCTYPE web>`: `fs`, `sqlite`, `server.*`, `ext window`, `ext game`, `ext ffi`.

## 2. Backend HTTP / HTTPS Server (`<!DOCTYPE script>`)

- Server config: `port = 8443`, `cors = true`, `static "/web" -> "./dist"`
- Native HTTPS/TLS:
  - `server.tls("server.p12", "password")` (sets PKCS#12 identity for the server — Windows Schannel / Linux OpenSSL)
  - `server.listenTls(8443, "server.p12", "password")`
- Middleware & routes: `before:`, `get "/path/:id" (req) { ... }`, `post`, `put`, `patch`, `delete`, `any`.
- Request (`req.*`): `param`, `query`, `queryOr`, `body`, `json`, `jsonOr`, `form`, `header`, `cookie`, `method`, `path`.
- Response (`res.*`): `return { "ok": true }`, `res.ok`, `res.html`, `res.json`, `res.file`, `res.redirect`, `res.error(code, msg)`, `res.status(code)`, `res.header(k, v)`, `res.cookie(k, v)`.
- Key-value store (`store.*`): `set`, `get`, `getOr`, `has`, `del`, `inc`, `dec`, `push`, `allJson`, `count`, `removeAt`, `clear`, `save(path)`, `load(path)`.

## 3. Desktop GUI (`ext window`)

```zg
<!DOCTYPE app.windows>
ext window
var count: num = 0
window "Counter" (480 x 360):
    theme = "dark"
    heading "Count: {count}"
    button "+1" -> { count += 1 }
```

Widgets: `theme`, `heading`, `label`, `badge`, `code`, `spacer`, `separator`, `input`, `textarea`, `checkbox`, `select`, `radio`, `slider`, `progress`, `chart`, `row`, `col`, `card`, `scroll`, `tabs`/`tab`, `if`/`else`, `for`, `menubar`/`menu`/`item`, `contextmenu`, `table(headers, rows, height)`, `canvas(width, height, cmds)`, `shortcut "Ctrl+S" -> { ... }`.
System APIs: `dialog.openFile`, `dialog.saveFile`, `dialog.message`, `clipboard.set`, `clipboard.get`.
Set `ZHENG_HEADLESS=1` for automated headless testing.

## 4. Unified 2D + 3D Game Engine (`ext game`)

```zg
<!DOCTYPE app.windows>
ext game
stage "Demo" (800 x 600):
    var angle: num = 0
    on start:
        stage.renderer("gpu")
        camera.fov(60)
        light.set(0.4, 0.8, -0.4, 0.25)
    on update(dt):
        angle += dt
    on draw:
        camera.lookAt(0, 2, -6, 0, 0.5, 0)
        draw.clear("#0f172a")
        draw.cube(0, 0.5, 0, 1.2, angle, "#38bdf8")
```

- 2D: `draw.clear`, `rect`, `roundRect`, `rectOutline`, `circle`, `circleOutline`, `ellipse`, `pixel`, `line`, `triangle`, `text`, `sprite`, `spriteRegion`.
- 3D: `draw.grid`, `plane`, `box`, `cube`, `pyramid`, `cylinder`, `cone`, `sphere`, `line3d`, `model`, `modelTextured`, `boxTextured`, `billboard`, `label3d`, `shadowEnable`, `shadowPlane`.
- GPU backend: `stage.renderer("gpu" | "software")`, `stage.gpuActive()`, `stage.gpuCmdCount()` (Win32 OpenGL 3.3, auto-fallback to software in headless mode).
- Assets & Input: `texture.load`/`createChecker`, `model.load` (`.obj`, `.gltf`, `.glb`), `audio.play`/`playBgm`/`stop`/`tone`, `hit.*`, `key.*`, `mouse.*`, `stage.width()`/`height()`/`fps()`/`time()`/`culledCount()`/`drawnTriangles()`.

## 5. CLI Cheatsheet (Full `braiter` & Zero-Rust `braiter_selfhost`)

| Command | Purpose |
| :--- | :--- |
| `braiter check [file.bag]` | Type, `const`, `NaN`, A11y static checks |
| `braiter run [file.bag]` | Cranelift JIT native run (no C compiler needed) |
| `braiter build [file.bag\|dir]` | MSVC AOT `.exe` (`--debug` adds `.pdb`) or HTML |
| `braiter build --backend c99 file.bag -o out.exe` | Zero-Rust pure C99 `-O2/-O3` native binary (~185 KB) |
| `braiter build --emit-ir file.bag` | Emit LLVM 15+ IR (`.ll`) |
| `braiter_selfhost build\|run\|emit-c\|check file.bag` | 100% self-hosted zero-Rust compiler (requires GCC/MSVC) |
| `braiter_selfhost fmt\|doc\|pkg list\|lsp` | Zero-Rust formatter, docgen, package list, LSP server |
| `braiter add/remove/install/pkg list` | Dependency management & SHA-256 `braiter.lock` |
| `braiter dev <file\|dir> [--port 3000]` | Live-reload web dev server |
| `braiter test [path]` / `fmt` / `doc` / `lsp` / `dap` | Testing, formatting, docs, IDE language & debug servers |
