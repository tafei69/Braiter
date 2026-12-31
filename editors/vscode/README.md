# Braiter Language Support (`.bag`)

Official Visual Studio Code extension for the **Braiter (`.bag`)** full-stack native programming language (`v1.0.0`).

## Features

- **Syntax Highlighting** — Full `.bag` grammar covering `<!DOCTYPE app.windows|app.linux|web|script>`, contextual `type` highlighting (struct declarations vs named arguments like `input(type: num, bind: x)`), `ext window` / `ext game` / `ext math` / `ext ffi`, closures, generics, enums, and string interpolation.
- **Built-in LSP Client** — Automatically starts `braiter lsp` for live diagnostics, Go to Definition, Find References, Rename, completions, hover docs, and inlay hints.
- **Built-in DAP Debugger** — Press `F5` (`type: "braiter"`) to debug `.bag` files with breakpoints, stepping, variable inspection, call stack, and expression evaluation.
- **One-Click Run / Build / Check** — Play & Build buttons right in the editor title bar.

## Install Braiter (Zero Rust / Visual Studio / MSYS2 Required)

```powershell
winget install braiter
```

Or download `BraiterSetup-1.0.0-win-x64.exe` from [GitHub Releases](https://github.com/tafei69/braiter/releases/tag/v1.0.0).

## Documentation & Links

- Official 8-Language Docs: https://tafei69.github.io/braiter/
- Source Code: https://github.com/tafei69/braiter
- Issues: https://github.com/tafei69/braiter/issues
- License: MIT
