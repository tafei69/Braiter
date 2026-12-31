# Braiter v1.0.2 — Syntax, Types, Standard Library, FFI & Packages

## Types & Declarations

- `var x = 10` (defaults to `any`, reassignable to any type)
- `var x: num = 10` (strict IEEE-754 `f64`), `var k: int = 1` (`i64`), `var s: text = "臻"`, `var ok: bool = true`
- `const MAX: num = 100` (immutable; reassignment fails `braiter check`)
- Optional & coalesce: `var maybe: num? = null`, `var v: num = maybe ?? 0`
- Containers:
  - `list nums: num = [10, 20, 30]` or `var nums: list<num> = [10, 20, 30]`
  - `var grid: list<list<num>> = [[1, 2], [3, 4]]`
  - `map ages: num = { "小明": 18 }` or `var sheet: map<text, Cell> = {}`
  - Methods: `list.add(x)`, `.pop()`, `.contains(x)`, `.clear()`, `.length()`, `.first()`, `.last()`, `.sort()`, `.reverse()`, `.slice(a, b)`, `.indexOf(x)`, `.join(sep)`, `.map(x => ...)`, `.filter(x => ...)`, `.reduce((a, b) => ..., init)`, `.find`, `.some`, `.every`.
  - `map.has(k)`, `.remove(k)`, `.clear()`, `.keys()`, `.length()`.
  - `text.length()`, `.upper()`, `.lower()`, `.trim()`, `.slice(a, b)`, `.charAt(i)`, `.indexOf(s)`, `.lastIndexOf(s)`, `.contains(s)`, `.startsWith(s)`, `.endsWith(s)`, `.replace(a, b)`, `.replaceAll(a, b)`, `.repeat(n)`, `.padStart(n, c)`, `.padEnd(n, c)`, `.split(sep)`, `.toNum()`.
  - Note: For `list` declared with the `list` keyword, the initializer must be a `[...]` literal. Use `var lines: list<text> = src.split("\n")` when initializing from an expression.

## Operators & Control Flow

- Arithmetic: `+`, `-`, `*`, `/`, `%`, `**`, postfix `n!` (requires `ext math`)
- Assign: `=`, `+=`, `-=`, `*=`, `/=`, `%=`
- Compare / Logic: `==`, `!=`, `<`, `<=`, `>`, `>=`, `and`, `or`, `not`, `??`, `cond ? a : b`
- Branches & Loops: `if` / `else if` / `else`, `match expr { pat { ... } else { ... } }`, `for i in start, end, step`, `for item in listVar`, `while`, `loop`, `break`, `continue`
- Error handling: `try { ... } catch err { ... } finally { ... }`, `throw "message"`

## Structs, Generics, Enums, Closures & ARC

```zg
type Box<T> {
    item: T
}
extend Box<T> {
    func get(): T {
        return this.item
    }
}
var b: Box<num> = Box<num>(item = 42)
```

- Algebraic enums with exhaustive `match`:
  ```zg
  enum Shape {
      Circle(r: num),
      Rect(w: num, h: num),
      Point
  }
  match s {
      Shape.Circle(r) -> print("{r}")
      Shape.Rect(w, h) -> print("{w * h}")
      Shape.Point -> print("pt")
  }
  ```
- First-class functions & closures: `func(x: num): num { return x + offset }`, `x => x * 2`, `(a, b) => a + b`.
- ARC & weak references: `weak T`, `weak(obj)`, `w.upgrade()`, `arc.retain(x)`, `arc.release(x)`, `arc.strongCount(x)`, `arc.weakCount(x)`, `arc.liveCount()`.

## Concurrency (M5)

- `async func fetchVal(n: num): num { return n * 2 }`
- `var t = spawn { return 42 }` · `var v: num = await t`
- `var ch: Channel<num> = channel<num>()` → `ch.send(v)`, `ch.recv()`, `ch.tryRecv()`, `ch.close()`
- `var m: Mutex<num> = mutex<num>(0)` → `m.get()`, `m.set(v)`, `m.update(x => x + 1)`

## Math, Statistics, Calculus & Vectors

