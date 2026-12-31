---
name: braiter-lang
description: Use when writing, debugging, reviewing, or compiling Braiter (.bag) programs, web pages (<!DOCTYPE web>), backend servers (<!DOCTYPE script>), desktop GUIs (ext window), 2D/3D games (ext game), native C FFI (ext ffi), or braiter.toml projects.
---

# Braiter (臻) v1.0.2 Programming Skill

Write idiomatic, type-safe Braiter (`.bag`) code across all four targets (`app.windows`, `app.linux`, `web`, `script`) and compile with either the full compiler (`braiter`) or the zero-Rust self-hosted C99 compiler (`braiter_selfhost`).

## Core Rules (Mandatory)

1. **Line 1 DOCTYPE**: Every `.bag` file MUST start with one of:
   - `<!DOCTYPE app.windows>` (Windows native EXE / JIT / C99)
   - `<!DOCTYPE app.linux>` (Linux native ELF via `--backend c99` / LLVM IR `.ll`)
   - `<!DOCTYPE web>` (Zero-framework HTML/CSS/JS frontend)
   - `<!DOCTYPE script>` (Native HTTP/HTTPS backend server)
2. **Blocks, Comments, Entry**: Both `{ ... }` braces and `:` + 4-space indentation are valid. Use `#` for single-line and `/* ... */` for multi-line comments. Top-level code runs directly — do NOT write `func main()`.
3. **`NaN` Guard**: When an explicit `:num` or `:int` variable receives `input(placeholder = "...", bind = x)`, you MUST include `if x.NaN { ... }` in the same block or `braiter check` rejects the file.
4. **Extension Guards (`ext`)**:
   - `ext math` — required for `n!`, `stat.*`, `calc.*`, `vec.*`, and advanced `math.*` (`comb`, `perm`, `gcd`, `lcm`, `log`, `ln`, `exp`, `asin`/`acos`/`atan`, `sinh`/`cosh`/`tanh`, `cbrt`, `normPdf`/`normCdf`).
   - `ext ffi` — required for `ffi.*`.
   - `ext window` — required for `window "Title" (W x H):`.
   - `ext game` — required for `stage "Title" (W x H):`, `draw.*`, `draw3d.*`, `camera.*`, `light.*`, `hit.*`, `texture.*`, `model.*`, `audio.*`.
   - **Web boundary**: `<!DOCTYPE web>` forbids `fs`, `sqlite`, `server.*`, `ext window`, `ext game`, and `ext ffi`.
5. **String Interpolation**: Use `{expr}`. For string keys inside quotes, use single quotes: `print("{ages['Alice']}")`.

## Quick Reference

| Area | Syntax / Command |
| :--- | :--- |
| Check / Run | `braiter check file.bag` · `braiter run file.bag` |
| Build (Full / Zero-Rust) | `braiter build file.bag` · `braiter build --backend c99 [--fast\|--portable] file.bag -o out.exe` · `braiter_selfhost build [--fast\|--portable] file.bag -o out.exe` |
| Self-hosted Tools | `braiter_selfhost check\|emit-c\|build\|run\|fmt\|doc\|pkg list\|lsp` |
| Packages | `braiter init [name]` · `braiter add <name> <path\|git> [--tag t]` · `braiter install` · `braiter pkg list` |
| Types | `num`, `int`, `text`, `bool`, `any` (untyped default), `T?` + `??`, `list<T>` / `list xs:num = []` (supports `.reserve(n)`), `map<K,V>` / `map m:num = {}`, `weak T` |
| Loops | `for i in start, end, step:` · `for item in listVar:` · `while cond:` · `loop:` |
| Structs / Enums | `type Point { x: num, y: num }` · `extend Point { func ... }` · `enum Status { Ok, Fail(msg: text) }` · `match s { Status.Ok { ... } Status.Fail(m) { ... } }` |

## Canonical Examples

### 1. Native CLI + Math + FFI + Struct/Enum (`<!DOCTYPE app.windows>`)

```zg
<!DOCTYPE app.windows>
ext math
ext ffi

type Point {
    x: num
    y: num
}
enum Status {
    Ok,
    Fail
}

var n: num = 0
input(placeholder = "Enter a number:", bind = n)
if n.NaN {
    print("Invalid number")
} else {
    list nums: num = [10, 20, 30]
    var fact5: num = 5!
    var avg: num = stat.mean(nums)
    var p: Point = Point(x = 3, y = 4)
    var libc: num = ffi.open("ucrtbase.dll")
    var fnStrlen: num = ffi.sym(libc, "strlen")
    var len: num = ffi.callNum(fnStrlen, "s->i", "hello")
    ffi.close(libc)
    var st: Status = Status.Ok
    match st {
        Status.Ok { print("ok fact={fact5} avg={avg} p=({p.x},{p.y}) len={len}") }
        Status.Fail { print("fail") }
    }
}
```

### 2. Web Frontend (`<!DOCTYPE web>`)

```zg
<!DOCTYPE web>
title = "Counter"
var count: num = 0
body:
    div.card:
        h1 "Count: {count}"
        button(onclick = { count += 1 }) "+1"
```

### 3. HTTPS Backend (`<!DOCTYPE script>`)

```zg
<!DOCTYPE script>
port = 8443
var tlsOk: num = server.tls("server.p12", "password")
get "/ping" (req) {
    return { "ok": true, "tls": tlsOk }
}
```

## Common Mistakes

| Wrong | Right |
| :--- | :--- |
| `fn add(a, b)` | `func add(a: num, b: num): num` |
| `<div><h1>Hi</h1></div>` | `div:` + indented `h1 "Hi"` (no `<>` in `<!DOCTYPE web>`) |
| `for i in 0..10` | `for i in 0, 10, 1` |
| `stage (800, 600):` | `stage "Title" (800 x 600):` with `on start:`, `on update(dt):`, `on draw:` |
| `5!` or `stat.mean(xs)` without `ext` | Declare `ext math` at top of file |
| `ffi.open(...)` without `ext` | Declare `ext ffi` at top of file |
| `input(..., bind = n)` on `:num` with no check | Add `if n.NaN { ... }` in the same block |
| `var xs: list<text> = s.split(",")` vs `list` | Use `var xs: list<text> = s.split(",")` (`list` expects `[...]` literal) |
| `"{ages["Alice"]}"` | `"{ages['Alice']}"` |

## Detailed References

Load these only when you need full API tables:
- [Syntax, Types, Stdlib, FFI & Packages](./references/syntax-and-stdlib.md)
- [Web Frontend, script HTTPS, GUI/Game Extensions & CLI](./references/web-zscript-ext.md)
