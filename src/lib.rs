pub mod ast;
pub mod checker;
pub mod codegen;
pub mod driver;
pub mod lexer;
pub mod modules;
pub mod mono;
pub mod parser;
pub mod project;
pub mod token;
pub mod tools;
pub use braiter_rt::{arc, concurrency, ext_game, ext_game_assets, ext_game_gpu, ext_window, runtime, stdlib_ffi, stdlib_m5, stdlib_v10};

use crate::ast::{Program, WebNode};
use crate::codegen::TargetPlatform;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn expand_web_includes(
    nodes: Vec<WebNode>,
    base_dir: Option<&Path>,
    visited: &mut HashSet<PathBuf>,
    hoisted_stmts: &mut Vec<crate::ast::Stmt>,
    hoisted_styles: &mut Vec<WebNode>,
    hoisted_css: &mut Vec<String>,
) -> Vec<WebNode> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            WebNode::Include(rel_path, span) => {
                if let Some(dir) = base_dir {
                    let full = dir.join(&rel_path);
                    let canon = std::fs::canonicalize(&full).unwrap_or_else(|_| full.clone());
                    if visited.contains(&canon) {
                        continue;
                    }
                    if let Ok(raw_src) = std::fs::read_to_string(&full) {
                        visited.insert(canon);
                        let wrapped = if raw_src.trim_start().starts_with("<!DOCTYPE") {
                            raw_src
                        } else {
                            format!("<!DOCTYPE web>\n{raw_src}")
                        };
                        if let Ok(tokens) = lexer::tokenize(&wrapped) {
                            if let Ok(partial) = parser::parse(&tokens) {
                                let child_base = full.parent();
                                for css in partial.web_meta.css {
                                    if !hoisted_css.contains(&css) {
                                        hoisted_css.push(css);
                                    }
                                }
                                let expanded_children = expand_web_includes(
                                    partial.web_nodes,
                                    child_base,
                                    visited,
                                    hoisted_stmts,
                                    hoisted_styles,
                                    hoisted_css,
                                );
                                hoisted_stmts.extend(partial.stmts);
                                for cn in expanded_children {
                                    if matches!(cn, WebNode::StyleRaw(_, _)) {
                                        hoisted_styles.push(cn);
                                    } else {
                                        out.push(cn);
                                    }
                                }
                                continue;
                            }
                        }
                    }
                }
                out.push(WebNode::Include(rel_path, span));
            }
            WebNode::Element {
                tag,
                classes,
                attrs,
                text,
                children,
                span,
            } => {
                let children = expand_web_includes(
                    children,
                    base_dir,
                    visited,
                    hoisted_stmts,
                    hoisted_styles,
                    hoisted_css,
                );
                out.push(WebNode::Element {
                    tag,
                    classes,
                    attrs,
                    text,
                    children,
                    span,
                });
            }
            WebNode::If {
                cond,
                then_nodes,
                else_nodes,
                span,
            } => {
                let then_nodes = expand_web_includes(
                    then_nodes,
                    base_dir,
                    visited,
                    hoisted_stmts,
                    hoisted_styles,
                    hoisted_css,
                );
                let else_nodes = expand_web_includes(
                    else_nodes,
                    base_dir,
                    visited,
                    hoisted_stmts,
                    hoisted_styles,
                    hoisted_css,
                );
                out.push(WebNode::If {
                    cond,
                    then_nodes,
                    else_nodes,
                    span,
                });
            }
            WebNode::ForIn {
                var,
                index_var,
                iter,
                body,
                span,
            } => {
                let body = expand_web_includes(
                    body,
                    base_dir,
                    visited,
                    hoisted_stmts,
                    hoisted_styles,
                    hoisted_css,
                );
                out.push(WebNode::ForIn {
                    var,
                    index_var,
                    iter,
                    body,
                    span,
                });
            }
            WebNode::ForRange {
                var,
                start,
                end,
                step,
                body,
                span,
            } => {
                let body = expand_web_includes(
                    body,
                    base_dir,
                    visited,
                    hoisted_stmts,
                    hoisted_styles,
                    hoisted_css,
                );
                out.push(WebNode::ForRange {
                    var,
                    start,
                    end,
                    step,
                    body,
                    span,
                });
            }
            WebNode::Match {
                subject,
                arms,
                span,
            } => {
                let arms = arms
                    .into_iter()
                    .map(|(p, b)| {
                        let b = expand_web_includes(
                            b,
                            base_dir,
                            visited,
                            hoisted_stmts,
                            hoisted_styles,
                            hoisted_css,
                        );
                        (p, b)
                    })
                    .collect();
                out.push(WebNode::Match {
                    subject,
                    arms,
                    span,
                });
            }
            WebNode::Router { routes, span } => {
                let routes = routes
                    .into_iter()
                    .map(|(p, b)| {
                        let b = expand_web_includes(
                            b,
                            base_dir,
                            visited,
                            hoisted_stmts,
                            hoisted_styles,
                            hoisted_css,
                        );
                        (p, b)
                    })
                    .collect();
                out.push(WebNode::Router { routes, span });
            }
            WebNode::ComponentCall {
                name,
                props,
                events,
                children,
                span,
            } => {
                let children = expand_web_includes(
                    children,
                    base_dir,
                    visited,
                    hoisted_stmts,
                    hoisted_styles,
                    hoisted_css,
                );
                out.push(WebNode::ComponentCall {
                    name,
                    props,
                    events,
                    children,
                    span,
                });
            }
            other => out.push(other),
        }
    }
    out
}

