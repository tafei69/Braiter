use crate::codegen::{cranelift_jit, cranelift_obj, llvm_ir, pe_linker, web, TargetPlatform};
use crate::token::DocType;
use crate::{parse_and_check_with_base, parse_and_check_with_file};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn run_cli(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err(usage());
    }
    let cmd = args[0].as_str();
    match cmd {
        "check" => {
            let path = if let Some(p) = args.get(1) {
                p.clone()
            } else if let Some(m) = crate::project::load_manifest(Path::new("."))? {
                m.entry
            } else {
                return Err(usage());
            };
            let src = read_source(&path)?;
            let (prog, warnings) =
                parse_and_check_with_file(&src, Path::new(&path)).map_err(|errs| errs.join("\n"))?;
            for w in &warnings {
                eprintln!("[WARN] {w}");
            }
            println!(
                "[OK] {} (<!DOCTYPE {}>) passed static checks.",
                path,
                prog.doc_type.as_str()
            );
            Ok(())
        }
        "build" => {
            let mut path_opt: Option<String> = None;
            let mut emit_ir_only = false;
            let mut emit_c_only = false;
            let mut emit_debug = false;
            let mut use_c99 = false;
            let mut c99_opt = C99OptMode::Default;
            let mut linker_mode = LinkerMode::Auto;
            let mut cc_mode = CcMode::Auto;
            let mut out_override: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--emit-ir" => emit_ir_only = true,
                    "--emit-c" => emit_c_only = true,
                    "--debug" => emit_debug = true,
                    "--c99" => use_c99 = true,
                    "--fast" => c99_opt = C99OptMode::Fast,
                    "--portable" => c99_opt = C99OptMode::Portable,
                    "--linker" => {
                        if let Some(l) = args.get(i + 1) {
                            linker_mode = LinkerMode::from_str(l)?;
                            i += 1;
                        }
                    }
                    "--cc" => {
                        if let Some(c) = args.get(i + 1) {
                            cc_mode = CcMode::from_str(c)?;
                            i += 1;
                        }
                    }
                    "--backend" => {
                        if let Some(b) = args.get(i + 1) {
                            if b.eq_ignore_ascii_case("c99") {
                                use_c99 = true;
                            }
                            i += 1;
                        }
                    }
                    "-o" | "--output" => {
                        if let Some(o) = args.get(i + 1) {
                            out_override = Some(o.clone());
                            i += 1;
                        }
                    }
                    a if !a.starts_with('-') && path_opt.is_none() => {
                        path_opt = Some(a.to_string());
                    }
                    _ => {}
                }
                i += 1;
            }
            let path = if let Some(p) = path_opt {
                p
            } else if let Some(m) = crate::project::load_manifest(Path::new("."))? {
                m.entry
            } else {
                return Err(usage());
            };
            let p = Path::new(&path);
            if p.is_dir() {
                build_dir(p)?;
            } else if emit_c_only || use_c99 {
                build_file_c99(&path, emit_c_only, out_override.as_deref(), c99_opt, cc_mode)?;
            } else {
                build_file_opts_ext(&path, emit_ir_only, emit_debug, out_override.as_deref(), linker_mode)?;
            }
            Ok(())
        }
        "lsp" => crate::tools::lsp::run_stdio_lsp(),
        "dap" => crate::tools::dap::run_stdio_dap(),
        "init" => {
            let name = args.get(1).map(|s| s.as_str()).unwrap_or("my_app");
            let dir = if args.len() > 1 { Path::new(name) } else { Path::new(".") };
            crate::project::scaffold_init(dir, name)?;
            println!("[OK] Initialized Braiter project '{name}' in {}", dir.display());
            Ok(())
        }
        "add" => {
            let name = args.get(1).ok_or_else(|| "Usage: braiter add <name> <path|git-url> [--tag <tag>]".to_string())?;
            let source = args.get(2).ok_or_else(|| "Usage: braiter add <name> <path|git-url> [--tag <tag>]".to_string())?;
            let tag = args.windows(2).find(|w| w[0] == "--tag").map(|w| w[1].as_str());
            crate::project::add_package(Path::new("."), name, source, tag)?;
            println!("[OK] Added package '{name}' ({source}) and updated braiter.lock");
            Ok(())
        }
        "remove" => {
            let name = args.get(1).ok_or_else(|| "Usage: braiter remove <name>".to_string())?;
            crate::project::remove_package(Path::new("."), name)?;
            println!("[OK] Removed package '{name}' and updated braiter.lock");
            Ok(())
        }
        "install" => {
            let items = crate::project::install_packages(Path::new("."))?;
            for item in &items {
                println!("[OK] Installed {item}");
            }
            println!("[OK] braiter.lock updated ({} package(s)).", items.len());
            Ok(())
        }
        "pkg" => {
            let sub = args.get(1).map(|s| s.as_str()).unwrap_or("list");
            match sub {
                "list" => {
                    let items = crate::project::list_packages(Path::new("."))?;
                    if items.is_empty() {
                        println!("(no packages installed)");
                    } else {
                        for it in items {
                            println!("  {it}");
                        }
                    }
                    Ok(())
                }
                "install" => {
                    let items = crate::project::install_packages(Path::new("."))?;
                    for it in &items {
                        println!("[OK] Installed {it}");
                    }
                    Ok(())
                }
                _ => Err("Usage: braiter pkg <list|install>".to_string()),
            }
        }
        "test" => {
            let target = args.get(1).map(Path::new).unwrap_or_else(|| Path::new("."));
            crate::tools::test_runner::run_tests(target)
        }
        "fmt" => {
            let check_only = args.iter().any(|a| a == "--check");
            let target = args
                .iter()
                .skip(1)
                .find(|a| !a.starts_with("--"))
                .map(Path::new)
                .unwrap_or_else(|| Path::new("."));
            let _ = crate::tools::formatter::format_path(target, check_only)?;
            Ok(())
        }
        "doc" => {
            let mut out_path: Option<String> = None;
            let mut target: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                if args[i] == "-o" || args[i] == "--output" {
                    if let Some(o) = args.get(i + 1) {
                        out_path = Some(o.clone());
                        i += 1;
                    }
                } else if target.is_none() {
                    target = Some(args[i].clone());
                }
                i += 1;
            }
            let tgt = target.as_deref().unwrap_or(".");
            let md = crate::tools::docgen::generate_docs_markdown(Path::new(tgt))?;
            if let Some(op) = out_path {
                if let Some(parent) = Path::new(&op).parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = fs::create_dir_all(parent);
                    }
                }
                fs::write(&op, &md).map_err(|e| format!("Failed to write '{op}': {e}"))?;
                println!("[OK] Generated API docs -> {op}");
            } else {
                print!("{md}");
            }
            Ok(())
        }
        "dev" => {
            let path = args.get(1).ok_or_else(usage)?;
            let mut port: u16 = 3000;
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--port" {
                    if let Some(p_str) = args.get(i + 1) {
                        port = p_str
                            .parse::<u16>()
                            .map_err(|_| format!("Invalid port '{p_str}'"))?;
                        i += 1;
                    }
                }
                i += 1;
            }
            run_dev_server(Path::new(path), port)
        }
        "run" => {
            let path = if let Some(p) = args.get(1) {
                p.clone()
            } else if let Some(m) = crate::project::load_manifest(Path::new("."))? {
                m.entry
            } else {
                return Err(usage());
            };
            let src = read_source(&path)?;
            let (prog, warnings) =
                parse_and_check_with_file(&src, Path::new(&path)).map_err(|errs| errs.join("\n"))?;
            for w in &warnings {
                eprintln!("[WARN] {w}");
            }
            if prog.doc_type == DocType::Web {
                let _ = build_file(&path, false)?;
                return Ok(());
            }
            let code = cranelift_jit::run_jit(&prog)?;
            if code != 0 {
                return Err(format!("Program exited with code {code}"));
            }
            Ok(())
        }
        "-h" | "--help" | "help" => {
            print!("{}", usage());
            Ok(())
        }
        other => Err(format!("Unknown subcommand '{other}'.\n{}", usage())),
    }
}

