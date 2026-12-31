use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DocEntry {
    pub kind: &'static str,
    pub is_pub: bool,
    pub signature: String,
    pub doc: String,
}

pub fn extract_docs_from_source(src: &str) -> Vec<DocEntry> {
    let mut entries = Vec::new();
    let mut pending_doc: Vec<String> = Vec::new();
    for line in src.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("###") {
            pending_doc.push(rest.trim().to_string());
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("##") {
            pending_doc.push(rest.trim().to_string());
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            if trimmed.is_empty() {
                pending_doc.clear();
            }
            continue;
        }
        let (is_pub, rest) = if let Some(r) = trimmed.strip_prefix("pub ") {
            (true, r.trim())
        } else {
            (false, trimmed)
        };
        let kind = if rest.starts_with("async func ") || rest.starts_with("func ") {
            Some("func")
        } else if rest.starts_with("type ") {
            Some("type")
        } else if rest.starts_with("enum ") {
            Some("enum")
        } else if rest.starts_with("const ") {
            Some("const")
        } else if rest.starts_with("extend ") {
            Some("extend")
        } else {
            None
        };
        if let Some(k) = kind {
            let sig = rest
                .trim_end_matches('{')
                .trim_end_matches(':')
                .trim()
                .to_string();
            entries.push(DocEntry {
                kind: k,
                is_pub,
                signature: sig,
                doc: pending_doc.join(" "),
            });
        }
        pending_doc.clear();
    }
    entries
}

pub fn generate_docs_markdown(path: &Path) -> Result<String, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    collect_zg(path, &mut files)?;
    files.sort();
    let mut md = String::from("# API 文件（由 `braiter doc` 自動產生）\n\n");
    for f in &files {
        let src = fs::read_to_string(f)
            .map_err(|e| format!("Failed to read '{}': {e}", f.display()))?;
        let docs = extract_docs_from_source(&src);
        if docs.is_empty() {
            continue;
        }
        let title = f.display().to_string().replace('\\', "/");
        md.push_str(&format!("## `{title}`\n\n"));
        for d in docs {
            let vis = if d.is_pub { "`pub` " } else { "" };
            md.push_str(&format!("### {vis}`{}`\n\n", d.signature));
            if !d.doc.is_empty() {
                md.push_str(&format!("{}\n\n", d.doc));
            }
        }
    }
    Ok(md)
}

fn collect_zg(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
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
            collect_zg(&p, out)?;
        }
    }
    Ok(())
}