#[allow(dead_code)]
fn expand_native_uses(
    stmts: Vec<crate::ast::Stmt>,
    base_dir: Option<&Path>,
    visited: &mut HashSet<PathBuf>,
    doc_type: token::DocType,
) -> Result<Vec<crate::ast::Stmt>, Vec<String>> {
    let mut out = Vec::new();
    for stmt in stmts {
        if let crate::ast::Stmt::Use { ref path, span, .. } = stmt {
            if let Some(dir) = base_dir {
                let full = dir.join(path);
                let canon = std::fs::canonicalize(&full).unwrap_or_else(|_| full.clone());
                if visited.contains(&canon) {
                    continue;
                }
                let raw_src = std::fs::read_to_string(&full).map_err(|e| {
                    vec![format!(
                        "Module error at {}:{}: failed to read '{}': {e}",
                        span.line,
                        span.col,
                        full.display()
                    )]
                })?;
                visited.insert(canon);
                let wrapped = if raw_src.trim_start().starts_with("<!DOCTYPE") {
                    raw_src
                } else {
                    format!("<!DOCTYPE {}>\n{raw_src}", doc_type.as_str())
                };
                let tokens = lexer::tokenize(&wrapped).map_err(|e| {
                    vec![format!("In module '{}': {e}", full.display())]
                })?;
                let partial = parser::parse(&tokens).map_err(|e| {
                    vec![format!("In module '{}': {e}", full.display())]
                })?;
                let expanded =
                    expand_native_uses(partial.stmts, full.parent(), visited, doc_type)?;
                out.extend(expanded);
                continue;
            }
        }
        out.push(stmt);
    }
    Ok(out)
}

pub fn parse_and_check_with_base(
    source: &str,
    base_dir: Option<&Path>,
) -> Result<(Program, Vec<String>), Vec<String>> {
    let tokens = lexer::tokenize(source).map_err(|e| vec![e.to_string()])?;
    let mut program = parser::parse(&tokens).map_err(|e| vec![e.to_string()])?;
    if program.doc_type == token::DocType::Web && base_dir.is_some() {
        let mut visited = HashSet::new();
        let mut hoisted_stmts = Vec::new();
        let mut hoisted_styles = Vec::new();
        let mut hoisted_css = Vec::new();
        let expanded = expand_web_includes(
            std::mem::take(&mut program.web_nodes),
            base_dir,
            &mut visited,
            &mut hoisted_stmts,
            &mut hoisted_styles,
            &mut hoisted_css,
        );
        // Hoist included declarations before root statements so components/funcs are visible
        let root_stmts = std::mem::take(&mut program.stmts);
        hoisted_stmts.extend(root_stmts);
        program.stmts = hoisted_stmts;
        for css in hoisted_css {
            if !program.web_meta.css.contains(&css) {
                program.web_meta.css.push(css);
            }
        }
        hoisted_styles.extend(expanded);
        program.web_nodes = hoisted_styles;
    } else if program.doc_type != token::DocType::Web && base_dir.is_some() {
        let mut deps = std::collections::HashMap::new();
        let mut cursor = base_dir;
        while let Some(d) = cursor {
            if let Ok(Some(manifest)) = project::load_manifest(d) {
                deps = manifest.dependencies;
                break;
            }
            cursor = d.parent();
        }
        program.stmts = modules::expand_uses(
            std::mem::take(&mut program.stmts),
            base_dir,
            program.doc_type,
            &deps,
        )?;
    }
    let warnings = checker::check_with_warnings(&program)
        .map_err(|errs| errs.into_iter().map(|e| e.to_string()).collect::<Vec<_>>())?;
    Ok((program, warnings))
}

pub fn parse_and_check_with_file(
    source: &str,
    file_path: &Path,
) -> Result<(Program, Vec<String>), Vec<String>> {
    let (mut prog, warnings) = parse_and_check_with_base(source, file_path.parent())?;
    prog.source_file = file_path.to_string_lossy().replace('\\', "/");
    Ok((prog, warnings))
}

pub fn parse_and_check(source: &str) -> Result<Program, Vec<String>> {
    parse_and_check_with_base(source, None).map(|(p, _)| p)
}

pub fn compile_to_ir(source: &str) -> Result<String, Vec<String>> {
    let program = parse_and_check(source)?;
    let target = TargetPlatform::from_doctype(program.doc_type);
    Ok(codegen::llvm_ir::emit_llvm_ir(&program, target))
}

pub fn compile_web(source: &str) -> Result<String, Vec<String>> {
    let program = parse_and_check(source)?;
    Ok(codegen::web::emit_html(&program))
}