- **Built-in (no `ext`)**: `random(lo, hi)`, `math.PI`/`E`/`TAU`, `abs`, `floor`, `ceil`, `round`, `trunc`, `sign`, `sqrt`, `pow`, `min`, `max`, `hypot`, `clamp`, `lerp`, `sin`, `cos`, `tan`, `atan2`, `deg`, `rad`.
- **Requires `ext math`**:
  - `n!`, `math.fact`, `comb(n, k)`, `perm(n, k)`, `gcd`, `lcm`, `asin`, `acos`, `atan`, `sinh`, `cosh`, `tanh`, `cbrt`, `log`, `ln`, `log2`, `exp`, `normPdf`, `normCdf`.
  - `stat.sum`, `mean`, `median`, `mode`, `variance`, `stdev`, `rms`, `min`, `max`, `range`, `percentile`, `cov`, `corr`, `linregSlope`, `linregIntercept`, `zscore`.
  - `calc.diff(fn, x)`, `diff2(fn, x)`, `integrate(fn, a, b)`, `simpson(fn, a, b, n)`, `root(fn, guess)`, `bisect(fn, a, b)`, `limit(fn, x)`.
  - `vec.len2`/`len3`, `dot2`/`dot3`, `dist2`/`dist3`, `angle2`.

## Production Stdlib

- `fs`: `readText`, `writeText`, `appendText`, `exists`, `delete`, `mkdir`, `listDir`, `openRead`, `openWrite`, `readChunk`, `writeChunk`, `close`.
- `sys`: `os`, `cwd`, `env`, `sleep`, `exec`, `execCode`, `argc`, `arg`, `readLine`, `readExact`, `printRaw`.
- `time`: `now`, `ms`, `iso`, `year`, `month`, `day`, `hour`, `minute`, `second`, `format`.
- `db` (SQLite): `open`, `exec`, `execParams`, `query`, `queryParams`, `scalar`/`queryScalar`, `queryNum`, `begin`, `commit`, `rollback`, `close`.
- `bytes`: `new`, `fromText`, `toText`, `toHex`, `fromHex`, `readFile`, `writeFile`, `len`, `get`, `set`, `push`, `concat`, `slice`.
- `csv`: `parse`, `rowCount`, `readFile`. `toml`: `get`, `toJson`. `zip`: `create`, `addText`, `readText`, `list`.
- `process`: `run`, `pid`, `exit`. `ws`: `connect`, `send`, `recv`, `close`, `startEchoServer`.
- `http`: `get`, `post`, `put`, `delete`, `request(method, url, body, headers)`, `status` (HTTPS/TLS built in).
- `regex`: `test`, `find`, `replace`, `count`. `crypto`: `uuid`, `sha256`, `hmac`, `token`, `base64Encode`, `base64Decode`.
- `auth`: `sign`, `verify`, `hashPassword`, `verifyPassword`. `json`: `get`, `has`, `pretty`, `valid`.

## Native C FFI (`ext ffi`)

Forbidden in `<!DOCTYPE web>`. API:
- `ffi.open(path)` → `libId: num` (`0` on failure)
- `ffi.sym(libId, name)` → `fnId: num`
- `ffi.callNum(fnId, sig, ...args)` → `num`
- `ffi.callText(fnId, sig, ...args)` → `text`
- `ffi.callVoid(fnId, sig, ...args)` → `num`
- `ffi.alloc(bytes)` → `ptrId: num`, `ffi.writeText(ptrId, str)`, `ffi.readText(ptrId)` → `text`, `ffi.free(ptrId)`
- `ffi.close(libId)`

Supported signatures: `->i`, `->u`, `->d`, `->v`, `->s`, `i->i`, `ii->i`, `iii->i`, `iiii->i`, `d->d`, `dd->d`, `s->i`, `ss->i`, `p->i`, `s->s`, `i->v`, `s->v`, `ss->v`.

## Modules & Package Management (`braiter.toml` / `braiter.lock`)

- `use "modules/geo.bag" as geo` (private by default; mark exports with `pub func` / `pub type` / `pub enum` / `pub const`).
- `use "pkg_name"` resolves `lib.bag` or `main.bag` inside the package; `use "pkg_name/sub.bag"` resolves subfiles.
- CLI: `braiter init [name]`, `braiter add <name> <path|git-url> [--tag <tag>]`, `braiter remove <name>`, `braiter install`, `braiter pkg list`.
- Inline `braiter.toml` dependencies: `{ path = "../pkg" }`, `{ git = "https://...git", tag = "v1.0.0" }`, `{ url = "https://.../lib.bag", sha256 = "..." }`.
