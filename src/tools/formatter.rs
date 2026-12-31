use std::fs;
use std::path::Path;

/// Formats a Braiter (.bag) source string with consistent 4-space indentation,
/// trimmed trailing whitespace, normalized blank lines, and preserved strings/comments.
pub fn format_source(src: &str) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    let mut brace_depth: usize = 0;
    let mut prev_blank = false;

    for raw_line in src.lines() {
        let expanded = raw_line.replace('\t', "    ");
        let trimmed = expanded.trim_end();
        let leading_spaces = trimmed.len() - trimmed.trim_start().len();
        let content = trimmed.trim_start();

        if content.is_empty() {
            if !prev_blank && !out_lines.is_empty() {
                out_lines.push(String::new());
                prev_blank = true;
            }
            continue;
        }
        prev_blank = false;

        // Comment or doctype: preserve clean indentation
        if content.starts_with("<!DOCTYPE") {
            out_lines.push(content.to_string());
            continue;
        }

        let leading_close = content.starts_with('}');
        let effective_depth = if leading_close {
            brace_depth.saturating_sub(1)
        } else {
            brace_depth
        };

        let indent = if brace_depth > 0 || leading_close {
            "    ".repeat(effective_depth)
        } else {
            // Normalize colon-block indentation to multiples of 4 spaces
            let level = (leading_spaces + 2) / 4;
            "    ".repeat(level)
        };

        out_lines.push(format!("{indent}{content}"));

        // Update brace depth outside string literals and comments
        let mut in_str: Option<char> = None;
        let mut escaped = false;
        for ch in content.chars() {
            if escaped {
                escaped = false;
                continue;
            }
            if let Some(q) = in_str {
                if ch == '\\' {
                    escaped = true;
                } else if ch == q {
                    in_str = None;
                }
                continue;
            }
            match ch {
                '#' => break,
                '"' | '\'' => in_str = Some(ch),
                '{' => brace_depth += 1,
                '}' => brace_depth = brace_depth.saturating_sub(1),
                _ => {}
            }
        }
    }

    while out_lines.last().is_some_and(|l| l.is_empty()) {
        out_lines.pop();
    }
    let mut res = out_lines.join("\n");
    if !res.is_empty() {
        res.push('\n');
    }
    res
}

pub fn format_path(path: &Path, check_only: bool) -> Result<bool, String> {
    let mut files = Vec::new();
    collect_zg_files(path, &mut files)?;
    let mut changed = 0usize;
    for f in &files {
        let src = fs::read_to_string(f)
            .map_err(|e| format!("Failed to read '{}': {e}", f.display()))?;
        let formatted = format_source(&src);
        if formatted != src.replace("\r\n", "\n") {
            changed += 1;
            if check_only {
                eprintln!("[UNFORMATTED] {}", f.display());
            } else {
                fs::write(f, &formatted)
                    .map_err(|e| format!("Failed to write '{}': {e}", f.display()))?;
                println!("[FMT] {}", f.display());
            }
        }
    }
    if check_only && changed > 0 {
        return Err(format!("{changed} file(s) need formatting."));
    }
    println!(
        "[OK] Checked {} file(s), {} reformatted.",
        files.len(),
        changed
    );
    Ok(changed == 0)
}

fn collect_zg_files(path: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<(), String> {
    if path.is_file() {
        if path.extension().and_then(|s| s.to_str()) == Some("bag") {
            out.push(path.to_path_buf());
        }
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
            collect_zg_files(&p, out)?;
        }
    }
    Ok(())
}