fn read_source(path: &str) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("Failed to read '{path}': {e}"))
}

fn is_static_asset(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str(),
        "css" | "js" | "png" | "jpg" | "jpeg" | "svg" | "ico" | "json" | "webp" | "woff2"
    )
}

fn mime_for(path: &Path) -> &'static str {
    match path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn copy_assets_recursive(src_dir: &Path, root: &Path, dist_dir: &Path) -> Result<usize, String> {
    let mut copied = 0usize;
    let entries = fs::read_dir(src_dir)
        .map_err(|e| format!("Failed to read dir '{}': {e}", src_dir.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            copied += copy_assets_recursive(&p, root, dist_dir)?;
        } else if is_static_asset(&p) {
            if let Ok(rel) = p.strip_prefix(root) {
                let dest = dist_dir.join(rel);
                if let Some(parent) = dest.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                fs::copy(&p, &dest)
                    .map_err(|e| format!("Failed to copy asset '{}': {e}", p.display()))?;
                copied += 1;
            }
        }
    }
    Ok(copied)
}

pub fn build_dir(dir: &Path) -> Result<Vec<PathBuf>, String> {
    build_dir_to(dir, Path::new("dist"))
}

pub fn build_dir_to(dir: &Path, dist_dir: &Path) -> Result<Vec<PathBuf>, String> {
    fs::create_dir_all(dist_dir)
        .map_err(|e| format!("Failed to create dist directory: {e}"))?;
    let mut outputs = Vec::new();
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read dir '{}': {e}", dir.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if !name.ends_with(".bag") || name.starts_with('_') {
            continue;
        }
        let src = fs::read_to_string(&p)
            .map_err(|e| format!("Failed to read '{}': {e}", p.display()))?;
        let (prog, warnings) = parse_and_check_with_file(&src, &p)
            .map_err(|errs| format!("{}:\n{}", p.display(), errs.join("\n")))?;
        for w in &warnings {
            eprintln!("[WARN] {} — {w}", p.display());
        }
        if prog.doc_type == DocType::Web {
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("page");
            let html = web::emit_html_with_base(&prog, Some(dir));
            let out_html = dist_dir.join(format!("{stem}.html"));
            fs::write(&out_html, html)
                .map_err(|e| format!("Failed to write {}: {e}", out_html.display()))?;
            println!("[OK] Built web page -> {}", out_html.display());
            outputs.push(out_html);
        }
    }
    let copied = copy_assets_recursive(dir, dir, dist_dir)?;
    println!(
        "[OK] Built {} page(s) and copied {} asset(s) into {}",
        outputs.len(),
        copied,
        dist_dir.display()
    );
    Ok(outputs)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum C99OptMode {
    Default,
    Portable,
    Fast,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkerMode {
    Auto,
    Native,
    Msvc,
}

impl LinkerMode {
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(LinkerMode::Auto),
            "native" | "pe" | "builtin" => Ok(LinkerMode::Native),
            "msvc" | "link" => Ok(LinkerMode::Msvc),
            _ => Err(format!("Unknown --linker '{s}' (expected auto, native, or msvc)")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CcMode {
    Auto,
    Msvc,
    Gcc,
    Tcc,
}

impl CcMode {
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(CcMode::Auto),
            "msvc" | "cl" => Ok(CcMode::Msvc),
            "gcc" => Ok(CcMode::Gcc),
            "tcc" | "tinycc" => Ok(CcMode::Tcc),
            _ => Err(format!("Unknown --cc '{s}' (expected auto, msvc, gcc, or tcc)")),
        }
    }
}

fn build_file_c99(
    path: &str,
    emit_c_only: bool,
    out_override: Option<&str>,
    opt_mode: C99OptMode,
    cc_mode: CcMode,
) -> Result<PathBuf, String> {
    let src = read_source(path)?;
    let (prog, warnings) =
        parse_and_check_with_file(&src, Path::new(path)).map_err(|errs| errs.join("\n"))?;
    for w in &warnings {
        eprintln!("[WARN] {w}");
    }
    let stem = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let dist_dir = PathBuf::from("dist");
    fs::create_dir_all(&dist_dir)
        .map_err(|e| format!("Failed to create dist directory: {e}"))?;

    let c_src = crate::codegen::c99::emit_c99(&prog)?;
    let out_c = if emit_c_only {
        out_override
            .map(PathBuf::from)
            .unwrap_or_else(|| dist_dir.join(format!("{stem}.c")))
    } else {
        dist_dir.join(format!("{stem}.c"))
    };
    if let Some(parent) = out_c.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(&out_c, &c_src).map_err(|e| format!("Failed to write {}: {e}", out_c.display()))?;
    if emit_c_only {
        println!("[OK] Emitted pure C99 source (zero-Rust) -> {}", out_c.display());
        return Ok(out_c);
    }

    let out_exe = out_override
        .map(PathBuf::from)
        .unwrap_or_else(|| dist_dir.join(format!("{stem}.exe")));
    if let Some(parent) = out_exe.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let rt_include = find_runtime_dir();
    let effective_cc = if cc_mode != CcMode::Auto {
        cc_mode
    } else if let Ok(env_cc) = std::env::var("BRAITER_CC") {
        CcMode::from_str(&env_cc).unwrap_or(CcMode::Auto)
    } else {
        CcMode::Auto
    };

    // Route 2 explicit: bundled TinyCC (--cc tcc / BRAITER_CC=tcc)
    if effective_cc == CcMode::Tcc {
        return compile_c99_with_tcc(&out_c, &out_exe, &rt_include, &c_src);
    }

    // Primary: MSVC cl.exe /O2 /utf-8 (native, zero-Rust, handles CJK paths)
    #[cfg(windows)]
    if matches!(effective_cc, CcMode::Auto | CcMode::Msvc) {
        if let Some((cl_exe, inc_paths, lib_paths)) = find_msvc_compiler() {
            let out_obj = dist_dir.join(format!("{stem}_c99.obj"));
            let inc_env = inc_paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(";");
            let lib_env = lib_paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(";");
            let mut cl_args: Vec<String> = vec!["/nologo".into(), "/O2".into()];
            if opt_mode != C99OptMode::Portable {
                cl_args.push("/GL".into());
                cl_args.push("/arch:AVX2".into());
            }
            cl_args.push("/utf-8".into());
            cl_args.push(format!("/I{}", rt_include.display()));
            cl_args.push(out_c.to_string_lossy().into_owned());
            cl_args.push(format!("/Fo:{}", out_obj.display()));
            cl_args.push(format!("/Fe:{}", out_exe.display()));
            cl_args.push("/link".into());
            if opt_mode != C99OptMode::Portable {
                cl_args.push("/LTCG".into());
            }
            cl_args.push("kernel32.lib".into());
            cl_args.push("shell32.lib".into());
            cl_args.push("user32.lib".into());
            let output = Command::new(&cl_exe)
                .env("INCLUDE", &inc_env)
                .env("LIB", &lib_env)
                .args(&cl_args)
                .output()
                .map_err(|e| format!("Failed to invoke cl.exe: {e}"))?;
            if output.status.success() {
                println!(
                    "[OK] Built ZERO-RUST native executable (C99 + MSVC /O2, {:?}) -> {}",
                    opt_mode,
                    out_exe.display()
                );
                return Ok(out_exe);
            }
            if effective_cc == CcMode::Msvc {
                return Err(format!(
                    "MSVC cl.exe failed:\n{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            eprintln!(
                "[WARN] MSVC cl.exe failed, falling back to gcc/tcc:\n{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        } else if effective_cc == CcMode::Msvc {
            return Err("MSVC cl.exe not found (try --cc auto or --cc tcc)".to_string());
        }
    }

    // Secondary: two-step MSYS2 gcc -O3 (safe for CJK TEMP paths on Windows)
    if matches!(effective_cc, CcMode::Auto | CcMode::Gcc) {
        let out_o = dist_dir.join(format!("{stem}_c99.o"));
        let mut c_args: Vec<String> = vec!["-O3".into(), "-std=c11".into()];
        let mut l_args: Vec<String> = vec!["-O3".into()];
        match opt_mode {
            C99OptMode::Portable => {}
            C99OptMode::Default => {
                c_args.extend(["-march=native".into(), "-flto".into()]);
                l_args.push("-flto".into());
            }
            C99OptMode::Fast => {
                // NaN-safe floating-point vectorization: explicitly preserve -fno-finite-math-only!
                let fast_flags = [
                    "-fno-math-errno",
                    "-fno-trapping-math",
                    "-fassociative-math",
                    "-freciprocal-math",
                    "-fno-signed-zeros",
                    "-fno-finite-math-only",
                    "-funroll-loops",
                ];
                c_args.extend(["-march=native".into(), "-flto".into()]);
                c_args.extend(fast_flags.iter().map(|s| (*s).to_string()));
                l_args.push("-flto".into());
                l_args.extend(fast_flags.iter().map(|s| (*s).to_string()));
            }
        }
        c_args.extend([
            format!("-I{}", rt_include.display()),
            "-c".into(),
            out_c.to_string_lossy().into_owned(),
            "-o".into(),
            out_o.to_string_lossy().into_owned(),
        ]);
        match Command::new("gcc")
            .env("TEMP", r"C:\Windows\Temp")
            .env("TMP", r"C:\Windows\Temp")
            .args(&c_args)
            .status()
        {
            Ok(c_status) if c_status.success() => {
                l_args.extend([
                    out_o.to_string_lossy().into_owned(),
                    "-o".into(),
                    out_exe.to_string_lossy().into_owned(),
                    "-lm".into(),
                    "-lshell32".into(),
                ]);
                let l_status = Command::new("gcc")
                    .env("TEMP", r"C:\Windows\Temp")
                    .env("TMP", r"C:\Windows\Temp")
                    .args(&l_args)
                    .status()
                    .map_err(|e| format!("Failed to link with gcc: {e}"))?;
                if !l_status.success() {
                    return Err("C99 linking failed with gcc".to_string());
                }
                println!(
                    "[OK] Built ZERO-RUST native executable (C99 + gcc -O3, {:?}) -> {}",
                    opt_mode,
                    out_exe.display()
                );
                return Ok(out_exe);
            }
            Ok(_) => {
                if effective_cc == CcMode::Gcc {
                    return Err("C99 compilation failed with gcc".to_string());
                }
            }
            Err(e) => {
                if effective_cc == CcMode::Gcc {
                    return Err(format!("Failed to invoke gcc: {e}"));
                }
            }
        }
    }

    // Route 2 fallback: bundled TinyCC (zero external tools required!)
    compile_c99_with_tcc(&out_c, &out_exe, &rt_include, &c_src)
}

fn compile_c99_with_tcc(
    out_c: &Path,
    out_exe: &Path,
    rt_include: &Path,
    c_src: &str,
) -> Result<PathBuf, String> {
    let tcc_dir = find_bundled_tcc_dir().ok_or_else(|| {
        "No C compiler found (cl.exe, gcc, or bundled TinyCC tcc.exe missing)".to_string()
    })?;
    let tcc_exe = tcc_dir.join("tcc.exe");
    let mut args: Vec<String> = vec![
        format!("-B{}", tcc_dir.display()),
        format!("-I{}", tcc_dir.join("include").display()),
        format!("-I{}", tcc_dir.join("include").join("winapi").display()),
        format!("-L{}", tcc_dir.join("lib").display()),
        format!("-I{}", rt_include.display()),
        out_c.to_string_lossy().into_owned(),
        "-o".into(),
        out_exe.to_string_lossy().into_owned(),
    ];
    if c_src.contains("braiter_http_rt.h") {
        args.push("-lws2_32".into());
    }
    if c_src.contains("braiter_win32_gui.h") || c_src.contains("braiter_gl_game.h") {
        args.extend(["-lgdi32".into(), "-luser32".into(), "-lopengl32".into()]);
    }
    let output = Command::new(&tcc_exe)
        .args(&args)
        .output()
        .map_err(|e| format!("Failed to invoke TinyCC ({}): {e}", tcc_exe.display()))?;
    if !output.status.success() {
        return Err(format!(
            "TinyCC compilation failed:\n{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    println!(
        "[OK] Built ZERO-RUST standalone executable (C99 + bundled TinyCC) -> {}",
        out_exe.display()
    );
    Ok(out_exe.to_path_buf())
}

#[cfg(windows)]
fn find_msvc_compiler() -> Option<(PathBuf, Vec<PathBuf>, Vec<PathBuf>)> {
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let vswhere = PathBuf::from(&pf86).join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    let mut vs_root: Option<PathBuf> = None;
    if vswhere.exists() {
        if let Ok(out) = Command::new(&vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "installationPath",
            ])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                vs_root = Some(PathBuf::from(s));
            }
        }
    }
    let root = vs_root?;
    let msvc_ver = newest_subdir(&root.join(r"VC\Tools\MSVC"))?;
    let cl_exe = msvc_ver.join(r"bin\Hostx64\x64\cl.exe");
    if !cl_exe.exists() {
        return None;
    }
    let mut inc = vec![msvc_ver.join("include")];
    let mut libs = vec![msvc_ver.join(r"lib\x64")];
    let kits_inc = PathBuf::from(&pf86).join(r"Windows Kits\10\Include");
    if let Some(sdk_ver) = newest_subdir(&kits_inc) {
        for sub in ["ucrt", "um", "shared"] {
            let p = sdk_ver.join(sub);
            if p.exists() { inc.push(p); }
        }
    }
    let kits_lib = PathBuf::from(&pf86).join(r"Windows Kits\10\Lib");
    if let Some(sdk_ver) = newest_subdir(&kits_lib) {
        for sub in [r"ucrt\x64", r"um\x64"] {
            let p = sdk_ver.join(sub);
            if p.exists() { libs.push(p); }
        }
    }
    Some((cl_exe, inc, libs))
}

fn build_file(path: &str, emit_ir_only: bool) -> Result<PathBuf, String> {
    build_file_opts_ext(path, emit_ir_only, false, None, LinkerMode::Auto)
}

fn build_file_opts_ext(
    path: &str,
    emit_ir_only: bool,
    emit_debug: bool,
    out_override: Option<&str>,
    linker_mode: LinkerMode,
) -> Result<PathBuf, String> {
    let src = read_source(path)?;
    let base_dir = Path::new(path).parent();
    let (prog, warnings) =
        parse_and_check_with_file(&src, Path::new(path)).map_err(|errs| errs.join("\n"))?;
    for w in &warnings {
        eprintln!("[WARN] {w}");
    }

    let stem = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let dist_dir = PathBuf::from("dist");
    fs::create_dir_all(&dist_dir)
        .map_err(|e| format!("Failed to create dist directory: {e}"))?;

    if prog.doc_type == DocType::Web {
        let html = web::emit_html_with_base(&prog, base_dir);
        let out_html = dist_dir.join(format!("{stem}.html"));
        fs::write(&out_html, html)
            .map_err(|e| format!("Failed to write {}: {e}", out_html.display()))?;
        println!("[OK] Built web page -> {}", out_html.display());
        return Ok(out_html);
    }

    if emit_ir_only || prog.doc_type == DocType::AppLinux {
        let target = TargetPlatform::from_doctype(prog.doc_type);
        let ir = llvm_ir::emit_llvm_ir(&prog, target);
        let out_ll = dist_dir.join(format!("{stem}.ll"));
        fs::write(&out_ll, ir).map_err(|e| format!("Failed to write {}: {e}", out_ll.display()))?;
        println!("[OK] Emitted LLVM 15+ IR -> {}", out_ll.display());
        return Ok(out_ll);
    }

    // Emit native x86-64 COFF object via Cranelift (zero LLVM dependency)
    let obj_bytes = cranelift_obj::emit_object(&prog)?;
    let out_obj = dist_dir.join(format!("{stem}.obj"));
    fs::write(&out_obj, &obj_bytes)
        .map_err(|e| format!("Failed to write {}: {e}", out_obj.display()))?;
    println!("[OK] Emitted native object -> {}", out_obj.display());

    let out_exe = out_override
        .map(PathBuf::from)
        .unwrap_or_else(|| dist_dir.join(format!("{stem}.exe")));
    if let Some(parent) = out_exe.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }

    // Route 1 (default for non-debug builds): Built-in pure-Rust PE64 linker + braiter_rt.dll
    // Requires ZERO Visual Studio, ZERO MSYS2/GCC, ZERO external linker!
    #[cfg(windows)]
    if !emit_debug && matches!(linker_mode, LinkerMode::Auto | LinkerMode::Native) {
        if let Some(rt_dll) = find_zheng_rt_dll() {
            let dll_name = "braiter_rt.dll";
            match pe_linker::link_coff_to_pe64(&obj_bytes, &out_exe, dll_name) {
                Ok(()) => {
                    if let Some(parent) = out_exe.parent() {
                        let dst_dll = parent.join(dll_name);
                        let should_copy = match (fs::metadata(&rt_dll), fs::metadata(&dst_dll)) {
                            (Ok(s), Ok(d)) => s.len() != d.len() || s.modified().ok() != d.modified().ok(),
                            _ => true,
                        };
                        if should_copy && rt_dll != dst_dll {
                            fs::copy(&rt_dll, &dst_dll).map_err(|e| {
                                format!("Failed to copy {} beside {}: {e}", rt_dll.display(), out_exe.display())
                            })?;
                        }
                    }
                    println!(
                        "[OK] Linked native PE64 executable (built-in linker + braiter_rt.dll) -> {}",
                        out_exe.display()
                    );
                    return Ok(out_exe);
                }
                Err(err) => {
                    if linker_mode == LinkerMode::Native {
                        return Err(err);
                    }
                    eprintln!("[WARN] Native PE64 linker fell back to MSVC/gcc: {err}");
                }
            }
        } else if linker_mode == LinkerMode::Native {
            return Err(
                "braiter_rt.dll not found (set BRAITER_RT_DLL or run `cargo build -p zheng-rt --release`)"
                    .to_string(),
            );
        }
    }

    // Legacy static path (--debug / --linker msvc): link against braiter_rt.lib via MSVC link.exe
    #[cfg(windows)]
    if let (Some(rt_lib), Some((link_exe, lib_paths))) = (find_zheng_rt_lib(), find_msvc_linker()) {
        let mut cmd = Command::new(&link_exe);
        cmd.arg("/NOLOGO")
            .arg("/SUBSYSTEM:CONSOLE")
            .arg(format!("/OUT:{}", out_exe.display()));
        if emit_debug {
            let out_pdb = dist_dir.join(format!("{stem}.pdb"));
            cmd.arg("/DEBUG").arg(format!("/PDB:{}", out_pdb.display()));
        }
        cmd.arg(&out_obj)
            .arg(&rt_lib);
        for lp in &lib_paths {
            cmd.arg(format!("/LIBPATH:{}", lp.display()));
        }
        if let Some(win52_dir) = find_windows_052_lib_dir(&rt_lib) {
            cmd.arg(format!("/LIBPATH:{}", win52_dir.display()));
        }
        cmd.args([
            "/NODEFAULTLIB:libcmt",
            "msvcrt.lib",
            "ucrt.lib",
            "vcruntime.lib",
            "legacy_stdio_definitions.lib",
            "opengl32.lib",
            "gdi32.lib",
            "kernel32.lib",
            "msimg32.lib",
            "user32.lib",
            "winspool.lib",
            "ntdll.lib",
            "userenv.lib",
            "ws2_32.lib",
            "dbghelp.lib",
            "synchronization.lib",
            "secur32.lib",
            "crypt32.lib",
            "ncrypt.lib",
            "advapi32.lib",
            "bcrypt.lib",
            "comdlg32.lib",
            "winmm.lib",
            "ole32.lib",
            "opengl32.lib",
            "windows.0.52.0.lib",
        ]);
        match cmd.output() {
            Ok(output) if output.status.success() => {
                if emit_debug {
                    let map_path = dist_dir.join(format!("{stem}.bag.map.json"));
                    let mut funcs_json = Vec::new();
                    for s in &prog.stmts {
                        if let crate::ast::Stmt::FuncDecl { name, span, .. } = s {
                            funcs_json.push(serde_json::json!({ "name": name, "line": span.line }));
                        }
                    }
                    let map_obj = serde_json::json!({
                        "source": path,
                        "pdb": format!("{stem}.pdb"),
                        "doctype": prog.doc_type.as_str(),
                        "functions": funcs_json
                    });
                    if let Ok(js) = serde_json::to_string_pretty(&map_obj) {
                        let _ = fs::write(&map_path, js);
                    }
                    println!("[OK] Emitted debug symbols -> dist\\{stem}.pdb & {}", map_path.display());
                }
                println!(
                    "[OK] Linked standalone native executable (MSVC + zheng-rt) -> {}",
                    out_exe.display()
                );
                return Ok(out_exe);
            }
            Ok(output) => {
                return Err(format!(
                    "MSVC link.exe failed:\n{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            Err(_) => {}
        }
    }

    // Fallback path: MSYS2 gcc / clang two-step C runtime link
    let rt_path = find_runtime_dir().join("braiter_rt.c");
    let rt_obj = dist_dir.join("braiter_rt.o");
    for linker in ["gcc", "clang"] {
        let mut link_inputs: Vec<PathBuf> = vec![out_obj.clone()];
        if rt_path.exists() {
            // Compile C runtime separately into dist/zeng_rt.o to avoid
            // non-ASCII Windows %TEMP% issues in MSYS2 gcc assembler.
            match Command::new(linker)
                .args(["-c", "-O2"])
                .arg(&rt_path)
                .arg("-o")
                .arg(&rt_obj)
                .output()
            {
                Ok(output) if output.status.success() => {
                    link_inputs.push(rt_obj.clone());
                }
                Ok(output) => {
                    return Err(format!(
                        "{linker} failed compiling runtime:\n{}",
                        String::from_utf8_lossy(&output.stderr)
                    ));
                }
                Err(_) => continue,
            }
        }
        let mut cmd = Command::new(linker);
        for inp in &link_inputs {
            cmd.arg(inp);
        }
        cmd.args(["-O2", "-o", out_exe.to_str().unwrap_or("")]);
        match cmd.output() {
            Ok(output) if output.status.success() => {
                println!(
                    "[OK] Linked standalone native executable ({linker}) -> {}",
                    out_exe.display()
                );
                return Ok(out_exe);
            }
            Ok(output) => {
                return Err(format!(
                    "{linker} failed:\n{}",
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
            Err(_) => continue,
        }
    }

    println!(
        "[INFO] Neither 'gcc' nor 'clang' found in PATH; keeping native object at {}.",
        out_obj.display()
    );
    Ok(out_obj)
}

fn max_mtime_millis(target: &Path) -> u128 {
    let mut best = 0u128;
    fn walk(p: &Path, best: &mut u128) {
        if let Ok(meta) = fs::metadata(p) {
            if meta.is_file() {
                let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
                if matches!(ext, "bag" | "css" | "js") {
                    if let Ok(m) = meta.modified() {
                        let ms = m
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis();
                        if ms > *best {
                            *best = ms;
                        }
                    }
                }
            } else if meta.is_dir() {
                if let Ok(rd) = fs::read_dir(p) {
                    for e in rd.flatten() {
                        walk(&e.path(), best);
                    }
                }
            }
        }
    }
    let watch_root = if target.is_file() {
        target.parent().unwrap_or_else(|| Path::new("."))
    } else {
        target
    };
    walk(watch_root, &mut best);
    if best == 0 {
        best = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
    }
    best
}

fn inject_live_reload(html: String, token: u128) -> String {
    let snippet = format!(
        "<script>(function(){{const _v=\"{token}\";setInterval(()=>{{fetch('/__zheng_reload').then(r=>r.text()).then(t=>{{if(t&&t!==_v)location.reload();}}).catch(()=>{{}});}},800);}})();</script>\n</body>"
    );
    if html.contains("</body>") {
        html.replacen("</body>", &snippet, 1)
    } else {
        format!("{html}\n{snippet}")
    }
}

pub fn dev_build_response(target: &Path, req_path: &str) -> (u16, &'static str, Vec<u8>) {
    let mtime = max_mtime_millis(target);
    if req_path == "/__zheng_reload" {
        return (200, "text/plain; charset=utf-8", mtime.to_string().into_bytes());
    }
    let clean = req_path.split('?').next().unwrap_or("/");
    if target.is_file() {
        if clean == "/" || clean == "/index.html" {
            let src = match fs::read_to_string(target) {
                Ok(s) => s,
                Err(e) => return (500, "text/plain; charset=utf-8", e.to_string().into_bytes()),
            };
            let base = target.parent();
            return match parse_and_check_with_base(&src, base) {
                Ok((prog, _)) => {
                    let html = inject_live_reload(web::emit_html_with_base(&prog, base), mtime);
                    (200, "text/html; charset=utf-8", html.into_bytes())
                }
                Err(errs) => {
                    let body = format!("<pre>{}</pre>", errs.join("\n"));
                    (500, "text/html; charset=utf-8", body.into_bytes())
                }
            };
        }
        if let Some(dir) = target.parent() {
            let rel = clean.trim_start_matches('/');
            let asset = dir.join(rel);
            if asset.is_file() && is_static_asset(&asset) {
                if let Ok(bytes) = fs::read(&asset) {
                    return (200, mime_for(&asset), bytes);
                }
            }
        }
        return (404, "text/plain; charset=utf-8", b"Not Found".to_vec());
    }

    // Directory mode
    let rel = clean.trim_start_matches('/');
    let zg_candidate = if rel.is_empty() || rel == "index.html" {
        target.join("index.bag")
    } else if rel.ends_with(".html") {
        target.join(rel.trim_end_matches(".html")).with_extension("bag")
    } else {
        target.join(rel).with_extension("bag")
    };
    if zg_candidate.is_file() {
        let src = match fs::read_to_string(&zg_candidate) {
            Ok(s) => s,
            Err(e) => return (500, "text/plain; charset=utf-8", e.to_string().into_bytes()),
        };
        return match parse_and_check_with_base(&src, Some(target)) {
            Ok((prog, _)) => {
                let html = inject_live_reload(web::emit_html_with_base(&prog, Some(target)), mtime);
                (200, "text/html; charset=utf-8", html.into_bytes())
            }
            Err(errs) => {
                let body = format!("<pre>{}</pre>", errs.join("\n"));
                (500, "text/html; charset=utf-8", body.into_bytes())
            }
        };
    }
    let asset = target.join(rel);
    if asset.is_file() && is_static_asset(&asset) {
        if let Ok(bytes) = fs::read(&asset) {
            return (200, mime_for(&asset), bytes);
        }
    }
    (404, "text/plain; charset=utf-8", b"Not Found".to_vec())
}

fn handle_dev_stream(target: &Path, mut stream: TcpStream) {
    let mut buf = [0u8; 4096];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let req = String::from_utf8_lossy(&buf[..n]);
    let req_path = req
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/");
    let (status, ctype, body) = dev_build_response(target, req_path);
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
}

fn run_dev_server(target: &Path, port: u16) -> Result<(), String> {
    if !target.exists() {
        return Err(format!("Path does not exist: {}", target.display()));
    }
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("Failed to bind 127.0.0.1:{port}: {e}"))?;
    let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
    println!(
        "[braiter dev] serving {} at http://127.0.0.1:{actual_port} (Ctrl+C to stop)",
        target.display()
    );
    for stream in listener.incoming().flatten() {
        handle_dev_stream(target, stream);
    }
    Ok(())
}

fn usage() -> String {
    "braiter 1.0.0 - Compiler for Braiter (.bag)\n\
Usage:\n\
  braiter init  [name]                 Scaffold a new Braiter project with braiter.toml
  braiter add   <name> <path|git> [--tag t]  Add dependency and update braiter.lock
  braiter remove <name>                Remove dependency from braiter.toml & braiter.lock
  braiter install                      Install/verify dependencies and generate braiter.lock
  braiter pkg   list                   List installed packages and SHA256 hashes\n\
  braiter check [file.bag]              Run lexer, parser, type, NaN & A11y checks\n\
  braiter build [file.bag|dir] [--linker auto|native|msvc] [--emit-ir] [--emit-c]\n\
              [--backend c99] [--cc auto|msvc|gcc|tcc] [--fast|--portable] [--debug] [-o out]\n\
                                     Emit native .exe (zero external tools!) / .pdb / .c / .ll / .html\n\
  braiter run   [file.bag]              Compile (Cranelift JIT) and run directly\n\
  braiter dev   <file.bag|dir> [--port 3000]  Start local live-reload dev server\n\
  braiter test  [path]                 Discover and run *_test.bag unit tests\n\
  braiter fmt   [path] [--check]       Format .bag source files (4-space standard)\n\
  braiter doc   [path] [-o out.md]     Generate Markdown API docs from ### comments\n\
  braiter lsp                          Start Language Server Protocol (stdio JSON-RPC)\n\
  braiter dap                          Start Debug Adapter Protocol server (stdio)\n\
Env:\n\
  BRAITER_RT_DLL=<path>                Override path to braiter_rt.dll for native PE64 linking\n\
  BRAITER_RT_LIB=<path>                Override path to unified braiter_rt.lib for MSVC static linking\n\
  BRAITER_RUNTIME_DIR=<path>           Override path to runtime/ C99 headers\n\
  BRAITER_CC=<auto|msvc|gcc|tcc>       Override C99 compiler for --backend c99 / braiter_selfhost\n\
  BRAITER_HEADLESS=1                   Run ext window / ext game headlessly for automated tests\n"
        .to_string()
}

fn find_zheng_rt_dll() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("BRAITER_RT_DLL") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let adj = dir.join("braiter_rt.dll");
            if adj.exists() {
                return Some(adj);
            }
        }
    }
    for cand in ["target/release/braiter_rt.dll", "target/debug/braiter_rt.dll"] {
        let pb = PathBuf::from(cand);
        if pb.exists() {
            return Some(pb);
        }
    }
    None
}

fn find_bundled_tcc_dir() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let same = dir.join("tcc");
            if same.join("tcc.exe").exists() {
                return Some(same);
            }
            if let Some(parent) = dir.parent() {
                let up = parent.join("tcc");
                if up.join("tcc.exe").exists() {
                    return Some(up);
                }
            }
        }
    }
    let local = PathBuf::from("tools/tcc");
    if local.join("tcc.exe").exists() {
        return Some(local);
    }
    None
}

fn find_runtime_dir() -> PathBuf {
    if let Ok(p) = std::env::var("BRAITER_RUNTIME_DIR") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return pb;
        }
    }
    let cwd_rt = Path::new("runtime");
    if cwd_rt.join("braiter_c99_rt.h").exists() {
        return cwd_rt.to_path_buf();
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let same_dir = dir.join("runtime");
            if same_dir.join("braiter_c99_rt.h").exists() {
                return same_dir;
            }
            if let Some(parent) = dir.parent() {
                let parent_rt = parent.join("runtime");
                if parent_rt.join("braiter_c99_rt.h").exists() {
                    return parent_rt;
                }
            }
        }
    }
    PathBuf::from("runtime")
}

