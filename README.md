<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo/braiter-wordmark-dark.svg">
    <img src="assets/logo/braiter-wordmark.svg" alt="Braiter" height="48">
  </picture>
</p>

# Braiter (`v1.0.0`)

**Languages:** **English** | [繁體中文](https://tafei69.github.io/braiter/?lang=zh_tw) | [简体中文](https://tafei69.github.io/braiter/?lang=zh_cn) | [日本語](https://tafei69.github.io/braiter/?lang=ja) | [Español](https://tafei69.github.io/braiter/?lang=es) | [العربية](https://tafei69.github.io/braiter/?lang=ar) | [한국어](https://tafei69.github.io/braiter/?lang=ko) | [Русский](https://tafei69.github.io/braiter/?lang=ru)

**As simple as writing notes, compiling to C/C++-level native speed — with zero Rust, zero Visual Studio, and zero MSYS2 required.**

> Official 12-chapter documentation → **[https://tafei69.github.io/braiter/](https://tafei69.github.io/braiter/)**

---

## Install (Zero External Toolchains Required)

- **Windows Setup Installer (recommended, no admin required):** Download [`BraiterSetup-1.0.0-win-x64.exe`](https://github.com/tafei69/braiter/releases/download/v1.0.0/BraiterSetup-1.0.0-win-x64.exe) from [GitHub Releases v1.0.0](https://github.com/tafei69/braiter/releases/tag/v1.0.0).
- **Winget (pending PR merge):** `winget install braiter` *(package ID: `Braiter.Braiter`, moniker: `braiter`)*
- **Zero-dependency native builds right out of the box:**
  - `braiter build app.bag` uses Braiter's **built-in pure-Rust Windows PE64 linker** + `braiter_rt.dll` (**0 GB** external installs).
  - `braiter build app.bag --backend c99` / `braiter_selfhost` automatically fall back to **bundled TinyCC (`1.6 MB`)** to emit single standalone ~23–40 KB `.exe` binaries when GCC/MSVC are not installed.
- **Portable ZIP:** Download `braiter-v1.0.0-win-x64.zip` from [Releases v1.0.0](https://github.com/tafei69/braiter/releases/tag/v1.0.0).
- **VS Code Extension:** Download `braiter-1.0.0.vsix` from [Releases v1.0.0](https://github.com/tafei69/braiter/releases/tag/v1.0.0) and run `code --install-extension braiter-1.0.0.vsix --force`.

---

## Quick Example (`hello.bag`)

```braiter
<!DOCTYPE app.windows>
ext math

var score: num = 0
input(type: num, bind: score)
if score.NaN {
    print("Please enter a valid number")
} else {
    list arr: num = [90, 72, score]
    arr.sort()
    print("min={arr[0]}, mean={stat.mean(arr)}")
}
```

---

## Core Strengths

1. **Zero-External-Toolchain Native Builds**
   No Visual Studio Build Tools (4–6 GB), no MSYS2 (1–2 GB), and no Rust (1.5 GB) required! The built-in PE64 linker emits native Windows x64 `.exe` executables directly from Cranelift COFF objects, and bundled TinyCC provides instant zero-DLL C99 compilation when GCC/MSVC are absent.
2. **Simple Syntax, Native Machine Speed**
   Python/JavaScript-like syntax compiled directly to native machine code (C99 `-O3 -march=native -flto`). The `--fast` compute benchmark runs in **`7 ms`** (preserving `-fno-finite-math-only` so `x.NaN` checks stay valid), and built-in `arr.sort()` uses a 3-tier IEEE-754 Skip-Pass LSD Radix / Introsort hybrid engine — sorting **100M numbers in `2.79 s`**.
3. **Zero-Syntax-Burden Automatic Memory Safety**
   No lifetime annotations (`'a`) required. Compile-time checks catch `arc.release` / `ffi.free` **Use-After-Free & Double-Free**, `spawn` **Data Races**, `for ... in` **Iterator Invalidation**, and **ARC strong reference cycles**. Runtime adds overflow-checked allocators, multi-path RAII auto-release, and automatic atomic ARC for `script`/`spawn`.
4. **Tiny Zero-Rust Self-Hosted Compiler**
   Written 100% in Braiter and verified across a **Stage 0 → 1 → 2 → 3 SHA-256 byte-for-byte fixed point**. The standalone zero-Rust compiler `braiter_selfhost` is only **`~279 KB`**, and compiled native executables are **`~7–60 KB`** with zero GC pauses.
5. **One Language Across the Entire Stack**
   Change only line 1 (`<!DOCTYPE ...>`) to target `app.windows`, `app.linux`, `web` (bracket-free responsive HTML/CSS/JS), and `script` (multi-threaded HTTP/HTTPS backend), plus `ext math`, `ext window`, `ext game` (2D+3D), `ext ffi`, and SQLite.
6. **Beginner-Friendly Guardrails & Built-in Toolchain**
   Mandatory `.NaN` checks after numeric `input`, optional types `T?` with `??`, dual block syntax (`:` and `{}`), flexible `=` / `:` named arguments, true UTF-8 `.length()`, plus built-in `fmt`, `test`, `doc`, LSP, and DAP debugger (`F5`).

---

## Benchmarks

> Same machine: Intel i7-1165G7 / Windows 11 / single-threaded. All languages verified against identical checksums.

### Compute Benchmark (Prime Sieve + 10M Float Loop + 50K ARC Strings)

| Language / Mode | Total Time | vs. Python |
| :--- | ---: | ---: |
| **Braiter `v1.0.0`** (`--fast`, NaN-safe AVX2 via GCC/MSVC) | **7 ms** | **~155×** |
| **C++** (`g++ 16 -O3 -march=native` + fast flags) | **10 ms** | ~110× |
| **Braiter `v1.0.0`** (Default Strict IEEE) | **17 ms** | ~65× |
| **C++** (`g++ 16 -O3 -march=native`, Strict IEEE) | **24 ms** | ~46× |
| **Rust `1.100`** (Strict IEEE) | **30 ms** | ~37× |
| **JS — Deno (V8)** | **28 ms** | ~39× |
| **JS — Bun (JSC) / Braiter `--cc tcc`** | **43–66 ms** | ~17×–25× |
| **Python 3** | **1,101 ms** | 1× |

### 100M Number Sort

| Language / Implementation | Array Memory | Sort Time |
| :--- | ---: | ---: |
| **C++** hand-written `uint32_t` Radix Sort | 800 MB | **1.64 s** |
| **Braiter `v1.0.0`** built-in `arr.sort()` (IEEE-754 Radix Sort) | 800 MB | **2.79 s** (worst-case 64-bit float: **3.38 s**) |
| **Rust `1.100`** `Vec<i32>::sort_unstable()` | 400 MB | **2.94 s** |
| **Rust `1.100`** `Vec<f64>::sort_unstable_by(f64::total_cmp)` | 800 MB | **5.33 s** |
| **C++ (GCC 16)** `std::sort` on `int32_t` | 400 MB | **14.67 s** |
| **C++ (GCC 16)** `std::sort` on `double` | 800 MB | **18.91 s** |

---

## Documentation

- **Official Reference Manual (8 Languages):** [https://tafei69.github.io/braiter/](https://tafei69.github.io/braiter/)
- **Releases & Downloads:** [https://github.com/tafei69/braiter/releases/tag/v1.0.0](https://github.com/tafei69/braiter/releases/tag/v1.0.0)
- **License:** [MIT](./LICENSE)
