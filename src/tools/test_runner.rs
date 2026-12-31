use crate::ast::{CallArg, Expr, Program, Stmt};
use crate::codegen::cranelift_jit;
use crate::parse_and_check_with_file;
use crate::token::Span;
use std::fs;
use std::path::{Path, PathBuf};

fn collect_test_files(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if path.is_file() {
        out.push(path.to_path_buf());
        return Ok(());
    }
    if path.is_dir() {
        let entries = fs::read_dir(path)
            .map_err(|e| format!("Failed to read dir '{}': {e}", path.display()))?;
        for e in entries.flatten() {
            let p = e.path();
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name == "dist" || name == "target" || name.starts_with('.') {
                continue;
            }
            if p.is_dir() {
                collect_test_files(&p, out)?;
            } else if name.ends_with("_test.bag") {
                out.push(p);
            }
        }
    }
    Ok(())
}

pub fn run_tests(path: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    collect_test_files(path, &mut files)?;
    files.sort();
    if files.is_empty() {
        return Err(format!("No *_test.bag files found under '{}'.", path.display()));
    }

    let mut passed = 0usize;
    let mut failed = 0usize;

    for file in &files {
        let src = fs::read_to_string(file)
            .map_err(|e| format!("Failed to read '{}': {e}", file.display()))?;
        let (prog, _) = match parse_and_check_with_file(&src, file) {
            Ok(v) => v,
            Err(errs) => {
                failed += 1;
                eprintln!("[FAIL] {} — {}", file.display(), errs.join(" | "));
                continue;
            }
        };

        let test_funcs: Vec<String> = prog
            .stmts
            .iter()
            .filter_map(|s| match s {
                Stmt::FuncDecl { name, params, .. }
                    if name.starts_with("test_") && params.is_empty() =>
                {
                    Some(name.clone())
                }
                _ => None,
            })
            .collect();

        if test_funcs.is_empty() {
            match cranelift_jit::run_jit(&prog) {
                Ok(0) => {
                    passed += 1;
                    println!("[PASS] {}", file.display());
                }
                Ok(code) => {
                    failed += 1;
                    eprintln!("[FAIL] {} (exit code {code})", file.display());
                }
                Err(e) => {
                    failed += 1;
                    eprintln!("[FAIL] {} — {e}", file.display());
                }
            }
            continue;
        }

        for tname in test_funcs {
            let mut stmts = prog.stmts.clone();
            stmts.push(Stmt::Expr(
                Expr::Call {
                    callee: Box::new(Expr::Ident(tname.clone())),
                    type_args: Vec::new(),
                    args: Vec::<CallArg>::new(),
                },
                Span::new(1, 1),
            ));
            let single = Program {
                doc_type: prog.doc_type,
                source_file: prog.source_file.clone(),
                web_meta: prog.web_meta.clone(),
                stmts,
                web_nodes: Vec::new(),
            };
            match cranelift_jit::run_jit(&single) {
                Ok(0) => {
                    passed += 1;
                    println!("[PASS] {}::{tname}", file.display());
                }
                Ok(code) => {
                    failed += 1;
                    eprintln!("[FAIL] {}::{tname} (exit code {code})", file.display());
                }
                Err(e) => {
                    failed += 1;
                    eprintln!("[FAIL] {}::{tname} — {e}", file.display());
                }
            }
        }
    }

    println!("\nTest summary: {passed} passed, {failed} failed.");
    if failed > 0 {
        Err(format!("{failed} test(s) failed."))
    } else {
        Ok(())
    }
}