#[cfg(windows)]
fn find_zheng_rt_lib() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("BRAITER_RT_LIB") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let adj = dir.join("braiter_rt.lib");
            if adj.exists() {
                return Some(adj);
            }
        }
    }
    for cand in ["target/release/braiter_rt.lib", "target/debug/braiter_rt.lib"] {
        let pb = PathBuf::from(cand);
        if pb.exists() {
            return Some(pb);
        }
    }
    if Path::new("crates/zheng-rt/Cargo.toml").exists() {
        let status = Command::new("cargo")
            .args(["build", "-p", "zheng-rt", "--release"])
            .status()
            .ok()?;
        if status.success() {
            let pb = PathBuf::from("target/release/braiter_rt.lib");
            if pb.exists() {
                return Some(pb);
            }
        }
    }
    None
}

#[cfg(windows)]
fn find_windows_052_lib_dir(rt_lib: &Path) -> Option<PathBuf> {
    if let Some(dir) = rt_lib.parent() {
        if dir.join("windows.0.52.0.lib").exists() {
            return Some(dir.to_path_buf());
        }
    }
    let cargo_home = std::env::var("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|_| std::env::var("USERPROFILE").map(|u| PathBuf::from(u).join(".cargo")))
        .ok()?;
    let reg_src = cargo_home.join("registry").join("src");
    if let Ok(indices) = fs::read_dir(&reg_src) {
        for idx in indices.flatten() {
            if let Ok(crates) = fs::read_dir(idx.path()) {
                for c in crates.flatten() {
                    let name = c.file_name().to_string_lossy().into_owned();
                    if name.starts_with("windows_x86_64_msvc-0.52.") {
                        let lib_dir = c.path().join("lib");
                        if lib_dir.join("windows.0.52.0.lib").exists() {
                            return Some(lib_dir);
                        }
                    }
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn newest_subdir(parent: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(parent)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.pop()
}

#[cfg(windows)]
fn find_msvc_linker() -> Option<(PathBuf, Vec<PathBuf>)> {
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let vswhere = PathBuf::from(&pf86).join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    let mut vs_root: Option<PathBuf> = None;
    if vswhere.exists() {
        if let Ok(out) = Command::new(&vswhere)
            .args([
                "-latest",
                "-products",
                "*",
                "-requires",
                "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
                "-property",
                "installationPath",
            ])
            .output()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                vs_root = Some(PathBuf::from(s));
            }
        }
    }
    let root = vs_root?;
    let msvc_ver = newest_subdir(&root.join(r"VC\Tools\MSVC"))?;
    let link_exe = msvc_ver.join(r"bin\Hostx64\x64\link.exe");
    if !link_exe.exists() {
        return None;
    }
    let mut lib_paths = vec![msvc_ver.join(r"lib\x64")];
    let kits_lib = PathBuf::from(&pf86).join(r"Windows Kits\10\Lib");
    if let Some(sdk_ver) = newest_subdir(&kits_lib) {
        let um = sdk_ver.join(r"um\x64");
        let ucrt = sdk_ver.join(r"ucrt\x64");
        if um.exists() {
            lib_paths.push(um);
        }
        if ucrt.exists() {
            lib_paths.push(ucrt);
        }
    }
    Some((link_exe, lib_paths))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_page_dir_build_and_assets() {
        let root = std::env::temp_dir().join("zheng_multipage_build_test");
        let dist = std::env::temp_dir().join("zheng_multipage_dist_test");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&dist);
        fs::create_dir_all(root.join("components")).unwrap();
        fs::write(
            root.join("components/card.bag"),
            "component Card(title:text):\n\tdiv.card:\n\t\th2 \"{title}\"\n\t\tslot\n",
        )
        .unwrap();
        fs::write(
            root.join("index.bag"),
            "<!DOCTYPE web>\ntitle = \"首頁\"\nbody:\n\tinclude \"components/card.bag\"\n\tCard(title = \"歡迎\"):\n\t\tp \"內容\"\n",
        )
        .unwrap();
        fs::write(root.join("_helper.bag"), "p \"skip me\"\n").unwrap();
        fs::write(root.join("app.css"), "body { margin: 0; }\n").unwrap();

        let outputs = build_dir_to(&root, &dist).expect("dir build ok");
        assert_eq!(outputs.len(), 1);
        let html = fs::read_to_string(dist.join("index.html")).unwrap();
        assert!(html.contains("<h2>歡迎</h2>") || html.contains("歡迎"), "html={html}");
        assert!(dist.join("app.css").exists());
        assert!(!dist.join("_helper.html").exists());

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&dist);
    }

    #[test]
    fn dev_server_serves_html_with_reload_and_endpoint() {
        let root = std::env::temp_dir().join("zheng_dev_server_test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let file = root.join("index.bag");
        fs::write(&file, "<!DOCTYPE web>\ntitle = \"預覽\"\nbody:\n\th1 \"嗨\"\n").unwrap();

        let (status, ctype, body) = dev_build_response(&file, "/");
        assert_eq!(status, 200);
        assert!(ctype.contains("text/html"));
        let html = String::from_utf8(body).unwrap();
        assert!(html.contains("<h1>嗨</h1>"));
        assert!(html.contains("/__zheng_reload"));

        let (rstatus, _, rbody) = dev_build_response(&file, "/__zheng_reload");
        assert_eq!(rstatus, 200);
        assert!(!String::from_utf8(rbody).unwrap().is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn m4_modules_visibility_cycle_test_fmt_doc() {
        let root = std::env::temp_dir().join("zheng_m4_modules_test");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("modules")).unwrap();
        fs::create_dir_all(root.join("tests")).unwrap();

        fs::write(
            root.join("braiter.toml"),
            "[package]\nname = \"m4demo\"\nversion = \"0.1.0\"\nentry = \"main.bag\"\ndoctype = \"app.windows\"\n[dependencies]\ngeo = \"modules/geo.bag\"\n",
        ).unwrap();
        fs::write(
            root.join("modules/geo.bag"),
            "### 內部平方輔助函式（私有）\nfunc sq(x: num): num {\n    return x * x\n}\n\n### 二維點結構\npub type Vec2 {\n    x: num\n    y: num\n}\n\n### 計算距離平方\npub func distSq(a: num, b: num): num {\n    return sq(a) + sq(b)\n}\n",
        ).unwrap();
        fs::write(
            root.join("main.bag"),
            "<!DOCTYPE app.windows>\nuse \"geo\" as geo\nvar p: geo.Vec2 = geo.Vec2(x = 3, y = 4)\nprint(\"{geo.distSq(p.x, p.y)}\")\n",
        ).unwrap();
        fs::write(
            root.join("tests/geo_test.bag"),
            "<!DOCTYPE app.windows>\nuse \"../modules/geo.bag\" as geo\nfunc test_dist() {\n    assertEq(geo.distSq(3, 4), 25)\n    assertNe(geo.distSq(1, 2), 99)\n    assert(geo.distSq(0, 0) == 0)\n}\n",
        ).unwrap();

        // 1. Valid namespaced module + dependency resolution
        let main_src = fs::read_to_string(root.join("main.bag")).unwrap();
        let (prog, _) = parse_and_check_with_file(&main_src, &root.join("main.bag")).expect("m4 module ok");
        assert_eq!(cranelift_jit::run_jit(&prog).expect("run m4 ok"), 0);

        // 2. Private visibility error
        let bad_vis = "<!DOCTYPE app.windows>\nuse \"modules/geo.bag\" as geo\nprint(\"{geo.sq(3)}\")\n";
        let errs = parse_and_check_with_file(bad_vis, &root.join("bad.bag")).expect_err("must reject private");
        assert!(errs.iter().any(|e| e.contains("private")), "errs={errs:?}");

        // 3. Circular dependency error
        fs::write(root.join("a.bag"), "use \"b.bag\" as b\npub func fa(): num { return 1 }\n").unwrap();
        fs::write(root.join("b.bag"), "use \"a.bag\" as a\npub func fb(): num { return 2 }\n").unwrap();
        let cyc_errs = parse_and_check_with_file("<!DOCTYPE app.windows>\nuse \"a.bag\" as a\n", &root.join("entry.bag"))
            .expect_err("must detect circular dependency");
        assert!(cyc_errs.iter().any(|e| e.contains("Circular")), "cyc_errs={cyc_errs:?}");

        // 4. Built-in test runner
        crate::tools::test_runner::run_tests(&root.join("tests")).expect("braiter test ok");

        // 5. Formatter
        let formatted = crate::tools::formatter::format_source("func f(x:num):num{\n  return x+1\n}\n");
        assert!(formatted.contains("    return x+1"), "formatted={formatted:?}");

        // 6. Doc generator
        let docs = crate::tools::docgen::generate_docs_markdown(&root.join("modules/geo.bag")).expect("docgen ok");
        assert!(docs.contains("distSq") && docs.contains("計算距離平方"), "docs={docs}");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pkg_add_install_lockfile_and_use_resolves() {
        let root = std::env::temp_dir().join("zheng_pkg_lock_test");
        let _ = fs::remove_dir_all(&root);
        let pkg_dir = root.join("deps").join("greetlib");
        fs::create_dir_all(&pkg_dir).unwrap();
        fs::write(
            pkg_dir.join("lib.bag"),
            "pub func doubleIt(n: num): num {\n    return n * 2\n}\n",
        ).unwrap();
        fs::write(
            pkg_dir.join("extra.bag"),
            "pub func tripleIt(n: num): num {\n    return n * 3\n}\n",
        ).unwrap();
        crate::project::scaffold_init(&root, "pkgdemo").unwrap();
        crate::project::add_package(&root, "greetlib", "deps/greetlib", None).expect("add pkg ok");
        let lock = crate::project::load_lockfile(&root).expect("load lock ok");
        assert_eq!(lock.len(), 1);
        assert_eq!(lock[0].name, "greetlib");
        assert_eq!(lock[0].sha256.len(), 64);

        let entry = root.join("main.bag");
        let src = "<!DOCTYPE app.windows>\nuse \"greetlib\" as g\nuse \"greetlib/extra.bag\" as ex\nassertEq(g.doubleIt(21), 42)\nassertEq(ex.tripleIt(7), 21)\n";
        fs::write(&entry, src).unwrap();
        let (prog, _) = parse_and_check_with_file(src, &entry).expect("parse pkg use ok");
        assert_eq!(cranelift_jit::run_jit(&prog).expect("run pkg use ok"), 0);

        crate::project::remove_package(&root, "greetlib").expect("remove pkg ok");
        let lock_after = crate::project::load_lockfile(&root).expect("load lock after ok");
        assert!(lock_after.is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
